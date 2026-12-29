//! Bounded, unambiguous client session discovery.
//!
//! Resolution order is explicit `--runtime-dir`, then `PIKES_RUNTIME_DIR`, then
//! one unambiguous live private session under `$XDG_RUNTIME_DIR/pikes/`.
//! Discovery never guesses: zero or multiple live candidates are errors.

use std::ffi::OsString;
use std::fs;
use std::os::unix::fs::{FileTypeExt, MetadataExt};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use rustix::event::{poll, PollFd, PollFlags, Timespec};
use rustix::net::sockopt::socket_error;
use rustix::net::{connect, socket_with, AddressFamily, SocketAddrUnix, SocketFlags, SocketType};
use rustix::process::geteuid;

const MAX_DISCOVERY_ENTRIES: usize = 64;
const DISCOVERY_DEADLINE: Duration = Duration::from_millis(250);
const DISCOVERY_HINT: &str =
    "--runtime-dir DIR required: pass --runtime-dir DIR or set PIKES_RUNTIME_DIR";
const NO_SESSION_ERROR: &str = "no live Pikes session found under $XDG_RUNTIME_DIR/pikes; --runtime-dir DIR required: pass --runtime-dir DIR or set PIKES_RUNTIME_DIR";
const TIMEOUT_ERROR: &str = "session discovery timed out under $XDG_RUNTIME_DIR/pikes; --runtime-dir DIR required: pass --runtime-dir DIR or set PIKES_RUNTIME_DIR";
const UNCERTAIN_ERROR: &str = "could not determine whether a Pikes session under $XDG_RUNTIME_DIR/pikes is live; --runtime-dir DIR required: pass --runtime-dir DIR or set PIKES_RUNTIME_DIR";

pub(crate) fn resolve_runtime_dir(explicit: Option<&Path>) -> Result<PathBuf, String> {
    resolve_with(
        explicit,
        std::env::var_os("PIKES_RUNTIME_DIR"),
        std::env::var_os("XDG_RUNTIME_DIR"),
        geteuid().as_raw(),
    )
}

fn resolve_with(
    explicit: Option<&Path>,
    pikes_env: Option<OsString>,
    xdg_env: Option<OsString>,
    owner: u32,
) -> Result<PathBuf, String> {
    if let Some(path) = explicit {
        return Ok(path.to_path_buf());
    }
    if let Some(value) = pikes_env {
        let path = PathBuf::from(value);
        if path.as_os_str().is_empty() || !path.is_absolute() {
            return Err("invalid PIKES_RUNTIME_DIR: must be a non-empty absolute path".to_string());
        }
        return Ok(path);
    }
    let xdg = PathBuf::from(xdg_env.unwrap_or_default());
    if xdg.as_os_str().is_empty() || !xdg.is_absolute() {
        return Err(format!(
            "invalid XDG_RUNTIME_DIR for session discovery: must be set to a non-empty absolute path; {DISCOVERY_HINT}"
        ));
    }
    discover(&xdg.join("pikes"), owner)
}

fn discover(root: &Path, owner: u32) -> Result<PathBuf, String> {
    discover_with_probe(root, owner, is_live_socket)
}

fn discover_with_probe<F>(root: &Path, owner: u32, mut probe: F) -> Result<PathBuf, String>
where
    F: FnMut(&Path, Instant) -> Result<bool, String>,
{
    let root_meta = fs::symlink_metadata(root).map_err(|_| NO_SESSION_ERROR.to_string())?;
    if root_meta.file_type().is_symlink() || !root_meta.is_dir() {
        return Err(NO_SESSION_ERROR.to_string());
    }
    let entries = fs::read_dir(root).map_err(|_| NO_SESSION_ERROR.to_string())?;
    let deadline = Instant::now() + DISCOVERY_DEADLINE;
    let mut live = Vec::new();
    for (index, entry) in entries.enumerate() {
        if index >= MAX_DISCOVERY_ENTRIES {
            return Err(format!(
                "discovery root $XDG_RUNTIME_DIR/pikes has more than {MAX_DISCOVERY_ENTRIES} entries; {DISCOVERY_HINT}"
            ));
        }
        let entry = entry.map_err(|_| NO_SESSION_ERROR.to_string())?;
        let path = entry.path();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink()
            || !meta.is_dir()
            || meta.uid() != owner
            || meta.mode() & 0o077 != 0
        {
            continue;
        }
        let socket = path.join("ctl.sock");
        let Ok(socket_meta) = fs::symlink_metadata(&socket) else {
            continue;
        };
        if socket_meta.file_type().is_symlink() || !socket_meta.file_type().is_socket() {
            continue;
        }
        if probe(&socket, deadline)? {
            live.push(path);
        }
    }
    match live.len() {
        0 => Err(NO_SESSION_ERROR.to_string()),
        1 => Ok(live.remove(0)),
        count => Err(format!(
            "{count} live Pikes sessions found under $XDG_RUNTIME_DIR/pikes; ambiguous session selection requires explicit --runtime-dir DIR or PIKES_RUNTIME_DIR"
        )),
    }
}

fn is_live_socket(socket: &Path, deadline: Instant) -> Result<bool, String> {
    let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
        return Err(TIMEOUT_ERROR.to_string());
    };
    let Ok(address) = SocketAddrUnix::new(socket) else {
        return Ok(false);
    };
    let Ok(fd) = socket_with(
        AddressFamily::UNIX,
        SocketType::STREAM,
        SocketFlags::NONBLOCK | SocketFlags::CLOEXEC,
        None,
    ) else {
        return Err(UNCERTAIN_ERROR.to_string());
    };
    match connect(&fd, &address) {
        Ok(()) => Ok(true),
        Err(errno)
            if errno == rustix::io::Errno::CONNREFUSED || errno == rustix::io::Errno::NOENT =>
        {
            Ok(false)
        }
        Err(errno)
            if errno == rustix::io::Errno::INPROGRESS
                || errno == rustix::io::Errno::AGAIN
                || errno == rustix::io::Errno::WOULDBLOCK =>
        {
            let timeout = Timespec::try_from(remaining).map_err(|_| TIMEOUT_ERROR.to_string())?;
            let mut fds = [PollFd::new(&fd, PollFlags::OUT)];
            match poll(&mut fds, Some(&timeout)) {
                Ok(0) => Err(TIMEOUT_ERROR.to_string()),
                Ok(_) => match socket_error(&fd) {
                    Ok(Ok(())) => Ok(true),
                    Ok(Err(errno))
                        if errno == rustix::io::Errno::CONNREFUSED
                            || errno == rustix::io::Errno::NOENT =>
                    {
                        Ok(false)
                    }
                    _ => Err(UNCERTAIN_ERROR.to_string()),
                },
                Err(_) => Err(UNCERTAIN_ERROR.to_string()),
            }
        }
        // Transient/unknown connect failures must never be mistaken for an
        // absent session (which could make another live session look unique).
        Err(_) => Err(UNCERTAIN_ERROR.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::net::UnixListener;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_TEMP: AtomicU64 = AtomicU64::new(1);

    struct TempTree(PathBuf);

    impl TempTree {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!(
                "pikes-cli-session-{name}-{}-{}",
                std::process::id(),
                NEXT_TEMP.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir_all(&path).expect("create temp tree");
            fs::set_permissions(&path, fs::Permissions::from_mode(0o700))
                .expect("private temp tree");
            Self(path)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempTree {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn make_dir(parent: &Path, name: &str, mode: u32) -> PathBuf {
        let path = parent.join(name);
        fs::create_dir_all(&path).expect("create candidate dir");
        fs::set_permissions(&path, fs::Permissions::from_mode(mode)).expect("set candidate mode");
        path
    }

    fn bind_socket(dir: &Path) -> UnixListener {
        UnixListener::bind(dir.join("ctl.sock")).expect("bind mock ctl socket")
    }

    #[test]
    fn unconnectable_session_is_uncertain_and_never_makes_another_session_look_unique() {
        if geteuid().as_raw() == 0 {
            eprintln!(
                "SKIP: unconnectable_session_is_uncertain_and_never_makes_another_session_look_unique requires unprivileged euid; root bypasses 0o000 socket DAC permissions (lab runs uid 1000)"
            );
            return;
        }
        let tree = TempTree::new("unconnectable");
        let xdg = tree.path().join("xdg");
        let root = xdg.join("pikes");
        fs::create_dir_all(&root).expect("create root");
        let live = make_dir(&root, "live", 0o700);
        let _live_listener = bind_socket(&live);
        let blocked = make_dir(&root, "blocked", 0o700);
        let _blocked_listener = bind_socket(&blocked);
        fs::set_permissions(blocked.join("ctl.sock"), fs::Permissions::from_mode(0o000))
            .expect("make ctl socket unconnectable");
        let error = resolve_with(None, None, xdg_from(&xdg), geteuid().as_raw())
            .expect_err("unconnectable candidate must not be treated as absent");
        assert!(
            error.contains("timed out") || error.contains("could not determine"),
            "{error}"
        );
        assert!(error.contains("--runtime-dir DIR"), "{error}");
    }

    fn xdg_from(xdg: &Path) -> Option<OsString> {
        Some(xdg.as_os_str().to_os_string())
    }

    #[test]
    fn explicit_and_env_precedence_and_validation() {
        let tree = TempTree::new("precedence");
        let explicit = tree.path().join("explicit");
        let env_path = tree.path().join("env");
        assert_eq!(
            resolve_with(
                Some(&explicit),
                Some(OsString::from("relative/invalid")),
                None,
                0,
            )
            .expect("explicit wins"),
            explicit
        );
        assert_eq!(
            resolve_with(None, Some(env_path.as_os_str().to_os_string()), None, 0)
                .expect("env used directly without filesystem checks"),
            env_path
        );
        for bad in ["", "relative/pikes"] {
            let error = resolve_with(None, Some(OsString::from(bad)), None, 0)
                .expect_err("invalid env rejected");
            assert!(error.contains("invalid PIKES_RUNTIME_DIR"), "{error}");
            assert!(error.contains("absolute"), "{error}");
        }
        for xdg in [None, Some(OsString::new()), Some(OsString::from("rel/xdg"))] {
            let error = resolve_with(None, None, xdg, 0).expect_err("invalid xdg rejected");
            assert!(error.contains("XDG_RUNTIME_DIR"), "{error}");
            assert!(error.contains("PIKES_RUNTIME_DIR"), "{error}");
            assert!(error.contains("--runtime-dir DIR required"), "{error}");
        }
    }

    #[test]
    fn missing_or_empty_discovery_roots_are_zero_candidates() {
        let tree = TempTree::new("zero");
        let missing = tree.path().join("missing");
        let error =
            resolve_with(None, None, xdg_from(&missing), 0).expect_err("missing root is zero");
        assert!(
            error.contains("no live Pikes session found under $XDG_RUNTIME_DIR/pikes"),
            "{error}"
        );
        let xdg = tree.path().join("xdg");
        fs::create_dir_all(xdg.join("pikes")).expect("create discovery root");
        let error = resolve_with(None, None, xdg_from(&xdg), 0).expect_err("empty root is zero");
        assert!(error.contains("no live Pikes session found"), "{error}");
        let file_xdg = tree.path().join("file-xdg");
        fs::create_dir_all(&file_xdg).expect("create file xdg");
        fs::write(file_xdg.join("pikes"), "x").expect("regular discovery root file");
        let error =
            resolve_with(None, None, xdg_from(&file_xdg), 0).expect_err("file root is zero");
        assert!(error.contains("no live Pikes session found"), "{error}");
    }

    #[test]
    fn single_live_private_candidate_is_selected() {
        let tree = TempTree::new("single");
        let xdg = tree.path().join("xdg");
        let root = xdg.join("pikes");
        fs::create_dir_all(&root).expect("create root");
        let candidate = make_dir(&root, "abc123", 0o700);
        let _listener = bind_socket(&candidate);
        let resolved = resolve_with(None, None, xdg_from(&xdg), geteuid().as_raw())
            .expect("single live candidate");
        assert_eq!(resolved, candidate);
    }

    #[test]
    fn multiple_live_candidates_are_ambiguous_and_never_selected() {
        let tree = TempTree::new("multiple");
        let xdg = tree.path().join("xdg");
        let root = xdg.join("pikes");
        fs::create_dir_all(&root).expect("create root");
        let first = make_dir(&root, "one", 0o700);
        let second = make_dir(&root, "two", 0o700);
        let _first_listener = bind_socket(&first);
        let _second_listener = bind_socket(&second);
        let error = resolve_with(None, None, xdg_from(&xdg), geteuid().as_raw())
            .expect_err("two live candidates rejected");
        assert!(error.contains("2 live Pikes sessions"), "{error}");
        assert!(error.contains("ambiguous"), "{error}");
        assert!(error.contains("--runtime-dir DIR"), "{error}");
        assert!(error.contains("PIKES_RUNTIME_DIR"), "{error}");
    }

    #[test]
    fn stale_and_invalid_candidates_are_ignored() {
        let tree = TempTree::new("invalid");
        let xdg = tree.path().join("xdg");
        let root = xdg.join("pikes");
        fs::create_dir_all(&root).expect("create root");
        let stale = make_dir(&root, "stale", 0o700);
        {
            let _listener = bind_socket(&stale);
        }
        let non_private = make_dir(&root, "public", 0o755);
        let _non_private_listener = bind_socket(&non_private);
        let regular_candidate = make_dir(&root, "regular", 0o700);
        fs::write(regular_candidate.join("ctl.sock"), "x").expect("regular ctl.sock");
        let _missing_socket = make_dir(&root, "missing-socket", 0o700);
        let file_candidate = root.join("not-a-directory");
        fs::write(&file_candidate, "x").expect("regular candidate file");
        let error = resolve_with(None, None, xdg_from(&xdg), geteuid().as_raw())
            .expect_err("invalid candidates ignored");
        assert!(error.contains("no live Pikes session found"), "{error}");
    }

    #[test]
    fn symlink_and_wrong_owner_or_nested_candidates_are_ignored() {
        let tree = TempTree::new("symlink");
        let xdg = tree.path().join("xdg");
        let root = xdg.join("pikes");
        let outside = tree.path().join("outside");
        fs::create_dir_all(&root).expect("create root");
        let real = make_dir(&outside, "real", 0o700);
        let _real_listener = bind_socket(&real);
        std::os::unix::fs::symlink(&real, root.join("linked")).expect("candidate symlink");
        let socket_link_dir = make_dir(&root, "socket-link", 0o700);
        std::os::unix::fs::symlink(real.join("ctl.sock"), socket_link_dir.join("ctl.sock"))
            .expect("socket symlink");
        let nested = make_dir(&root, "outer", 0o700);
        let nested_inner = make_dir(&nested, "inner", 0o700);
        let _nested_listener = bind_socket(&nested_inner);
        let error = resolve_with(None, None, xdg_from(&xdg), geteuid().as_raw())
            .expect_err("symlink and nested candidates ignored");
        assert!(error.contains("no live Pikes session found"), "{error}");
        let wrong_owner = geteuid().as_raw().wrapping_add(1);
        let direct = make_dir(&root, "live", 0o700);
        let _direct_listener = bind_socket(&direct);
        let error =
            resolve_with(None, None, xdg_from(&xdg), wrong_owner).expect_err("wrong owner ignored");
        assert!(error.contains("no live Pikes session found"), "{error}");
    }

    #[test]
    fn uncertain_candidate_blocks_unique_selection() {
        let tree = TempTree::new("uncertain");
        let xdg = tree.path().join("xdg");
        let root = xdg.join("pikes");
        fs::create_dir_all(&root).expect("create root");
        let slow = make_dir(&root, "slow", 0o700);
        let _slow = bind_socket(&slow);
        let fast = make_dir(&root, "fast", 0o700);
        let _fast = bind_socket(&fast);
        let error = discover_with_probe(&root, geteuid().as_raw(), |socket, _| {
            if socket.parent() == Some(slow.as_path()) {
                Err(TIMEOUT_ERROR.to_string())
            } else {
                Ok(true)
            }
        })
        .expect_err("uncertain candidate must block selection");
        assert!(error.contains("timed out"), "{error}");
        assert!(error.contains("--runtime-dir DIR"), "{error}");
        let error = discover_with_probe(&root, geteuid().as_raw(), |socket, _| {
            if socket.parent() == Some(slow.as_path()) {
                Err(UNCERTAIN_ERROR.to_string())
            } else {
                Ok(true)
            }
        })
        .expect_err("transient candidate must block selection");
        assert!(error.contains("could not determine"), "{error}");
        // Expired discovery deadline is uncertainty, never absence.
        let socket = slow.join("ctl.sock");
        let expired = Instant::now() - Duration::from_millis(1);
        assert_eq!(
            is_live_socket(&socket, expired).expect_err("expired deadline"),
            TIMEOUT_ERROR
        );
    }

    #[test]
    fn discovery_scan_is_bounded_by_entry_count() {
        let tree = TempTree::new("bounded");
        let xdg = tree.path().join("xdg");
        let root = xdg.join("pikes");
        fs::create_dir_all(&root).expect("create root");
        for index in 0..=MAX_DISCOVERY_ENTRIES {
            fs::write(root.join(format!("entry-{index}")), "x").expect("entry");
        }
        let error = resolve_with(None, None, xdg_from(&xdg), geteuid().as_raw())
            .expect_err("bounded scan rejects overflow");
        assert!(error.contains("more than 64 entries"), "{error}");
    }
}
