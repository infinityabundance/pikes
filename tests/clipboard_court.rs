//! Bounded clipboard/primary-selection recovery court: deterministic real
//! Wayland clients exchange text and binary payloads through forwarded file
//! descriptors across repeated presentation-worker SIGKILLs, source
//! replacement, focus changes, real pinned `wl-clipboard` (`wl-copy`/
//! `wl-paste`/`--watch`) round-trips and a session-lock transition, with
//! data-control authorization, offer-lifetime/resource bounds, FD/RSS
//! observations and an artifact summary.
//!
//! Ignored in the default suite; run inside the bounded lab with
//! `./lab/run clipboard-court`.

mod common;

use std::fs;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use common::data_control::ControlClient;
use common::surface::SurfaceClient;
use common::{LockFixtureClient, SessionProc};
use rustix::process::Signal;

const T: Duration = Duration::from_secs(10);
const KEY_A: u32 = 30;
const TEXT_MIME: &str = "text/plain;charset=utf-8";
const BINARY_MIME: &str = "image/png";
const RED: [u8; 4] = [0x10, 0x20, 0xE0, 0xFF];
const BLUE: [u8; 4] = [0xE0, 0x20, 0x10, 0xFF];

fn write_artifact(name: &str, summary: &str) {
    if let Some(dir) = std::env::var_os("PIKES_ARTIFACT_DIR") {
        let dir = std::path::PathBuf::from(dir);
        fs::create_dir_all(&dir).expect("create artifact dir");
        let path = dir.join(format!("{name}.txt"));
        fs::write(&path, summary).expect("write clipboard court artifact");
        println!("clipboard-court artifact: {}", path.display());
    }
}

fn ctl_ok(sess: &SessionProc, command: &str) -> String {
    let response = sess.ctl(command);
    assert!(response.starts_with("ok"), "ctl {command:?}: {response}");
    response
}

fn map_toplevel(client: &mut SurfaceClient, label: usize, color: [u8; 4]) -> Result<(), String> {
    client.create_toplevel(label, "pikes.clipboard.court")?;
    client.commit_empty(label)?;
    client.wait_configure(label, 1, T)?;
    client.ack_latest_configure(label)?;
    client.commit_solid(label, color, 100, 80)
}

fn wait_focus(client: &mut SurfaceClient, label: usize, what: &str) -> Result<(), String> {
    let id = client.surface_id(label)?;
    client.wait_until(
        |state| state.keyboard_enters.last().copied() == Some(id),
        T,
        what,
    )
}

fn user_key_serial(sess: &SessionProc, client: &mut SurfaceClient, key: u32) -> u32 {
    let before = client.keyboard_keys().len();
    ctl_ok(sess, &format!("synthetic-key {key} pressed"));
    client
        .wait_until(
            |state| {
                state.keyboard_keys.len() > before
                    && state
                        .keyboard_keys
                        .last()
                        .is_some_and(|(_, k, pressed)| *k == key && *pressed)
            },
            T,
            "keyboard press",
        )
        .expect("key press");
    let serial = client
        .keyboard_keys()
        .last()
        .map(|(serial, _, _)| *serial)
        .expect("key serial");
    ctl_ok(sess, &format!("synthetic-key {key} released"));
    client
        .wait_until(
            |state| {
                state.keyboard_keys.len() > before + 1
                    && state
                        .keyboard_keys
                        .last()
                        .is_some_and(|(_, k, pressed)| *k == key && !*pressed)
            },
            T,
            "keyboard release",
        )
        .expect("key release");
    serial
}

fn receive_from_source(
    receiver: &mut SurfaceClient,
    source: &mut SurfaceClient,
    offer_id: u32,
    mime_type: &str,
    source_label: usize,
) -> Result<Vec<u8>, String> {
    let expected = source.source_sends(source_label).len() + 1;
    let read_fd = receiver.begin_receive_offer(offer_id, mime_type)?;
    source.wait_source_send(source_label, expected, T, "source send")?;
    receiver.read_received(read_fd, T)
}

fn receive_primary_from_source(
    receiver: &mut SurfaceClient,
    source: &mut SurfaceClient,
    offer_id: u32,
    mime_type: &str,
    source_label: usize,
) -> Result<Vec<u8>, String> {
    let expected = source.primary_source_sends(source_label).len() + 1;
    let read_fd = receiver.begin_receive_primary_offer(offer_id, mime_type)?;
    source.wait_primary_source_send(source_label, expected, T, "primary source send")?;
    receiver.read_received(read_fd, T)
}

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
    for name in ["tmp", "home"] {
        let path = sess.runtime_dir.join(name);
        let _ = fs::create_dir_all(&path);
        let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o700));
    }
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
    let stderr_path = sess
        .runtime_dir
        .join(format!("cot-copy-stderr-{}", std::process::id()));
    let stderr = fs::File::create(&stderr_path).expect("create wl-copy stderr");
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

fn copy_ok(sess: &SessionProc, payload: &str) {
    let (code, stderr) = run_copy(sess, &["--type", "text/plain"], Some(payload));
    assert_eq!(code, Some(0), "wl-copy failed: {stderr}");
}

fn clear_ok(sess: &SessionProc) {
    let (code, stderr) = run_copy(sess, &["--clear"], None);
    assert_eq!(code, Some(0), "wl-copy --clear failed: {stderr}");
}

fn paste_output(sess: &SessionProc, args: &[&str]) -> std::process::Output {
    let paste = tool_path("wl-paste");
    tool_command(sess, &paste, args, true)
        .stdin(Stdio::null())
        .output()
        .expect("run wl-paste")
}

fn paste_ok(sess: &SessionProc, payload: &str) {
    let output = paste_output(sess, &["--no-newline"]);
    assert_eq!(
        output.status.code(),
        Some(0),
        "wl-paste failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&output.stdout), payload);
}

fn paste_empty_no_hang(sess: &SessionProc) {
    let output = paste_output(sess, &[]);
    assert_ne!(output.status.code(), Some(124), "wl-paste hung on empty");
    assert!(output.stdout.is_empty(), "empty selection produced output");
}

fn wl_clipboard_roundtrip_clear(sess: &SessionProc, payload: &str) {
    copy_ok(sess, payload);
    paste_ok(sess, payload);
    clear_ok(sess);
    paste_empty_no_hang(sess);
    clear_ok(sess);
}

fn run_watch(sess: &SessionProc, marker: &str) {
    let wl_paste = tool_path("wl-paste");
    let log = sess.runtime_dir.join(format!("watch-{marker}.log"));
    let script = sess.runtime_dir.join(format!("watch-{marker}.sh"));
    fs::write(
        &script,
        format!(
            "#!/bin/sh\n{{ printf 'STATE=%s\\n' \"${{CLIPBOARD_STATE:-}}\"; cat; printf '\\nEND\\n'; }} >> '{}'\n",
            log.display()
        ),
    )
    .expect("write watch script");
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).expect("chmod watch");
    prepare_env(sess);
    let mut watch = tool_command(
        sess,
        &wl_paste,
        &[
            "--watch",
            script.to_str().expect("script"),
            script.to_str().expect("script"),
        ],
        false,
    )
    .stdin(Stdio::null())
    .stdout(Stdio::null())
    .stderr(Stdio::null())
    .spawn()
    .expect("spawn watch");
    let wait_log = |needle: &str, what: &str| {
        let deadline = Instant::now() + T;
        loop {
            let text = fs::read_to_string(&log).unwrap_or_default();
            if text.contains(needle) {
                return;
            }
            assert!(Instant::now() < deadline, "watch missing {what}");
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    wait_log("STATE=nil", "initial nil");
    copy_ok(sess, "watch-court-one");
    wait_log("STATE=data\nwatch-court-one\nEND", "data one");
    copy_ok(sess, "watch-court-two");
    wait_log("STATE=data\nwatch-court-two\nEND", "data two");
    clear_ok(sess);
    let deadline = Instant::now() + T;
    loop {
        let text = fs::read_to_string(&log).unwrap_or_default();
        if text.matches("STATE=nil").count() >= 2 {
            break;
        }
        assert!(Instant::now() < deadline, "watch missing clear nil");
        std::thread::sleep(Duration::from_millis(20));
    }
    let _ = watch.kill();
    let _ = watch.wait();
    clear_ok(sess);
}

fn receive_legacy_to_tool(
    sess: &SessionProc,
    source: &mut SurfaceClient,
    offer: u32,
    mime: &str,
    payload: &str,
    source_label: usize,
) {
    let sends = source.source_sends(source_label).len();
    let paste = tool_path("wl-paste");
    let child = tool_command(sess, &paste, &["--no-newline"], true)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn wl-paste for legacy source");
    let deadline = Instant::now() + T;
    while source.source_sends(source_label).len() <= sends && Instant::now() < deadline {
        source.pump(Duration::from_millis(5)).expect("pump source");
    }
    assert!(
        source.source_sends(source_label).len() > sends,
        "source never sent to wl-paste"
    );
    let output = child.wait_with_output().expect("wait wl-paste");
    assert_eq!(
        output.status.code(),
        Some(0),
        "wl-paste legacy source failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&output.stdout), payload);
    assert!(source.offer_mimes(offer).iter().any(|m| m == mime));
    clear_ok(sess);
}

fn hostile_offer_bounds(
    sess: &mut SessionProc,
    client: &mut SurfaceClient,
) -> (usize, usize, usize) {
    let fd_start = sess.fd_count();
    let rss_start = sess.rss_kib();
    let mut offers = Vec::new();
    let mut cleared = 0usize;
    let mut suppressed = 0usize;
    for cycle in 0..140usize {
        let label = 200 + cycle;
        client.create_source_label(label).expect("hostile source");
        client
            .source_offer_mime(label, TEXT_MIME)
            .expect("hostile mime");
        client.set_source_payload(label, TEXT_MIME, format!("hostile-{cycle}").as_bytes());
        let serial = user_key_serial(sess, client, KEY_A);
        let before = client.data_selection_events().len();
        client
            .set_selection_source(Some(label), serial)
            .expect("hostile selection");
        let deadline = Instant::now() + Duration::from_millis(40);
        while Instant::now() < deadline && client.data_selection_events().len() == before {
            client.pump(Duration::from_millis(5)).expect("pump hostile");
        }
        if client.data_selection_events().len() > before {
            match client.data_selection_events().last().copied().flatten() {
                Some(offer) => offers.push(offer),
                None => cleared += 1,
            }
        } else {
            suppressed += 1;
        }
        assert!(
            sess.fd_count() <= fd_start + 4,
            "authority FD growth while offers capped"
        );
        assert!(
            sess.rss_kib() <= rss_start + 2048,
            "authority RSS growth while offers capped"
        );
    }
    assert_eq!(offers.len(), 128, "per-connection offer cap");
    assert_eq!(
        cleared, 1,
        "over-cap transition clears stale selection with explicit NULL"
    );
    assert_eq!(suppressed, 11, "further over-cap changes stay silenced");
    assert_eq!(
        client.data_selection_events().last().copied().flatten(),
        None
    );
    let old = offers[0];
    let resume_before = client.data_selection_events().len();
    client.destroy_offer(old);
    client.destroy_offer(old);
    client
        .wait_data_offer(resume_before + 1, T, "offer resumes")
        .expect("offer resumes after client destroy");
    let offer = *client
        .data_selection_events()
        .iter()
        .rev()
        .flatten()
        .next()
        .expect("resumed offer");
    assert_eq!(
        client
            .receive_offer(offer, TEXT_MIME, T)
            .expect("resumed payload"),
        b"hostile-139"
    );
    assert!(client.protocol_error().is_none());
    (offers.len(), cleared, suppressed)
}

#[test]
#[ignore]
fn clipboard_primary_court_recovery_lock_and_bounded_resources() {
    let started = Instant::now();
    let cycles = std::env::var("PIKES_CLIPBOARD_COURT_CYCLES")
        .ok()
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(8)
        .clamp(1, 16);
    let wl_copy = tool_path("wl-copy");
    let wl_paste = tool_path("wl-paste");
    let version_output = Command::new(&wl_copy)
        .arg("--version")
        .output()
        .expect("wl-copy --version");
    let version_line = String::from_utf8_lossy(&version_output.stdout)
        .lines()
        .next()
        .unwrap_or("wl-clipboard")
        .replace(' ', "_");
    let mut sess =
        SessionProc::launch_with_data_control_allowlist(1000, 3000, &[wl_copy, wl_paste]);
    sess.wait_epoch_running(1, T);
    let mut a = SurfaceClient::connect(&sess.socket_path, true).expect("connect a");
    map_toplevel(&mut a, 1, RED).expect("map a");
    wait_focus(&mut a, 1, "a focus").expect("a focus");
    a.wait_until(
        |state| {
            !state.data_selections.is_empty()
                && state.data_selections.last().is_some_and(Option::is_none)
                && !state.primary_selections.is_empty()
                && state.primary_selections.last().is_some_and(Option::is_none)
        },
        T,
        "initial empty selection notifications",
    )
    .expect("empty selection state");

    // Unauthorized deterministic client (test binary is not in the allowlist)
    // does not see data-control globals (per-client visibility), cannot bind or
    // read state, and ordinary clients are unaffected.
    let mut denied = ControlClient::connect(&sess.socket_path).expect("denied control");
    assert!(!denied.has_wlr() && !denied.has_ext());
    assert!(!denied
        .global_list()
        .iter()
        .any(|name| name.contains("data_control")));
    denied.pump(Duration::from_millis(40)).expect("pump denied");
    assert!(denied.selection_events().is_empty());
    assert!(denied.primary_selection_events().is_empty());
    assert!(denied.create_source(false, 1).is_err());
    assert!(denied.set_selection(false, Some(1)).is_err());
    denied
        .pump(Duration::from_millis(40))
        .expect("pump denied 2");
    assert!(denied.selection_events().is_empty());
    assert!(denied.protocol_error().is_none());

    // Authorized real wl-copy/wl-paste data-control round-trip, clear/no-hang,
    // watcher and worker-recovery ownership preservation.
    wl_clipboard_roundtrip_clear(&sess, "pikes-clipboard-oracle");
    copy_ok(&sess, "real-before-worker-kill");
    let mut epoch = sess.epoch();
    sess.kill_worker(Signal::KILL);
    epoch += 1;
    sess.wait_epoch_running(epoch, T);
    paste_ok(&sess, "real-before-worker-kill");
    clear_ok(&sess);
    run_watch(&sess, "court");
    // Real wl-copy source -> deterministic focused legacy receiver.
    copy_ok(&sess, "real-source-to-legacy");
    let before = a.data_selection_events().len();
    let offer = a
        .wait_data_offer(before + 1, T, "legacy offer from wl-copy")
        .expect("legacy offer from wl-copy");
    let fd = a
        .begin_receive_offer(offer, "text/plain")
        .expect("legacy receive from wl-copy");
    let data = a.read_received(fd, T).expect("payload from wl-copy");
    assert_eq!(data, b"real-source-to-legacy");
    clear_ok(&sess);

    let mut b = SurfaceClient::connect(&sess.socket_path, true).expect("connect b");
    let mut transfers = 0usize;
    let mut worker_kills = 1usize;
    let mut bytes_transferred = 0usize;
    let mut fd_min = usize::MAX;
    let mut fd_max = 0usize;
    let mut rss_max = 0u64;
    rss_max = rss_max.max(sess.rss_kib());
    let mut last_b_offer = 0u32;
    let mut last_source = 0usize;
    let mut last_primary = 0usize;

    // Initial deterministic clipboard + primary ownership from A; real
    // wl-paste consumes deterministic legacy source through data-control.
    a.create_source_label(1).expect("clipboard source");
    a.source_offer_mime(1, TEXT_MIME).expect("offer text");
    a.source_offer_mime(1, BINARY_MIME).expect("offer binary");
    a.set_source_payload(1, TEXT_MIME, b"deterministic-to-real-paste");
    a.create_primary_source_label(1).expect("primary source");
    a.primary_source_offer_mime(1, TEXT_MIME)
        .expect("primary offer");
    a.set_primary_source_payload(1, TEXT_MIME, b"primary-deterministic");
    let serial = user_key_serial(&sess, &mut a, KEY_A);
    let before_data = a.data_selection_events().len();
    a.set_selection_source(Some(1), serial)
        .expect("clipboard selection");
    let serial = user_key_serial(&sess, &mut a, KEY_A);
    let before_primary = a.primary_selection_events().len();
    a.set_primary_selection_source(Some(1), serial)
        .expect("primary selection");
    let offer_a = a
        .wait_data_offer(before_data + 1, T, "a clipboard offer")
        .expect("a clipboard offer");
    assert_eq!(a.offer_mimes(offer_a), vec![TEXT_MIME, BINARY_MIME]);
    a.wait_primary_offer(before_primary + 1, T, "a primary offer")
        .expect("a primary offer");
    receive_legacy_to_tool(
        &sess,
        &mut a,
        offer_a,
        TEXT_MIME,
        "deterministic-to-real-paste",
        1,
    );
    // Re-establish A ownership after the tool's clear with a fresh source.
    a.create_source_label(2).expect("re-established source");
    a.source_offer_mime(2, TEXT_MIME)
        .expect("re-established text");
    a.source_offer_mime(2, BINARY_MIME)
        .expect("re-established binary");
    a.set_source_payload(2, TEXT_MIME, b"cycle-zero");
    a.set_source_payload(2, BINARY_MIME, b"\x00\x01\x02\x03");
    let serial = user_key_serial(&sess, &mut a, KEY_A);
    let before_data = a.data_selection_events().len();
    a.set_selection_source(Some(2), serial)
        .expect("re-establish clipboard");
    a.wait_data_offer(before_data + 1, T, "re-established offer")
        .expect("re-established offer");
    let serial = user_key_serial(&sess, &mut a, KEY_A);
    let before_primary = a.primary_selection_events().len();
    a.set_primary_selection_source(Some(1), serial)
        .expect("re-establish primary");
    a.wait_primary_offer(before_primary + 1, T, "re-established primary")
        .expect("re-established primary");
    let primary_text = a.primary_selection_events().last().copied().flatten();

    for cycle in 0..cycles {
        let text = format!("cycle-{cycle}-clipboard");
        let binary: Vec<u8> = (0..64u8)
            .map(|index| index.wrapping_mul(3).wrapping_add(cycle as u8))
            .collect();
        let source_label = 10 + cycle;
        // A focused: replace clipboard source with fresh payload.
        map_toplevel(&mut a, 10 + cycle, RED).expect("map a cycle");
        wait_focus(&mut a, 10 + cycle, "a cycle focus").expect("a cycle focus");
        a.create_source_label(source_label).expect("cycle source");
        a.source_offer_mime(source_label, TEXT_MIME)
            .expect("cycle text offer");
        a.source_offer_mime(source_label, BINARY_MIME)
            .expect("cycle binary offer");
        a.set_source_payload(source_label, TEXT_MIME, text.as_bytes());
        a.set_source_payload(source_label, BINARY_MIME, &binary);
        let serial = user_key_serial(&sess, &mut a, KEY_A);
        let before = a.data_selection_events().len();
        a.set_selection_source(Some(source_label), serial)
            .expect("cycle selection");
        if cycle > 0 {
            a.wait_source_cancelled(source_label - 1, 1, T, "previous source cancelled")
                .expect("previous source cancelled");
        }
        a.wait_data_offer(before + 1, T, "cycle offer")
            .expect("cycle offer");
        let primary_label = 50 + cycle;
        a.create_primary_source_label(primary_label)
            .expect("cycle primary source");
        a.primary_source_offer_mime(primary_label, TEXT_MIME)
            .expect("cycle primary offer");
        let primary_bytes = format!("primary-cycle-{cycle}");
        a.set_primary_source_payload(primary_label, TEXT_MIME, primary_bytes.as_bytes());
        let serial = user_key_serial(&sess, &mut a, KEY_A);
        let before = a.primary_selection_events().len();
        a.set_primary_selection_source(Some(primary_label), serial)
            .expect("cycle primary selection");
        a.wait_primary_offer(before + 1, T, "cycle primary offer")
            .expect("cycle primary offer");

        // B focused: receives offers and both payload mime types.
        let b_events = b.data_selection_events().len();
        let b_primary_events = b.primary_selection_events().len();
        map_toplevel(&mut b, 10 + cycle, BLUE).expect("map b cycle");
        wait_focus(&mut b, 10 + cycle, "b cycle focus").expect("b cycle focus");
        let b_offer = b
            .wait_data_offer(b_events + 1, T, "b cycle offer")
            .expect("b cycle offer");
        let b_primary = b
            .wait_primary_offer(b_primary_events + 1, T, "b cycle primary offer")
            .expect("b cycle primary offer");
        assert_eq!(
            receive_from_source(&mut b, &mut a, b_offer, TEXT_MIME, source_label)
                .expect("text transfer"),
            text.as_bytes()
        );
        assert_eq!(
            receive_from_source(&mut b, &mut a, b_offer, BINARY_MIME, source_label)
                .expect("binary transfer"),
            binary
        );
        assert_eq!(
            receive_primary_from_source(&mut b, &mut a, b_primary, TEXT_MIME, primary_label)
                .expect("primary transfer"),
            primary_bytes.as_bytes()
        );
        transfers += 3;
        bytes_transferred += text.len() + binary.len() + primary_bytes.len();
        last_b_offer = b_offer;
        last_source = source_label;
        last_primary = primary_label;

        // Worker SIGKILL during the cycle: authority-owned selection survives.
        let pid = sess.worker_pid();
        sess.kill_worker(Signal::KILL);
        epoch += 1;
        sess.wait_epoch_running(epoch, T);
        assert_ne!(sess.worker_pid(), pid);
        worker_kills += 1;
        assert_eq!(
            receive_from_source(&mut b, &mut a, b_offer, TEXT_MIME, source_label)
                .expect("post-kill transfer"),
            text.as_bytes()
        );
        transfers += 1;
        bytes_transferred += text.len();
        let fd = sess.fd_count();
        fd_min = fd_min.min(fd);
        fd_max = fd_max.max(fd);
        rss_max = rss_max.max(sess.rss_kib());
        assert!(a.protocol_error().is_none());
        assert!(b.protocol_error().is_none());
    }
    let _ = primary_text;
    let _ = last_primary;

    // In-flight transfer lock boundary: the receiver pipe fd was forwarded
    // before lock; locking cancels ownership/offers but cannot revoke the
    // already-transferred descriptor data flow.
    let inflight = format!("inflight-lock-{cycles}");
    a.set_source_payload(last_source, TEXT_MIME, inflight.as_bytes());
    let fd = b
        .begin_receive_offer(last_b_offer, TEXT_MIME)
        .expect("begin in-flight receive");
    let sends = a.source_sends(last_source).len();
    a.wait_source_send(last_source, sends + 1, T, "in-flight source send")
        .expect("in-flight source send");
    let b_events_before_lock = b.data_selection_events().len();
    let mut lock = LockFixtureClient::connect(&sess.lock_socket_path, true).expect("lock client");
    lock.lock_and_commit([0x12, 0x34, 0x56, 0xFF], 320, 240, T)
        .expect("lock");
    lock.wait_locked(T).expect("locked");
    a.wait_source_cancelled(last_source, 1, T, "clipboard cancelled on lock")
        .expect("clipboard cancelled on lock");
    a.wait_primary_source_cancelled(last_primary, 1, T, "primary cancelled on lock")
        .expect("primary cancelled on lock");
    assert_eq!(
        b.wait_selection_event(b_events_before_lock + 1, T, "b none on lock")
            .expect("b none on lock"),
        None
    );
    assert_eq!(
        b.read_received(fd, T)
            .expect("in-flight payload after lock"),
        inflight.as_bytes()
    );
    assert!(b
        .receive_offer(last_b_offer, TEXT_MIME, T)
        .expect("stale offer closed")
        .is_empty());
    assert!(lock.data_selection_events().iter().all(Option::is_none));
    lock.unlock_and_destroy().expect("unlock");
    sess.wait_status(
        |s| {
            s.get("lock_phase").is_some_and(|v| v == "unlocked")
                && s.get("locked").is_some_and(|v| v == "0")
        },
        T,
        "unlocked",
    );
    b.pump(Duration::from_millis(50)).expect("pump unlock");
    assert!(b
        .data_selection_events()
        .last()
        .is_none_or(|event| event.is_none()));
    let fd = sess.fd_count();
    fd_min = fd_min.min(fd);
    fd_max = fd_max.max(fd);
    rss_max = rss_max.max(sess.rss_kib());
    assert!(a.protocol_error().is_none());
    assert!(b.protocol_error().is_none());
    assert!(denied.protocol_error().is_none());
    sess.quit();

    // Legacy focus path without data-control configuration: real tools use
    // wl_data_device + keyboard focus-enter clipboard grants; data-control
    // globals are omitted; fresh sessions isolate state; hostile offer
    // hoarding stays bounded and late destroy is safe.
    let mut legacy = SessionProc::launch(1000, 3000, None);
    legacy.wait_epoch_running(1, T);
    let control = ControlClient::connect(&legacy.socket_path).expect("legacy control");
    assert!(!control.has_wlr() && !control.has_ext());
    assert!(!control
        .global_list()
        .iter()
        .any(|name| name.contains("data_control")));
    wl_clipboard_roundtrip_clear(&legacy, "legacy-wl-clipboard-oracle");
    let watch_script = legacy.runtime_dir.join("legacy-watch.sh");
    fs::write(&watch_script, "#!/bin/sh\nexit 0\n").expect("write legacy watch");
    fs::set_permissions(&watch_script, fs::Permissions::from_mode(0o755)).expect("chmod");
    prepare_env(&legacy);
    let watch_out = tool_command(
        &legacy,
        &tool_path("wl-paste"),
        &[
            "--watch",
            watch_script.to_str().expect("watch script"),
            watch_script.to_str().expect("watch script"),
        ],
        true,
    )
    .stdin(Stdio::null())
    .output()
    .expect("legacy watch run");
    assert_ne!(watch_out.status.code(), Some(124));
    assert!(!watch_out.status.success());
    let mut fresh = SurfaceClient::connect(&legacy.socket_path, true).expect("fresh client");
    map_toplevel(&mut fresh, 1, RED).expect("map fresh");
    wait_focus(&mut fresh, 1, "fresh focus").expect("fresh focus");
    fresh
        .wait_until(
            |state| {
                !state.data_selections.is_empty()
                    && state.data_selections.last().is_some_and(Option::is_none)
                    && !state.primary_selections.is_empty()
            },
            T,
            "fresh empty selection",
        )
        .expect("fresh empty selection");
    fresh.pump(Duration::from_millis(30)).expect("pump fresh");
    assert!(fresh.data_selection_events().iter().all(Option::is_none));
    assert!(fresh.primary_selection_events().iter().all(Option::is_none));
    let (offer_cap, over_cap_cleared, over_cap_suppressed) =
        hostile_offer_bounds(&mut legacy, &mut fresh);
    fd_min = fd_min.min(legacy.fd_count());
    fd_max = fd_max.max(legacy.fd_count());
    rss_max = rss_max.max(legacy.rss_kib());
    legacy.quit();

    let elapsed_ms = started.elapsed().as_millis();
    let summary = format!(
        "verdict=PASS backend=software-headless client=real-wayland-shm-scope+real-wl-clipboard \
         geometry_scope=unmanaged-selection primary_scope=deterministic-transfer+wl-clipboard \
         cycles={cycles} transfers={transfers} worker_kill_recoveries={worker_kills} \
         epoch={epoch} bytes_transferred={bytes_transferred} fd_min={fd_min} fd_max={fd_max} \
         rss_max_kib={rss_max} elapsed_ms={elapsed_ms} lock_isolation=cleared \
         lock_inflight_fd_boundary=yes wl_clipboard_version={version_line} \
         wl_clipboard_roundtrip=ok wl_clipboard_clear_no_hang=ok wl_clipboard_watch=ok \
         wl_clipboard_legacy_focus=ok data_control_protocols=wlr_v2+ext_v1 \
         data_control_authorized=yes data_control_per_client_visibility=yes \
         data_control_unauthorized_rejected=yes \
         empty_selection_state=yes legacy_focus_enter=yes offer_cap={offer_cap} \
         offer_over_cap_cleared={over_cap_cleared} \
         offer_over_cap_suppressed={over_cap_suppressed} \
         offer_late_destroy_safe=yes offer_resumed=yes \
         fresh_session_isolated=yes real_app_clipboard=wl-copy+wl-paste+watch_court\n"
    );
    write_artifact("clipboard-court", &summary);
    println!("clipboard-court {summary}");
}
