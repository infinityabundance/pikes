//! Executable M1.1 real-terminal application court.
//!
//! One real, unmodified Wayland terminal application (`foot`, pinned in the
//! lab image) connects to the production Pikes session authority over a real
//! Wayland socket and runs its shell in a PTY. Synthetic keyboard input is
//! injected only through the existing private authority `ctl.sock` hook; the
//! terminal receives real `wl_keyboard` key events and writes to its PTY.
//!
//! These tests are `#[ignore]` in the default suite because they execute the
//! terminal binary; run them with `./lab/run app-court` (offline, bounded,
//! using the pinned lab image). Focused authority protocol tests for the gaps
//! fixed here live in `tests/app_protocol.rs` and run in the default suite.

mod common;

use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use common::{expected_empty_output, wait_until, SessionProc};
use pikes::output::OutputHeader;
use rustix::process::Signal;

const T: Duration = Duration::from_secs(10);
/// Recovery and input steps on a 2-CPU debug build complete in milliseconds to
/// low seconds; this is an upper bound for a stuck path, not a performance
/// claim.
const STEP_BOUND: Duration = Duration::from_secs(10);

const KEY_BACKSPACE: u32 = 14;
const KEY_E: u32 = 18;
const KEY_RETURN: u32 = 28;
const KEY_A: u32 = 30;
const KEY_D: u32 = 32;
const KEY_C: u32 = 46;
const KEY_B: u32 = 48;

fn sh_quote(path: &Path) -> String {
    let s = path.to_string_lossy();
    format!("'{}'", s.replace('\'', "'\\''"))
}

fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

fn non_background_count(pixels: &[u8], background: &[u8]) -> usize {
    pixels
        .as_chunks::<4>()
        .0
        .iter()
        .zip(background.as_chunks::<4>().0.iter())
        .filter(|(a, b)| a != b)
        .count()
}

fn foot_version_string() -> String {
    let output = Command::new("foot")
        .arg("--version")
        .output()
        .expect("run foot --version (pinned lab image must include foot)");
    let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&output.stderr));
    text.lines()
        .find(|line| line.contains("foot version"))
        .unwrap_or("foot version: unknown")
        .trim()
        .to_string()
}

struct FootProc {
    child: Child,
    pid: u32,
    proof: PathBuf,
    log_path: PathBuf,
    out_path: PathBuf,
    reaped: bool,
}

impl FootProc {
    fn alive(&mut self) -> bool {
        if self.reaped {
            return false;
        }
        matches!(self.child.try_wait(), Ok(None))
    }

    fn assert_alive(&mut self, context: &str) {
        assert!(
            self.alive(),
            "terminal process {} exited during {context}; log={:?}",
            self.pid,
            self.log_text()
        );
    }

    fn log_text(&self) -> String {
        fs::read_to_string(&self.log_path).unwrap_or_default()
    }

    fn out_text(&self) -> String {
        fs::read_to_string(&self.out_path).unwrap_or_default()
    }

    fn terminate(&mut self) {
        if self.reaped {
            return;
        }
        if matches!(self.child.try_wait(), Ok(None)) {
            let _ = self.child.kill();
        }
        let _ = self.child.wait().expect("reap terminal process");
        self.reaped = true;
    }
}

impl Drop for FootProc {
    fn drop(&mut self) {
        if !self.reaped {
            if matches!(self.child.try_wait(), Ok(None)) {
                let _ = self.child.kill();
            }
            let _ = self.child.wait();
            self.reaped = true;
        }
    }
}

fn spawn_terminal(sess: &SessionProc) -> FootProc {
    let runtime = &sess.runtime_dir;
    let home = runtime.join("home");
    let config = home.join("config");
    let cache = home.join("cache");
    fs::create_dir_all(&config).expect("create terminal config dir");
    fs::create_dir_all(&cache).expect("create terminal cache dir");
    let proof = runtime.join("proof.txt");
    let script = runtime.join("fixture.sh");
    let log_path = runtime.join("foot.log");
    let out_path = runtime.join("foot.out");

    let script_text = format!(
        "#!/bin/sh\n\
         printf 'PIKES-TERMINAL-READY\\n'\n\
         while IFS= read -r line; do\n\
         \tprintf '%s\\n' \"$line\" >> {proof}\n\
         \tprintf 'MARKER:%s\\n' \"$line\"\n\
         done\n",
        proof = sh_quote(&proof)
    );
    fs::write(&script, script_text).expect("write terminal fixture script");

    let wayland_display = sess
        .socket_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("wayland-0")
        .to_string();
    let out_file = File::create(&out_path).expect("create terminal stdout");
    let log_file = File::create(&log_path).expect("create terminal stderr");

    let mut cmd = Command::new("foot");
    cmd.arg("-o")
        .arg("font=DejaVu Sans Mono:size=8")
        .arg("-o")
        .arg("pad=0x0")
        .arg("-o")
        .arg("csd.preferred=none")
        .arg("-w")
        .arg("320x240")
        .arg("-D")
        .arg(runtime)
        .arg("/bin/sh")
        .arg(&script);
    cmd.env_clear()
        .env(
            "PATH",
            "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin",
        )
        .env("HOME", &home)
        .env("XDG_RUNTIME_DIR", runtime)
        .env("XDG_CONFIG_HOME", &config)
        .env("XDG_CACHE_HOME", &cache)
        .env("XDG_DATA_HOME", home.join("data"))
        .env("WAYLAND_DISPLAY", &wayland_display)
        .env("LANG", "C.UTF-8")
        .env("LC_ALL", "C.UTF-8")
        .env("TMPDIR", "/tmp")
        .stdin(Stdio::null())
        .stdout(Stdio::from(out_file))
        .stderr(Stdio::from(log_file));
    let child = cmd.spawn().expect("spawn unmodified foot terminal");
    let pid = child.id();
    FootProc {
        child,
        pid,
        proof,
        log_path,
        out_path,
        reaped: false,
    }
}

fn ctl_ok(sess: &SessionProc, command: &str) -> String {
    let response = sess.ctl(command);
    assert!(
        response.starts_with("ok"),
        "ctl {command:?} failed: {response}"
    );
    response
}

fn synth_key(sess: &SessionProc, keycode: u32) {
    let press = ctl_ok(sess, &format!("synthetic-key {keycode} pressed"));
    assert!(
        press.contains("applied"),
        "key press {keycode} not applied: {press}"
    );
    let release = ctl_ok(sess, &format!("synthetic-key {keycode} released"));
    assert!(
        release.contains("applied"),
        "key release {keycode} not applied: {release}"
    );
    thread::sleep(Duration::from_millis(5));
}

fn synth_modifiers(sess: &SessionProc, depressed: u32) {
    let response = ctl_ok(sess, &format!("synthetic-modifiers {depressed} 0 0 0"));
    assert!(
        response.contains("applied"),
        "modifiers {depressed} not applied: {response}"
    );
    thread::sleep(Duration::from_millis(5));
}

fn wait_proof_lines(path: &Path, expected: &[&str], timeout: Duration) {
    let result = wait_until(
        || {
            let text = fs::read_to_string(path).unwrap_or_default();
            let lines: Vec<&str> = if text.is_empty() {
                Vec::new()
            } else {
                text.lines().collect()
            };
            lines == expected
        },
        timeout,
        &format!("proof file lines {expected:?}"),
    );
    if let Err(e) = result {
        panic!(
            "{e}; proof={:?}",
            fs::read_to_string(path).unwrap_or_default()
        );
    }
}

fn wait_stable_output<F: FnMut(&OutputHeader, &[u8]) -> bool>(
    sess: &SessionProc,
    min_epoch: u64,
    timeout: Duration,
    mut accept: F,
    what: &str,
) -> (OutputHeader, Vec<u8>) {
    let deadline = Instant::now() + timeout;
    let mut last: Option<(OutputHeader, Vec<u8>)> = None;
    loop {
        let status = sess.status();
        let quiet = status.get("phase").is_some_and(|v| v == "running")
            && status.get("restoring").is_some_and(|v| v == "0")
            && status.get("in_flight").is_some_and(|v| v == "0")
            && status.get("pending_callbacks").is_some_and(|v| v == "0");
        if quiet {
            if let Some((hdr, pixels)) = sess.read_output() {
                if hdr.epoch >= min_epoch && hdr.seq > 0 && accept(&hdr, &pixels) {
                    if let Some((last_hdr, last_pixels)) = &last {
                        if last_hdr.epoch == hdr.epoch
                            && last_hdr.seq == hdr.seq
                            && last_pixels == &pixels
                        {
                            return (hdr, pixels);
                        }
                    }
                    last = Some((hdr, pixels));
                } else {
                    last = None;
                }
            }
        } else {
            last = None;
        }
        if Instant::now() >= deadline {
            panic!(
                "timeout waiting for stable output {what} epoch>={min_epoch}; status={status:?}"
            );
        }
        thread::sleep(Duration::from_millis(10));
    }
}

fn sample_metrics(sess: &SessionProc, fd_max: &mut usize, rss_min: &mut u64, rss_max: &mut u64) {
    *fd_max = (*fd_max).max(sess.fd_count());
    let rss = sess.rss_kib();
    *rss_min = (*rss_min).min(rss);
    *rss_max = (*rss_max).max(rss);
}

fn proc_children(pid: u32) -> Vec<u32> {
    let path = format!("/proc/{pid}/task/{pid}/children");
    fs::read_to_string(path)
        .unwrap_or_default()
        .split_whitespace()
        .filter_map(|s| s.parse::<u32>().ok())
        .collect()
}

fn wait_proc_gone(pid: u32, timeout: Duration) -> Result<(), String> {
    if pid == 0 {
        return Ok(());
    }
    wait_until(
        || !Path::new(&format!("/proc/{pid}")).exists(),
        timeout,
        &format!("process {pid} gone"),
    )
}

fn write_artifact(name: &str, summary: &str) {
    for line in summary.lines() {
        println!("app-court: {line}");
    }
    if let Some(dir) = std::env::var_os("PIKES_ARTIFACT_DIR") {
        let dir = PathBuf::from(dir);
        fs::create_dir_all(&dir).expect("create artifact dir");
        let path = dir.join(format!("app-court-{name}.txt"));
        fs::write(&path, summary).expect("write app court artifact");
        println!("app-court artifact: {}", path.display());
    }
}

fn wait_terminal_ready(
    sess: &SessionProc,
    foot: &mut FootProc,
    background: &[u8],
) -> (OutputHeader, Vec<u8>) {
    let status = sess.wait_status(
        |s| {
            s.get("phase").is_some_and(|v| v == "running")
                && s.get("accepted_connections").is_some_and(|v| v == "1")
                && s.get("active_connections").is_some_and(|v| v == "1")
                && s.get("keyboard_focus").is_some_and(|v| v != "-")
                && s.get("snapshots")
                    .and_then(|v| v.parse::<u64>().ok())
                    .is_some_and(|v| v >= 1)
                && s.get("commits")
                    .and_then(|v| v.parse::<u64>().ok())
                    .is_some_and(|v| v >= 1)
        },
        STEP_BOUND,
        "terminal connected and mapped",
    );
    assert_ne!(status["active_connection_ids"], "");
    let (hdr, pixels) = wait_stable_output(
        sess,
        1,
        STEP_BOUND,
        |_, p| p != background,
        "terminal ready frame",
    );
    assert_ne!(pixels, background);
    let nonbg = non_background_count(&pixels, background);
    assert!(
        nonbg > 100,
        "terminal frame differs from background in only {nonbg} pixels"
    );
    foot.assert_alive("terminal startup");
    let log = foot.log_text();
    for fatal in [
        "failed to execute",
        "no clipboard available",
        "no compositor",
        "no sub compositor",
        "no shared memory buffers interface",
        "no XDG shell interface",
        "no seats available",
        "no monitors available",
    ] {
        assert!(
            !log.contains(fatal),
            "foot startup log contains fatal message {fatal:?}: {log}"
        );
    }
    (hdr, pixels)
}

#[test]
#[ignore = "run via ./lab/run app-court (requires foot in the pinned lab image)"]
fn terminal_app_court_idle_worker_kill_preserves_client_state() {
    let started = Instant::now();
    let foot_version = foot_version_string();
    let background = expected_empty_output();
    let mut sess = SessionProc::launch(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut foot = spawn_terminal(&sess);
    let (ready_hdr, ready_pixels) = wait_terminal_ready(&sess, &mut foot, &background);
    let ready_hash = fnv1a64(&ready_pixels);
    let ready_nonbg = non_background_count(&ready_pixels, &background);
    assert_eq!(ready_hdr.epoch, 1);

    let initial = sess.status();
    let connection_ids = initial["active_connection_ids"].clone();
    let keyboard_focus = initial["keyboard_focus"].clone();
    assert_eq!(initial["accepted_connections"], "1");
    assert_eq!(initial["active_connections"], "1");
    assert_eq!(initial["seat_keyboard_objects"], "1");
    assert_eq!(initial["seat_pointer_objects"], "1");
    let terminal_pid = foot.pid;
    let worker0: u32 = initial["worker_pid"].parse().expect("worker pid");
    let epoch0: u64 = initial["epoch"].parse().expect("epoch");
    let fd_baseline = sess.fd_count();
    let mut fd_max = fd_baseline;
    let rss_baseline = sess.rss_kib();
    let mut rss_min = rss_baseline;
    let mut rss_max = rss_baseline;

    // First typed line: a,b,c,Return through wl_keyboard -> foot -> PTY -> sh.
    for key in [KEY_A, KEY_B, KEY_C] {
        synth_key(&sess, key);
    }
    synth_key(&sess, KEY_RETURN);
    wait_proof_lines(&foot.proof, &["abc"], STEP_BOUND);
    // Let foot read the shell's MARKER line written just after the proof file
    // and commit the corresponding frame before taking the stable reference.
    thread::sleep(Duration::from_millis(100));
    let (abc_hdr, abc_pixels) = wait_stable_output(
        &sess,
        1,
        STEP_BOUND,
        |_, p| p != ready_pixels.as_slice(),
        "display update after abc Return",
    );
    assert_ne!(fnv1a64(&abc_pixels), ready_hash);
    assert_eq!(abc_hdr.epoch, 1);
    let abc_hash = fnv1a64(&abc_pixels);
    let abc_nonbg = non_background_count(&abc_pixels, &background);
    assert!(abc_nonbg > 100);
    let pre_kill_pixels = abc_pixels;
    let pre_kill_hash = abc_hash;
    sample_metrics(&sess, &mut fd_max, &mut rss_min, &mut rss_max);

    let before = sess.status();
    assert_eq!(before["accepted_connections"], "1");
    assert_eq!(before["active_connections"], "1");
    assert_eq!(before["active_connection_ids"], connection_ids);
    assert_eq!(before["keyboard_focus"], keyboard_focus);
    assert_eq!(before["stale_rejected"], "0");
    assert_eq!(before["duplicates_ignored"], "0");
    assert_eq!(before["rejected_commits"], "0");
    assert_eq!(before["in_flight"], "0");
    assert_eq!(before["pending_callbacks"], "0");

    // Kill the presentation worker while the terminal is idle. The client must
    // remain connected with the same opaque connection/surface identity, the
    // terminal process must remain the same process, and the authority-owned
    // snapshot must restore the exact pre-kill terminal pixels.
    sess.kill_worker(Signal::KILL);
    let epoch1 = epoch0 + 1;
    let restored = sess.wait_status(
        |s| {
            s.get("phase").is_some_and(|v| v == "running")
                && s.get("epoch")
                    .and_then(|v| v.parse::<u64>().ok())
                    .is_some_and(|v| v >= epoch1)
                && s.get("accepted_connections").is_some_and(|v| v == "1")
                && s.get("active_connection_ids")
                    .is_some_and(|v| v == &connection_ids)
                && s.get("restoring").is_some_and(|v| v == "0")
                && s.get("in_flight").is_some_and(|v| v == "0")
                && s.get("pending_callbacks").is_some_and(|v| v == "0")
        },
        STEP_BOUND,
        "idle-kill recovery complete",
    );
    let worker1: u32 = restored["worker_pid"].parse().expect("replacement pid");
    assert_ne!(worker1, worker0, "worker must be replaced");
    assert_ne!(worker1, terminal_pid);
    let (rest_hdr, rest_pixels) = sess.wait_output_raw(
        epoch1,
        &pre_kill_pixels,
        STEP_BOUND,
        "restored terminal frame after idle kill",
    );
    assert_eq!(rest_hdr.epoch, epoch1);
    assert_eq!(rest_hdr.pid, worker1);
    assert_eq!(fnv1a64(&rest_pixels), pre_kill_hash);
    assert_eq!(rest_pixels, pre_kill_pixels);
    assert_eq!(restored["accepted_connections"], "1");
    assert_eq!(restored["active_connections"], "1");
    assert_eq!(restored["active_connection_ids"], connection_ids);
    assert_eq!(restored["keyboard_focus"], keyboard_focus);
    assert_eq!(restored["stale_rejected"], "0");
    assert_eq!(restored["duplicates_ignored"], "0");
    assert_eq!(restored["in_flight"], "0");
    assert_eq!(restored["pending_callbacks"], "0");
    foot.assert_alive("idle worker kill recovery");
    assert_eq!(foot.pid, terminal_pid);
    let idle_detect_us: u64 = restored["last_detect_us"].parse().unwrap_or(0);
    let idle_recover_us: u64 = restored["last_recover_us"].parse().unwrap_or(0);
    sample_metrics(&sess, &mut fd_max, &mut rss_min, &mut rss_max);

    // More input over the SAME connection after recovery: d, e, Backspace,
    // Return must reach the shell/PTY and produce the line "d".
    for key in [KEY_D, KEY_E, KEY_BACKSPACE] {
        synth_key(&sess, key);
    }
    synth_key(&sess, KEY_RETURN);
    wait_proof_lines(&foot.proof, &["abc", "d"], STEP_BOUND);
    thread::sleep(Duration::from_millis(100));
    let (post_hdr, post_pixels) = wait_stable_output(
        &sess,
        epoch1,
        STEP_BOUND,
        |_, p| p != pre_kill_pixels.as_slice(),
        "display update after recovery input",
    );
    assert_ne!(fnv1a64(&post_pixels), pre_kill_hash);
    assert_ne!(post_pixels, pre_kill_pixels);
    assert!(post_hdr.epoch >= epoch1);
    let post_hash = fnv1a64(&post_pixels);

    // Shift modifier + a over the same connection after recovery -> "A".
    synth_modifiers(&sess, 1);
    synth_key(&sess, KEY_A);
    synth_modifiers(&sess, 0);
    synth_key(&sess, KEY_RETURN);
    wait_proof_lines(&foot.proof, &["abc", "d", "A"], STEP_BOUND);
    thread::sleep(Duration::from_millis(100));
    let (final_hdr, final_pixels) = wait_stable_output(
        &sess,
        epoch1,
        STEP_BOUND,
        |_, p| p != post_pixels.as_slice(),
        "display update after shifted input",
    );
    assert_ne!(fnv1a64(&final_pixels), post_hash);
    assert!(final_hdr.epoch >= epoch1);
    let final_hash = fnv1a64(&final_pixels);
    let final_nonbg = non_background_count(&final_pixels, &background);

    let final_status = sess.status();
    assert_eq!(final_status["accepted_connections"], "1");
    assert_eq!(final_status["active_connections"], "1");
    assert_eq!(final_status["active_connection_ids"], connection_ids);
    assert_eq!(final_status["keyboard_focus"], keyboard_focus);
    assert_eq!(final_status["stale_rejected"], "0");
    assert_eq!(final_status["duplicates_ignored"], "0");
    assert_eq!(final_status["rejected_commits"], "0");
    assert_eq!(final_status["in_flight"], "0");
    assert_eq!(final_status["pending_callbacks"], "0");
    assert_eq!(final_status["restoring"], "0");
    assert_eq!(final_status["last_worker_error"], "-");
    assert_eq!(final_status["synthetic_input_rejected"], "0");
    foot.assert_alive("post-recovery input");
    let journal = ctl_ok(&sess, "journal");
    assert!(journal.contains("worker_failed"));
    assert!(journal.contains("restoration_completed"));
    sample_metrics(&sess, &mut fd_max, &mut rss_min, &mut rss_max);
    assert!(
        fd_max <= fd_baseline + 16,
        "authority FD growth exceeded bound: baseline={fd_baseline} max={fd_max}"
    );
    assert!(
        rss_max.saturating_sub(rss_baseline) <= 32 * 1024,
        "authority RSS growth exceeded bound: baseline={rss_baseline} KiB max={rss_max} KiB"
    );
    assert!(
        started.elapsed() < Duration::from_secs(60),
        "app court exceeded bounded duration: {:?}",
        started.elapsed()
    );

    let log = foot.log_text();
    for fatal in ["failed to execute", "no clipboard available"] {
        assert!(
            !log.contains(fatal),
            "foot log contains fatal message {fatal:?}: {log}"
        );
    }
    let out = foot.out_text();
    let proof_text = fs::read_to_string(&foot.proof).unwrap_or_default();
    let summary = format!(
        "test=terminal_app_court_idle_worker_kill_preserves_client_state\n\
         result=PASS\n\
         terminal=foot\n\
         foot_version={foot_version}\n\
         terminal_pid={terminal_pid}\n\
         connection_ids_initial={connection_ids}\n\
         connection_ids_final={}\n\
         keyboard_focus={keyboard_focus}\n\
         epoch_initial={epoch0}\n\
         epoch_recovered={}\n\
         worker_pid_initial={worker0}\n\
         worker_pid_recovered={worker1}\n\
         accepted_connections=1\n\
         active_connections=1\n\
         proof_lines={:?}\n\
         output_ready_hash={ready_hash:#018x}\n\
         output_ready_nonbg={ready_nonbg}\n\
         output_abc_hash={pre_kill_hash:#018x}\n\
         output_abc_nonbg={abc_nonbg}\n\
         output_restored_hash={:#018x}\n\
         output_post_hash={post_hash:#018x}\n\
         output_final_hash={final_hash:#018x}\n\
         output_final_nonbg={final_nonbg}\n\
         restored_pixels_equal_pre_kill=true\n\
         idle_detect_us={idle_detect_us}\n\
         idle_recover_us={idle_recover_us}\n\
         synthetic_input_events={}\n\
         synthetic_input_ignored={}\n\
         synthetic_input_rejected={}\n\
         stale_rejected={}\n\
         duplicates_ignored={}\n\
         rejected_commits={}\n\
         fd_baseline={fd_baseline}\n\
         fd_max={fd_max}\n\
         rss_baseline_kib={rss_baseline}\n\
         rss_min_kib={rss_min}\n\
         rss_max_kib={rss_max}\n\
         journal_has_worker_failed=true\n\
         journal_has_restoration_completed=true\n\
         foot_log_fatal=none\n\
         foot_stdout_bytes={}\n\
         elapsed_ms={}\n",
        final_status["active_connection_ids"],
        final_status["epoch"],
        proof_text.lines().collect::<Vec<_>>(),
        fnv1a64(&rest_pixels),
        final_status["synthetic_input_events"],
        final_status["synthetic_input_ignored"],
        final_status["synthetic_input_rejected"],
        final_status["stale_rejected"],
        final_status["duplicates_ignored"],
        final_status["rejected_commits"],
        out.len(),
        started.elapsed().as_millis()
    );
    write_artifact("idle-kill", &summary);

    // Clean teardown: terminate the terminal, quit the authority, and verify
    // the terminal PID, shell child PIDs, worker PID and authority PID are gone.
    let shell_children = proc_children(foot.pid);
    let last_worker: u32 = final_status["worker_pid"].parse().unwrap_or(0);
    foot.terminate();
    wait_proc_gone(terminal_pid, STEP_BOUND).expect("terminal process reaped");
    sess.quit();
    wait_proc_gone(sess.pid, STEP_BOUND).expect("authority process reaped");
    wait_proc_gone(last_worker, STEP_BOUND).expect("worker process reaped");
    for pid in shell_children {
        wait_proc_gone(pid, STEP_BOUND).expect("terminal shell child reaped");
    }
}

#[test]
#[ignore = "run via ./lab/run app-court (requires foot in the pinned lab image)"]
fn terminal_app_court_active_recovery_kill_before_restore_ack() {
    let started = Instant::now();
    let foot_version = foot_version_string();
    let background = expected_empty_output();
    let mut sess = SessionProc::launch(2000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut foot = spawn_terminal(&sess);
    let (ready_hdr, ready_pixels) = wait_terminal_ready(&sess, &mut foot, &background);
    let ready_hash = fnv1a64(&ready_pixels);
    assert_eq!(ready_hdr.epoch, 1);

    let initial = sess.status();
    let connection_ids = initial["active_connection_ids"].clone();
    let keyboard_focus = initial["keyboard_focus"].clone();
    let terminal_pid = foot.pid;
    let worker0: u32 = initial["worker_pid"].parse().expect("worker pid");
    let epoch0: u64 = initial["epoch"].parse().expect("epoch");
    let fd_baseline = sess.fd_count();
    let mut fd_max = fd_baseline;
    let rss_baseline = sess.rss_kib();
    let mut rss_min = rss_baseline;
    let mut rss_max = rss_baseline;

    // Arm the existing one-shot worker fault on the next spawned worker: it
    // pauses after rendering the restoration frame but before sending the
    // restore `Presented` acknowledgement. Kill the current idle worker so the
    // replacement enters that active restoration boundary deterministically.
    sess.arm_fault("restore_pause");
    sess.kill_worker(Signal::KILL);
    let marker = sess.wait_fault_marker(STEP_BOUND);
    let epoch1 = epoch0 + 1;
    let paused = sess.wait_status(
        |s| {
            s.get("phase").is_some_and(|v| v == "recovering")
                && s.get("epoch")
                    .and_then(|v| v.parse::<u64>().ok())
                    .is_some_and(|v| v == epoch1)
                && s.get("accepted_connections").is_some_and(|v| v == "1")
                && s.get("active_connection_ids")
                    .is_some_and(|v| v == &connection_ids)
        },
        STEP_BOUND,
        "replacement paused before restore completion",
    );
    let paused_worker: u32 = paused["worker_pid"].parse().expect("paused worker pid");
    assert_ne!(paused_worker, worker0);
    assert_eq!(paused["stale_rejected"], "0");
    assert_eq!(paused["duplicates_ignored"], "0");
    // The paused worker has already written the restored frame for its epoch.
    let (paused_hdr, paused_pixels) = sess.wait_output_raw(
        epoch1,
        &ready_pixels,
        STEP_BOUND,
        "paused worker restored frame",
    );
    assert_eq!(paused_hdr.epoch, epoch1);
    assert_eq!(paused_hdr.pid, paused_worker);
    assert_eq!(fnv1a64(&paused_pixels), ready_hash);
    assert!(marker.exists(), "restore_pause marker must exist");
    foot.assert_alive("restore_pause active recovery");

    // Kill the replacement while it is paused at the restoration completion
    // boundary (active recovery, before its restore acknowledgement). The
    // authority must advance another epoch and restore the same terminal scene.
    sess.kill_worker(Signal::KILL);
    let epoch2 = epoch1 + 1;
    let recovered = sess.wait_status(
        |s| {
            s.get("phase").is_some_and(|v| v == "running")
                && s.get("epoch")
                    .and_then(|v| v.parse::<u64>().ok())
                    .is_some_and(|v| v >= epoch2)
                && s.get("accepted_connections").is_some_and(|v| v == "1")
                && s.get("active_connection_ids")
                    .is_some_and(|v| v == &connection_ids)
                && s.get("restoring").is_some_and(|v| v == "0")
                && s.get("in_flight").is_some_and(|v| v == "0")
                && s.get("pending_callbacks").is_some_and(|v| v == "0")
        },
        STEP_BOUND,
        "active-recovery replacement complete",
    );
    let worker2: u32 = recovered["worker_pid"].parse().expect("worker2 pid");
    assert_ne!(worker2, paused_worker);
    assert_ne!(worker2, worker0);
    let (rec_hdr, rec_pixels) = sess.wait_output_raw(
        epoch2,
        &ready_pixels,
        STEP_BOUND,
        "restored terminal frame after active kill",
    );
    assert_eq!(rec_hdr.epoch, epoch2);
    assert_eq!(rec_hdr.pid, worker2);
    assert_eq!(fnv1a64(&rec_pixels), ready_hash);
    assert_eq!(rec_pixels, ready_pixels);
    assert_eq!(recovered["accepted_connections"], "1");
    assert_eq!(recovered["active_connections"], "1");
    assert_eq!(recovered["active_connection_ids"], connection_ids);
    assert_eq!(recovered["keyboard_focus"], keyboard_focus);
    assert_eq!(recovered["stale_rejected"], "0");
    assert_eq!(recovered["duplicates_ignored"], "0");
    assert_eq!(recovered["in_flight"], "0");
    assert_eq!(recovered["pending_callbacks"], "0");
    foot.assert_alive("active recovery kill");
    assert_eq!(foot.pid, terminal_pid);
    let active_detect_us: u64 = recovered["last_detect_us"].parse().unwrap_or(0);
    let active_recover_us: u64 = recovered["last_recover_us"].parse().unwrap_or(0);
    sample_metrics(&sess, &mut fd_max, &mut rss_min, &mut rss_max);

    // Input over the SAME connection after active recovery.
    for key in [KEY_A, KEY_B, KEY_C] {
        synth_key(&sess, key);
    }
    synth_key(&sess, KEY_RETURN);
    wait_proof_lines(&foot.proof, &["abc"], STEP_BOUND);
    thread::sleep(Duration::from_millis(100));
    let (post_hdr, post_pixels) = wait_stable_output(
        &sess,
        epoch2,
        STEP_BOUND,
        |_, p| p != ready_pixels.as_slice(),
        "display update after active recovery input",
    );
    assert_ne!(fnv1a64(&post_pixels), ready_hash);
    assert!(post_hdr.epoch >= epoch2);
    let post_hash = fnv1a64(&post_pixels);
    let final_status = sess.status();
    assert_eq!(final_status["accepted_connections"], "1");
    assert_eq!(final_status["active_connections"], "1");
    assert_eq!(final_status["active_connection_ids"], connection_ids);
    assert_eq!(final_status["keyboard_focus"], keyboard_focus);
    assert_eq!(final_status["stale_rejected"], "0");
    assert_eq!(final_status["duplicates_ignored"], "0");
    assert_eq!(final_status["rejected_commits"], "0");
    assert_eq!(final_status["in_flight"], "0");
    assert_eq!(final_status["pending_callbacks"], "0");
    assert_eq!(final_status["restoring"], "0");
    assert_eq!(final_status["last_worker_error"], "-");
    foot.assert_alive("active-recovery input");
    let log = foot.log_text();
    for fatal in ["failed to execute", "no clipboard available"] {
        assert!(
            !log.contains(fatal),
            "foot log contains fatal message {fatal:?}: {log}"
        );
    }
    sample_metrics(&sess, &mut fd_max, &mut rss_min, &mut rss_max);
    assert!(
        fd_max <= fd_baseline + 16,
        "authority FD growth exceeded bound: baseline={fd_baseline} max={fd_max}"
    );
    assert!(
        rss_max.saturating_sub(rss_baseline) <= 32 * 1024,
        "authority RSS growth exceeded bound: baseline={rss_baseline} KiB max={rss_max} KiB"
    );
    assert!(
        started.elapsed() < Duration::from_secs(60),
        "active recovery court exceeded bounded duration: {:?}",
        started.elapsed()
    );

    let proof_text = fs::read_to_string(&foot.proof).unwrap_or_default();
    let summary = format!(
        "test=terminal_app_court_active_recovery_kill_before_restore_ack\n\
         result=PASS\n\
         terminal=foot\n\
         foot_version={foot_version}\n\
         terminal_pid={terminal_pid}\n\
         connection_ids_initial={connection_ids}\n\
         connection_ids_final={}\n\
         keyboard_focus={keyboard_focus}\n\
         epoch_initial={epoch0}\n\
         epoch_paused={epoch1}\n\
         epoch_recovered={epoch2}\n\
         worker_pid_initial={worker0}\n\
         worker_pid_paused={paused_worker}\n\
         worker_pid_recovered={worker2}\n\
         accepted_connections=1\n\
         active_connections=1\n\
         proof_lines={:?}\n\
         output_ready_hash={ready_hash:#018x}\n\
         output_paused_restore_hash={:#018x}\n\
         output_restored_hash={:#018x}\n\
         output_post_hash={post_hash:#018x}\n\
         restored_pixels_equal_ready=true\n\
         active_detect_us={active_detect_us}\n\
         active_recover_us={active_recover_us}\n\
         synthetic_input_events={}\n\
         synthetic_input_rejected={}\n\
         stale_rejected={}\n\
         duplicates_ignored={}\n\
         rejected_commits={}\n\
         fd_baseline={fd_baseline}\n\
         fd_max={fd_max}\n\
         rss_baseline_kib={rss_baseline}\n\
         rss_min_kib={rss_min}\n\
         rss_max_kib={rss_max}\n\
         foot_log_fatal=none\n\
         elapsed_ms={}\n",
        final_status["active_connection_ids"],
        proof_text.lines().collect::<Vec<_>>(),
        fnv1a64(&paused_pixels),
        fnv1a64(&rec_pixels),
        final_status["synthetic_input_events"],
        final_status["synthetic_input_rejected"],
        final_status["stale_rejected"],
        final_status["duplicates_ignored"],
        final_status["rejected_commits"],
        started.elapsed().as_millis()
    );
    write_artifact("active-recovery", &summary);

    let shell_children = proc_children(foot.pid);
    let last_worker: u32 = final_status["worker_pid"].parse().unwrap_or(0);
    foot.terminate();
    wait_proc_gone(terminal_pid, STEP_BOUND).expect("terminal process reaped");
    sess.quit();
    wait_proc_gone(sess.pid, STEP_BOUND).expect("authority process reaped");
    wait_proc_gone(last_worker, STEP_BOUND).expect("worker process reaped");
    for pid in shell_children {
        wait_proc_gone(pid, STEP_BOUND).expect("terminal shell child reaped");
    }
}
