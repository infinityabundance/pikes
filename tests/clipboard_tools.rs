//! Real pinned `wl-clipboard` (`wl-copy`/`wl-paste`, including
//! `wl-paste --watch`) regression tests against an isolated Pikes session in
//! the bounded lab container: round-trip, replace, clear/no-hang, worker
//! recovery, data-control allowlist and legacy `wl_data_device` focus path.

mod common;

use std::fs;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use common::SessionProc;
use rustix::process::Signal;

const T: Duration = Duration::from_secs(10);

fn tool_path(name: &str) -> PathBuf {
    for dir in ["/usr/bin", "/bin"] {
        let path = Path::new(dir).join(name);
        if path.exists() {
            return fs::canonicalize(&path).unwrap_or(path);
        }
    }
    panic!("required pinned wl-clipboard tool missing: {name}");
}

fn prepare_env(sess: &SessionProc) {
    let tmp = sess.runtime_dir.join("tmp");
    let home = sess.runtime_dir.join("home");
    let _ = fs::create_dir_all(&tmp);
    let _ = fs::create_dir_all(&home);
    let _ = fs::set_permissions(&tmp, fs::Permissions::from_mode(0o700));
    let _ = fs::set_permissions(&home, fs::Permissions::from_mode(0o700));
}

fn tool_command(sess: &SessionProc, bin: &Path, args: &[&str], timeout: bool) -> Command {
    prepare_env(sess);
    let mut cmd = if timeout {
        let mut cmd = Command::new("timeout");
        cmd.arg("5s").arg(bin);
        cmd
    } else {
        Command::new(bin)
    };
    cmd.args(args)
        .env("WAYLAND_DISPLAY", "wayland-0")
        .env("XDG_RUNTIME_DIR", &sess.runtime_dir)
        .env("HOME", sess.runtime_dir.join("home"))
        .env("TMPDIR", sess.runtime_dir.join("tmp"))
        .env(
            "PATH",
            "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin",
        );
    cmd
}

fn run_copy(sess: &SessionProc, args: &[&str], payload: Option<&str>) -> (Option<i32>, String) {
    let copy = tool_path("wl-copy");
    prepare_env(sess);
    let stderr_path = sess
        .runtime_dir
        .join(format!("wl-copy-stderr-{}", std::process::id()));
    let stderr = fs::File::create(&stderr_path).expect("create wl-copy stderr file");
    let mut child = tool_command(sess, &copy, args, true)
        .stdin(if payload.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::null())
        .stderr(Stdio::from(stderr))
        .spawn()
        .expect("spawn wl-copy");
    if let Some(payload) = payload {
        child
            .stdin
            .take()
            .expect("wl-copy stdin")
            .write_all(payload.as_bytes())
            .expect("write wl-copy stdin");
    }
    let status = child.wait().expect("wait wl-copy");
    let stderr = fs::read_to_string(&stderr_path).unwrap_or_default();
    let _ = fs::remove_file(&stderr_path);
    (status.code(), stderr)
}

fn wl_copy_text(sess: &SessionProc, payload: &str) -> (Option<i32>, String) {
    run_copy(sess, &["--type", "text/plain"], Some(payload))
}

fn wl_paste_output(sess: &SessionProc, args: &[&str]) -> std::process::Output {
    let paste = tool_path("wl-paste");
    tool_command(sess, &paste, args, true)
        .stdin(Stdio::null())
        .output()
        .expect("run wl-paste")
}

fn wl_clear(sess: &SessionProc) -> (Option<i32>, String) {
    run_copy(sess, &["--clear"], None)
}

fn assert_copy_ok(output: &(Option<i32>, String), what: &str) {
    assert_eq!(output.0, Some(0), "{what} failed: stderr={}", output.1);
}

fn assert_paste_ok(output: &std::process::Output, what: &str) {
    assert_eq!(
        output.status.code(),
        Some(0),
        "{what} failed: stderr={}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn assert_paste_empty_no_hang(output: &std::process::Output) {
    assert_ne!(
        output.status.code(),
        Some(124),
        "wl-paste hung on empty/cleared selection"
    );
    assert!(
        output.stdout.is_empty(),
        "cleared selection produced output: {:?}",
        String::from_utf8_lossy(&output.stdout)
    );
}

fn roundtrip_and_clear(sess: &SessionProc, payload: &str) {
    let copy = wl_copy_text(sess, payload);
    assert_copy_ok(&copy, "wl-copy stdin");
    let paste = wl_paste_output(sess, &["--no-newline"]);
    assert_paste_ok(&paste, "wl-paste --no-newline");
    assert_eq!(
        String::from_utf8_lossy(&paste.stdout),
        payload,
        "wl-paste output mismatch"
    );
    let clear = wl_clear(sess);
    assert_copy_ok(&clear, "wl-copy --clear");
    let empty = wl_paste_output(sess, &[]);
    assert_paste_empty_no_hang(&empty);
}

#[test]
fn real_wl_clipboard_data_control_roundtrip_clear_watch_recovery() {
    let wl_copy = tool_path("wl-copy");
    let wl_paste = tool_path("wl-paste");
    let mut sess = SessionProc::launch_with_data_control_allowlist(
        1000,
        3000,
        &[wl_copy.clone(), wl_paste.clone()],
    );
    sess.wait_epoch_running(1, T);

    roundtrip_and_clear(&sess, "pikes-clipboard-oracle");
    roundtrip_and_clear(&sess, "second-transfer");
    assert_ne!(wl_paste, wl_copy);

    // Multiple transfers replace ownership and preserve worker independence.
    let copy = wl_copy_text(&sess, "before-worker-kill");
    assert_copy_ok(&copy, "wl-copy before kill");
    sess.kill_worker(Signal::KILL);
    sess.wait_epoch_running(2, T);
    let paste = wl_paste_output(&sess, &["--no-newline"]);
    assert_paste_ok(&paste, "wl-paste after worker kill");
    assert_eq!(String::from_utf8_lossy(&paste.stdout), "before-worker-kill");
    let clear = wl_clear(&sess);
    assert_copy_ok(&clear, "clear after recovery");

    // wl-paste --watch requires data-control; observe initial nil, two data
    // updates and a final nil clear.
    let log = sess.runtime_dir.join("watch.log");
    let script = sess.runtime_dir.join("watch.sh");
    fs::write(
        &script,
        format!(
            "#!/bin/sh\n{{ printf 'STATE=%s\\n' \"${{CLIPBOARD_STATE:-}}\"; cat; printf '\\nEND\\n'; }} >> '{}'\n",
            log.display()
        ),
    )
    .expect("write watch script");
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).expect("chmod watch script");
    prepare_env(&sess);
    let mut watch = tool_command(
        &sess,
        &wl_paste,
        &[
            "--watch",
            script.to_str().expect("script path"),
            script.to_str().expect("unused"),
        ],
        false,
    )
    .stdin(Stdio::null())
    .stdout(Stdio::null())
    .stderr(Stdio::piped())
    .spawn()
    .expect("spawn wl-paste --watch");
    let deadline = Instant::now() + T;
    loop {
        if fs::read_to_string(&log)
            .ok()
            .is_some_and(|text| text.contains("STATE=nil"))
        {
            break;
        }
        assert!(Instant::now() < deadline, "watch initial nil event missing");
        std::thread::sleep(Duration::from_millis(20));
    }
    let copy = wl_copy_text(&sess, "watch-one");
    assert_copy_ok(&copy, "watch copy one");
    let deadline = Instant::now() + T;
    loop {
        let text = fs::read_to_string(&log).unwrap_or_default();
        if text.contains("STATE=data\nwatch-one\nEND") {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "watch data event one missing; log={:?}",
            fs::read_to_string(&log).unwrap_or_default()
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    let copy = wl_copy_text(&sess, "watch-two");
    assert_copy_ok(&copy, "watch copy two");
    let deadline = Instant::now() + T;
    loop {
        let text = fs::read_to_string(&log).unwrap_or_default();
        if text.contains("STATE=data\nwatch-two\nEND") {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "watch data event two missing; log={:?}",
            fs::read_to_string(&log).unwrap_or_default()
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    let clear = wl_clear(&sess);
    assert_copy_ok(&clear, "watch clear");
    let deadline = Instant::now() + T;
    loop {
        let text = fs::read_to_string(&log).unwrap_or_default();
        if text.matches("STATE=nil").count() >= 2 {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "watch clear nil event missing; log={:?}",
            text
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    let _ = watch.kill();
    let _ = watch.wait();
    let empty = wl_paste_output(&sess, &[]);
    assert_paste_empty_no_hang(&empty);
    assert!(sess.ctl("status").contains("phase=running"));
    sess.quit();
}

#[test]
fn real_wl_clipboard_legacy_focus_path_without_data_control() {
    let mut sess = SessionProc::launch(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    roundtrip_and_clear(&sess, "legacy-focus-oracle");
    roundtrip_and_clear(&sess, "legacy-second");
    // Watch mode requires data-control and fails explicitly, not by hanging.
    let wl_paste = tool_path("wl-paste");
    prepare_env(&sess);
    let script = sess.runtime_dir.join("watch-legacy.sh");
    fs::write(&script, "#!/bin/sh\nexit 0\n").expect("write legacy watch script");
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).expect("chmod");
    let output = tool_command(
        &sess,
        &wl_paste,
        &[
            "--watch",
            script.to_str().expect("script path"),
            script.to_str().expect("unused"),
        ],
        true,
    )
    .stdin(Stdio::null())
    .output()
    .expect("run legacy watch");
    assert_ne!(
        output.status.code(),
        Some(124),
        "legacy watch must fail explicitly, not hang"
    );
    assert!(
        !output.status.success(),
        "wl-paste --watch must require data-control"
    );
    sess.quit();
}

#[allow(dead_code)]
fn kill_child(child: &mut Child) {
    let _ = child.kill();
    let _ = child.wait();
}
