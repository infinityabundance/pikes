//! Guest-local seat broker fixture (`seat-broker`, feature `seat-court`).
//!
//! Compiled only with the non-default `seat-court` feature and executed inside
//! the disposable QEMU TCG guest. The broker is the guest-only seat fixture:
//! it owns the guest kernel input device nodes, creates one virtual keyboard
//! and one virtual pointer through `/dev/uinput`, reads the real kernel
//! `/dev/input/event*` streams, normalizes key/modifier/pointer/button/axis
//! events and delivers bounded typed lines to the Pikes authority over the
//! private `input.sock` input-source IPC. The authority never opens a device
//! node and remains the sole owner of focus, held physical state, serials and
//! lock/input routing.
//!
//! Scope and non-claims: this is a **guest-local seat fixture**, not
//! `seatd`/`logind`/`libseat`, not a production seat manager, not VT switching
//! and not DRM-master/device mediation. No host device or network is used. The
//! stimulus commands on stdin only drive real writes to the virtual uinput
//! device; the authority receives only events read back from kernel evdev.

use std::collections::BTreeSet;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::{Duration, Instant};

const PREFIX: &str = "PIKES-SEAT-BROKER";
const UINPUT_PATH: &str = "/dev/uinput";
const INPUT_DIR: &str = "/dev/input";

// Linux input event constants (uapi/linux/input-event-codes.h).
const EV_SYN: u16 = 0x00;
const EV_KEY: u16 = 0x01;
const EV_REL: u16 = 0x02;
const SYN_REPORT: u16 = 0;
const REL_X: u16 = 0;
const REL_Y: u16 = 1;
const REL_HWHEEL: u16 = 6;
const REL_WHEEL: u16 = 8;
const BUS_VIRTUAL: u16 = 0x06;

// Linux uinput ioctl requests (uapi/linux/uinput.h) for x86_64:
// `_IOC(dir, type, nr, size)` = (dir << 30) | (size << 16) | (type << 8) | nr.
const UI_SET_EVBIT: libc::c_ulong = 0x4004_5564; // _IOW('U', 100, int)
const UI_SET_KEYBIT: libc::c_ulong = 0x4004_5565; // _IOW('U', 101, int)
const UI_SET_RELBIT: libc::c_ulong = 0x4004_5566; // _IOW('U', 102, int)
const UI_DEV_CREATE: libc::c_ulong = 0x0000_5501; // _IO('U', 1)
const UI_DEV_DESTROY: libc::c_ulong = 0x0000_5502; // _IO('U', 2)
const UI_DEV_SETUP: libc::c_ulong = 0x405c_5503; // _IOW('U', 3, struct uinput_setup)
const EVIOCGNAME_80: libc::c_ulong = 0x8050_4506; // _IOC(_IOC_READ, 'E', 0x06, 80)
const INPUT_EVENT_BYTES: usize = 24;
const UINPUT_SETUP_BYTES: usize = 92;
const MAX_NAME_BYTES: usize = 80;

const KEYBOARD_NAME: &str = "pikes-vkbd";
const POINTER_NAME: &str = "pikes-vmouse";

/// Key codes enabled on the virtual keyboard (basic typing + modifiers).
const KEYBOARD_KEYS: &[u16] = &[
    1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26,
    27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40, 41, 42, 43, 44, 45, 46, 47, 48, 49, 50,
    51, 52, 53, 54, 55, 56, 57, 58, 59, 60, 61, 62, 63, 64, 65, 66, 67, 68, 69, 70, 87, 88, 97,
    100, 102, 103, 104, 105, 106, 107, 108, 109, 110, 111, 125, 126, 127,
];
const POINTER_BUTTONS: &[u16] = &[0x110, 0x111, 0x112, 0x113, 0x114, 0x115, 0x116, 0x117];
const POINTER_RELS: &[u16] = &[REL_X, REL_Y, REL_WHEEL, REL_HWHEEL];

const KEY_LEFTCTRL: u16 = 29;
const KEY_LEFTSHIFT: u16 = 42;
const KEY_RIGHTSHIFT: u16 = 54;
const KEY_LEFTALT: u16 = 56;
const KEY_CAPSLOCK: u16 = 58;
const KEY_RIGHTCTRL: u16 = 97;
const KEY_RIGHTALT: u16 = 100;
const AXIS_SCALE: f64 = 15.0;

fn emit(key: &str, value: &str) {
    println!("{PREFIX}: {key}={}", sanitize(value, 300));
    let _ = io::stdout().flush();
}

fn sanitize(value: &str, max: usize) -> String {
    value
        .chars()
        .map(|c| if c.is_control() { '_' } else { c })
        .take(max)
        .collect()
}

fn io_err(e: &io::Error) -> String {
    match e.raw_os_error() {
        Some(code) => format!("{} (errno={code})", e),
        None => e.to_string(),
    }
}

struct Stats {
    uinput_events: u64,
    uinput_commands: u64,
    evdev_events: u64,
    forwarded: u64,
    keys: u64,
    modifiers: u64,
    pointer_moves: u64,
    buttons: u64,
    axes: u64,
    errors: u64,
}

impl Stats {
    fn new() -> Self {
        Self {
            uinput_events: 0,
            uinput_commands: 0,
            evdev_events: 0,
            forwarded: 0,
            keys: 0,
            modifiers: 0,
            pointer_moves: 0,
            buttons: 0,
            axes: 0,
            errors: 0,
        }
    }

    fn render(&self) -> String {
        format!(
            "uinput_commands={} uinput_events={} evdev_events={} forwarded={} keys={} modifiers={} pointer_moves={} buttons={} axes={} errors={}\n",
            self.uinput_commands,
            self.uinput_events,
            self.evdev_events,
            self.forwarded,
            self.keys,
            self.modifiers,
            self.pointer_moves,
            self.buttons,
            self.axes,
            self.errors
        )
    }
}

struct BrokerOptions {
    input_socket: PathBuf,
    name: String,
    width: u32,
    height: u32,
    ready: Option<PathBuf>,
    stats: Option<PathBuf>,
}

fn parse_args(args: &[String]) -> Result<BrokerOptions, String> {
    let mut input_socket: Option<PathBuf> = None;
    let mut name = "guest-seat0".to_string();
    let mut width = crate::core::OUTPUT_WIDTH;
    let mut height = crate::core::OUTPUT_HEIGHT;
    let mut ready: Option<PathBuf> = None;
    let mut stats: Option<PathBuf> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--input-socket" => {
                i += 1;
                input_socket =
                    Some(PathBuf::from(args.get(i).ok_or_else(|| {
                        "--input-socket requires a value".to_string()
                    })?));
            }
            "--name" => {
                i += 1;
                name = args
                    .get(i)
                    .ok_or_else(|| "--name requires a value".to_string())?
                    .clone();
            }
            "--width" => {
                i += 1;
                width = args
                    .get(i)
                    .ok_or_else(|| "--width requires a value".to_string())?
                    .parse()
                    .map_err(|_| "invalid --width".to_string())?;
            }
            "--height" => {
                i += 1;
                height = args
                    .get(i)
                    .ok_or_else(|| "--height requires a value".to_string())?
                    .parse()
                    .map_err(|_| "invalid --height".to_string())?;
            }
            "--ready" => {
                i += 1;
                ready = Some(PathBuf::from(
                    args.get(i)
                        .ok_or_else(|| "--ready requires a value".to_string())?,
                ));
            }
            "--stats" => {
                i += 1;
                stats = Some(PathBuf::from(
                    args.get(i)
                        .ok_or_else(|| "--stats requires a value".to_string())?,
                ));
            }
            other => return Err(format!("unknown seat-broker argument: {other}")),
        }
        i += 1;
    }
    let input_socket = input_socket.ok_or_else(|| "--input-socket required".to_string())?;
    if name.is_empty()
        || name.len() > 31
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
    {
        return Err("invalid --name (1..=31 safe characters)".to_string());
    }
    if width == 0
        || height == 0
        || width > crate::core::OUTPUT_WIDTH
        || height > crate::core::OUTPUT_HEIGHT
    {
        return Err("invalid broker output geometry".to_string());
    }
    Ok(BrokerOptions {
        input_socket,
        name,
        width,
        height,
        ready,
        stats,
    })
}

fn open_uinput() -> Result<OwnedFd, String> {
    // SAFETY: path is a fixed NUL-terminated constant; open returns a fresh fd or -1.
    let fd = unsafe {
        libc::open(
            c"/dev/uinput".as_ptr(),
            libc::O_RDWR | libc::O_NONBLOCK | libc::O_CLOEXEC,
        )
    };
    if fd < 0 {
        return Err(format!(
            "open {UINPUT_PATH}: {}",
            io_err(&io::Error::last_os_error())
        ));
    }
    // SAFETY: fd is a fresh owned descriptor returned by open().
    Ok(unsafe { OwnedFd::from_raw_fd(fd) })
}

fn ioctl_int(fd: RawFd, request: libc::c_ulong, value: i32) -> Result<(), String> {
    // SAFETY: the request expects a scalar int argument for the SET_*BIT ioctls.
    let rc = unsafe { libc::ioctl(fd, request, value) };
    if rc != 0 {
        return Err(format!(
            "ioctl {request:#x} ({value}): {}",
            io_err(&io::Error::last_os_error())
        ));
    }
    Ok(())
}

fn setup_device(name: &str, keyboard: bool) -> Result<(OwnedFd, OwnedFd), String> {
    let uinput = open_uinput()?;
    let fd = uinput.as_raw_fd();
    ioctl_int(fd, UI_SET_EVBIT, i32::from(EV_KEY))?;
    if keyboard {
        for code in KEYBOARD_KEYS {
            ioctl_int(fd, UI_SET_KEYBIT, i32::from(*code))?;
        }
    } else {
        ioctl_int(fd, UI_SET_EVBIT, i32::from(EV_REL))?;
        for code in POINTER_BUTTONS {
            ioctl_int(fd, UI_SET_KEYBIT, i32::from(*code))?;
        }
        for code in POINTER_RELS {
            ioctl_int(fd, UI_SET_RELBIT, i32::from(*code))?;
        }
    }
    // struct uinput_setup { struct input_id id; char name[80]; __u32 ff_effects_max; }
    // Built as a plain byte buffer to avoid layout assumptions beyond the kernel UAPI.
    let mut setup = [0u8; UINPUT_SETUP_BYTES];
    setup[0..2].copy_from_slice(&BUS_VIRTUAL.to_ne_bytes());
    setup[2..4].copy_from_slice(&1u16.to_ne_bytes());
    setup[4..6].copy_from_slice(&(if keyboard { 1u16 } else { 2u16 }).to_ne_bytes());
    setup[6..8].copy_from_slice(&1u16.to_ne_bytes());
    let name_bytes = name.as_bytes();
    if name_bytes.len() >= MAX_NAME_BYTES {
        return Err("uinput device name too long".to_string());
    }
    setup[8..8 + name_bytes.len()].copy_from_slice(name_bytes);
    // SAFETY: `setup` is a valid 92-byte kernel uinput_setup buffer for the call.
    let rc = unsafe { libc::ioctl(fd, UI_DEV_SETUP, setup.as_ptr()) };
    if rc != 0 {
        return Err(format!(
            "UI_DEV_SETUP {name}: {}",
            io_err(&io::Error::last_os_error())
        ));
    }
    // SAFETY: fd is a configured uinput device fd; no pointer arguments.
    let rc = unsafe { libc::ioctl(fd, UI_DEV_CREATE) };
    if rc != 0 {
        return Err(format!(
            "UI_DEV_CREATE {name}: {}",
            io_err(&io::Error::last_os_error())
        ));
    }
    // Open the corresponding kernel evdev node once devtmpfs exposes it.
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        match find_event_node(name) {
            Ok(event) => return Ok((uinput, event)),
            Err(e) => {
                if Instant::now() >= deadline {
                    return Err(e);
                }
            }
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn read_device_name(fd: RawFd) -> Result<String, String> {
    let mut buf = [0u8; MAX_NAME_BYTES];
    // SAFETY: buf is a writable 80-byte buffer matching the requested name length.
    let rc = unsafe { libc::ioctl(fd, EVIOCGNAME_80, buf.as_mut_ptr()) };
    if rc < 0 {
        return Err(format!(
            "EVIOCGNAME: {}",
            io_err(&io::Error::last_os_error())
        ));
    }
    let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
    Ok(String::from_utf8_lossy(&buf[..end]).to_string())
}

fn find_event_node(want_name: &str) -> Result<OwnedFd, String> {
    let entries = fs::read_dir(INPUT_DIR).map_err(|e| format!("read {INPUT_DIR}: {e}"))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("input dir entry: {e}"))?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if !name.starts_with("event") {
            continue;
        }
        let path = entry.path();
        let cpath = match std::ffi::CString::new(path.as_os_str().as_encoded_bytes()) {
            Ok(c) => c,
            Err(_) => continue,
        };
        // SAFETY: cpath is a valid NUL-terminated path; returns a fresh fd or -1.
        let fd = unsafe {
            libc::open(
                cpath.as_ptr(),
                libc::O_RDONLY | libc::O_NONBLOCK | libc::O_CLOEXEC,
            )
        };
        if fd < 0 {
            continue;
        }
        // SAFETY: fd is a fresh owned descriptor.
        let owned = unsafe { OwnedFd::from_raw_fd(fd) };
        if let Ok(found) = read_device_name(owned.as_raw_fd()) {
            if found == want_name {
                return Ok(owned);
            }
        }
    }
    Err(format!("no evdev node named {want_name} under {INPUT_DIR}"))
}

fn write_all_fd(fd: RawFd, mut bytes: &[u8]) -> Result<(), String> {
    while !bytes.is_empty() {
        // SAFETY: bytes points to valid readable memory of the given length.
        let rc = unsafe { libc::write(fd, bytes.as_ptr().cast::<libc::c_void>(), bytes.len()) };
        if rc < 0 {
            let e = io::Error::last_os_error();
            if e.kind() == io::ErrorKind::Interrupted {
                continue;
            }
            if e.kind() == io::ErrorKind::WouldBlock {
                std::thread::sleep(Duration::from_millis(2));
                continue;
            }
            return Err(format!("write: {}", io_err(&e)));
        }
        bytes = &bytes[rc as usize..];
    }
    Ok(())
}

fn encode_event(type_: u16, code: u16, value: i32) -> [u8; INPUT_EVENT_BYTES] {
    let mut out = [0u8; INPUT_EVENT_BYTES];
    // x86_64 struct input_event { struct timeval time; __u16 type, code; __s32 value; }
    out[0..8].copy_from_slice(&0i64.to_ne_bytes());
    out[8..16].copy_from_slice(&0i64.to_ne_bytes());
    out[16..18].copy_from_slice(&type_.to_ne_bytes());
    out[18..20].copy_from_slice(&code.to_ne_bytes());
    out[20..24].copy_from_slice(&value.to_ne_bytes());
    out
}

fn decode_event(bytes: &[u8]) -> Option<(u16, u16, i32)> {
    if bytes.len() < INPUT_EVENT_BYTES {
        return None;
    }
    let type_ = u16::from_ne_bytes([bytes[16], bytes[17]]);
    let code = u16::from_ne_bytes([bytes[18], bytes[19]]);
    let value = i32::from_ne_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
    Some((type_, code, value))
}

fn write_uinput_events(
    fd: RawFd,
    events: &[(u16, u16, i32)],
    stats: &mut Stats,
) -> Result<(), String> {
    let mut buf = Vec::with_capacity(events.len() * INPUT_EVENT_BYTES);
    for (type_, code, value) in events {
        buf.extend_from_slice(&encode_event(*type_, *code, *value));
        stats.uinput_events = stats.uinput_events.saturating_add(1);
    }
    write_all_fd(fd, &buf)
}

struct Broker {
    keyboard_uinput: OwnedFd,
    pointer_uinput: OwnedFd,
    keyboard_ev: OwnedFd,
    pointer_ev: OwnedFd,
    authority: UnixStream,
    width: i32,
    height: i32,
    pointer_x: i32,
    pointer_y: i32,
    rel_dx: i32,
    rel_dy: i32,
    wheel: i32,
    hwheel: i32,
    held_modifiers: BTreeSet<u16>,
    caps_locked: bool,
    mod_depressed: u32,
    mod_locked: u32,
    stats: Stats,
    stats_path: Option<PathBuf>,
    stats_dirty: bool,
}

impl Broker {
    fn new(opts: &BrokerOptions) -> Result<Self, String> {
        if INPUT_EVENT_BYTES != std::mem::size_of::<InputEventLayoutProbe>() {
            return Err("input_event layout mismatch on this target".to_string());
        }
        let (keyboard_uinput, keyboard_ev) = setup_device(KEYBOARD_NAME, true)?;
        let (pointer_uinput, pointer_ev) = setup_device(POINTER_NAME, false)?;
        let deadline = Instant::now() + Duration::from_secs(5);
        let authority = loop {
            match UnixStream::connect(&opts.input_socket) {
                Ok(stream) => break stream,
                Err(e) => {
                    if Instant::now() >= deadline {
                        return Err(format!("connect {}: {e}", opts.input_socket.display()));
                    }
                    std::thread::sleep(Duration::from_millis(20));
                }
            }
        };
        let mut broker = Self {
            keyboard_uinput,
            pointer_uinput,
            keyboard_ev,
            pointer_ev,
            authority,
            width: opts.width as i32,
            height: opts.height as i32,
            pointer_x: 0,
            pointer_y: 0,
            rel_dx: 0,
            rel_dy: 0,
            wheel: 0,
            hwheel: 0,
            held_modifiers: BTreeSet::new(),
            caps_locked: false,
            mod_depressed: 0,
            mod_locked: 0,
            stats: Stats::new(),
            stats_path: opts.stats.clone(),
            stats_dirty: false,
        };
        broker.send_line(&format!("hello caps=keyboard,pointer name={}", opts.name))?;
        broker.write_stats();
        Ok(broker)
    }

    fn send_line(&mut self, line: &str) -> Result<(), String> {
        let mut bytes = Vec::with_capacity(line.len() + 1);
        bytes.extend_from_slice(line.as_bytes());
        bytes.push(b'\n');
        self.authority
            .write_all(&bytes)
            .and_then(|_| self.authority.flush())
            .map_err(|e| {
                self.stats.errors = self.stats.errors.saturating_add(1);
                format!("authority write: {e}")
            })
    }

    fn write_stats(&mut self) {
        if let Some(path) = &self.stats_path {
            let _ = fs::write(path, self.stats.render());
        }
        self.stats_dirty = false;
    }

    fn note_forwarded(&mut self, kind: &str) {
        self.stats.forwarded = self.stats.forwarded.saturating_add(1);
        match kind {
            "key" => self.stats.keys = self.stats.keys.saturating_add(1),
            "modifiers" => self.stats.modifiers = self.stats.modifiers.saturating_add(1),
            "pointer-move" => self.stats.pointer_moves = self.stats.pointer_moves.saturating_add(1),
            "pointer-button" => self.stats.buttons = self.stats.buttons.saturating_add(1),
            "pointer-axis" => self.stats.axes = self.stats.axes.saturating_add(1),
            _ => {}
        }
        self.stats_dirty = true;
    }

    fn refresh_modifiers(&mut self) {
        let shift = self.held_modifiers.contains(&KEY_LEFTSHIFT)
            || self.held_modifiers.contains(&KEY_RIGHTSHIFT);
        let ctrl = self.held_modifiers.contains(&KEY_LEFTCTRL)
            || self.held_modifiers.contains(&KEY_RIGHTCTRL);
        let alt = self.held_modifiers.contains(&KEY_LEFTALT)
            || self.held_modifiers.contains(&KEY_RIGHTALT);
        let depressed = u32::from(shift) | (u32::from(ctrl) << 2) | (u32::from(alt) << 3);
        let locked = u32::from(self.caps_locked) << 1;
        self.mod_depressed = depressed;
        self.mod_locked = locked;
    }

    fn handle_keyboard_key(&mut self, code: u16, value: i32) -> Result<(), String> {
        if value != 0 && value != 1 {
            return Ok(());
        }
        let pressed = value == 1;
        self.send_line(&format!(
            "key {code} {}",
            if pressed { "pressed" } else { "released" }
        ))?;
        self.note_forwarded("key");
        let is_modifier = matches!(
            code,
            KEY_LEFTCTRL
                | KEY_LEFTSHIFT
                | KEY_RIGHTSHIFT
                | KEY_LEFTALT
                | KEY_CAPSLOCK
                | KEY_RIGHTCTRL
                | KEY_RIGHTALT
        );
        if is_modifier {
            if code == KEY_CAPSLOCK {
                if pressed {
                    self.caps_locked = !self.caps_locked;
                }
            } else if pressed {
                self.held_modifiers.insert(code);
            } else {
                self.held_modifiers.remove(&code);
            }
            let before = (self.mod_depressed, self.mod_locked);
            self.refresh_modifiers();
            if before != (self.mod_depressed, self.mod_locked) || code == KEY_CAPSLOCK {
                self.send_line(&format!(
                    "modifiers {} 0 {} 0",
                    self.mod_depressed, self.mod_locked
                ))?;
                self.note_forwarded("modifiers");
            }
        }
        Ok(())
    }

    fn handle_pointer_key(&mut self, code: u16, value: i32) -> Result<(), String> {
        if value != 0 && value != 1 {
            return Ok(());
        }
        self.send_line(&format!(
            "pointer-button {code} {}",
            if value == 1 { "pressed" } else { "released" }
        ))?;
        self.note_forwarded("pointer-button");
        Ok(())
    }

    fn handle_pointer_syn(&mut self) -> Result<(), String> {
        if self.rel_dx != 0 || self.rel_dy != 0 {
            self.pointer_x =
                (self.pointer_x + self.rel_dx).clamp(0, self.width.saturating_sub(1).max(0));
            self.pointer_y =
                (self.pointer_y + self.rel_dy).clamp(0, self.height.saturating_sub(1).max(0));
            self.rel_dx = 0;
            self.rel_dy = 0;
            self.send_line(&format!(
                "pointer-move {} {}",
                self.pointer_x, self.pointer_y
            ))?;
            self.note_forwarded("pointer-move");
        }
        if self.wheel != 0 {
            let value = f64::from(self.wheel) * AXIS_SCALE;
            self.wheel = 0;
            self.send_line(&format!("pointer-axis 0 {value:.3}"))?;
            self.note_forwarded("pointer-axis");
        }
        if self.hwheel != 0 {
            let value = f64::from(self.hwheel) * AXIS_SCALE;
            self.hwheel = 0;
            self.send_line(&format!("pointer-axis 1 {value:.3}"))?;
            self.note_forwarded("pointer-axis");
        }
        Ok(())
    }

    fn drain_evdev(&mut self, fd: RawFd, keyboard: bool) -> Result<bool, String> {
        let mut changed = false;
        loop {
            let mut buf = [0u8; INPUT_EVENT_BYTES * 32];
            // SAFETY: buf is a valid writable buffer of the requested length.
            let rc = unsafe { libc::read(fd, buf.as_mut_ptr().cast::<libc::c_void>(), buf.len()) };
            if rc < 0 {
                let e = io::Error::last_os_error();
                if e.kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                if e.kind() == io::ErrorKind::WouldBlock {
                    break;
                }
                return Err(format!("evdev read: {}", io_err(&e)));
            }
            if rc == 0 {
                break;
            }
            let data = &buf[..rc as usize];
            for chunk in data.as_chunks::<INPUT_EVENT_BYTES>().0 {
                let Some((type_, code, value)) = decode_event(chunk) else {
                    continue;
                };
                self.stats.evdev_events = self.stats.evdev_events.saturating_add(1);
                changed = true;
                if keyboard {
                    match type_ {
                        EV_KEY => self.handle_keyboard_key(code, value)?,
                        EV_SYN if code == SYN_REPORT => {}
                        _ => {}
                    }
                } else {
                    match type_ {
                        EV_KEY => self.handle_pointer_key(code, value)?,
                        EV_REL => match code {
                            REL_X => self.rel_dx = self.rel_dx.saturating_add(value),
                            REL_Y => self.rel_dy = self.rel_dy.saturating_add(value),
                            REL_WHEEL => self.wheel = self.wheel.saturating_add(value),
                            REL_HWHEEL => self.hwheel = self.hwheel.saturating_add(value),
                            _ => {}
                        },
                        EV_SYN if code == SYN_REPORT => self.handle_pointer_syn()?,
                        _ => {}
                    }
                }
            }
        }
        if changed && self.stats_dirty {
            self.write_stats();
        }
        Ok(changed)
    }

    fn handle_stdin_line(&mut self, line: &str) -> Result<bool, String> {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            return Ok(false);
        }
        let tokens: Vec<&str> = trimmed.split_whitespace().collect();
        match tokens.as_slice() {
            ["quit"] => return Ok(true),
            ["key", code, direction] => {
                let code: u16 = code.parse().map_err(|_| "invalid key code".to_string())?;
                let value = parse_direction(direction)?;
                self.stats.uinput_commands = self.stats.uinput_commands.saturating_add(1);
                write_uinput_events(
                    self.keyboard_uinput.as_raw_fd(),
                    &[(EV_KEY, code, value), (EV_SYN, SYN_REPORT, 0)],
                    &mut self.stats,
                )?;
            }
            ["btn", code, direction] => {
                let code: u16 = code
                    .parse()
                    .map_err(|_| "invalid button code".to_string())?;
                let value = parse_direction(direction)?;
                self.stats.uinput_commands = self.stats.uinput_commands.saturating_add(1);
                write_uinput_events(
                    self.pointer_uinput.as_raw_fd(),
                    &[(EV_KEY, code, value), (EV_SYN, SYN_REPORT, 0)],
                    &mut self.stats,
                )?;
            }
            ["rel", dx, dy] => {
                let dx: i32 = dx.parse().map_err(|_| "invalid rel dx".to_string())?;
                let dy: i32 = dy.parse().map_err(|_| "invalid rel dy".to_string())?;
                if dx.abs() > 4096 || dy.abs() > 4096 {
                    return Err("relative motion out of bounds".to_string());
                }
                self.stats.uinput_commands = self.stats.uinput_commands.saturating_add(1);
                let mut events = Vec::new();
                if dx != 0 {
                    events.push((EV_REL, REL_X, dx));
                }
                if dy != 0 {
                    events.push((EV_REL, REL_Y, dy));
                }
                events.push((EV_SYN, SYN_REPORT, 0));
                write_uinput_events(self.pointer_uinput.as_raw_fd(), &events, &mut self.stats)?;
            }
            ["wheel", value] => {
                let value: i32 = value.parse().map_err(|_| "invalid wheel".to_string())?;
                if value.abs() > 64 {
                    return Err("wheel out of bounds".to_string());
                }
                self.stats.uinput_commands = self.stats.uinput_commands.saturating_add(1);
                write_uinput_events(
                    self.pointer_uinput.as_raw_fd(),
                    &[(EV_REL, REL_WHEEL, value), (EV_SYN, SYN_REPORT, 0)],
                    &mut self.stats,
                )?;
            }
            ["hwheel", value] => {
                let value: i32 = value.parse().map_err(|_| "invalid hwheel".to_string())?;
                if value.abs() > 64 {
                    return Err("hwheel out of bounds".to_string());
                }
                self.stats.uinput_commands = self.stats.uinput_commands.saturating_add(1);
                write_uinput_events(
                    self.pointer_uinput.as_raw_fd(),
                    &[(EV_REL, REL_HWHEEL, value), (EV_SYN, SYN_REPORT, 0)],
                    &mut self.stats,
                )?;
            }
            ["stats"] => self.write_stats(),
            _ => return Err(format!("unknown broker command: {}", sanitize(trimmed, 80))),
        }
        if self.stats_dirty {
            self.write_stats();
        }
        Ok(false)
    }

    fn run(&mut self) -> Result<(), String> {
        let mut stdin_buf: Vec<u8> = Vec::new();
        loop {
            let mut pfds = [
                libc::pollfd {
                    fd: 0,
                    events: libc::POLLIN,
                    revents: 0,
                },
                libc::pollfd {
                    fd: self.keyboard_ev.as_raw_fd(),
                    events: libc::POLLIN,
                    revents: 0,
                },
                libc::pollfd {
                    fd: self.pointer_ev.as_raw_fd(),
                    events: libc::POLLIN,
                    revents: 0,
                },
            ];
            // SAFETY: pfds is a valid array of 3 pollfd entries for the duration of poll().
            let rc = unsafe { libc::poll(pfds.as_mut_ptr(), pfds.len() as libc::nfds_t, 100) };
            if rc < 0 {
                let e = io::Error::last_os_error();
                if e.kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                return Err(format!("poll: {}", io_err(&e)));
            }
            if pfds[0].revents & (libc::POLLIN | libc::POLLHUP) != 0 {
                let mut buf = [0u8; 256];
                // SAFETY: buf is a valid writable buffer for read(0, ...).
                let n =
                    unsafe { libc::read(0, buf.as_mut_ptr().cast::<libc::c_void>(), buf.len()) };
                if n <= 0 {
                    break;
                }
                for &b in &buf[..n as usize] {
                    if b == b'\n' {
                        let line = String::from_utf8_lossy(&stdin_buf).to_string();
                        stdin_buf.clear();
                        if self.handle_stdin_line(&line)? {
                            self.finish();
                            return Ok(());
                        }
                    } else if stdin_buf.len() < 512 {
                        stdin_buf.push(b);
                    } else {
                        return Err("broker stdin line too long".to_string());
                    }
                }
            }
            if pfds[1].revents & libc::POLLIN != 0 {
                self.drain_evdev(self.keyboard_ev.as_raw_fd(), true)?;
            }
            if pfds[2].revents & libc::POLLIN != 0 {
                self.drain_evdev(self.pointer_ev.as_raw_fd(), false)?;
            }
            if pfds[1].revents & (libc::POLLERR | libc::POLLHUP) != 0
                || pfds[2].revents & (libc::POLLERR | libc::POLLHUP) != 0
            {
                return Err("evdev node hung up".to_string());
            }
        }
        self.finish();
        Ok(())
    }

    fn finish(&mut self) {
        self.write_stats();
        // Best-effort explicit device destroy; closing the fds also destroys
        // the virtual devices in the guest kernel.
        // SAFETY: fd is an owned uinput device fd; destroy is idempotent with close.
        let _ = unsafe { libc::ioctl(self.keyboard_uinput.as_raw_fd(), UI_DEV_DESTROY) };
        // SAFETY: same as above for the pointer device.
        let _ = unsafe { libc::ioctl(self.pointer_uinput.as_raw_fd(), UI_DEV_DESTROY) };
        emit(
            "final",
            &format!("pid={} {}", std::process::id(), self.stats.render().trim()),
        );
    }
}

fn parse_direction(value: &str) -> Result<i32, String> {
    match value {
        "pressed" | "press" | "1" => Ok(1),
        "released" | "release" | "0" => Ok(0),
        other => Err(format!("invalid direction: {other}")),
    }
}

#[repr(C)]
struct InputEventLayoutProbe {
    tv_sec: i64,
    tv_usec: i64,
    type_: u16,
    code: u16,
    value: i32,
}

pub fn run_broker_cli(args: &[String]) -> Result<(), String> {
    let opts = parse_args(args)?;
    let mut broker = Broker::new(&opts).inspect_err(|e| {
        emit("error", e);
    })?;
    if let Some(ready) = &opts.ready {
        let mut file = OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .open(ready)
            .map_err(|e| format!("open ready {}: {e}", ready.display()))?;
        file.write_all(
            format!(
                "ok pid={} devices=keyboard,mouse uinput=yes evdev=yes caps=keyboard,pointer authority=connected path={}\n",
                std::process::id(),
                INPUT_DIR
            )
            .as_bytes(),
        )
        .map_err(|e| format!("write ready: {e}"))?;
    }
    emit(
        "ready",
        &format!(
            "pid={} name={} devices=keyboard,mouse uinput=yes evdev=yes caps=keyboard,pointer authority=connected",
            std::process::id(),
            opts.name
        ),
    );
    let result = broker.run();
    if let Err(e) = &result {
        emit("error", e);
    }
    result
}
