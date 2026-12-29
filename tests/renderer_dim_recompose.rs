//! Default-suite regression for renderer dim background damage: showing an
//! empty special workspace changes the global dim state without changing the
//! visible layer order, so the worker must recompose the full output (including
//! background pixels outside changed layer rectangles) and restore the exact
//! undimmed frame on hide.

mod common;

use std::time::{Duration, Instant};

use common::capture::{array_field, u64_field};
use common::{dim_color, SessionProc, WmFixtureClient};
use pikes::core::control::{ControlCommand, InspectTarget};

const T: Duration = Duration::from_secs(10);
const COL_A: [u8; 4] = [0x10, 0x20, 0x30, 0xFF];
const COL_B: [u8; 4] = [0x40, 0x50, 0x60, 0xFF];

fn ctl_ok(sess: &SessionProc, command: &str) -> String {
    let response = sess.ctl(command);
    assert!(
        response.starts_with("ok"),
        "ctl {command:?} failed: {response}"
    );
    response
}

fn wait_quiet(sess: &SessionProc, what: &str) {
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
}

fn wait_stable_output(sess: &SessionProc, what: &str) -> Vec<u8> {
    wait_quiet(sess, what);
    let deadline = Instant::now() + T;
    let mut last: Option<Vec<u8>> = None;
    let mut stable_since = Instant::now();
    loop {
        if let Some((_, pixels)) = sess.read_output() {
            if last.as_ref() == Some(&pixels) {
                if stable_since.elapsed() >= Duration::from_millis(60) {
                    return pixels;
                }
            } else {
                last = Some(pixels);
                stable_since = Instant::now();
            }
        }
        assert!(
            Instant::now() < deadline,
            "timeout waiting for stable output {what}"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn special_dim_background_damage_recomposes_full_frame() {
    let sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);

    let mut a = WmFixtureClient::connect(&sess.socket_path, false).expect("connect A");
    a.set_title("dim-bg-a");
    a.set_app_id("pikes.dim.a");
    a.commit_solid(COL_A, 160, 120, T).expect("commit A");
    let mut b = WmFixtureClient::connect(&sess.socket_path, false).expect("connect B");
    b.set_title("dim-bg-b");
    b.set_app_id("pikes.dim.b");
    b.commit_solid(COL_B, 160, 120, T).expect("commit B");
    sess.wait_status(
        |s| {
            s.get("wm_windows") == Some(&"2".to_string())
                && s.get("wm_visible") == Some(&"2".to_string())
        },
        T,
        "two mapped windows",
    );
    let workspace = sess.control_cmd(&ControlCommand::Inspect {
        target: InspectTarget::Workspace,
    });
    let ids: Vec<u64> = array_field(&workspace, "windows")
        .iter()
        .map(|window| u64_field(window, "window_id"))
        .collect();
    assert_eq!(ids.len(), 2);
    for id in ids {
        ctl_ok(&sess, &format!("omarchy-toggle-float {id}"));
    }
    wait_quiet(&sess, "floating windows");
    let baseline = wait_stable_output(&sess, "normal two-window baseline");
    let background = pikes::backend::software::BACKGROUND;
    assert_eq!(
        baseline[0..4],
        background[..],
        "normal scene background pixel"
    );

    ctl_ok(&sess, "omarchy-toggle-special qconsole");
    wait_quiet(&sess, "qconsole shown");
    let dim_bg = dim_color(background, 153);
    let dimmed = wait_stable_output(&sess, "dimmed qconsole scene");
    assert_eq!(
        dimmed[0..4],
        dim_bg[..],
        "background outside layer rects must be dimmed on special show"
    );
    sess.wait_output_raw(1, &dimmed, T, "stable dimmed frame");

    ctl_ok(&sess, "omarchy-toggle-special qconsole");
    wait_quiet(&sess, "qconsole hidden");
    let restored = wait_stable_output(&sess, "restored normal scene");
    assert_eq!(
        restored, baseline,
        "hiding the special workspace must restore the exact normal frame"
    );
    sess.wait_output_raw(1, &baseline, T, "restored exact baseline");
}
