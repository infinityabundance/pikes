//! Bounded structured diagnostic journal court.
//!
//! Scope: headless software session authority inside the bounded lab. The
//! journal is observational metadata only: no diagnostic/model process, no
//! model proposals, no network and no disk sink are exercised here.

mod common;

use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::time::{Duration, Instant};

use common::{FixtureClient, SessionProc};
use pikes::core::journal::{JournalKind, OutputFailureStage, SpawnRefuseReason, JOURNAL_CAPACITY};
use rustix::process::Signal;

const T: Duration = Duration::from_secs(10);
const BOUND: Duration = Duration::from_secs(2);
const MAX_JOURNAL_RESPONSE_BYTES: usize = 16 * 1024;
const KEY_DISTINCT: u32 = 917;
const BUTTON_DISTINCT: u32 = 60013;

#[derive(Clone, Debug)]
struct JournalRecord {
    seq: u64,
    gen: u64,
    epoch: u64,
    kind: String,
    a: u64,
    b: u64,
    c: u64,
    d: u64,
}

#[derive(Clone, Debug)]
struct JournalView {
    header: BTreeMap<String, String>,
    records: Vec<JournalRecord>,
    raw: String,
}

impl JournalView {
    fn u64(&self, key: &str) -> u64 {
        self.header
            .get(key)
            .unwrap_or_else(|| panic!("missing journal header {key}: {}", self.raw))
            .parse()
            .unwrap_or_else(|_| panic!("non-numeric journal header {key}"))
    }

    fn kinds(&self) -> BTreeSet<&str> {
        self.records.iter().map(|r| r.kind.as_str()).collect()
    }

    fn of_kind<'a>(&'a self, kind: &'a str) -> Vec<&'a JournalRecord> {
        self.records.iter().filter(|r| r.kind == kind).collect()
    }
}

fn parse_journal(response: &str) -> JournalView {
    assert!(
        response.len() <= MAX_JOURNAL_RESPONSE_BYTES,
        "journal response exceeded bound: {} bytes",
        response.len()
    );
    assert!(response.is_ascii(), "journal response must be ASCII");
    assert!(response.starts_with("ok\n"), "journal response: {response}");
    assert!(
        response.ends_with("end\n"),
        "journal response missing end: {response}"
    );
    let allowed = JournalKind::ALL
        .iter()
        .map(|k| k.label())
        .collect::<BTreeSet<_>>();
    let mut header = BTreeMap::new();
    let mut records = Vec::new();
    for line in response.lines() {
        if line == "ok" || line == "end" || line.is_empty() {
            continue;
        }
        if let Some(rest) = line.strip_prefix("record ") {
            let mut fields = BTreeMap::new();
            for token in rest.split_whitespace() {
                let (key, value) = token
                    .split_once('=')
                    .unwrap_or_else(|| panic!("malformed journal record token {token:?}"));
                assert!(
                    fields.insert(key, value).is_none(),
                    "duplicate journal record field {key}"
                );
            }
            let expected = ["a", "b", "c", "d", "epoch", "gen", "kind", "seq"];
            assert_eq!(
                fields.keys().copied().collect::<Vec<_>>(),
                expected,
                "journal record schema is closed"
            );
            let kind = fields["kind"].to_string();
            assert!(
                allowed.contains(kind.as_str()),
                "journal record kind not in closed enum: {kind}"
            );
            let parse = |key: &str| -> u64 {
                fields[key]
                    .parse()
                    .unwrap_or_else(|_| panic!("non-numeric journal field {key}={}", fields[key]))
            };
            records.push(JournalRecord {
                seq: parse("seq"),
                gen: parse("gen"),
                epoch: parse("epoch"),
                kind,
                a: parse("a"),
                b: parse("b"),
                c: parse("c"),
                d: parse("d"),
            });
        } else {
            let (key, value) = line
                .split_once('=')
                .unwrap_or_else(|| panic!("malformed journal header line {line:?}"));
            assert!(
                header.insert(key.to_string(), value.to_string()).is_none(),
                "duplicate journal header {key}"
            );
            assert!(
                value.bytes().all(|b| b.is_ascii_digit()),
                "journal header {key} must be numeric, got {value:?}"
            );
        }
    }
    let view = JournalView {
        header,
        records,
        raw: response.to_string(),
    };
    assert_eq!(
        view.u64("journal_returned"),
        view.records.len() as u64,
        "journal_returned matches records"
    );
    assert_eq!(view.u64("journal_capacity"), JOURNAL_CAPACITY as u64);
    assert!(view.u64("journal_stored") <= JOURNAL_CAPACITY as u64);
    assert!(view.u64("journal_dropped") <= view.u64("journal_total"));
    assert_eq!(
        view.u64("journal_stored") + view.u64("journal_dropped"),
        view.u64("journal_total"),
        "stored + dropped must equal total recorded"
    );
    view
}

fn journal(sess: &SessionProc) -> JournalView {
    let response = sess.ctl("journal");
    parse_journal(&response)
}

fn connect_seat(sess: &SessionProc) -> FixtureClient {
    let mut client =
        FixtureClient::connect_with_seat(&sess.socket_path, 5).expect("connect with wl_seat");
    client.wait_seat_capabilities(T).expect("seat capabilities");
    client.wait_keymap_count(1, T).expect("keymap event");
    client
}

fn timed_ctl(sess: &SessionProc, command: &str) -> Duration {
    let started = Instant::now();
    let response = sess.ctl(command);
    let elapsed = started.elapsed();
    assert!(
        response.starts_with("ok"),
        "ctl {command:?} failed: {response}"
    );
    assert!(
        elapsed < BOUND,
        "ctl {command:?} took {elapsed:?} (bound {BOUND:?})"
    );
    elapsed
}

#[test]
fn journal_ring_bounds_redaction_and_snapshot_shape() {
    let mut sess = SessionProc::launch(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut client = connect_seat(&sess);
    client.wait_repeat_info(T).expect("repeat_info");
    client.commit_frame(1, T).expect("commit frame 1");
    sess.wait_output(1, 1, T);
    client.wait_keyboard_enter_count(1, T).expect("enter");

    assert!(timed_ctl(&sess, "synthetic-pointer-move 10 10") < BOUND);
    client
        .wait_pointer_enter_count(1, T)
        .expect("pointer enter");
    assert!(timed_ctl(&sess, &format!("synthetic-key {KEY_DISTINCT} pressed")) < BOUND);
    client.wait_key_count(1, T).expect("key press");
    assert!(
        timed_ctl(
            &sess,
            &format!("synthetic-pointer-button {BUTTON_DISTINCT} pressed")
        ) < BOUND
    );
    client
        .wait_pointer_button_count(1, T)
        .expect("button press");
    assert!(timed_ctl(&sess, "synthetic-pointer-move 1337 1663") < BOUND);
    // The out-of-range keycode is rejected by the control hook.
    assert!(sess.ctl("synthetic-key 999999 pressed").starts_with("err"));
    assert!(sess.ctl("journal extra").starts_with("err"));
    assert!(sess.ctl("journal-overflow").starts_with("err"));

    let view = journal(&sess);
    assert_eq!(view.u64("journal_capacity"), 128);
    assert!(view.u64("journal_total") > 0);
    assert!(view.u64("journal_stored") <= 128);
    assert!(view.records.len() <= 64);
    assert!(
        view.records.len() <= view.u64("journal_stored") as usize,
        "returned records bounded by stored"
    );
    // Sequence is strictly increasing and generations never go backwards.
    for pair in view.records.windows(2) {
        assert!(pair[1].seq > pair[0].seq, "journal sequence order");
        assert!(
            pair[1].gen >= pair[0].gen,
            "journal state generation is non-decreasing"
        );
    }
    if let Some(first) = view.records.first() {
        assert_eq!(first.seq, view.u64("journal_oldest_seq"));
    }
    if let Some(last) = view.records.last() {
        assert_eq!(last.seq, view.u64("journal_newest_seq"));
    }
    let kinds = view.kinds();
    for required in [
        "client_connected",
        "worker_spawned",
        "worker_ready",
        "restoration_started",
        "restoration_completed",
        "seat_lifecycle",
        "input_focus_changed",
        "input_injection",
        "input_rejected",
    ] {
        assert!(
            kinds.contains(required),
            "expected journal kind {required}, got {kinds:?}"
        );
    }

    // Redaction: client title/app-id strings, synthetic keycodes/buttons and
    // pointer coordinates must never appear in the journal response.
    for forbidden in [
        "pikes-fixture",
        "pikes.fixture",
        "pikes-seat0",
        "917",
        "60013",
        "1337",
        "1663",
        "999999",
    ] {
        assert!(
            !view.raw.contains(forbidden),
            "journal leaked {forbidden:?}: {}",
            view.raw
        );
    }
    // Input records carry only closed kind/outcome codes and counts.
    for record in view.records.iter().filter(|r| {
        matches!(
            r.kind.as_str(),
            "input_injection" | "input_rejected" | "input_focus_changed" | "seat_lifecycle"
        )
    }) {
        for value in [record.a, record.b, record.c, record.d] {
            assert_ne!(value, u64::from(KEY_DISTINCT));
            assert_ne!(value, u64::from(BUTTON_DISTINCT));
            assert_ne!(value, 1337);
            assert_ne!(value, 1663);
            assert_ne!(value, 999999);
        }
    }
    for record in view.of_kind("input_injection") {
        assert!(record.a >= 1 && record.a <= 5, "closed command kind code");
        assert!(record.b >= 1 && record.b <= 7, "closed outcome code");
        assert_eq!((record.c, record.d), (0, 0));
    }
    for record in view.of_kind("seat_lifecycle") {
        assert!(record.a >= 1 && record.a <= 8, "closed seat event code");
    }
    sess.quit();
}

#[test]
fn journal_records_recovery_events_and_stays_bounded() {
    let mut sess = SessionProc::launch(1500, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut client = FixtureClient::connect(&sess.socket_path).expect("client");
    client.commit_frame(1, T).expect("frame 1");
    sess.wait_output(1, 1, T);

    // 1. Duplicate completion fault -> duplicate_ignored journal record.
    let e0 = sess.epoch();
    sess.arm_fault("before_completion_duplicate");
    sess.kill_worker(Signal::KILL);
    sess.wait_epoch_running(e0 + 1, T);
    let seq2 = client.begin_frame(2).expect("begin 2");
    let marker = sess.wait_fault_marker(T);
    assert!(marker.exists());
    sess.release_fault();
    client.wait_callback(seq2, T).expect("callback 2");
    client.pump(Duration::from_millis(50)).expect("pump");
    sess.wait_output(e0 + 1, 2, T);
    assert!(sess.val_u64("duplicates_ignored") >= 1);

    // 2. Wrong-epoch completion fault -> stale_rejected journal record.
    let e1 = sess.epoch();
    sess.arm_fault("before_completion_stale_epoch");
    sess.kill_worker(Signal::KILL);
    sess.wait_epoch_running(e1 + 1, T);
    let seq3 = client.begin_frame(3).expect("begin 3");
    let marker = sess.wait_fault_marker(T);
    assert!(marker.exists());
    sess.release_fault();
    client.wait_callback(seq3, T).expect("callback 3");
    sess.wait_output(e1 + 1, 3, T);
    assert!(sess.val_u64("stale_rejected") >= 1);

    let view = journal(&sess);
    let kinds = view.kinds();
    for required in [
        "worker_fault_injected",
        "fault_released",
        "worker_failed",
        "worker_retired",
        "epoch_advanced",
        "worker_spawn_scheduled",
        "worker_spawned",
        "worker_ready",
        "restoration_started",
        "restoration_completed",
        "duplicate_ignored",
        "stale_rejected",
    ] {
        assert!(
            kinds.contains(required),
            "missing recovery journal kind {required}: {kinds:?}"
        );
    }
    // Worker failure fields: closed reason code, detection duration, epoch
    // transition pairs, and restoration start/complete scalar fields.
    for record in view.of_kind("worker_failed") {
        assert!(record.a >= 1 && record.a <= 5, "closed failure code");
    }
    for record in view.of_kind("worker_retired") {
        assert!(record.a >= 1 && record.a <= 5, "closed failure code");
        assert!(record.b <= 1, "killed flag is 0/1");
    }
    for record in view.of_kind("epoch_advanced") {
        assert_eq!(record.b, record.a + 1, "epoch advances by one");
    }
    let started = view.of_kind("restoration_started");
    assert!(!started.is_empty());
    for record in &started {
        assert!(record.a > 0, "restoration sequence");
        assert!(record.c <= 16, "restoration layer count is bounded");
    }
    assert!(
        started.iter().any(|record| record.c == 1),
        "recovery restoration must include the committed scene layer"
    );
    let completed = view.of_kind("restoration_completed");
    assert!(!completed.is_empty());
    for record in completed {
        assert!(record.a > 0, "restoration completion sequence");
    }
    let fault_injected = view.of_kind("worker_fault_injected");
    assert!(!fault_injected.is_empty());
    for record in fault_injected {
        assert!(record.a >= 2 && record.a <= 11, "known fault code");
    }
    assert_eq!(view.of_kind("fault_released").last().map(|r| r.a), Some(1));

    // 3. Repeated idle-kill recoveries: ring fills and overwrites oldest while
    // response count and size stay bounded and FD/RSS stay stable.
    let conn_ids = sess.status()["active_connection_ids"].clone();
    let stale_before = sess.val_u64("stale_rejected");
    let duplicates_before = sess.val_u64("duplicates_ignored");
    let mut frame = 3u32;
    let mut fds = Vec::new();
    let mut rss = Vec::new();
    for i in 0..16 {
        let epoch = sess.wait_epoch_running(sess.epoch(), T)["epoch"]
            .parse::<u64>()
            .expect("epoch");
        sess.wait_output(epoch, frame, T);
        let pid = sess.worker_pid();
        assert!(pid > 0);
        sess.arm_fault("none");
        sess.kill_worker(Signal::KILL);
        let next = epoch + 1;
        sess.wait_epoch_running(next, T);
        sess.wait_output(next, frame, T);
        frame += 1;
        client.commit_frame(frame, T).expect("post-recovery commit");
        sess.wait_output(next, frame, T);
        let st = sess.status();
        assert_eq!(st["accepted_connections"], "1");
        assert_eq!(st["active_connections"], "1");
        assert_eq!(st["active_connection_ids"], conn_ids);
        assert_eq!(st["stale_rejected"], stale_before.to_string());
        assert_eq!(st["duplicates_ignored"], duplicates_before.to_string());
        if i >= 4 {
            fds.push(sess.fd_count());
            rss.push(sess.rss_kib());
        }
    }
    assert!(fds.len() >= 10);
    let fd_min = *fds.iter().min().unwrap();
    let fd_max = *fds.iter().max().unwrap();
    assert!(
        fd_max <= fd_min + 2,
        "authority FD count grew across recoveries: min={fd_min} max={fd_max} all={fds:?}"
    );
    let rss_min = *rss.iter().min().unwrap();
    let rss_max = *rss.iter().max().unwrap();
    assert!(
        rss_max.saturating_sub(rss_min) <= 8192,
        "authority RSS span too large across recoveries: min={rss_min} max={rss_max} debug={rss:?}"
    );

    let status = sess.status();
    assert_eq!(status["journal_capacity"], "128");
    assert_eq!(status["journal_stored"], "128");
    assert!(status["journal_dropped"].parse::<u64>().unwrap() > 0);
    assert!(status["journal_total"].parse::<u64>().unwrap() > 128);

    let view = journal(&sess);
    assert_eq!(view.u64("journal_capacity"), 128);
    assert_eq!(view.u64("journal_stored"), 128);
    assert!(view.u64("journal_dropped") > 0);
    assert_eq!(
        view.u64("journal_stored") + view.u64("journal_dropped"),
        view.u64("journal_total")
    );
    assert_eq!(view.records.len(), 64);
    assert_eq!(view.u64("journal_omitted"), 64);
    assert_eq!(view.u64("journal_truncated"), 1);
    for pair in view.records.windows(2) {
        assert_eq!(pair[1].seq, pair[0].seq + 1, "contiguous retained window");
        assert!(pair[1].gen >= pair[0].gen);
        assert!(pair[1].epoch >= pair[0].epoch);
    }
    assert_eq!(
        view.records.first().map(|r| r.seq),
        Some(view.u64("journal_oldest_seq") + view.u64("journal_omitted"))
    );
    assert_eq!(
        view.records.last().map(|r| r.seq),
        Some(view.u64("journal_newest_seq"))
    );
    assert!(view.raw.len() <= MAX_JOURNAL_RESPONSE_BYTES);
    sess.quit();
}

#[test]
fn journal_snapshot_and_hostile_ctl_input_do_not_stall_authority() {
    let mut sess = SessionProc::launch(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut client = connect_seat(&sess);
    client.commit_frame(1, T).expect("frame 1");
    sess.wait_output(1, 1, T);
    client.wait_keyboard_enter_count(1, T).expect("enter");
    assert!(timed_ctl(&sess, "synthetic-pointer-move 10 10") < BOUND);
    client
        .wait_pointer_enter_count(1, T)
        .expect("pointer enter");

    let ctl_path = sess.runtime_dir.join("ctl.sock");

    // A control client that sends a partial line and never completes it must
    // not block input dispatch.
    let mut partial = UnixStream::connect(&ctl_path).expect("connect partial ctl");
    partial.write_all(b"jour").expect("partial write");
    partial.flush().expect("partial flush");
    timed_ctl(&sess, &format!("synthetic-key {KEY_DISTINCT} pressed"));
    client.wait_key_count(1, T).expect("key during partial ctl");
    client.pump(Duration::from_millis(30)).expect("pump");
    assert!(partial
        .set_read_timeout(Some(Duration::from_millis(20)))
        .is_ok());
    drop(partial);

    // Several stalled readers request journal snapshots and never read them.
    let mut stalled = Vec::new();
    for _ in 0..10 {
        let mut stream = UnixStream::connect(&ctl_path).expect("connect stalled ctl");
        stream
            .write_all(b"journal\n")
            .expect("write journal request");
        stream.flush().expect("flush journal request");
        stalled.push(stream);
    }
    let started = Instant::now();
    client
        .commit_frame(2, T)
        .expect("frame 2 with stalled ctl readers");
    let presentation_elapsed = started.elapsed();
    assert!(
        presentation_elapsed < BOUND,
        "presentation stalled by ctl readers: {presentation_elapsed:?}"
    );
    let epoch = sess.epoch();
    sess.wait_output(epoch, 2, T);
    timed_ctl(&sess, "synthetic-pointer-move 20 30");
    client
        .wait_pointer_motion_count(1, T)
        .expect("pointer motion during stalled ctl readers");
    timed_ctl(&sess, &format!("synthetic-key {KEY_DISTINCT} released"));
    client.wait_key_count(2, T).expect("release key");

    // Oversized control line is rejected without executing it or panicking.
    let mut oversized = UnixStream::connect(&ctl_path).expect("connect oversized ctl");
    oversized
        .write_all(&[b'A'; 8192])
        .expect("write oversized line");
    oversized.flush().expect("flush oversized");
    let _ = oversized.shutdown(std::net::Shutdown::Write);
    oversized
        .set_read_timeout(Some(BOUND))
        .expect("oversized read timeout");
    let mut response = [0u8; 128];
    let n = oversized.read(&mut response).expect("oversized response");
    let text = String::from_utf8_lossy(&response[..n]);
    assert!(
        text.starts_with("err control line too long"),
        "unexpected oversized response: {text:?}"
    );

    // Invalid UTF-8 / unknown command is rejected without panic.
    let mut hostile = UnixStream::connect(&ctl_path).expect("connect hostile ctl");
    hostile
        .write_all(b"\xff\xfe\x00hostile-title\n")
        .expect("write hostile line");
    hostile.flush().expect("flush hostile");
    let _ = hostile.shutdown(std::net::Shutdown::Write);
    hostile
        .set_read_timeout(Some(BOUND))
        .expect("hostile read timeout");
    let n = hostile.read(&mut response).expect("hostile response");
    let text = String::from_utf8_lossy(&response[..n]);
    assert!(
        text.starts_with("err unknown command"),
        "unexpected hostile response: {text:?}"
    );

    // Authority remains responsive and the journal stays bounded/redacted.
    let status = sess.status();
    assert_eq!(status["phase"], "running");
    let view = journal(&sess);
    assert!(view.raw.len() <= MAX_JOURNAL_RESPONSE_BYTES);
    assert!(!view.raw.contains("hostile-title"));
    assert!(!view.raw.contains("pikes-fixture"));
    assert!(!view.raw.contains(&KEY_DISTINCT.to_string()));
    timed_ctl(&sess, &format!("synthetic-key {KEY_DISTINCT} pressed"));
    client.wait_key_count(3, T).expect("key after hostile ctl");

    drop(stalled);
    sess.quit();
}

#[test]
fn journal_records_output_failure_and_budget_refusal() {
    // Snapshot aggregate budget refusal is recorded with bounded scalar fields.
    let mut sess = SessionProc::launch_with_snapshot_budget(1000, 3000, None, Some(1024));
    sess.wait_epoch_running(1, T);
    let mut client = FixtureClient::connect(&sess.socket_path).expect("client");
    let seq = client.begin_frame(1).expect("begin over-budget frame");
    client.wait_callback(seq, T).expect("over-budget callback");
    client
        .wait_released(seq + 1, T)
        .expect("over-budget release");
    assert_eq!(sess.status()["rejected_commits"], "1");
    let view = journal(&sess);
    let budget = view.of_kind("snapshot_budget_refused");
    assert!(!budget.is_empty(), "budget refusal not recorded");
    assert!(budget.iter().any(|record| record.b == 1024));
    assert!(!view.kinds().contains("snapshot_rejected"));
    sess.quit();

    // Output-establishment failure and the resulting spawn refusal are
    // recorded with closed stage/reason codes.
    let mut sess = SessionProc::launch_with_output_fault(1500, 2000, "publish");
    sess.wait_epoch_running(1, T);
    let mut client = FixtureClient::connect(&sess.socket_path).expect("client");
    client.commit_frame(1, T).expect("frame A");
    sess.wait_output(1, 1, T);
    let epoch0 = sess.epoch();
    sess.kill_worker(Signal::KILL);
    let st = sess.wait_epoch_running(epoch0 + 2, T);
    assert_eq!(st["output_failures"], "1");
    assert_eq!(st["spawn_refusals"], "1");
    let view = journal(&sess);
    let kinds = view.kinds();
    assert!(kinds.contains("output_establish_failed"));
    assert!(kinds.contains("worker_spawn_refused"));
    assert!(view
        .of_kind("output_establish_failed")
        .iter()
        .any(
            |record| record.a == OutputFailureStage::PublishFault as u64 && record.b == epoch0 + 1
        ));
    assert!(view
        .of_kind("worker_spawn_refused")
        .iter()
        .any(|record| record.a == SpawnRefuseReason::NoOutput as u64));
    sess.quit();
}
