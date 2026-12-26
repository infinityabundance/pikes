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

use std::collections::BTreeMap;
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
use std::time::{Duration, Instant};

use protocol::{
    encode_install, parse_hello_response, parse_install_response, parse_shim_output, translate,
    InstallResponse, Translation, HELLO_LINE, MAX_CONFIG_BYTES, MAX_SHIM_OUTPUT_BYTES,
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
}

fn usage() -> ! {
    eprintln!(
        "usage: pikes-compat-lua --runtime-dir DIR --config PATH [--home DIR] [--omarchy-path PATH] [--lua PATH] [--log PATH] [--work-dir DIR] [--lua-timeout-ms N] [--version]"
    );
    std::process::exit(2);
}

fn take_value(args: &[String], i: &mut usize, flag: &str) -> Result<String, String> {
    args.get(*i)
        .cloned()
        .ok_or_else(|| format!("missing value for {flag}"))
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
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--runtime-dir" => {
                i += 1;
                runtime_dir = Some(PathBuf::from(take_value(args, &mut i, "--runtime-dir")?));
            }
            "--config" => {
                i += 1;
                config = Some(PathBuf::from(take_value(args, &mut i, "--config")?));
            }
            "--home" => {
                i += 1;
                home = Some(PathBuf::from(take_value(args, &mut i, "--home")?));
            }
            "--omarchy-path" => {
                i += 1;
                omarchy_path = Some(PathBuf::from(take_value(args, &mut i, "--omarchy-path")?));
            }
            "--lua" => {
                i += 1;
                lua = Some(take_value(args, &mut i, "--lua")?);
            }
            "--log" => {
                i += 1;
                log = Some(PathBuf::from(take_value(args, &mut i, "--log")?));
            }
            "--work-dir" => {
                i += 1;
                work_dir = Some(PathBuf::from(take_value(args, &mut i, "--work-dir")?));
            }
            "--lua-timeout-ms" => {
                i += 1;
                let raw = take_value(args, &mut i, "--lua-timeout-ms")?;
                let parsed: u64 = raw
                    .parse()
                    .map_err(|_| format!("invalid --lua-timeout-ms value: {raw}"))?;
                lua_timeout_ms = parsed.clamp(MIN_LUA_TIMEOUT_MS, MAX_LUA_TIMEOUT_MS);
            }
            "--version" => {
                println!(
                    "pikes-compat-lua protocol={} lua={}",
                    protocol::ADAPTER_PROTOCOL_VERSION,
                    lua.as_deref().unwrap_or("lua")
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
    })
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

struct Adapter {
    opts: Options,
    logger: Logger,
    work_dir: PathBuf,
    shim_path: PathBuf,
    result_path: PathBuf,
    sock: SocketLines,
    aliases: BTreeMap<String, String>,
    children: Vec<Child>,
    next_token: u64,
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
            aliases: BTreeMap::new(),
            children: Vec::new(),
            next_token: 1,
            lua_path,
        })
    }

    fn evaluate_config(&mut self) -> Result<Translation, String> {
        let metadata =
            fs::metadata(&self.opts.config).map_err(|e| format!("config metadata: {e}"))?;
        if !metadata.is_file() {
            return Err("config is not a regular file".to_string());
        }
        if metadata.len() > MAX_CONFIG_BYTES as u64 {
            return Err("config file too large".to_string());
        }
        let _ = fs::remove_file(&self.result_path);
        let mut cmd = Command::new(&self.lua_path);
        cmd.arg(&self.shim_path)
            .arg(&self.opts.config)
            .arg(&self.result_path)
            .env("HOME", &self.opts.home)
            .env("OMARCHY_PATH", &self.opts.omarchy_path)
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
        loop {
            match child.try_wait() {
                Ok(Some(status)) => {
                    if !status.success() {
                        return Err(format!("lua exited with {status}"));
                    }
                    break;
                }
                Ok(None) => {
                    if Instant::now() >= deadline {
                        let _ = child.kill();
                        let _ = child.wait();
                        return Err("lua config evaluation timed out".to_string());
                    }
                    thread::sleep(Duration::from_millis(2));
                }
                Err(e) => return Err(format!("lua wait: {e}")),
            }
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
        let translation = translate(&report)?;
        self.logger.log(&format!(
            "event lua_loaded lua_version={} raw_binds={} bind_calls={} records={}",
            log_escape(&report.lua_version),
            report.raw_binds.len(),
            report.bind_calls,
            report.records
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
        let Some(exec) = self.aliases.get(alias).cloned() else {
            self.logger.log(&format!(
                "event dispatch_unknown alias={}",
                log_escape(alias)
            ));
            return;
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

    fn send_install(&mut self, translation: &Translation) -> Result<InstallResponse, String> {
        let token = self.next_token;
        let request = encode_install(token, translation);
        self.sock.write_all(request.as_bytes())?;
        let deadline = Instant::now() + INSTALL_RESPONSE_TIMEOUT;
        loop {
            if Instant::now() >= deadline {
                return Err("install response timeout".to_string());
            }
            match self.sock.read_line(Duration::from_millis(100))? {
                Some(line) => {
                    if line.starts_with("dispatch ") {
                        self.handle_dispatch_line(&line);
                        continue;
                    }
                    let response = parse_install_response(&line)?;
                    self.next_token = self.next_token.saturating_add(1);
                    return Ok(response);
                }
                None => continue,
            }
        }
    }

    fn install_and_swap(&mut self, translation: Translation, reload: bool) -> Result<(), String> {
        let response = self.send_install(&translation)?;
        let mut new_aliases = BTreeMap::new();
        for (alias, command) in &translation.aliases {
            new_aliases.insert(alias.clone(), command.clone());
        }
        self.aliases = new_aliases;
        self.logger.log(&format!(
            "event install_ok reload={} gen={} records={} native={} aliases={} skipped={} duplicate_shadows={}",
            u8::from(reload),
            response.generation,
            response.records,
            response.native,
            response.aliases,
            translation.skipped_total,
            translation.duplicate_shadows
        ));
        if !translation.skipped_reasons.is_empty() {
            let reasons = translation
                .skipped_reasons
                .iter()
                .map(|(reason, count)| format!("{reason}:{count}"))
                .collect::<Vec<_>>()
                .join(",");
            self.logger.log(&format!(
                "event install_skipped total={} reasons={}",
                translation.skipped_total,
                log_escape(&reasons)
            ));
        }
        Ok(())
    }

    fn reload(&mut self) {
        match self.evaluate_config() {
            Ok(translation) => match self.install_and_swap(translation, true) {
                Ok(()) => {}
                Err(e) => self
                    .logger
                    .log(&format!("event reload_error reason={}", log_escape(&e))),
            },
            Err(e) => self
                .logger
                .log(&format!("event reload_error reason={}", log_escape(&e))),
        }
    }

    fn run(&mut self) -> i32 {
        let translation = match self.evaluate_config() {
            Ok(translation) => translation,
            Err(e) => {
                self.logger
                    .log(&format!("event config_error reason={}", log_escape(&e)));
                return 1;
            }
        };
        self.reap_children();
        if let Err(e) = self.install_and_swap(translation, false) {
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
                                "event status aliases={} children={} next_token={}",
                                self.aliases.len(),
                                self.children.len(),
                                self.next_token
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
