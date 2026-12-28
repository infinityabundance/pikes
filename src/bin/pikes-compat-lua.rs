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

#[path = "../compat_adapter/protocol.rs"]
mod protocol;

use std::env;
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, Read, Write};
use std::net::Shutdown;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, TryRecvError};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use protocol::{
    encode_install, parse_hello_response, parse_install_error, parse_install_response,
    parse_shim_output, translate, AckOutcome, AliasBook, DispatchLookup, InstallResponse,
    Translation, HELLO_LINE, MAX_CONFIG_BYTES, MAX_SHIM_OUTPUT_BYTES,
};

const HL_SHIM: &str = include_str!("../compat_adapter/hl_shim.lua");
const SOCKET_NAME: &str = "adapter.sock";
const MAX_SOCKET_LINE: usize = 4096;
const MAX_CHILDREN: usize = 16;
const DEFAULT_LUA_TIMEOUT_MS: u64 = 3000;
const MIN_LUA_TIMEOUT_MS: u64 = 200;
const MAX_LUA_TIMEOUT_MS: u64 = 30_000;
const INSTALL_RESPONSE_TIMEOUT: Duration = Duration::from_millis(3000);
const EVENT_READ_TIMEOUT: Duration = Duration::from_millis(30);
const CONNECT_ATTEMPTS: u32 = 200;
const CONNECT_RETRY: Duration = Duration::from_millis(10);

struct Options {
    runtime_dir: PathBuf,
    config: PathBuf,
    home: PathBuf,
    omarchy_path: PathBuf,
    lua: String,
    log: Option<PathBuf>,
    work_dir: Option<PathBuf>,
    lua_timeout_ms: u64,
    trusted_config: bool,
}

fn usage() -> ! {
    eprintln!(
        "usage: pikes-compat-lua --runtime-dir DIR --config PATH [--home DIR] [--omarchy-path PATH] [--lua PATH] [--log PATH] [--work-dir DIR] [--lua-timeout-ms N] [--config-mode trusted|discovery] [--version]"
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

fn parse_options(args: &[String]) -> Result<Options, String> {
    let mut runtime_dir = None;
    let mut config = None;
    let mut home = None;
    let mut omarchy_path = None;
    let mut lua = None;
    let mut log = None;
    let mut work_dir = None;
    let mut lua_timeout_ms = DEFAULT_LUA_TIMEOUT_MS;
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
            "--lua-timeout-ms" => {
                let raw = next_value(args, &mut i, "--lua-timeout-ms")?;
                let parsed: u64 = raw
                    .parse()
                    .map_err(|_| format!("invalid --lua-timeout-ms value: {raw}"))?;
                lua_timeout_ms = parsed.clamp(MIN_LUA_TIMEOUT_MS, MAX_LUA_TIMEOUT_MS);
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
        if out.len() >= 320 {
            out.push('…');
            break;
        }
    }
    out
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

struct Adapter {
    opts: Options,
    logger: Logger,
    work_dir: PathBuf,
    shim_path: PathBuf,
    result_path: PathBuf,
    sock: SocketLines,
    book: AliasBook,
    children: Vec<Child>,
    lua_path: String,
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
        Ok(Self {
            opts,
            logger,
            work_dir,
            shim_path,
            result_path,
            sock,
            book: AliasBook::new(process_nonce()),
            children: Vec::new(),
            lua_path,
        })
    }

    fn evaluate_config(&mut self, alias_prefix: &str) -> Result<Translation, String> {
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
            .env("HOME", &self.opts.home)
            .env("OMARCHY_PATH", &self.opts.omarchy_path)
            .env("PIKES_LUA_CONFIG_MODE", mode)
            .env("PIKES_LUA_WORK_DIR", &self.work_dir)
            .env(
                "PIKES_LUA_POPEN_TIMEOUT_MS",
                self.opts.lua_timeout_ms.min(1000).to_string(),
            )
            .process_group(0)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        if env::var_os("XDG_RUNTIME_DIR").is_none() {
            cmd.env("XDG_RUNTIME_DIR", &self.opts.runtime_dir);
        }
        let mut child = cmd
            .spawn()
            .map_err(|e| format!("spawn lua {:?}: {e}", self.lua_path))?;
        let deadline = Instant::now() + Duration::from_millis(self.opts.lua_timeout_ms);
        let mut timed_out = false;
        loop {
            match child.try_wait() {
                Ok(Some(status)) => {
                    if !status.success() {
                        kill_process_group(child.id());
                        return Err(format!("lua exited with {status}"));
                    }
                    break;
                }
                Ok(None) => {
                    if Instant::now() >= deadline {
                        kill_process_group(child.id());
                        let _ = child.kill();
                        let _ = child.wait();
                        timed_out = true;
                        break;
                    }
                    thread::sleep(Duration::from_millis(2));
                }
                Err(e) => return Err(format!("lua wait: {e}")),
            }
        }
        // Clean up any descriptor-holding descendants still in the Lua
        // process group (bounded io.popen children on timeout/exit).
        kill_process_group(child.id());
        if timed_out {
            return Err("lua config evaluation timed out".to_string());
        }
        let file = File::open(&self.result_path).map_err(|e| format!("read shim result: {e}"))?;
        let mut bytes = Vec::new();
        file.take((MAX_SHIM_OUTPUT_BYTES as u64) + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| format!("read shim result: {e}"))?;
        if bytes.len() > MAX_SHIM_OUTPUT_BYTES {
            return Err("shim output too large".to_string());
        }
        let text = std::str::from_utf8(&bytes).map_err(|_| "shim output non-utf8".to_string())?;
        let report = parse_shim_output(text)?;
        let translation = translate(&report, alias_prefix)?;
        self.logger.log(&format!(
            "event lua_loaded lua_version={} raw_binds={} bind_calls={} records={} mode={} io_popen={} io_popen_denied={}",
            log_escape(&report.lua_version),
            report.raw_binds.len(),
            report.bind_calls,
            report.records,
            mode,
            report.counts.get("io.popen").copied().unwrap_or(0),
            report.counts.get("io.popen_denied").copied().unwrap_or(0)
        ));
        Ok(translation)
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
        self.reap_children();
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
        if self.children.len() >= MAX_CHILDREN {
            self.logger.log(&format!(
                "event spawn_dropped_full alias={}",
                log_escape(alias)
            ));
            return;
        }
        let mut child_cmd = Command::new("sh");
        child_cmd
            .arg("-c")
            .arg(&exec)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        child_cmd.process_group(0);
        match child_cmd.spawn() {
            Ok(child) => {
                let pid = child.id();
                self.children.push(child);
                self.logger.log(&format!(
                    "event dispatch alias={} pid={} command={}",
                    log_escape(alias),
                    pid,
                    log_escape(&exec)
                ));
            }
            Err(e) => {
                self.logger.log(&format!(
                    "event spawn_failed alias={} error={}",
                    log_escape(alias),
                    log_escape(&e.to_string())
                ));
            }
        }
    }

    fn reap_children(&mut self) {
        self.children
            .retain_mut(|child| !matches!(child.try_wait(), Ok(Some(_))));
    }

    fn hello(&mut self) -> Result<(), String> {
        self.sock.write_all(HELLO_LINE.as_bytes())?;
        match self.sock.read_line(Duration::from_secs(2))? {
            Some(line) => parse_hello_response(&line),
            None => Err("hello response timeout".to_string()),
        }
    }

    fn prepare_install(&mut self) -> Result<(u64, Translation), String> {
        let token = self.book.begin_attempt();
        let prefix = self.book.alias_prefix(token);
        let translation = self.evaluate_config(&prefix)?;
        Ok((token, translation))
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
            Ok(response) => match self.book.resolve_ok(
                response.token,
                response.generation,
                response.records,
                response.native,
                response.aliases,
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

    fn log_install_ok(&mut self, reload: bool, response: &InstallResponse, t: &Translation) {
        self.logger.log(&format!(
            "event install_ok reload={} gen={} records={} native={} aliases={} skipped={} duplicate_shadows={} globals={} token={} defaults={}",
            u8::from(reload), response.generation, response.records, response.native,
            response.aliases, t.skipped_total, t.duplicate_shadows, t.global_count,
            response.token, u8::from(response.defaults_active)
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
        translation: Translation,
        reload: bool,
    ) -> Result<(), String> {
        self.book.mark_sent(
            token,
            translation.bindings.len(),
            translation.native_count,
            &translation.aliases,
        );
        let request = encode_install(token, &translation);
        if let Err(e) = self.sock.write_all(request.as_bytes()) {
            self.book.timeout(token);
            return Err(e);
        }
        let deadline = Instant::now() + INSTALL_RESPONSE_TIMEOUT;
        loop {
            if Instant::now() >= deadline {
                self.book.timeout(token);
                self.logger
                    .log(&format!("event install_timeout token={token}"));
                return Err("install response timeout".to_string());
            }
            match self.sock.read_line(Duration::from_millis(100))? {
                Some(line) => {
                    if line.starts_with("dispatch ") {
                        self.handle_dispatch_line(&line);
                        continue;
                    }
                    if line.starts_with("ok install ") || line.starts_with("err install ") {
                        match self.apply_install_reply(&line, token, false) {
                            ReplyDisposition::Committed(response) => {
                                self.log_install_ok(reload, &response, &translation);
                                return Ok(());
                            }
                            ReplyDisposition::Rejected(reason) => return Err(reason),
                            ReplyDisposition::Ignored => continue,
                            ReplyDisposition::Inconsistent => {
                                self.book.timeout(token);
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
        let result = self
            .prepare_install()
            .and_then(|(token, translation)| self.install_and_swap(token, translation, true));
        if let Err(e) = result {
            self.logger
                .log(&format!("event reload_error reason={}", log_escape(&e)));
        }
    }

    fn run(&mut self) -> i32 {
        let (token, translation) = match self.prepare_install() {
            Ok(prepared) => prepared,
            Err(e) => {
                self.logger
                    .log(&format!("event config_error reason={}", log_escape(&e)));
                return 1;
            }
        };
        self.reap_children();
        if let Err(e) = self.install_and_swap(token, translation, false) {
            self.logger
                .log(&format!("event install_error reason={}", log_escape(&e)));
            return 1;
        }
        self.logger.log("event ready");

        let (tx, rx) = mpsc::channel::<String>();
        thread::spawn(move || {
            let stdin = io::stdin();
            for line in stdin.lock().lines() {
                let Ok(line) = line else { break };
                if tx.send(line).is_err() {
                    break;
                }
            }
        });

        let mut exit_code = 0;
        loop {
            let mut quit = false;
            loop {
                match rx.try_recv() {
                    Ok(line) => match line.trim() {
                        "reload" => self.reload(),
                        "status" => {
                            self.reap_children();
                            self.logger.log(&format!(
                                "event status aliases={} generation={} uncertain={} children={} next_token={} dropped_uncertain={} dropped_unknown={} stale_acks={} duplicate_acks={}",
                                self.book.alias_count(),
                                self.book.generation(),
                                u8::from(self.book.is_uncertain()),
                                self.children.len(),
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
            self.reap_children();
            match self.sock.read_line(EVENT_READ_TIMEOUT) {
                Ok(Some(line)) => {
                    if line.starts_with("dispatch ") {
                        self.handle_dispatch_line(&line);
                    } else if line.starts_with("ok install ") || line.starts_with("err install ") {
                        let _ = self.apply_install_reply(&line, 0, true);
                    } else if !line.is_empty() {
                        self.logger
                            .log(&format!("event unexpected_event {}", log_escape(&line)));
                    }
                }
                Ok(None) => {}
                Err(e) => {
                    if e == "adapter socket closed" {
                        self.logger.log("event authority_disconnected");
                    } else {
                        self.logger
                            .log(&format!("event socket_error reason={}", log_escape(&e)));
                        exit_code = 1;
                    }
                    break;
                }
            }
        }
        self.sock.close();
        let _ = fs::remove_file(&self.shim_path);
        let _ = fs::remove_file(&self.result_path);
        let _ = fs::remove_dir(&self.work_dir);
        exit_code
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
