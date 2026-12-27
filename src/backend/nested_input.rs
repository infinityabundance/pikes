//! Guest-only uinput keyboard/pointer stimulus fixture for the nested court
//! (`nested-input`, feature `nested-court`).
//!
//! Creates one virtual keyboard and one virtual relative pointer through
//! `/dev/uinput` inside the disposable QEMU TCG guest so the real parent
//! compositor (Hyprland/libinput) receives genuine kernel evdev input. Commands
//! arrive on a named FIFO and are written to the virtual devices; this fixture
//! never forwards input to Pikes directly. No host device is accessed.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::path::PathBuf;
use std::time::Duration;

const PREFIX: &str = "PIKES-NESTED-INPUT";
const UINPUT_PATH: &str = "/dev/uinput";
const EV_SYN: u16 = 0x00;
const EV_KEY: u16 = 0x01;
const EV_REL: u16 = 0x02;
const SYN_REPORT: u16 = 0;
const REL_X: u16 = 0;
const REL_Y: u16 = 1;
const REL_HWHEEL: u16 = 6;
const REL_WHEEL: u16 = 8;
const BUS_VIRTUAL: u16 = 0x06;
const UI_SET_EVBIT: libc::c_ulong = 0x4004_5564;
const UI_SET_KEYBIT: libc::c_ulong = 0x4004_5565;
const UI_SET_RELBIT: libc::c_ulong = 0x4004_5566;
const UI_DEV_CREATE: libc::c_ulong = 0x0000_5501;
const UI_DEV_DESTROY: libc::c_ulong = 0x0000_5502;
const UI_DEV_SETUP: libc::c_ulong = 0x405c_5503;
const INPUT_EVENT_BYTES: usize = 24;
const UINPUT_SETUP_BYTES: usize = 92;
const MAX_NAME_BYTES: usize = 80;
const KEYBOARD_NAME: &str = "pikes-vkbd";
const POINTER_NAME: &str = "pikes-vmouse";

const KEYBOARD_KEYS: &[u16] = &[
    1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26,
    27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40, 41, 42, 43, 44, 45, 46, 47, 48, 49, 50,
    51, 52, 53, 54, 55, 56, 57, 58, 59, 60, 61, 62, 63, 64, 65, 66, 67, 68, 69, 70, 87, 88, 97,
    100, 102, 103, 104, 105, 106, 107, 108, 109, 110, 111, 125, 126, 127,
];
const POINTER_BUTTONS: &[u16] = &[0x110, 0x111, 0x112, 0x113, 0x114, 0x115, 0x116, 0x117];
const POINTER_RELS: &[u16] = &[REL_X, REL_Y, REL_WHEEL, REL_HWHEEL];

fn emit(line: &str) {
    println!("{PREFIX}: {line}");
    let _ = io::stdout().flush();
}

fn open_uinput() -> Result<OwnedFd, String> {
    // SAFETY: fixed NUL-terminated path; open returns a fresh descriptor or -1.
    let fd = unsafe {
        libc::open(
            c"/dev/uinput".as_ptr(),
            libc::O_RDWR | libc::O_NONBLOCK | libc::O_CLOEXEC,
        )
    };
    if fd < 0 {
        return Err(format!(
            "open {UINPUT_PATH}: {}",
            io::Error::last_os_error()
        ));
    }
    // SAFETY: fresh descriptor returned by open().
    Ok(unsafe { OwnedFd::from_raw_fd(fd) })
}

fn ioctl_int(fd: RawFd, request: libc::c_ulong, value: i32) -> Result<(), String> {
    // SAFETY: SET_*BIT ioctls take a scalar int argument.
    let rc = unsafe { libc::ioctl(fd, request, value) };
    if rc != 0 {
        return Err(format!(
            "ioctl {request:#x} ({value}): {}",
            io::Error::last_os_error()
        ));
    }
    Ok(())
}

fn setup_device(name: &str, keyboard: bool) -> Result<OwnedFd, String> {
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
    // SAFETY: setup is a valid 92-byte uinput_setup buffer.
    let rc = unsafe { libc::ioctl(fd, UI_DEV_SETUP, setup.as_ptr()) };
    if rc != 0 {
        return Err(format!(
            "UI_DEV_SETUP {name}: {}",
            io::Error::last_os_error()
        ));
    }
    // SAFETY: fd is a configured uinput device.
    let rc = unsafe { libc::ioctl(fd, UI_DEV_CREATE) };
    if rc != 0 {
        return Err(format!(
            "UI_DEV_CREATE {name}: {}",
            io::Error::last_os_error()
        ));
    }
    Ok(uinput)
}

fn encode_event(type_: u16, code: u16, value: i32) -> [u8; INPUT_EVENT_BYTES] {
    let mut out = [0u8; INPUT_EVENT_BYTES];
    out[0..8].copy_from_slice(&0i64.to_ne_bytes());
    out[8..16].copy_from_slice(&0i64.to_ne_bytes());
    out[16..18].copy_from_slice(&type_.to_ne_bytes());
    out[18..20].copy_from_slice(&code.to_ne_bytes());
    out[20..24].copy_from_slice(&value.to_ne_bytes());
    out
}

fn write_events(fd: RawFd, events: &[(u16, u16, i32)]) -> Result<(), String> {
    let mut buf = Vec::with_capacity(events.len() * INPUT_EVENT_BYTES);
    for (type_, code, value) in events {
        buf.extend_from_slice(&encode_event(*type_, *code, *value));
    }
    let mut bytes = buf.as_slice();
    while !bytes.is_empty() {
        // SAFETY: bytes is valid readable memory of the given length.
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
            return Err(format!("uinput write: {e}"));
        }
        bytes = &bytes[rc as usize..];
    }
    Ok(())
}

fn parse_direction(value: &str) -> Result<i32, String> {
    match value {
        "press" | "pressed" | "1" => Ok(1),
        "release" | "released" | "0" => Ok(0),
        other => Err(format!("invalid direction: {other}")),
    }
}

fn handle_line(
    line: &str,
    keyboard: RawFd,
    pointer: RawFd,
    commands: &mut u64,
    stats_path: &Option<PathBuf>,
) -> Result<bool, String> {
    let tokens: Vec<&str> = line.split_whitespace().collect();
    if tokens.is_empty() {
        return Ok(false);
    }
    match tokens.as_slice() {
        ["quit"] => return Ok(true),
        ["key", code, direction] => {
            let code: u16 = code.parse().map_err(|_| "invalid key code".to_string())?;
            let value = parse_direction(direction)?;
            write_events(keyboard, &[(EV_KEY, code, value), (EV_SYN, SYN_REPORT, 0)])?;
            *commands = commands.saturating_add(1);
            emit(&format!(
                "key code={code} value={value} commands={commands}"
            ));
        }
        ["tap", code] => {
            let code: u16 = code.parse().map_err(|_| "invalid key code".to_string())?;
            // Press and release in one kernel event batch so a slow parent
            // compositor draw cannot stretch the client-side repeat gap.
            write_events(
                keyboard,
                &[
                    (EV_KEY, code, 1),
                    (EV_SYN, SYN_REPORT, 0),
                    (EV_KEY, code, 0),
                    (EV_SYN, SYN_REPORT, 0),
                ],
            )?;
            *commands = commands.saturating_add(1);
            emit(&format!("tap code={code} commands={commands}"));
        }
        ["btn", code, direction] => {
            let code: u16 = code
                .parse()
                .map_err(|_| "invalid button code".to_string())?;
            let value = parse_direction(direction)?;
            write_events(pointer, &[(EV_KEY, code, value), (EV_SYN, SYN_REPORT, 0)])?;
            *commands = commands.saturating_add(1);
            emit(&format!(
                "btn code={code} value={value} commands={commands}"
            ));
        }
        ["rel", dx, dy] => {
            let dx: i32 = dx.parse().map_err(|_| "invalid rel dx".to_string())?;
            let dy: i32 = dy.parse().map_err(|_| "invalid rel dy".to_string())?;
            if dx.abs() > 4096 || dy.abs() > 4096 {
                return Err("relative motion out of bounds".to_string());
            }
            let mut events = Vec::new();
            if dx != 0 {
                events.push((EV_REL, REL_X, dx));
            }
            if dy != 0 {
                events.push((EV_REL, REL_Y, dy));
            }
            events.push((EV_SYN, SYN_REPORT, 0));
            write_events(pointer, &events)?;
            *commands = commands.saturating_add(1);
            emit(&format!("rel dx={dx} dy={dy} commands={commands}"));
        }
        ["wheel", value] => {
            let value: i32 = value.parse().map_err(|_| "invalid wheel".to_string())?;
            if value.abs() > 64 {
                return Err("wheel out of bounds".to_string());
            }
            write_events(
                pointer,
                &[(EV_REL, REL_WHEEL, value), (EV_SYN, SYN_REPORT, 0)],
            )?;
            *commands = commands.saturating_add(1);
            emit(&format!("wheel value={value} commands={commands}"));
        }
        ["stats"] => {}
        _ => return Err(format!("unknown nested-input command: {line}")),
    }
    if let Some(path) = stats_path {
        let _ = fs::write(path, format!("commands={commands}\n"));
    }
    Ok(false)
}

pub fn run_cli(args: &[String]) -> Result<(), String> {
    let mut fifo: Option<PathBuf> = None;
    let mut ready: Option<PathBuf> = None;
    let mut stats_path: Option<PathBuf> = None;
    let mut i = 0;
    while i < args.len() {
        let value = |i: &mut usize, flag: &str| -> Result<String, String> {
            *i += 1;
            args.get(*i)
                .cloned()
                .ok_or_else(|| format!("{flag} requires a value"))
        };
        match args[i].as_str() {
            "--fifo" => fifo = Some(PathBuf::from(value(&mut i, "--fifo")?)),
            "--ready" => ready = Some(PathBuf::from(value(&mut i, "--ready")?)),
            "--stats" => stats_path = Some(PathBuf::from(value(&mut i, "--stats")?)),
            other => return Err(format!("unknown nested-input argument: {other}")),
        }
        i += 1;
    }
    let fifo = fifo.ok_or_else(|| "--fifo required".to_string())?;
    let keyboard = setup_device(KEYBOARD_NAME, true)?;
    let pointer = setup_device(POINTER_NAME, false)?;
    let path = std::ffi::CString::new(fifo.as_os_str().as_encoded_bytes())
        .map_err(|_| "invalid fifo path".to_string())?;
    // O_RDWR keeps the FIFO open without blocking on a writer; commands arrive
    // from the bounded guest court coordinator.
    // SAFETY: path is a valid NUL-terminated path.
    let raw = unsafe {
        libc::open(
            path.as_ptr(),
            libc::O_RDWR | libc::O_NONBLOCK | libc::O_CLOEXEC,
        )
    };
    if raw < 0 {
        return Err(format!(
            "open fifo {}: {}",
            fifo.display(),
            io::Error::last_os_error()
        ));
    }
    // SAFETY: fresh descriptor returned by open().
    let fifo_fd = unsafe { OwnedFd::from_raw_fd(raw) };
    if let Some(dir) = ready.as_ref().and_then(|p| p.parent()) {
        let _ = fs::create_dir_all(dir);
    }
    if let Some(path) = &ready {
        let text = format!("ok pid={} uinput=yes\n", std::process::id());
        let _ = OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .open(path)
            .and_then(|mut f| f.write_all(text.as_bytes()));
    }
    emit(&format!(
        "ready pid={} keyboard={KEYBOARD_NAME} pointer={POINTER_NAME}",
        std::process::id()
    ));
    let mut buf = Vec::new();
    let mut commands = 0u64;
    loop {
        let mut pfd = libc::pollfd {
            fd: fifo_fd.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: pfd is one valid pollfd entry for the duration of poll().
        let rc = unsafe { libc::poll(&mut pfd, 1, 100) };
        if rc < 0 {
            let e = io::Error::last_os_error();
            if e.kind() == io::ErrorKind::Interrupted {
                continue;
            }
            return Err(format!("fifo poll: {e}"));
        }
        if rc == 0 {
            continue;
        }
        let mut chunk = [0u8; 256];
        // SAFETY: chunk is a valid writable buffer.
        let n = unsafe {
            libc::read(
                fifo_fd.as_raw_fd(),
                chunk.as_mut_ptr().cast::<libc::c_void>(),
                chunk.len(),
            )
        };
        if n <= 0 {
            if n < 0 {
                let e = io::Error::last_os_error();
                if e.kind() == io::ErrorKind::WouldBlock || e.kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                return Err(format!("fifo read: {e}"));
            }
            continue;
        }
        for &b in &chunk[..n as usize] {
            if b == b'\n' {
                let line = String::from_utf8_lossy(&buf).to_string();
                buf.clear();
                if handle_line(
                    &line,
                    keyboard.as_raw_fd(),
                    pointer.as_raw_fd(),
                    &mut commands,
                    &stats_path,
                )? {
                    // SAFETY: owned uinput devices; idempotent with close.
                    let _ = unsafe { libc::ioctl(keyboard.as_raw_fd(), UI_DEV_DESTROY) };
                    let _ = unsafe { libc::ioctl(pointer.as_raw_fd(), UI_DEV_DESTROY) };
                    emit(&format!("bye commands={commands}"));
                    return Ok(());
                }
            } else if buf.len() < 512 {
                buf.push(b);
            } else {
                return Err("nested-input command line too long".to_string());
            }
        }
    }
}
