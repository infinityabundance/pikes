//! Bounded clipboard/primary-selection recovery court: deterministic real
//! Wayland clients exchange text and binary payloads through forwarded file
//! descriptors across repeated presentation-worker SIGKILLs, source
//! replacement, focus changes and a session-lock transition, with bounded
//! FD/RSS observations and an artifact summary.
//!
//! Ignored in the default suite; run inside the bounded lab with
//! `./lab/run clipboard-court`.

mod common;

use std::fs;
use std::time::{Duration, Instant};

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

#[test]
#[ignore]
fn clipboard_primary_court_recovery_lock_and_bounded_resources() {
    let started = Instant::now();
    let cycles = std::env::var("PIKES_CLIPBOARD_COURT_CYCLES")
        .ok()
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(8)
        .clamp(1, 16);
    let mut sess = SessionProc::launch(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut a = SurfaceClient::connect(&sess.socket_path, true).expect("connect a");
    map_toplevel(&mut a, 1, RED).expect("map a");
    wait_focus(&mut a, 1, "a focus").expect("a focus");
    let mut b = SurfaceClient::connect(&sess.socket_path, true).expect("connect b");

    let mut bytes_transferred = 0usize;
    let mut transfers = 0usize;
    let mut worker_kills = 0usize;
    let mut fd_min = usize::MAX;
    let mut fd_max = 0usize;
    let mut rss_max = 0u64;
    let mut epoch = sess.epoch();

    // Initial clipboard + primary selection established by A.
    a.create_source_label(1).expect("clipboard source");
    a.source_offer_mime(1, TEXT_MIME).expect("offer text");
    a.source_offer_mime(1, BINARY_MIME).expect("offer binary");
    a.create_primary_source_label(1).expect("primary source");
    a.primary_source_offer_mime(1, TEXT_MIME)
        .expect("primary offer");
    let serial = user_key_serial(&sess, &mut a, KEY_A);
    a.set_selection_source(Some(1), serial)
        .expect("clipboard selection");
    let serial = user_key_serial(&sess, &mut a, KEY_A);
    a.set_primary_selection_source(Some(1), serial)
        .expect("primary selection");
    let offer_a = a
        .wait_selection_event(1, T, "a clipboard offer")
        .expect("a clipboard offer")
        .expect("non-null");
    assert_eq!(a.offer_mimes(offer_a), vec![TEXT_MIME, BINARY_MIME]);
    a.wait_primary_selection_event(1, T, "a primary offer")
        .expect("a primary offer")
        .expect("non-null");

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
        let _ = a
            .wait_data_offer(before + 1, T, "cycle offer")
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
        let _ = a
            .wait_primary_offer(before + 1, T, "cycle primary offer")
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

    // Lock transition clears both owners and exposes nothing to the lock
    // client; post-unlock requires a fresh source and user action.
    let mut lock = LockFixtureClient::connect(&sess.lock_socket_path, true).expect("lock client");
    lock.lock_and_commit([0x12, 0x34, 0x56, 0xFF], 320, 240, T)
        .expect("lock");
    lock.wait_locked(T).expect("locked");
    let last_label = 10 + cycles - 1;
    a.wait_source_cancelled(last_label, 1, T, "clipboard cancelled on lock")
        .expect("clipboard cancelled on lock");
    let last_primary = 50 + cycles - 1;
    a.wait_primary_source_cancelled(last_primary, 1, T, "primary cancelled on lock")
        .expect("primary cancelled on lock");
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
    assert_eq!(b.data_selection_events().last().copied().flatten(), None);

    let elapsed_ms = started.elapsed().as_millis();
    let summary = format!(
        "verdict=PASS backend=software-headless client=real-wayland-shm-scope \
         geometry_scope=unmanaged-selection primary_scope=deterministic-transfer \
         cycles={cycles} transfers={transfers} worker_kill_recoveries={worker_kills} \
         epoch={epoch} bytes_transferred={bytes_transferred} fd_min={fd_min} fd_max={fd_max} \
         rss_max_kib={rss_max} elapsed_ms={elapsed_ms} lock_isolation=cleared \
         real_app_clipboard=untested\n"
    );
    write_artifact("clipboard-court", &summary);
    println!("clipboard-court {summary}");
    sess.quit();
}
