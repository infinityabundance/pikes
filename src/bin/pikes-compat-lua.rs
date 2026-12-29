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
#[path = "../compat_adapter/protocol.rs"]
mod protocol;
#[path = "../compat_adapter/rule_match.rs"]
mod rule_match;
#[path = "../compat_adapter/state.rs"]
mod state;

use std::collections::{BTreeMap, HashMap};
use std::env;
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::Shutdown;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver, SyncSender, TryRecvError};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use protocol::{
    decode_callback_target, encode_install, parse_hello_response, parse_install_error,
    parse_install_response, parse_runtime_action, parse_runtime_timer, parse_shim_output,
    translate, AckOutcome, AliasBook, DispatchLookup, InstallResponse, RuntimeAction, ShimTimer,
    Translation, WindowRule, HELLO_LINE, MAX_CONFIG_BYTES, MAX_SHIM_OUTPUT_BYTES, MAX_TIMERS,
};

const HL_SHIM: &str = include_str!("../compat_adapter/hl_shim.lua");
const SOCKET_NAME: &str = "adapter.sock";
const MAX_SOCKET_LINE: usize = 4096;
const MAX_CHILDREN: usize = 16;
const DEFAULT_LUA_TIMEOUT_MS: u64 = 3000;
const MIN_LUA_TIMEOUT_MS: u64 = 200;
const MAX_LUA_TIMEOUT_MS: u64 = 30_000;
const INSTALL_RESPONSE_TIMEOUT: Duration = Duration::from_millis(3000);
const EVENT_READ_TIMEOUT: Duration = Duration::from_millis(10);
const CONNECT_ATTEMPTS: u32 = 200;
const CONNECT_RETRY: Duration = Duration::from_millis(10);
const MAX_RUNTIME_LINE_BYTES: usize = 4096;
const CALLBACK_TIMEOUT: Duration = Duration::from_millis(250);
const STATE_CTL_TIMEOUT: Duration = Duration::from_millis(250);
const MAX_STATE_LINE_BYTES: usize = 48 * 1024;
const RUNTIME_CHANNEL_DEPTH: usize = 64;
const MAX_STATE_TAGS: usize = 16;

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

struct CompiledRule {
    class: Option<rule_match::Matcher>,
    title: Option<rule_match::Matcher>,
    initial_title: Option<rule_match::Matcher>,
    match_tag: String,
    tag: String,
}

fn compile_rules(rules: &[WindowRule]) -> (Vec<CompiledRule>, usize) {
    let mut out = Vec::with_capacity(rules.len());
    let mut rejected = 0usize;
    for rule in rules {
        let compile = |text: &str| -> Result<Option<rule_match::Matcher>, &'static str> {
            if text.is_empty() {
                Ok(None)
            } else {
                rule_match::Matcher::compile(text).map(Some)
            }
        };
        let Ok(class) = compile(&rule.match_class) else {
            rejected += 1;
            continue;
        };
        let Ok(title) = compile(&rule.match_title) else {
            rejected += 1;
            continue;
        };
        let Ok(initial_title) = compile(&rule.match_initial_title) else {
            rejected += 1;
            continue;
        };
        if !rule.tag.is_empty() && !(rule.tag.starts_with('+') || rule.tag.starts_with('-')) {
            rejected += 1;
            continue;
        }
        out.push(CompiledRule {
            class,
            title,
            initial_title,
            match_tag: rule.match_tag.clone(),
            tag: rule.tag.clone(),
        });
    }
    (out, rejected)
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

struct ActiveTimer {
    timeout_ms: u32,
    repeat: bool,
    deadline: Instant,
}

struct PendingCall {
    callback_id: u32,
    deadline: Instant,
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

fn spawn_runtime_reader(stdout: std::process::ChildStdout, tx: SyncSender<RuntimeEvent>) {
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
                    return;
                }
            };
            if line.len() + chunk.len() > MAX_RUNTIME_LINE_BYTES {
                let _ = tx.send(RuntimeEvent::Overflow);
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
            }
        }
    });
}

struct PreparedInstall {
    translation: Translation,
    runtime: LuaRuntime,
    rules: Vec<CompiledRule>,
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
    runtime: Option<LuaRuntime>,
    rules: Vec<CompiledRule>,
    next_key_token: u64,
    key_token_map: HashMap<u32, u64>,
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
            runtime: None,
            rules: Vec::new(),
            next_key_token: 0,
            key_token_map: HashMap::new(),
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
        spawn_runtime_reader(stdout, tx);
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
            let (rules, rejected) = compile_rules(&report.window_rules);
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
                    alive: false,
                },
                rules,
            });
        }
        let report = self.read_shim_report()?;
        let translation = translate(&report, alias_prefix)?;
        let (rules, rejected) = compile_rules(&report.window_rules);
        self.log_lua_loaded(&report, mode, rules.len(), rejected);
        let mut runtime = LuaRuntime {
            child,
            stdin,
            rx,
            timers: BTreeMap::new(),
            pending_call: None,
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
        })
    }

    fn log_lua_loaded(
        &mut self,
        report: &protocol::ShimReport,
        mode: &str,
        rules: usize,
        rejected: usize,
    ) {
        self.logger.log(&format!(
            "event lua_loaded lua_version={} raw_binds={} bind_calls={} records={} mode={} io_popen={} io_popen_denied={} rules={} rules_rejected={} timers={} action_symbol={}",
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
            }
        ));
    }

    fn tags_for_window(&self, class: &str, title: &str) -> Vec<String> {
        let mut tags: Vec<String> = Vec::new();
        for rule in &self.rules {
            if let Some(matcher) = &rule.class {
                if !matcher.is_full_match(class).unwrap_or(false) {
                    continue;
                }
            }
            if let Some(matcher) = &rule.title {
                if !matcher.is_full_match(title).unwrap_or(false) {
                    continue;
                }
            }
            if let Some(matcher) = &rule.initial_title {
                if !matcher.is_full_match(title).unwrap_or(false) {
                    continue;
                }
            }
            if !rule.match_tag.is_empty()
                && !tags.iter().any(|tag| {
                    tag == &rule.match_tag || tag.trim_end_matches('*') == rule.match_tag
                })
            {
                continue;
            }
            if let Some(name) = rule.tag.strip_prefix('+') {
                if !name.is_empty()
                    && name.len() <= 64
                    && tags.len() < MAX_STATE_TAGS
                    && !tags.iter().any(|tag| tag.trim_end_matches('*') == name)
                {
                    tags.push(format!("{name}*"));
                }
            } else if let Some(name) = rule.tag.strip_prefix('-') {
                tags.retain(|tag| tag.trim_end_matches('*') != name);
            }
        }
        tags
    }

    fn build_state_line(&self) -> String {
        let snapshot =
            ctl::ctl_request_bounded(&self.opts.runtime_dir, "omarchy-state", STATE_CTL_TIMEOUT)
                .ok()
                .and_then(|response| state::parse_state_response(&response).ok());
        let Some(snapshot) = snapshot else {
            return "-".to_string();
        };
        let mut records = Vec::new();
        let mut active_id: Option<u64> = None;
        let mut total = 0usize;
        for window in &snapshot.windows {
            let tags = self.tags_for_window(&window.app_id, &window.title);
            let (wsid, wsname) = snapshot
                .specials
                .iter()
                .find(|special| special.workspace == window.workspace)
                .map(|special| (special.id, special.name.clone()))
                .unwrap_or_else(|| (window.workspace as i32, window.workspace.to_string()));
            let address = format!("0x{:x}", window.id);
            let record = format!(
                "{},{},{},{},{},{},{},{},{},{},{},{},{},{}",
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
                u8::from(window.fullscreen),
                0u8,
                hex_text(&tags.join(","), 256)
            );
            if total.saturating_add(record.len()).saturating_add(1) > MAX_STATE_LINE_BYTES {
                break;
            }
            total += record.len() + 1;
            if snapshot.wm
                && !snapshot.locked
                && window.focused
                && snapshot.focus.as_deref() == Some(window.key.as_str())
            {
                active_id = Some(window.id);
            }
            records.push(record);
        }
        let active = active_id
            .map(|id| id.to_string())
            .unwrap_or_else(|| "-".to_string());
        if records.is_empty() {
            active
        } else {
            format!("{active} {}", records.join(";"))
        }
    }

    fn forward_key_state(&mut self, local_token: u32, mods: u32, keycode: u32, down: bool) {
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
                    return;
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
            return;
        }
        self.logger.log(&format!(
            "event key_state token={token} mods={mods} keycode={keycode} state={}",
            if down { "down" } else { "up" }
        ));
    }

    fn invoke_callback(&mut self, callback_id: u32, now: Instant) {
        let state_line = self.build_state_line();
        let Some(runtime) = self.runtime.as_mut() else {
            self.logger.log(&format!(
                "event callback_dropped reason=unavailable id={callback_id}"
            ));
            return;
        };
        if !runtime.alive {
            self.logger.log(&format!(
                "event callback_dropped reason=unavailable id={callback_id}"
            ));
            return;
        }
        if runtime.pending_call.is_some() {
            self.logger.log(&format!(
                "event callback_dropped reason=busy id={callback_id}"
            ));
            return;
        }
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
        runtime.pending_call = Some(PendingCall {
            callback_id,
            deadline: now + CALLBACK_TIMEOUT,
        });
    }

    fn handle_runtime_line(&mut self, runtime: &mut LuaRuntime, line: &str, now: Instant) {
        if line.starts_with("action ") {
            match parse_runtime_action(line) {
                Ok(RuntimeAction::KeyState {
                    token,
                    mods,
                    keycode,
                    down,
                }) => self.forward_key_state(token, mods, keycode, down),
                Err(_) => self.logger.log("event runtime_action_rejected"),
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
                    .is_some_and(|call| call.callback_id == id)
                {
                    runtime.pending_call = None;
                    match status {
                        "ok" => self
                            .logger
                            .log(&format!("event callback_done id={id} status=ok")),
                        "missing" => self.logger.log(&format!("event callback_missing id={id}")),
                        _ => self.logger.log(&format!("event callback_error id={id}")),
                    }
                }
            }
            return;
        }
        if line == "runtime_config_ignored" {
            self.logger.log("event runtime_config_ignored");
            return;
        }
        if let Some(rest) = line.strip_prefix("action_rejected ") {
            let reason = runtime_reason(rest);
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
            self.key_token_map.clear();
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
        if runtime.alive && kill_reason.is_none() {
            if let Some(call) = runtime.pending_call.as_ref() {
                if now >= call.deadline {
                    self.logger
                        .log(&format!("event callback_timeout id={}", call.callback_id));
                    kill_reason = Some("callback_timeout");
                }
            }
        }
        if runtime.alive && kill_reason.is_none() && runtime.pending_call.is_none() {
            let due = runtime
                .timers
                .iter()
                .min_by_key(|(_, timer)| timer.deadline)
                .map(|(&id, timer)| (id, timer.deadline, timer.timeout_ms, timer.repeat));
            if let Some((id, deadline, timeout_ms, repeat)) = due {
                if deadline <= now {
                    if repeat {
                        if let Some(timer) = runtime.timers.get_mut(&id) {
                            timer.deadline = now + Duration::from_millis(u64::from(timeout_ms));
                        }
                    } else {
                        runtime.timers.remove(&id);
                    }
                    let state_line = self.build_state_line();
                    let result = runtime
                        .write_line(&format!("state {state_line}"))
                        .and_then(|_| runtime.write_line(&format!("call {id}")));
                    if result.is_err() {
                        self.logger
                            .log(&format!("event callback_dropped reason=write id={id}"));
                        kill_reason = Some("write");
                    } else {
                        runtime.pending_call = Some(PendingCall {
                            callback_id: id,
                            deadline: now + CALLBACK_TIMEOUT,
                        });
                    }
                }
            }
        }
        if runtime.alive && kill_reason.is_some() {
            runtime.kill();
        }
        if runtime.alive {
            self.runtime = Some(runtime);
        } else {
            self.key_token_map.clear();
            if let Some(reason) = kill_reason {
                self.logger
                    .log(&format!("event runtime_ended reason={reason}"));
            }
            drop(runtime);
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
        if let Some(callback_id) = decode_callback_target(&exec) {
            self.logger.log(&format!(
                "event callback_dispatch alias={} id={callback_id}",
                log_escape(alias)
            ));
            self.invoke_callback(callback_id, Instant::now());
            return;
        }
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
        reload: bool,
    ) -> Result<(), String> {
        let PreparedInstall {
            translation,
            runtime,
            rules,
        } = prepared;
        self.book.mark_sent_with_action(
            token,
            translation.bindings.len(),
            translation.native_count,
            &translation.aliases,
            translation.action.clone(),
        );
        let request = encode_install(token, &translation);
        if let Err(e) = self.sock.write_all(request.as_bytes()) {
            self.book.timeout(token);
            drop(runtime);
            return Err(e);
        }
        let deadline = Instant::now() + INSTALL_RESPONSE_TIMEOUT;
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
                                self.runtime = Some(runtime);
                                self.log_install_ok(reload, &response, &translation);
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
        let result = self
            .prepare_install()
            .and_then(|(token, prepared)| self.install_and_swap(token, prepared, true));
        if let Err(e) = result {
            self.logger
                .log(&format!("event reload_error reason={}", log_escape(&e)));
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
        self.reap_children();
        if let Err(e) = self.install_and_swap(token, prepared, false) {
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
            self.service_runtime(Instant::now());
            let mut quit = false;
            loop {
                match rx.try_recv() {
                    Ok(line) => match line.trim() {
                        "reload" => self.reload(),
                        "status" => {
                            self.reap_children();
                            self.logger.log(&format!(
                                "event status aliases={} action={} generation={} uncertain={} children={} next_token={} dropped_uncertain={} dropped_unknown={} stale_acks={} duplicate_acks={}",
                                self.book.alias_count(),
                                u8::from(self.book.action_present()),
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
            self.service_runtime(Instant::now());
        }
        self.runtime.take();
        self.key_token_map.clear();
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
