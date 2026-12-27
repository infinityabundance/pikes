//! Bounded surface-hierarchy recovery court: real Wayland SHM client with
//! xdg window geometry, a synchronized wl_subsurface and an xdg_popup over
//! repeated presentation-worker SIGKILL/recovery cycles, exact clipped/scrolled
//! oracle pixels, stable connection identity and bounded FD/RSS observations.
//!
//! Ignored in the default suite; run inside the bounded lab with
//! `./lab/run surface-hierarchy-court`.

mod common;

use std::fs;
use std::time::{Duration, Instant};

use common::surface::{expected_scene, pattern_pixels, OracleLayer, PositionerSpec, SurfaceClient};
use common::SessionProc;
use rustix::process::Signal;

const T: Duration = Duration::from_secs(10);
const COLORS: [[u8; 4]; 6] = [
    [0x10, 0x20, 0xE0, 0xFF],
    [0xE0, 0x20, 0x10, 0xFF],
    [0x10, 0xC0, 0x20, 0xFF],
    [0x20, 0xD0, 0xD0, 0xFF],
    [0xF0, 0xF0, 0xF0, 0xFF],
    [0x80, 0x30, 0xC0, 0xFF],
];

fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

fn write_artifact(name: &str, summary: &str) {
    if let Some(dir) = std::env::var_os("PIKES_ARTIFACT_DIR") {
        let dir = std::path::PathBuf::from(dir);
        fs::create_dir_all(&dir).expect("create artifact dir");
        let path = dir.join(format!("{name}.txt"));
        fs::write(&path, summary).expect("write surface hierarchy court artifact");
        println!("surface-hierarchy-court artifact: {}", path.display());
    }
}

fn wait_output(sess: &SessionProc, min_epoch: u64, expected: &[u8], what: &str) {
    sess.wait_status(
        |s| {
            s.get("phase").is_some_and(|v| v == "running")
                && s.get("restoring").is_some_and(|v| v == "0")
                && s.get("in_flight").is_some_and(|v| v == "0")
                && s.get("pending_callbacks").is_some_and(|v| v == "0")
        },
        T,
        what,
    );
    sess.wait_output_raw(min_epoch, expected, T, what);
}

fn expected_for(cycle: usize) -> Vec<u8> {
    let tag = 1 + (cycle % 5) as u8;
    let popup = COLORS[cycle % COLORS.len()];
    let sub = COLORS[(cycle + 3) % COLORS.len()];
    let dx = 5 + (cycle % 3) as i32;
    expected_scene(&[
        OracleLayer::window(
            0,
            0,
            100,
            80,
            10,
            8,
            120,
            100,
            pattern_pixels(tag, 120, 100),
        ),
        OracleLayer::solid(-10 + dx, -3, 20, 15, sub).clipped(0, 0, 100, 80),
        OracleLayer::solid(20, 20, 30, 20, popup),
    ])
}

#[test]
#[ignore]
fn surface_hierarchy_court_recovery_matrix_and_bounded_resources() {
    let started = Instant::now();
    let cycles = std::env::var("PIKES_SURFACE_HIERARCHY_COURT_CYCLES")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(8)
        .clamp(1, 16);
    let mut sess = SessionProc::launch(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut client = SurfaceClient::connect(&sess.socket_path, false).expect("connect client");
    client
        .create_toplevel(1, "pikes.hierarchy.court")
        .expect("toplevel");
    client.create_decoration(1).expect("decoration");
    client
        .wait_decoration_configure(1, 1, T)
        .expect("decoration server_side configure");
    assert_eq!(client.decoration_configures(1), vec![2]);
    client
        .set_window_geometry(1, 10, 8, 100, 80)
        .expect("window geometry");
    client.commit_empty(1).expect("initial commit");
    client.wait_configure(1, 1, T).expect("configure");
    client.ack_latest_configure(1).expect("ack");
    client.commit_pattern(1, 1, 120, 100).expect("pattern");
    client.create_subsurface(2, 1).expect("subsurface");
    client
        .subsurface_set_position(2, 5, 5)
        .expect("sub position");
    client
        .commit_solid(2, COLORS[3], 20, 15)
        .expect("sub commit");
    client.commit_empty(1).expect("parent commit");
    let spec = PositionerSpec {
        width: 30,
        height: 20,
        anchor_x: 10,
        anchor_y: 10,
        anchor_w: 10,
        anchor_h: 10,
        anchor: 8,
        gravity: 8,
        adjustment: 0,
        offset_x: 0,
        offset_y: 0,
        reactive: false,
    };
    let positioner = client.create_positioner(&spec);
    client.create_popup(3, 1, &positioner).expect("popup");
    client.commit_empty(3).expect("popup initial");
    client
        .wait_popup_configure(3, 1, T)
        .expect("popup configure");
    client.wait_configure(3, 1, T).expect("popup xdg configure");
    let popup_configure = *client.popup_configures(3).last().unwrap();
    assert_eq!(popup_configure, (20, 20, 30, 20));
    client.ack_latest_configure(3).expect("popup ack");
    client
        .commit_solid(3, COLORS[0], 30, 20)
        .expect("popup map");

    let mut epoch = sess.epoch();
    let mut fd_min = usize::MAX;
    let mut fd_max = 0usize;
    let mut rss_max = 0u64;
    let mut hashes = Vec::new();
    let mut transitions = 0u32;
    for cycle in 0..cycles {
        let tag = 1 + (cycle % 5) as u8;
        let popup_color = COLORS[cycle % COLORS.len()];
        let sub_color = COLORS[(cycle + 3) % COLORS.len()];
        let dx = 5 + (cycle % 3) as i32;
        client
            .commit_pattern(1, tag, 120, 100)
            .expect("pattern update");
        client
            .subsurface_set_position(2, dx, 5)
            .expect("sub position");
        client
            .commit_solid(2, sub_color, 20, 15)
            .expect("sub update");
        client.commit_empty(1).expect("parent commit");
        client
            .commit_solid(3, popup_color, 30, 20)
            .expect("popup update");
        let expected = expected_for(cycle);
        wait_output(&sess, epoch, &expected, &format!("cycle {cycle} pre-kill"));
        hashes.push(fnv1a64(&expected));
        let fd = sess.fd_count();
        fd_min = fd_min.min(fd);
        fd_max = fd_max.max(fd);
        rss_max = rss_max.max(sess.rss_kib());
        let status = sess.status();
        let connections = status["active_connection_ids"].clone();
        let accepted = status["accepted_connections"].clone();
        let pid0 = sess.worker_pid();
        sess.kill_worker(Signal::KILL);
        epoch += 1;
        sess.wait_epoch_running(epoch, T);
        sess.wait_output_raw(epoch, &expected, T, &format!("cycle {cycle} restored"));
        transitions += 1;
        let status = sess.status();
        assert_eq!(status["active_connection_ids"], connections);
        assert_eq!(status["accepted_connections"], accepted);
        assert_ne!(sess.worker_pid(), pid0);
        assert!(client.protocol_error().is_none());
        // Post-recovery progress over the original connection.
        let after_color = COLORS[(cycle + 1) % COLORS.len()];
        client
            .commit_solid(3, after_color, 30, 20)
            .expect("post-recovery popup");
        let after = expected_scene(&[
            OracleLayer::window(
                0,
                0,
                100,
                80,
                10,
                8,
                120,
                100,
                pattern_pixels(tag, 120, 100),
            ),
            OracleLayer::solid(-10 + dx, -3, 20, 15, sub_color).clipped(0, 0, 100, 80),
            OracleLayer::solid(20, 20, 30, 20, after_color),
        ]);
        wait_output(
            &sess,
            epoch,
            &after,
            &format!("cycle {cycle} post-recovery progress"),
        );
    }
    assert_eq!(client.popup_done_count(3), 0);
    assert!(client.protocol_error().is_none());
    let elapsed_ms = started.elapsed().as_millis();
    let summary = format!(
        "verdict=PASS backend=software-headless client=real-wayland-shm-scope decoration_mode=server_side cycles={cycles} \
         worker_kill_recoveries={transitions} epoch={epoch} fd_min={fd_min} fd_max={fd_max} \
         rss_max_kib={rss_max} elapsed_ms={elapsed_ms} output_hash_first={:016x} \
         output_hash_last={:016x}\n",
        hashes.first().copied().unwrap_or(0),
        hashes.last().copied().unwrap_or(0),
    );
    write_artifact("surface-hierarchy-recovery", &summary);
    println!("surface-hierarchy-court {summary}");
    sess.quit();
}
