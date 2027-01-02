//! D239 damage-proportional retained snapshot tests (default copy transport).
//!
//! Every incremental sequence is checked against an independently constructed
//! full-surface output oracle and, where noted, against the immutable full
//! snapshot path (arena transport). Ownership gates are exercised with a paused
//! in-flight worker, a quarantined retired worker, a pending capture, lock and
//! recovery.

mod common;

use std::fs::File;
use std::os::unix::fs::FileExt;
use std::path::PathBuf;
use std::time::Duration;

use common::capture::{array_field, capture_request_json};
use common::{
    expected_empty_output, make_memfd, BufferSpec, FixtureClient, FixtureLayer, LayerFixtureClient,
    LockFixtureClient, SessionProc, WmFixtureClient,
};
use pikes::core::control::{ControlCommand, InspectTarget};
use pikes::core::OUTPUT_WIDTH;
use rustix::process::Signal;
use wayland_client::protocol::wl_shm;

const T: Duration = Duration::from_secs(10);
const W: u32 = 40;
const H: u32 = 30;
const A: [u8; 4] = [0x20, 0x40, 0x60, 0xFF];
const B: [u8; 4] = [0x90, 0x30, 0x50, 0xFF];
const C: [u8; 4] = [0xC0, 0x40, 0x30, 0xFF];
const D: [u8; 4] = [0x30, 0xC0, 0x70, 0xFF];
const E: [u8; 4] = [0x70, 0x30, 0xC0, 0xFF];
const F: [u8; 4] = [0xE0, 0xE0, 0x40, 0xFF];
const G: [u8; 4] = [0x40, 0xE0, 0xE0, 0xFF];
const H_COL: [u8; 4] = [0xE0, 0x40, 0xE0, 0xFF];
const LOCK_COL: [u8; 4] = [0x12, 0x34, 0x56, 0xFF];
const LAYER_ANCHOR_TOP_LEFT: u32 = 1 | 4;
const LAYER_SIZE: u32 = 8;

fn set_pixel(out: &mut [u8], x: u32, y: u32, color: [u8; 4]) {
    let index = ((y * OUTPUT_WIDTH + x) * 4) as usize;
    out[index..index + 4].copy_from_slice(&[color[0], color[1], color[2], 0xFF]);
}

fn fill_surface(out: &mut [u8], width: u32, height: u32, color: [u8; 4]) {
    for y in 0..height {
        for x in 0..width {
            set_pixel(out, x, y, color);
        }
    }
}

fn solid_output(color: [u8; 4], width: u32, height: u32) -> Vec<u8> {
    let mut out = expected_empty_output();
    fill_surface(&mut out, width, height, color);
    out
}

fn apply_patch(out: &mut [u8], rect: (u32, u32, u32, u32), color: [u8; 4]) {
    let (x, y, w, h) = rect;
    for oy in y..y + h {
        for ox in x..x + w {
            set_pixel(out, ox, oy, color);
        }
    }
}

fn write_image(file: &File, width: u32, height: u32, color: [u8; 4]) {
    let pixels: Vec<u8> = (0..width * height)
        .flat_map(|_| [color[0], color[1], color[2], 0xFF])
        .collect();
    file.write_all_at(&pixels, 0).expect("write image");
}

fn write_image_patch(file: &File, width: u32, rect: (u32, u32, u32, u32), color: [u8; 4]) {
    let (x, y, w, h) = rect;
    let row: Vec<u8> = (0..w)
        .flat_map(|_| [color[0], color[1], color[2], 0xFF])
        .collect();
    for oy in y..y + h {
        let offset = ((oy * width + x) * 4) as u64;
        file.write_all_at(&row, offset).expect("write patch row");
    }
}

fn quiet(sess: &SessionProc, what: &str) -> std::collections::BTreeMap<String, String> {
    sess.wait_status(
        |s| {
            s.get("phase").is_some_and(|v| v == "running")
                && s.get("restoring").is_some_and(|v| v == "0")
                && s.get("in_flight").is_some_and(|v| v == "0")
                && s.get("pending_callbacks").is_some_and(|v| v == "0")
        },
        T,
        what,
    )
}

fn commit_custom(
    client: &mut FixtureClient,
    buffer: &wayland_client::protocol::wl_buffer::WlBuffer,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
) {
    let released = client.released_count();
    let seq = client
        .begin_frame_region_with_buffer(buffer, x, y, w, h)
        .expect("commit custom buffer");
    client.wait_callback(seq, T).expect("custom callback");
    client
        .wait_released(released + 1, T)
        .expect("custom release");
}

fn release_from_marker(marker: &std::path::Path) {
    let mut s = marker.as_os_str().to_os_string();
    s.push(".release");
    std::fs::write(PathBuf::from(s), b"go\n").expect("write release");
}

fn proc_io_bytes(pid: u32, field: &str) -> u64 {
    let text = std::fs::read_to_string(format!("/proc/{pid}/io")).unwrap_or_default();
    text.lines()
        .find_map(|line| line.strip_prefix(&format!("{field}:")))
        .and_then(|value| value.trim().parse().ok())
        .unwrap_or(0)
}

fn patch_bytes(rect: (u32, u32, u32, u32)) -> u64 {
    u64::from(rect.2 * rect.3 * 4)
}

#[test]
fn incremental_retained_snapshots_are_damage_proportional_and_byte_exact() {
    let mut sess = SessionProc::launch(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut client = WmFixtureClient::connect(&sess.socket_path, false).expect("fixture");

    client.commit_solid(A, W, H, T).expect("initial full");
    sess.wait_output_raw(1, &solid_output(A, W, H), T, "initial solid");
    quiet(&sess, "initial quiet");
    let st = sess.status();
    assert_eq!(st["snapshots"], "1");
    assert_eq!(st["snapshot_incremental_updates"], "0");
    assert!(sess.val_u64("snapshot_full_copies") >= 1);

    let before_copied = sess.val_u64("snapshot_bytes_copied");
    let before_inc = sess.val_u64("snapshot_incremental_updates");
    let before_full = sess.val_u64("snapshot_full_copies");
    let before_created = sess.val_u64("snapshots_created");
    let rect_b = (5u32, 4u32, 20u32, 15u32);
    client
        .commit_solid_region(B, W, H, rect_b, T)
        .expect("partial B");
    let mut expected = solid_output(A, W, H);
    apply_patch(&mut expected, rect_b, B);
    sess.wait_output_raw(1, &expected, T, "partial B oracle");
    let st = quiet(&sess, "partial B quiet");
    assert_eq!(
        sess.val_u64("snapshot_bytes_copied") - before_copied,
        u64::from(rect_b.2 * rect_b.3 * 4),
        "partial 20x15 update must copy 300 px / 1,200 B, not 4,800 B"
    );
    assert_eq!(sess.val_u64("snapshot_incremental_updates"), before_inc + 1);
    assert_eq!(sess.val_u64("snapshot_full_copies"), before_full);
    assert_eq!(sess.val_u64("snapshots_created"), before_created);
    assert_eq!(st["snapshots"], "1");

    let before_copied = sess.val_u64("snapshot_bytes_copied");
    let before_inc = sess.val_u64("snapshot_incremental_updates");
    let before_full = sess.val_u64("snapshot_full_copies");
    let rect_c = (21u32, 10u32, 10u32, 5u32);
    client
        .commit_solid_region(C, W, H, rect_c, T)
        .expect("partial C");
    apply_patch(&mut expected, rect_c, C);
    sess.wait_output_raw(1, &expected, T, "partial C oracle");
    quiet(&sess, "partial C quiet");
    assert_eq!(
        sess.val_u64("snapshot_bytes_copied") - before_copied,
        u64::from(rect_c.2 * rect_c.3 * 4),
        "different partial rect must copy only 50 px / 200 B"
    );
    assert_eq!(sess.val_u64("snapshot_incremental_updates"), before_inc + 1);
    assert_eq!(sess.val_u64("snapshot_full_copies"), before_full);
    assert_eq!(sess.status()["snapshots"], "1");

    // Full-surface damage falls back to a fresh full snapshot (new SnapshotId).
    let before_copied = sess.val_u64("snapshot_bytes_copied");
    let before_inc = sess.val_u64("snapshot_incremental_updates");
    let before_full = sess.val_u64("snapshot_full_copies");
    let before_created = sess.val_u64("snapshots_created");
    client.commit_solid(D, W, H, T).expect("full damage");
    sess.wait_output_raw(1, &solid_output(D, W, H), T, "full damage oracle");
    quiet(&sess, "full damage quiet");
    assert_eq!(
        sess.val_u64("snapshot_bytes_copied") - before_copied,
        u64::from(W * H * 4)
    );
    assert_eq!(sess.val_u64("snapshot_incremental_updates"), before_inc);
    assert_eq!(sess.val_u64("snapshot_full_copies"), before_full + 1);
    assert_eq!(sess.val_u64("snapshots_created"), before_created + 1);
    assert_eq!(sess.status()["snapshots"], "1");

    // Empty/unknown client damage normalizes conservatively to a full snapshot.
    let before_copied = sess.val_u64("snapshot_bytes_copied");
    let before_inc = sess.val_u64("snapshot_incremental_updates");
    let before_full = sess.val_u64("snapshot_full_copies");
    let before_created = sess.val_u64("snapshots_created");
    client
        .commit_solid_no_damage(E, W, H, T)
        .expect("empty damage");
    sess.wait_output_raw(1, &solid_output(E, W, H), T, "empty damage oracle");
    quiet(&sess, "empty damage quiet");
    assert_eq!(
        sess.val_u64("snapshot_bytes_copied") - before_copied,
        u64::from(W * H * 4)
    );
    assert_eq!(sess.val_u64("snapshot_incremental_updates"), before_inc);
    assert_eq!(sess.val_u64("snapshot_full_copies"), before_full + 1);
    assert_eq!(sess.val_u64("snapshots_created"), before_created + 1);
    assert_eq!(sess.status()["snapshots"], "1");
    assert_eq!(sess.status()["rejected_commits"], "0");
    sess.quit();
}

#[test]
fn incremental_snapshot_output_matches_immutable_arena_reference() {
    let mut copy_sess = SessionProc::launch(1000, 3000, None);
    let mut arena_sess = SessionProc::launch_with_snapshot_transport("arena");
    copy_sess.wait_epoch_running(1, T);
    arena_sess.wait_epoch_running(1, T);
    let mut copy_client = WmFixtureClient::connect(&copy_sess.socket_path, false).expect("copy");
    let mut arena_client = WmFixtureClient::connect(&arena_sess.socket_path, false).expect("arena");

    let rect_b = (5u32, 4u32, 20u32, 15u32);
    let rect_c = (21u32, 10u32, 10u32, 5u32);
    let mut expected = solid_output(A, W, H);
    copy_client.commit_solid(A, W, H, T).expect("copy initial");
    arena_client
        .commit_solid(A, W, H, T)
        .expect("arena initial");
    copy_sess.wait_output_raw(1, &expected, T, "copy initial");
    arena_sess.wait_output_raw(1, &expected, T, "arena initial");

    copy_client
        .commit_solid_region(B, W, H, rect_b, T)
        .expect("copy B");
    arena_client
        .commit_solid_region(B, W, H, rect_b, T)
        .expect("arena B");
    apply_patch(&mut expected, rect_b, B);
    let (_, copy_pixels) = copy_sess.wait_output_raw(1, &expected, T, "copy B");
    let (_, arena_pixels) = arena_sess.wait_output_raw(1, &expected, T, "arena B");
    assert_eq!(
        copy_pixels, arena_pixels,
        "B byte-exact vs full snapshot path"
    );

    copy_client
        .commit_solid_region(C, W, H, rect_c, T)
        .expect("copy C");
    arena_client
        .commit_solid_region(C, W, H, rect_c, T)
        .expect("arena C");
    apply_patch(&mut expected, rect_c, C);
    let (_, copy_pixels) = copy_sess.wait_output_raw(1, &expected, T, "copy C");
    let (_, arena_pixels) = arena_sess.wait_output_raw(1, &expected, T, "arena C");
    assert_eq!(
        copy_pixels, arena_pixels,
        "C byte-exact vs full snapshot path"
    );
    assert!(copy_sess.val_u64("snapshot_incremental_updates") >= 2);
    assert_eq!(arena_sess.val_u64("snapshot_incremental_updates"), 0);
    copy_sess.quit();
    arena_sess.quit();
}

#[test]
fn alternating_buffers_format_resize_and_surface_reuse_fallbacks() {
    let mut sess = SessionProc::launch(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut client = FixtureClient::connect(&sess.socket_path).expect("fixture");
    let size = (W * H * 4) as u64;
    let file1 = make_memfd("pikes-d239-a", size);
    let file2 = make_memfd("pikes-d239-b", size);
    write_image(&file1, W, H, A);
    write_image(&file2, W, H, A);
    let (_pool1, buffer1) = client.create_pool_buffer(
        &file1,
        BufferSpec {
            pool_size: size as i32,
            offset: 0,
            width: W as i32,
            height: H as i32,
            stride: (W * 4) as i32,
            format: wl_shm::Format::Xrgb8888,
        },
    );
    let (_pool2, buffer2) = client.create_pool_buffer(
        &file2,
        BufferSpec {
            pool_size: size as i32,
            offset: 0,
            width: W as i32,
            height: H as i32,
            stride: (W * 4) as i32,
            format: wl_shm::Format::Xrgb8888,
        },
    );
    commit_custom(&mut client, &buffer1, 0, 0, W as i32, H as i32);
    let mut expected = solid_output(A, W, H);
    sess.wait_output_raw(1, &expected, T, "initial buffer1");
    quiet(&sess, "initial buffer1 quiet");
    assert!(sess.val_u64("snapshot_full_copies") >= 1);

    // Alternate to a second client buffer with the same geometry: only the
    // damaged rows are copied into the retained mutable snapshot.
    let before_copied = sess.val_u64("snapshot_bytes_copied");
    let before_inc = sess.val_u64("snapshot_incremental_updates");
    let before_full = sess.val_u64("snapshot_full_copies");
    let before_created = sess.val_u64("snapshots_created");
    let rect_b = (5u32, 4u32, 20u32, 15u32);
    write_image_patch(&file2, W, rect_b, B);
    commit_custom(&mut client, &buffer2, 5, 4, 20, 15);
    apply_patch(&mut expected, rect_b, B);
    sess.wait_output_raw(1, &expected, T, "buffer2 partial");
    quiet(&sess, "buffer2 partial quiet");
    assert_eq!(
        sess.val_u64("snapshot_bytes_copied") - before_copied,
        u64::from(rect_b.2 * rect_b.3 * 4)
    );
    assert_eq!(sess.val_u64("snapshot_incremental_updates"), before_inc + 1);
    assert_eq!(sess.val_u64("snapshot_full_copies"), before_full);
    assert_eq!(sess.val_u64("snapshots_created"), before_created);

    // Alternate back to buffer1 with another partial rect.
    let before_copied = sess.val_u64("snapshot_bytes_copied");
    let before_inc = sess.val_u64("snapshot_incremental_updates");
    let rect_c = (21u32, 10u32, 10u32, 5u32);
    write_image(&file1, W, H, A);
    write_image_patch(&file1, W, rect_b, B);
    write_image_patch(&file1, W, rect_c, C);
    commit_custom(&mut client, &buffer1, 21, 10, 10, 5);
    apply_patch(&mut expected, rect_c, C);
    sess.wait_output_raw(1, &expected, T, "buffer1 second partial");
    quiet(&sess, "buffer1 second partial quiet");
    assert_eq!(
        sess.val_u64("snapshot_bytes_copied") - before_copied,
        u64::from(rect_c.2 * rect_c.3 * 4)
    );
    assert_eq!(sess.val_u64("snapshot_incremental_updates"), before_inc + 1);

    // Format change (ARGB8888) forces a fresh full snapshot; a following ARGB
    // partial update may then be incremental again.
    let file3 = make_memfd("pikes-d239-argb", size);
    let pixel_a = [expected[0], expected[1], expected[2], 0xFF];
    write_image(&file3, W, H, [expected[0], expected[1], expected[2], 0xFF]);
    for y in 0..H {
        for x in 0..W {
            let index = ((y * OUTPUT_WIDTH + x) * 4) as usize;
            let color = [
                expected[index],
                expected[index + 1],
                expected[index + 2],
                0xFF,
            ];
            let off = (((y * W + x) * 4) as usize) as u64;
            file3.write_all_at(&color, off).expect("write argb pixel");
        }
    }
    let _ = pixel_a;
    let (_pool3, buffer3) = client.create_pool_buffer(
        &file3,
        BufferSpec {
            pool_size: size as i32,
            offset: 0,
            width: W as i32,
            height: H as i32,
            stride: (W * 4) as i32,
            format: wl_shm::Format::Argb8888,
        },
    );
    let before_copied = sess.val_u64("snapshot_bytes_copied");
    let before_inc = sess.val_u64("snapshot_incremental_updates");
    let before_full = sess.val_u64("snapshot_full_copies");
    let before_created = sess.val_u64("snapshots_created");
    commit_custom(&mut client, &buffer3, 0, 0, W as i32, H as i32);
    sess.wait_output_raw(1, &expected, T, "argb full fallback");
    quiet(&sess, "argb full fallback quiet");
    assert_eq!(
        sess.val_u64("snapshot_bytes_copied") - before_copied,
        u64::from(W * H * 4)
    );
    assert_eq!(sess.val_u64("snapshot_incremental_updates"), before_inc);
    assert_eq!(sess.val_u64("snapshot_full_copies"), before_full + 1);
    assert_eq!(sess.val_u64("snapshots_created"), before_created + 1);

    let before_copied = sess.val_u64("snapshot_bytes_copied");
    let before_inc = sess.val_u64("snapshot_incremental_updates");
    let before_created = sess.val_u64("snapshots_created");
    let rect_d = (10u32, 10u32, 10u32, 10u32);
    write_image_patch(&file3, W, rect_d, D);
    commit_custom(&mut client, &buffer3, 10, 10, 10, 10);
    apply_patch(&mut expected, rect_d, D);
    sess.wait_output_raw(1, &expected, T, "argb partial");
    quiet(&sess, "argb partial quiet");
    assert_eq!(
        sess.val_u64("snapshot_bytes_copied") - before_copied,
        u64::from(rect_d.2 * rect_d.3 * 4)
    );
    assert_eq!(sess.val_u64("snapshot_incremental_updates"), before_inc + 1);
    assert_eq!(sess.val_u64("snapshots_created"), before_created);

    // Geometry change forces a full snapshot; partial updates on the new size
    // then use the fresh mutable master.
    let rw = 60u32;
    let rh = 40u32;
    let size_r = (rw * rh * 4) as u64;
    let file4 = make_memfd("pikes-d239-resize", size_r);
    write_image(&file4, rw, rh, E);
    let (_pool4, buffer4) = client.create_pool_buffer(
        &file4,
        BufferSpec {
            pool_size: size_r as i32,
            offset: 0,
            width: rw as i32,
            height: rh as i32,
            stride: (rw * 4) as i32,
            format: wl_shm::Format::Xrgb8888,
        },
    );
    let before_copied = sess.val_u64("snapshot_bytes_copied");
    let before_inc = sess.val_u64("snapshot_incremental_updates");
    let before_created = sess.val_u64("snapshots_created");
    commit_custom(&mut client, &buffer4, 0, 0, rw as i32, rh as i32);
    let mut expected_resized = solid_output(E, rw, rh);
    sess.wait_output_raw(1, &expected_resized, T, "resize full fallback");
    quiet(&sess, "resize full fallback quiet");
    assert_eq!(
        sess.val_u64("snapshot_bytes_copied") - before_copied,
        u64::from(rw * rh * 4)
    );
    assert_eq!(sess.val_u64("snapshot_incremental_updates"), before_inc);
    assert_eq!(sess.val_u64("snapshots_created"), before_created + 1);

    let before_copied = sess.val_u64("snapshot_bytes_copied");
    let before_inc = sess.val_u64("snapshot_incremental_updates");
    let rect_f = (10u32, 10u32, 20u32, 10u32);
    write_image_patch(&file4, rw, rect_f, F);
    commit_custom(&mut client, &buffer4, 10, 10, 20, 10);
    apply_patch(&mut expected_resized, rect_f, F);
    sess.wait_output_raw(1, &expected_resized, T, "resize partial");
    quiet(&sess, "resize partial quiet");
    assert_eq!(
        sess.val_u64("snapshot_bytes_copied") - before_copied,
        u64::from(rect_f.2 * rect_f.3 * 4)
    );
    assert_eq!(sess.val_u64("snapshot_incremental_updates"), before_inc + 1);

    // Surface destroy releases the retained snapshot and forgets the mapping;
    // a recreated surface starts with a fresh full snapshot.
    client.destroy_surface().expect("destroy surface");
    sess.wait_status(|s| s["snapshots"] == "0", T, "snapshot released");
    client.create_role_surface().expect("recreate surface");
    let size5 = 30u32 * 20 * 4;
    let file5 = make_memfd("pikes-d239-recreated", u64::from(size5));
    write_image(&file5, 30, 20, G);
    let (_pool5, buffer5) = client.create_pool_buffer(
        &file5,
        BufferSpec {
            pool_size: size5 as i32,
            offset: 0,
            width: 30,
            height: 20,
            stride: 120,
            format: wl_shm::Format::Xrgb8888,
        },
    );
    let before_created = sess.val_u64("snapshots_created");
    let before_full = sess.val_u64("snapshot_full_copies");
    let before_inc = sess.val_u64("snapshot_incremental_updates");
    commit_custom(&mut client, &buffer5, 0, 0, 30, 20);
    let mut expected_new = solid_output(G, 30, 20);
    sess.wait_output_raw(1, &expected_new, T, "recreated surface");
    quiet(&sess, "recreated surface quiet");
    assert_eq!(sess.val_u64("snapshots_created"), before_created + 1);
    assert_eq!(sess.val_u64("snapshot_full_copies"), before_full + 1);
    assert_eq!(sess.val_u64("snapshot_incremental_updates"), before_inc);
    let before_copied = sess.val_u64("snapshot_bytes_copied");
    let before_inc = sess.val_u64("snapshot_incremental_updates");
    let rect_h = (4u32, 4u32, 10u32, 8u32);
    write_image_patch(&file5, 30, rect_h, H_COL);
    commit_custom(&mut client, &buffer5, 4, 4, 10, 8);
    apply_patch(&mut expected_new, rect_h, H_COL);
    sess.wait_output_raw(1, &expected_new, T, "recreated partial");
    quiet(&sess, "recreated partial quiet");
    assert_eq!(
        sess.val_u64("snapshot_bytes_copied") - before_copied,
        u64::from(rect_h.2 * rect_h.3 * 4)
    );
    assert_eq!(sess.val_u64("snapshot_incremental_updates"), before_inc + 1);
    sess.quit();
}

#[test]
fn in_flight_compact_present_allows_continuous_same_surface_updates() {
    // An incremental Present carries an immutable compact patch descriptor, so
    // a second partial commit while it is unacknowledged may still rewrite the
    // mutable master in place.
    let mut sess = SessionProc::launch(1500, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut client = WmFixtureClient::connect(&sess.socket_path, false).expect("fixture");
    client.commit_solid(A, W, H, T).expect("initial A");
    sess.wait_output_raw(1, &solid_output(A, W, H), T, "initial A");
    let epoch0 = sess.epoch();
    sess.arm_fault("recv_pause");
    sess.kill_worker(Signal::KILL);
    sess.wait_epoch_running(epoch0 + 1, T);
    sess.wait_status(
        |s| s["restoring"] == "0" && s["in_flight"] == "0",
        T,
        "replacement restored before pause",
    );
    sess.wait_output_raw(epoch0 + 1, &solid_output(A, W, H), T, "restored A");
    quiet(&sess, "before paused commit");

    let before_copied = sess.val_u64("snapshot_bytes_copied");
    let before_inc = sess.val_u64("snapshot_incremental_updates");
    let before_full = sess.val_u64("snapshot_full_copies");
    let rect_b = (5u32, 4u32, 20u32, 15u32);
    let (seq_b, rel_b) = client
        .begin_solid_region(B, W, H, rect_b)
        .expect("begin partial B");
    let marker = sess.wait_fault_marker(T);
    assert!(marker.exists(), "worker must pause at recv boundary");
    client.wait_released(rel_b + 1, T).expect("release B");
    let st = sess.status();
    assert_eq!(
        sess.val_u64("snapshot_bytes_copied") - before_copied,
        u64::from(rect_b.2 * rect_b.3 * 4)
    );
    assert_eq!(sess.val_u64("snapshot_incremental_updates"), before_inc + 1);
    assert_eq!(sess.val_u64("snapshot_full_copies"), before_full);
    assert_eq!(st["in_flight"], "1", "first Present must be in flight");

    // Second partial commit while compact Present B is unacknowledged: B does
    // not read the mutable master, so C stays incremental on the same snapshot.
    let before_copied = sess.val_u64("snapshot_bytes_copied");
    let before_inc = sess.val_u64("snapshot_incremental_updates");
    let before_full = sess.val_u64("snapshot_full_copies");
    let before_created = sess.val_u64("snapshots_created");
    let rect_c = (21u32, 10u32, 10u32, 5u32);
    let (seq_c, rel_c) = client
        .begin_solid_region(C, W, H, rect_c)
        .expect("begin partial C while compact present in flight");
    client.wait_released(rel_c + 1, T).expect("release C");
    sess.wait_status(
        |s| s["commits"].parse::<u64>().unwrap_or(0) >= 2,
        T,
        "second commit accepted",
    );
    assert_eq!(
        sess.val_u64("snapshot_bytes_copied") - before_copied,
        patch_bytes(rect_c),
        "compact in-flight Present leaves the mutable master rewritable"
    );
    assert_eq!(sess.val_u64("snapshot_incremental_updates"), before_inc + 1);
    assert_eq!(sess.val_u64("snapshot_full_copies"), before_full);
    assert_eq!(sess.val_u64("snapshots_created"), before_created);

    release_from_marker(&marker);
    let mut expected = solid_output(A, W, H);
    apply_patch(&mut expected, rect_b, B);
    apply_patch(&mut expected, rect_c, C);
    sess.wait_output_raw(epoch0 + 1, &expected, T, "final B+C output");
    client.wait_callback(seq_b, T).expect("callback B");
    client.wait_callback(seq_c, T).expect("callback C");
    quiet(&sess, "after released in-flight present");

    // Once idle again, partial updates resume incremental copying.
    let before_copied = sess.val_u64("snapshot_bytes_copied");
    let before_inc = sess.val_u64("snapshot_incremental_updates");
    let rect_d = (10u32, 10u32, 10u32, 10u32);
    client
        .commit_solid_region(D, W, H, rect_d, T)
        .expect("partial D after recovery");
    apply_patch(&mut expected, rect_d, D);
    sess.wait_output_raw(epoch0 + 1, &expected, T, "post-recovery partial D");
    quiet(&sess, "post-recovery partial D quiet");
    assert_eq!(
        sess.val_u64("snapshot_bytes_copied") - before_copied,
        u64::from(rect_d.2 * rect_d.3 * 4)
    );
    assert_eq!(sess.val_u64("snapshot_incremental_updates"), before_inc + 1);
    sess.quit();
}

#[test]
fn unrelated_in_flight_present_allows_incremental_other_surface() {
    let mut sess = SessionProc::launch(1500, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut a = WmFixtureClient::connect(&sess.socket_path, false).expect("client A");
    let mut b = WmFixtureClient::connect(&sess.socket_path, false).expect("client B");
    a.commit_solid(A, W, H, T).expect("initial A");
    b.commit_solid(D, 10, 10, T).expect("initial B");
    let mut expected = solid_output(A, W, H);
    apply_patch(&mut expected, (0, 0, 10, 10), D);
    sess.wait_output_raw(1, &expected, T, "two-window initial");
    quiet(&sess, "two-window quiet");

    // Restart the worker so the next Present pauses after importing it.
    let epoch0 = sess.epoch();
    sess.arm_fault("after_import_pause");
    sess.kill_worker(Signal::KILL);
    sess.wait_epoch_running(epoch0 + 1, T);
    sess.wait_status(
        |s| s["restoring"] == "0" && s["in_flight"] == "0" && s["retired_workers"] == "0",
        T,
        "replacement restored and retired reaped",
    );
    sess.wait_output_raw(epoch0 + 1, &expected, T, "restored two windows");
    quiet(&sess, "restored two-window quiet");

    // Surface A's Present is imported and consumed while the worker is paused;
    // its snapshot id is an active reader for the whole in-flight interval.
    let rect_a = (15u32, 10u32, 20u32, 10u32);
    let (seq_a, rel_a) = a
        .begin_solid_region(B, W, H, rect_a)
        .expect("begin partial A");
    let marker = sess.wait_fault_marker(T);
    a.wait_released(rel_a + 1, T).expect("release A");
    assert_eq!(sess.status()["in_flight"], "1", "A Present in flight");

    // A different surface's precise partial update must still rewrite its own
    // mutable snapshot in place instead of copying the full window.
    let before_copied = sess.val_u64("snapshot_bytes_copied");
    let before_inc = sess.val_u64("snapshot_incremental_updates");
    let before_full = sess.val_u64("snapshot_full_copies");
    let before_created = sess.val_u64("snapshots_created");
    let rect_b = (2u32, 2u32, 4u32, 4u32);
    let (seq_b, rel_b) = b
        .begin_solid_region(C, 10, 10, rect_b)
        .expect("begin partial B while A in flight");
    b.wait_released(rel_b + 1, T).expect("release B");
    sess.wait_status(
        |s| {
            s["snapshot_incremental_updates"]
                .parse::<u64>()
                .unwrap_or(0)
                > before_inc
        },
        T,
        "B incremental update while A reader active",
    );
    assert_eq!(
        sess.val_u64("snapshot_bytes_copied") - before_copied,
        u64::from(rect_b.2 * rect_b.3 * 4),
        "unrelated surface copies only its 4x4 damaged pixels"
    );
    assert_eq!(sess.val_u64("snapshot_incremental_updates"), before_inc + 1);
    assert_eq!(sess.val_u64("snapshot_full_copies"), before_full);
    assert_eq!(
        sess.val_u64("snapshots_created"),
        before_created,
        "incremental update reuses the same SnapshotId"
    );

    release_from_marker(&marker);
    apply_patch(&mut expected, rect_a, B);
    apply_patch(&mut expected, rect_b, C);
    sess.wait_output_raw(epoch0 + 1, &expected, T, "combined two-window output");
    a.wait_callback(seq_a, T).expect("callback A");
    b.wait_callback(seq_b, T).expect("callback B");
    quiet(&sess, "two-window final quiet");
    sess.quit();
}

#[test]
fn same_surface_compact_present_after_import_allows_incremental_and_recovers() {
    let mut sess = SessionProc::launch(1500, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut client = WmFixtureClient::connect(&sess.socket_path, false).expect("fixture");
    client.commit_solid(A, W, H, T).expect("initial A");
    sess.wait_output_raw(1, &solid_output(A, W, H), T, "initial A");
    quiet(&sess, "initial quiet");

    let epoch0 = sess.epoch();
    sess.arm_fault("after_import_pause");
    sess.kill_worker(Signal::KILL);
    sess.wait_epoch_running(epoch0 + 1, T);
    sess.wait_status(
        |s| s["restoring"] == "0" && s["in_flight"] == "0" && s["retired_workers"] == "0",
        T,
        "replacement restored and retired reaped",
    );
    sess.wait_output_raw(epoch0 + 1, &solid_output(A, W, H), T, "restored A");
    quiet(&sess, "restored quiet");

    let rect_b = (5u32, 4u32, 20u32, 15u32);
    let before_copied = sess.val_u64("snapshot_bytes_copied");
    let before_inc = sess.val_u64("snapshot_incremental_updates");
    let before_full = sess.val_u64("snapshot_full_copies");
    let (seq_b, rel_b) = client
        .begin_solid_region(B, W, H, rect_b)
        .expect("begin partial B");
    let marker = sess.wait_fault_marker(T);
    client.wait_released(rel_b + 1, T).expect("release B");
    assert_eq!(sess.status()["in_flight"], "1", "B Present in flight");
    assert_eq!(
        sess.val_u64("snapshot_bytes_copied") - before_copied,
        u64::from(rect_b.2 * rect_b.3 * 4)
    );
    assert_eq!(sess.val_u64("snapshot_incremental_updates"), before_inc + 1);
    assert_eq!(sess.val_u64("snapshot_full_copies"), before_full);

    // The imported compact Present carries the immutable patch descriptor, so a
    // second partial commit while it is unacknowledged stays incremental.
    let rect_c = (21u32, 10u32, 10u32, 5u32);
    let before_copied = sess.val_u64("snapshot_bytes_copied");
    let before_inc = sess.val_u64("snapshot_incremental_updates");
    let before_full = sess.val_u64("snapshot_full_copies");
    let before_created = sess.val_u64("snapshots_created");
    let (seq_c, rel_c) = client
        .begin_solid_region(C, W, H, rect_c)
        .expect("begin partial C while same surface compact present in flight");
    client.wait_released(rel_c + 1, T).expect("release C");
    sess.wait_status(
        |s| s["commits"].parse::<u64>().unwrap_or(0) >= 3,
        T,
        "second partial accepted while compact present in flight",
    );
    assert_eq!(
        sess.val_u64("snapshot_bytes_copied") - before_copied,
        patch_bytes(rect_c),
        "compact in-flight Present does not block the same surface master"
    );
    assert_eq!(sess.val_u64("snapshot_incremental_updates"), before_inc + 1);
    assert_eq!(sess.val_u64("snapshot_full_copies"), before_full);
    assert_eq!(sess.val_u64("snapshots_created"), before_created);

    release_from_marker(&marker);
    let mut expected = solid_output(A, W, H);
    apply_patch(&mut expected, rect_b, B);
    apply_patch(&mut expected, rect_c, C);
    sess.wait_output_raw(epoch0 + 1, &expected, T, "combined B+C output");
    client.wait_callback(seq_b, T).expect("callback B");
    client.wait_callback(seq_c, T).expect("callback C");
    quiet(&sess, "in-flight cleared quiet");

    // After the compact Present is acknowledged, updates stay incremental.
    let before_copied = sess.val_u64("snapshot_bytes_copied");
    let before_inc = sess.val_u64("snapshot_incremental_updates");
    let before_full = sess.val_u64("snapshot_full_copies");
    let rect_d = (10u32, 10u32, 10u32, 10u32);
    client
        .commit_solid_region(D, W, H, rect_d, T)
        .expect("partial D after in-flight clears");
    apply_patch(&mut expected, rect_d, D);
    sess.wait_output_raw(epoch0 + 1, &expected, T, "post-reader partial D");
    quiet(&sess, "post-reader partial D quiet");
    assert_eq!(
        sess.val_u64("snapshot_bytes_copied") - before_copied,
        u64::from(rect_d.2 * rect_d.3 * 4)
    );
    assert_eq!(sess.val_u64("snapshot_incremental_updates"), before_inc + 1);
    assert_eq!(sess.val_u64("snapshot_full_copies"), before_full);
    sess.quit();
}

#[test]
fn in_flight_full_snapshot_present_forces_full_copy_until_acked() {
    // A Present that carries the full snapshot fd (here a fresh full-surface
    // commit with no compact patch) is a genuine reader of the mutable master:
    // a partial commit while it is unacknowledged must allocate a fresh full
    // snapshot instead of rewriting the master in place.
    let mut sess = SessionProc::launch(5000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut client = WmFixtureClient::connect(&sess.socket_path, false).expect("fixture");
    client.commit_solid(A, W, H, T).expect("initial A");
    sess.wait_output_raw(1, &solid_output(A, W, H), T, "initial A");
    quiet(&sess, "initial quiet");

    let epoch0 = sess.epoch();
    sess.arm_fault("recv_pause");
    sess.kill_worker(Signal::KILL);
    sess.wait_epoch_running(epoch0 + 1, T);
    sess.wait_status(
        |s| s["restoring"] == "0" && s["in_flight"] == "0" && s["retired_workers"] == "0",
        T,
        "replacement restored and retired reaped",
    );
    sess.wait_output_raw(epoch0 + 1, &solid_output(A, W, H), T, "restored A");
    quiet(&sess, "restored quiet");

    // Full-surface damage allocates a fresh full snapshot with no compact
    // patch; its Present carries the snapshot fd and pauses before import.
    let before_copied = sess.val_u64("snapshot_bytes_copied");
    let before_inc = sess.val_u64("snapshot_incremental_updates");
    let before_full = sess.val_u64("snapshot_full_copies");
    let before_created = sess.val_u64("snapshots_created");
    let (seq_d, rel_d) = client
        .begin_solid_region(D, W, H, (0, 0, W, H))
        .expect("begin full D");
    let marker = sess.wait_fault_marker(T);
    assert!(marker.exists(), "worker paused before full-read Present");
    client.wait_released(rel_d + 1, T).expect("release D");
    assert_eq!(sess.status()["in_flight"], "1", "full Present in flight");
    assert_eq!(
        sess.val_u64("snapshot_bytes_copied") - before_copied,
        u64::from(W * H * 4)
    );
    assert_eq!(sess.val_u64("snapshot_incremental_updates"), before_inc);
    assert_eq!(sess.val_u64("snapshot_full_copies"), before_full + 1);
    assert_eq!(sess.val_u64("snapshots_created"), before_created + 1);

    let before_copied = sess.val_u64("snapshot_bytes_copied");
    let before_inc = sess.val_u64("snapshot_incremental_updates");
    let before_full = sess.val_u64("snapshot_full_copies");
    let before_created = sess.val_u64("snapshots_created");
    let rect_e = (5u32, 4u32, 20u32, 15u32);
    let (seq_e, rel_e) = client
        .begin_solid_region(E, W, H, rect_e)
        .expect("begin partial E while full Present in flight");
    client.wait_released(rel_e + 1, T).expect("release E");
    sess.wait_status(
        |s| s["commits"].parse::<u64>().unwrap_or(0) >= 3,
        T,
        "partial E accepted while full Present in flight",
    );
    assert_eq!(
        sess.val_u64("snapshot_bytes_copied") - before_copied,
        u64::from(W * H * 4),
        "full-read in-flight Present must force a full snapshot copy"
    );
    assert_eq!(sess.val_u64("snapshot_incremental_updates"), before_inc);
    assert_eq!(sess.val_u64("snapshot_full_copies"), before_full + 1);
    assert_eq!(sess.val_u64("snapshots_created"), before_created + 1);

    release_from_marker(&marker);
    let mut expected = solid_output(D, W, H);
    apply_patch(&mut expected, rect_e, E);
    sess.wait_output_raw(epoch0 + 1, &expected, T, "final D+E output");
    client.wait_callback(seq_d, T).expect("callback D");
    client.wait_callback(seq_e, T).expect("callback E");
    quiet(&sess, "full-read in-flight quiet");

    // Once acknowledged, partial updates resume incremental copying.
    let before_copied = sess.val_u64("snapshot_bytes_copied");
    let before_inc = sess.val_u64("snapshot_incremental_updates");
    let before_full = sess.val_u64("snapshot_full_copies");
    let before_created = sess.val_u64("snapshots_created");
    let rect_f = (10u32, 10u32, 10u32, 10u32);
    client
        .commit_solid_region(F, W, H, rect_f, T)
        .expect("partial F after ack");
    apply_patch(&mut expected, rect_f, F);
    sess.wait_output_raw(epoch0 + 1, &expected, T, "post-ack partial F");
    quiet(&sess, "post-ack partial F quiet");
    assert_eq!(
        sess.val_u64("snapshot_bytes_copied") - before_copied,
        patch_bytes(rect_f)
    );
    assert_eq!(sess.val_u64("snapshot_incremental_updates"), before_inc + 1);
    assert_eq!(sess.val_u64("snapshot_full_copies"), before_full);
    assert_eq!(sess.val_u64("snapshots_created"), before_created);
    sess.quit();
}

#[test]
fn continuous_same_surface_updates_are_incremental_while_present_in_flight() {
    let mut sess = SessionProc::launch(5000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut client = WmFixtureClient::connect(&sess.socket_path, false).expect("fixture");
    client.commit_solid(A, W, H, T).expect("initial A");
    sess.wait_output_raw(1, &solid_output(A, W, H), T, "initial A");
    quiet(&sess, "initial quiet");

    let epoch0 = sess.epoch();
    sess.arm_fault("recv_pause");
    sess.kill_worker(Signal::KILL);
    sess.wait_epoch_running(epoch0 + 1, T);
    sess.wait_status(
        |s| s["restoring"] == "0" && s["in_flight"] == "0" && s["retired_workers"] == "0",
        T,
        "replacement restored and retired reaped",
    );
    sess.wait_output_raw(epoch0 + 1, &solid_output(A, W, H), T, "restored A");
    quiet(&sess, "restored quiet");
    let pid = sess.status()["worker_pid"]
        .parse::<u32>()
        .expect("worker pid");

    let before_copied = sess.val_u64("snapshot_bytes_copied");
    let before_inc = sess.val_u64("snapshot_incremental_updates");
    let before_full = sess.val_u64("snapshot_full_copies");
    let before_created = sess.val_u64("snapshots_created");
    let rchar_before = proc_io_bytes(pid, "rchar");
    let mut expected = solid_output(A, W, H);

    let rect_b = (2u32, 2u32, 8u32, 4u32);
    let (seq_b, rel_b) = client
        .begin_solid_region(B, W, H, rect_b)
        .expect("begin paused compact B");
    let marker = sess.wait_fault_marker(T);
    assert!(marker.exists(), "worker paused on compact Present");
    client.wait_released(rel_b + 1, T).expect("release B");
    apply_patch(&mut expected, rect_b, B);
    assert_eq!(sess.status()["in_flight"], "1", "compact Present in flight");
    assert_eq!(
        sess.val_u64("snapshot_bytes_copied") - before_copied,
        patch_bytes(rect_b)
    );
    assert_eq!(sess.val_u64("snapshot_incremental_updates"), before_inc + 1);
    let mut seqs = vec![seq_b];
    let mut copied = before_copied + patch_bytes(rect_b);
    let mut inc = before_inc + 1;
    let steps: [([u8; 4], (u32, u32, u32, u32)); 6] = [
        (C, (2, 2, 8, 4)),
        (D, (12, 2, 8, 4)),
        (E, (4, 4, 8, 4)),
        (F, (20, 10, 8, 4)),
        (G, (22, 12, 8, 4)),
        (H_COL, (2, 2, 8, 4)),
    ];
    for (index, (color, rect)) in steps.iter().enumerate() {
        let (seq, rel) = client
            .begin_solid_region(*color, W, H, *rect)
            .expect("begin continuous partial update");
        client.wait_released(rel + 1, T).expect("release partial");
        apply_patch(&mut expected, *rect, *color);
        copied += patch_bytes(*rect);
        inc += 1;
        let in_flight = (index + 2) as u64;
        sess.wait_status(
            |s| {
                s["snapshot_bytes_copied"].parse::<u64>().unwrap_or(0) == copied
                    && s["snapshot_incremental_updates"]
                        .parse::<u64>()
                        .unwrap_or(0)
                        == inc
                    && s["in_flight"].parse::<u64>().unwrap_or(0) == in_flight
            },
            T,
            "incremental churn commit accepted",
        );
        assert_eq!(sess.val_u64("snapshot_full_copies"), before_full);
        assert_eq!(sess.val_u64("snapshots_created"), before_created);
        seqs.push(seq);
    }

    release_from_marker(&marker);
    sess.wait_output_raw(epoch0 + 1, &expected, T, "final continuous output");
    for seq in seqs {
        client
            .wait_callback(seq, T)
            .expect("continuous frame callback");
    }
    quiet(&sess, "continuous updates quiet");
    let rchar_delta = proc_io_bytes(pid, "rchar") - rchar_before;
    let full_window = u64::from(W * H * 4);
    assert_eq!(sess.val_u64("snapshot_full_copies"), before_full);
    assert_eq!(sess.val_u64("snapshots_created"), before_created);
    assert_eq!(sess.val_u64("snapshot_bytes_copied"), copied);
    assert!(
        rchar_delta < full_window,
        "worker read {rchar_delta} B across 7 compact updates, full window is {full_window} B"
    );
    println!(
        "continuous_incremental updates=7 snapshot_copy_bytes={} worker_rchar_delta={rchar_delta} full_window_bytes={full_window}",
        copied - before_copied
    );
    sess.quit();
}

#[test]
fn retired_quarantined_worker_blocks_in_place_snapshot_mutation() {
    let hold = std::env::temp_dir().join(format!("pikes-d239-hold-{}", std::process::id()));
    let _ = std::fs::remove_file(&hold);
    std::fs::write(&hold, b"").expect("create hold");
    let mut sess = SessionProc::launch_quarantine_hold(300, 3000, &hold);
    sess.wait_epoch_running(1, T);
    let mut client = WmFixtureClient::connect(&sess.socket_path, false).expect("fixture");
    client.commit_solid(A, W, H, T).expect("initial A");
    sess.wait_output_raw(1, &solid_output(A, W, H), T, "initial A");
    quiet(&sess, "initial quiet");
    let epoch0 = sess.epoch();
    sess.kill_worker(Signal::KILL);
    sess.wait_status(
        |s| {
            s.get("epoch").is_some_and(|v| v != &epoch0.to_string())
                && s.get("phase").is_some_and(|v| v == "running")
                && s.get("retired_workers").is_some_and(|v| v == "1")
                && s.get("in_flight").is_some_and(|v| v == "0")
        },
        T,
        "replacement running with retired quarantine",
    );
    let epoch1 = sess.epoch();
    sess.wait_output_raw(epoch1, &solid_output(A, W, H), T, "restored A");

    let before_copied = sess.val_u64("snapshot_bytes_copied");
    let before_inc = sess.val_u64("snapshot_incremental_updates");
    let before_full = sess.val_u64("snapshot_full_copies");
    let before_created = sess.val_u64("snapshots_created");
    let rect_b = (5u32, 4u32, 20u32, 15u32);
    client
        .commit_solid_region(B, W, H, rect_b, T)
        .expect("partial with retired worker");
    let mut expected = solid_output(A, W, H);
    apply_patch(&mut expected, rect_b, B);
    sess.wait_output_raw(epoch1, &expected, T, "retired fallback output");
    quiet(&sess, "retired fallback quiet");
    assert_eq!(
        sess.val_u64("snapshot_bytes_copied") - before_copied,
        u64::from(W * H * 4),
        "a live retired worker must force a full snapshot"
    );
    assert_eq!(sess.val_u64("snapshot_incremental_updates"), before_inc);
    assert_eq!(sess.val_u64("snapshot_full_copies"), before_full + 1);
    assert_eq!(sess.val_u64("snapshots_created"), before_created + 1);

    std::fs::remove_file(&hold).expect("release hold");
    let released = sess.wait_status(
        |s| s["retired_workers"] == "0" && s["in_flight"] == "0",
        T,
        "retired quarantined worker reaped",
    );
    assert_eq!(released["retired_workers"], "0");
    let before_copied = sess.val_u64("snapshot_bytes_copied");
    let before_inc = sess.val_u64("snapshot_incremental_updates");
    let rect_c = (21u32, 10u32, 10u32, 5u32);
    client
        .commit_solid_region(C, W, H, rect_c, T)
        .expect("partial after retire reaped");
    apply_patch(&mut expected, rect_c, C);
    sess.wait_output_raw(epoch1, &expected, T, "post-retire incremental output");
    quiet(&sess, "post-retire quiet");
    assert_eq!(
        sess.val_u64("snapshot_bytes_copied") - before_copied,
        u64::from(rect_c.2 * rect_c.3 * 4)
    );
    assert_eq!(sess.val_u64("snapshot_incremental_updates"), before_inc + 1);
    let _ = std::fs::remove_file(&hold);
    sess.quit();
}

#[test]
fn retired_worker_does_not_block_snapshot_created_after_recovery() {
    let hold = std::env::temp_dir().join(format!("pikes-d316-hold-{}", std::process::id()));
    let _ = std::fs::remove_file(&hold);
    std::fs::write(&hold, b"").expect("create hold");
    let mut sess = SessionProc::launch_quarantine_hold(300, 3000, &hold);
    sess.wait_epoch_running(1, T);
    let mut a = WmFixtureClient::connect(&sess.socket_path, false).expect("client A");
    a.commit_solid(A, W, H, T).expect("initial A");
    let mut expected = solid_output(A, W, H);
    sess.wait_output_raw(1, &expected, T, "initial A");
    quiet(&sess, "initial quiet");

    // Kill the worker and hold its epoch quarantined while epoch1 restores A.
    let epoch0 = sess.epoch();
    sess.kill_worker(Signal::KILL);
    sess.wait_status(
        |s| {
            s.get("epoch").is_some_and(|v| v != &epoch0.to_string())
                && s.get("phase").is_some_and(|v| v == "running")
                && s.get("retired_workers").is_some_and(|v| v == "1")
                && s.get("in_flight").is_some_and(|v| v == "0")
        },
        T,
        "replacement running with retired quarantine",
    );
    let epoch1 = sess.epoch();
    sess.wait_output_raw(epoch1, &expected, T, "restored A");

    // A new client created after recovery has a snapshot that retired epoch0
    // never received; its updates must stay incremental while epoch0 remains
    // quarantined.
    let mut b = WmFixtureClient::connect(&sess.socket_path, false).expect("client B");
    b.commit_solid(D, 10, 10, T).expect("initial B");
    apply_patch(&mut expected, (0, 0, 10, 10), D);
    sess.wait_output_raw(epoch1, &expected, T, "initial B on A");
    quiet(&sess, "initial B quiet");
    assert_eq!(sess.status()["retired_workers"], "1");

    let before_copied = sess.val_u64("snapshot_bytes_copied");
    let before_inc = sess.val_u64("snapshot_incremental_updates");
    let before_full = sess.val_u64("snapshot_full_copies");
    let before_created = sess.val_u64("snapshots_created");
    let rect_b = (2u32, 2u32, 4u32, 4u32);
    b.commit_solid_region(C, 10, 10, rect_b, T)
        .expect("partial B while epoch0 quarantined");
    apply_patch(&mut expected, rect_b, C);
    sess.wait_output_raw(epoch1, &expected, T, "partial B oracle");
    quiet(&sess, "partial B quiet");
    assert_eq!(
        sess.val_u64("snapshot_bytes_copied") - before_copied,
        patch_bytes(rect_b),
        "snapshot created after recovery must stay damage-proportional"
    );
    assert_eq!(sess.val_u64("snapshot_incremental_updates"), before_inc + 1);
    assert_eq!(sess.val_u64("snapshot_full_copies"), before_full);
    assert_eq!(sess.val_u64("snapshots_created"), before_created);
    assert_eq!(sess.status()["retired_workers"], "1");

    // Snapshot A was delivered to retired epoch0, so its in-place rewrite is
    // still blocked and falls back to a full snapshot copy.
    let before_copied = sess.val_u64("snapshot_bytes_copied");
    let before_inc = sess.val_u64("snapshot_incremental_updates");
    let before_full = sess.val_u64("snapshot_full_copies");
    let before_created = sess.val_u64("snapshots_created");
    let rect_a = (20u32, 15u32, 4u32, 4u32);
    a.commit_solid_region(E, W, H, rect_a, T)
        .expect("partial A while epoch0 quarantined");
    apply_patch(&mut expected, rect_a, E);
    sess.wait_output_raw(epoch1, &expected, T, "partial A oracle");
    quiet(&sess, "partial A quiet");
    assert_eq!(
        sess.val_u64("snapshot_bytes_copied") - before_copied,
        u64::from(W * H * 4),
        "a snapshot delivered to the quarantined epoch must force a full copy"
    );
    assert_eq!(sess.val_u64("snapshot_incremental_updates"), before_inc);
    assert_eq!(sess.val_u64("snapshot_full_copies"), before_full + 1);
    assert_eq!(sess.val_u64("snapshots_created"), before_created + 1);
    assert_eq!(sess.status()["retired_workers"], "1");

    // Once the quarantined epoch is reaped, B stays incremental.
    std::fs::remove_file(&hold).expect("release hold");
    sess.wait_status(
        |s| s["retired_workers"] == "0" && s["in_flight"] == "0",
        T,
        "retired quarantined worker reaped",
    );
    let before_copied = sess.val_u64("snapshot_bytes_copied");
    let before_inc = sess.val_u64("snapshot_incremental_updates");
    let before_full = sess.val_u64("snapshot_full_copies");
    let before_created = sess.val_u64("snapshots_created");
    let rect_b2 = (4u32, 4u32, 4u32, 4u32);
    b.commit_solid_region(F, 10, 10, rect_b2, T)
        .expect("partial B after retire reaped");
    apply_patch(&mut expected, rect_b2, F);
    sess.wait_output_raw(epoch1, &expected, T, "post-retire B oracle");
    quiet(&sess, "post-retire B quiet");
    assert_eq!(
        sess.val_u64("snapshot_bytes_copied") - before_copied,
        patch_bytes(rect_b2)
    );
    assert_eq!(sess.val_u64("snapshot_incremental_updates"), before_inc + 1);
    assert_eq!(sess.val_u64("snapshot_full_copies"), before_full);
    assert_eq!(sess.val_u64("snapshots_created"), before_created);
    let _ = std::fs::remove_file(&hold);
    sess.quit();
}

#[test]
fn lock_and_pending_capture_block_mutation_and_recover_byte_exact() {
    let mut sess = SessionProc::launch(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut client = WmFixtureClient::connect(&sess.socket_path, false).expect("fixture");
    client.commit_solid(A, W, H, T).expect("initial A");
    let mut expected = solid_output(A, W, H);
    sess.wait_output_raw(1, &expected, T, "initial A");
    quiet(&sess, "initial quiet");
    let mut lock = LockFixtureClient::connect(&sess.lock_socket_path, false).expect("lock");
    lock.lock_and_commit(LOCK_COL, OUTPUT_WIDTH, 240, T)
        .expect("lock and commit");
    lock.wait_locked(T).expect("locked event");
    sess.wait_output_raw(
        1,
        &solid_output(LOCK_COL, OUTPUT_WIDTH, 240),
        T,
        "locked frame",
    );

    // Ordinary client commit while locked is retained hidden and may not mutate
    // any retained snapshot in place.
    let before_copied = sess.val_u64("snapshot_bytes_copied");
    let before_inc = sess.val_u64("snapshot_incremental_updates");
    let before_full = sess.val_u64("snapshot_full_copies");
    let before_created = sess.val_u64("snapshots_created");
    let rect_b = (5u32, 4u32, 20u32, 15u32);
    client
        .commit_solid_region(B, W, H, rect_b, T)
        .expect("hidden commit while locked");
    sess.wait_status(
        |s| s["commits"].parse::<u64>().unwrap_or(0) >= 2,
        T,
        "hidden commit accepted while locked",
    );
    assert_eq!(
        sess.val_u64("snapshot_bytes_copied") - before_copied,
        u64::from(W * H * 4)
    );
    assert_eq!(sess.val_u64("snapshot_incremental_updates"), before_inc);
    assert_eq!(sess.val_u64("snapshot_full_copies"), before_full + 1);
    assert_eq!(sess.val_u64("snapshots_created"), before_created + 1);
    let (_, locked_pixels) = sess.read_output().expect("locked output");
    assert_eq!(locked_pixels, solid_output(LOCK_COL, OUTPUT_WIDTH, 240));

    lock.unlock_and_destroy().expect("unlock");
    sess.wait_status(
        |s| s["lock_phase"] == "unlocked" && s["locked"] == "0" && s["retired_workers"] == "0",
        T,
        "unlocked with reaped retire list",
    );
    apply_patch(&mut expected, rect_b, B);
    let head = sess.read_output().map(|(h, _)| h);
    let restore_epoch = head.map(|h| h.epoch).unwrap_or(1);
    sess.wait_output_raw(restore_epoch, &expected, T, "restored after unlock");
    quiet(&sess, "after unlock quiet");
    let before_copied = sess.val_u64("snapshot_bytes_copied");
    let before_inc = sess.val_u64("snapshot_incremental_updates");
    let rect_c = (21u32, 10u32, 10u32, 5u32);
    client
        .commit_solid_region(C, W, H, rect_c, T)
        .expect("partial after unlock");
    apply_patch(&mut expected, rect_c, C);
    sess.wait_output_raw(restore_epoch, &expected, T, "post-unlock partial");
    quiet(&sess, "post-unlock partial quiet");
    assert_eq!(
        sess.val_u64("snapshot_bytes_copied") - before_copied,
        u64::from(rect_c.2 * rect_c.3 * 4),
        "unlocked idle session resumes incremental snapshot copies"
    );
    assert_eq!(sess.val_u64("snapshot_incremental_updates"), before_inc + 1);
    sess.quit();

    // Pending capture pin: a capture request queued to a stopped worker pins the
    // snapshot; committing while it is pending must allocate a full snapshot.
    let exe = std::fs::canonicalize(std::env::current_exe().expect("test exe"))
        .expect("canonical test exe");
    let mut sess = SessionProc::launch_with_capture_controller_stall(5000, 3000, &exe);
    sess.wait_epoch_running(1, T);
    let mut client = WmFixtureClient::connect(&sess.socket_path, false).expect("capture fixture");
    client.set_title("d239-capture");
    client.set_app_id("pikes.d239.capture");
    client.commit_solid(A, W, H, T).expect("initial A");
    sess.wait_output_raw(1, &solid_output(A, W, H), T, "capture initial A");
    quiet(&sess, "capture initial quiet");
    let scene = sess.control_cmd(&ControlCommand::Inspect {
        target: InspectTarget::Scene,
    });
    let window_id = array_field(&scene, "layers")
        .iter()
        .filter_map(|layer| layer.field("window_id").and_then(|value| value.as_u64()))
        .find(|window_id| *window_id != 0)
        .expect("scene layer window id");
    sess.kill_worker(Signal::STOP);
    let dir = sess.runtime_dir.clone();
    let request = capture_request_json(window_id, None, None);
    let capture_thread =
        std::thread::spawn(move || pikes::ctl::control_request_with_fd(&dir, &request));
    sess.wait_status(
        |s| s["capture_pending"].parse::<u64>().unwrap_or(0) >= 1,
        T,
        "capture pending",
    );
    let before_copied = sess.val_u64("snapshot_bytes_copied");
    let before_inc = sess.val_u64("snapshot_incremental_updates");
    let before_full = sess.val_u64("snapshot_full_copies");
    let before_created = sess.val_u64("snapshots_created");
    let rect_b = (5u32, 4u32, 20u32, 15u32);
    let (_seq_b, rel_b) = client
        .begin_solid_region(B, W, H, rect_b)
        .expect("commit while capture pending");
    client.wait_released(rel_b + 1, T).expect("release commit");
    sess.wait_status(
        |s| s["snapshot_full_copies"].parse::<u64>().unwrap_or(0) > before_full,
        T,
        "capture-pending full snapshot fallback",
    );
    assert_eq!(
        sess.val_u64("snapshot_bytes_copied") - before_copied,
        u64::from(W * H * 4),
        "pending capture must force a full snapshot copy"
    );
    assert_eq!(sess.val_u64("snapshot_incremental_updates"), before_inc);
    assert_eq!(sess.val_u64("snapshot_full_copies"), before_full + 1);
    assert_eq!(sess.val_u64("snapshots_created"), before_created + 1);

    let epoch0 = sess.epoch();
    sess.kill_worker(Signal::KILL);
    sess.wait_epoch_running(epoch0 + 1, T);
    let capture_result = capture_thread.join().expect("capture thread");
    assert!(
        match &capture_result {
            Ok((_, fd)) => fd.is_none(),
            Err(_) => true,
        },
        "pending capture must not return an image after worker replacement"
    );
    let mut expected = solid_output(A, W, H);
    apply_patch(&mut expected, rect_b, B);
    sess.wait_output_raw(epoch0 + 1, &expected, T, "capture recovery output");
    quiet(&sess, "capture recovery quiet");
    sess.wait_status(
        |s| s["capture_pending"] == "0" && s["retired_workers"] == "0",
        T,
        "capture drained and retired reaped",
    );

    let before_copied = sess.val_u64("snapshot_bytes_copied");
    let before_inc = sess.val_u64("snapshot_incremental_updates");
    let rect_c = (21u32, 10u32, 10u32, 5u32);
    client
        .commit_solid_region(C, W, H, rect_c, T)
        .expect("partial after capture drain");
    apply_patch(&mut expected, rect_c, C);
    sess.wait_output_raw(epoch0 + 1, &expected, T, "post-capture partial");
    quiet(&sess, "post-capture partial quiet");
    assert_eq!(
        sess.val_u64("snapshot_bytes_copied") - before_copied,
        u64::from(rect_c.2 * rect_c.3 * 4)
    );
    assert_eq!(sess.val_u64("snapshot_incremental_updates"), before_inc + 1);
    sess.quit();
}

#[test]
fn pending_capture_of_one_window_keeps_unrelated_window_snapshot_incremental() {
    let exe = std::fs::canonicalize(std::env::current_exe().expect("test exe"))
        .expect("canonical test exe");
    let mut sess = SessionProc::launch_with_capture_controller_stall(5000, 3000, &exe);
    sess.wait_epoch_running(1, T);
    let mut a = WmFixtureClient::connect(&sess.socket_path, false).expect("capture client A");
    a.set_title("d310-capture");
    a.set_app_id("pikes.d310.capture");
    a.commit_solid(A, W, H, T).expect("initial A");
    sess.wait_output_raw(1, &solid_output(A, W, H), T, "capture initial A");
    quiet(&sess, "capture initial quiet");
    let scene = sess.control_cmd(&ControlCommand::Inspect {
        target: InspectTarget::Scene,
    });
    let window_id = array_field(&scene, "layers")
        .iter()
        .filter_map(|layer| layer.field("window_id").and_then(|value| value.as_u64()))
        .find(|window_id| *window_id != 0)
        .expect("scene layer window id");
    let mut b = WmFixtureClient::connect(&sess.socket_path, false).expect("capture client B");
    b.commit_solid(D, 10, 10, T).expect("initial B");
    let mut expected = solid_output(A, W, H);
    apply_patch(&mut expected, (0, 0, 10, 10), D);
    sess.wait_output_raw(1, &expected, T, "two-window initial");
    quiet(&sess, "two-window quiet");

    sess.kill_worker(Signal::STOP);
    let dir = sess.runtime_dir.clone();
    let request = capture_request_json(window_id, None, None);
    let capture_thread =
        std::thread::spawn(move || pikes::ctl::control_request_with_fd(&dir, &request));
    sess.wait_status(
        |s| s["capture_pending"].parse::<u64>().unwrap_or(0) >= 1,
        T,
        "capture A pending",
    );
    let before_copied = sess.val_u64("snapshot_bytes_copied");
    let before_inc = sess.val_u64("snapshot_incremental_updates");
    let before_full = sess.val_u64("snapshot_full_copies");
    let before_created = sess.val_u64("snapshots_created");
    let rect_b = (2u32, 2u32, 4u32, 4u32);
    let (seq_b, rel_b) = b
        .begin_solid_region(C, 10, 10, rect_b)
        .expect("incremental B while A capture pending");
    b.wait_released(rel_b + 1, T).expect("release B");
    sess.wait_status(
        |s| {
            s["snapshot_incremental_updates"]
                .parse::<u64>()
                .unwrap_or(0)
                > before_inc
        },
        T,
        "B incremental while capture of A pending",
    );
    assert_eq!(
        sess.val_u64("snapshot_bytes_copied") - before_copied,
        u64::from(rect_b.2 * rect_b.3 * 4),
        "capture of A must not force a full copy for unrelated window B"
    );
    assert_eq!(sess.val_u64("snapshot_incremental_updates"), before_inc + 1);
    assert_eq!(sess.val_u64("snapshot_full_copies"), before_full);
    assert_eq!(sess.val_u64("snapshots_created"), before_created);
    assert!(
        sess.status()["capture_pending"].parse::<u64>().unwrap_or(0) >= 1,
        "capture of A remains pending after B incremental update"
    );
    apply_patch(&mut expected, rect_b, C);

    let epoch0 = sess.epoch();
    sess.kill_worker(Signal::KILL);
    sess.wait_epoch_running(epoch0 + 1, T);
    let capture_result = capture_thread.join().expect("capture thread");
    assert!(
        match &capture_result {
            Ok((_, fd)) => fd.is_none(),
            Err(_) => true,
        },
        "pending capture must not return an image after worker replacement"
    );
    sess.wait_output_raw(epoch0 + 1, &expected, T, "capture recovery output");
    quiet(&sess, "capture recovery quiet");
    sess.wait_status(
        |s| s["capture_pending"] == "0" && s["retired_workers"] == "0",
        T,
        "capture drained and retired reaped",
    );
    b.wait_callback(seq_b, T).expect("callback B");
    sess.quit();
}

#[test]
fn pending_target_pins_only_its_snapshot_and_unrelated_window_stays_incremental() {
    let mut sess = SessionProc::launch(5000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut b = WmFixtureClient::connect(&sess.socket_path, false).expect("window B");
    b.commit_solid(D, W, H, T).expect("initial B");
    let mut expected = solid_output(D, W, H);
    sess.wait_output_raw(1, &expected, T, "initial B");
    quiet(&sess, "initial B quiet");

    // Configure layer surface A without mapping it yet; its first buffer commit
    // will be deferred into the single pending target while the worker is stalled.
    let mut a =
        LayerFixtureClient::connect(&sess.socket_path, FixtureLayer::Top, "pikes-test", false)
            .expect("layer A");
    a.set_anchor(LAYER_ANCHOR_TOP_LEFT);
    a.set_size(LAYER_SIZE, LAYER_SIZE);
    a.set_margin(0, 0, 0, 0);
    a.set_exclusive_zone(0);
    a.set_keyboard_interactivity(0);
    a.handshake(T).expect("layer A handshake");
    assert_eq!(sess.status()["wm_tx_pending"], "0");

    // Restart the worker so the next incoming Present stalls at the recv boundary.
    let epoch0 = sess.epoch();
    sess.arm_fault("recv_pause");
    sess.kill_worker(Signal::KILL);
    sess.wait_epoch_running(epoch0 + 1, T);
    sess.wait_status(
        |s| s["restoring"] == "0" && s["in_flight"] == "0" && s["retired_workers"] == "0",
        T,
        "replacement restored and retired reaped",
    );
    sess.wait_output_raw(epoch0 + 1, &expected, T, "restored B");
    quiet(&sess, "restored B quiet");

    // Fill the in-flight budget with compact incremental Presents of window B
    // while the paused worker cannot acknowledge them.
    let sat_rect = (10u32, 10u32, 4u32, 4u32);
    let mut marker = None;
    for i in 0..64 {
        let (_, rel) = b
            .begin_solid_region(C, W, H, sat_rect)
            .expect("saturate B partial");
        b.wait_released(rel + 1, T).expect("saturate release");
        if i == 0 {
            let path = sess.wait_fault_marker(T);
            assert!(path.exists(), "worker must pause at recv boundary");
            marker = Some(path);
        }
    }
    let marker = marker.expect("recv pause marker");
    let saturated = sess.wait_status(
        |s| s["in_flight"] == "64" && s["pending_callbacks"] == "64",
        T,
        "64 compact presents in flight",
    );
    assert_eq!(saturated["wm_tx_pending"], "0");

    // A's first buffer commit cannot be admitted: the single pending target now
    // references A's snapshot.
    let a_full_bytes = u64::from(LAYER_SIZE * LAYER_SIZE * 4);
    let before_copied = sess.val_u64("snapshot_bytes_copied");
    let before_inc = sess.val_u64("snapshot_incremental_updates");
    let before_full = sess.val_u64("snapshot_full_copies");
    let before_created = sess.val_u64("snapshots_created");
    let deferred_before_a = sess.val_u64("wm_tx_deferred");
    let (_, rel_a1) = a
        .begin_solid(F, LAYER_SIZE, LAYER_SIZE)
        .expect("layer A first buffer commit");
    a.wait_released(rel_a1 + 1, T).expect("layer A release");
    sess.wait_status(
        |s| s["wm_tx_deferred"].parse::<u64>().unwrap_or(0) > deferred_before_a,
        T,
        "layer A commit deferred into pending target",
    );
    assert_eq!(sess.status()["wm_tx_pending"], "1");
    assert_eq!(sess.val_u64("wm_tx_deferred"), deferred_before_a + 1);
    assert_eq!(
        sess.val_u64("snapshot_bytes_copied") - before_copied,
        a_full_bytes
    );
    assert_eq!(sess.val_u64("snapshot_full_copies"), before_full + 1);
    assert_eq!(sess.val_u64("snapshots_created"), before_created + 1);
    assert_eq!(sess.val_u64("snapshot_incremental_updates"), before_inc);

    // A second partial commit on A while the pending target references A's
    // snapshot must still allocate a full snapshot (not damage-proportional).
    let before_copied = sess.val_u64("snapshot_bytes_copied");
    let before_inc = sess.val_u64("snapshot_incremental_updates");
    let before_full = sess.val_u64("snapshot_full_copies");
    let before_created = sess.val_u64("snapshots_created");
    let deferred_before_a2 = sess.val_u64("wm_tx_deferred");
    let coalesced_before_a2 = sess.val_u64("wm_tx_coalesced");
    let (_, rel_a2) = a
        .begin_solid_region(G, LAYER_SIZE, LAYER_SIZE, (0, 0, 4, 4))
        .expect("layer A second partial commit");
    a.wait_released(rel_a2 + 1, T)
        .expect("layer A second release");
    sess.wait_status(
        |s| s["wm_tx_deferred"].parse::<u64>().unwrap_or(0) > deferred_before_a2,
        T,
        "layer A update deferred while pending target pins its snapshot",
    );
    assert_eq!(sess.status()["wm_tx_pending"], "1");
    assert_eq!(sess.val_u64("wm_tx_deferred"), deferred_before_a2 + 1);
    assert_eq!(sess.val_u64("wm_tx_coalesced"), coalesced_before_a2 + 1);
    assert_eq!(
        sess.val_u64("snapshot_bytes_copied") - before_copied,
        a_full_bytes,
        "pending target referencing A's snapshot must force a full copy for A"
    );
    assert_eq!(sess.val_u64("snapshot_full_copies"), before_full + 1);
    assert_eq!(sess.val_u64("snapshots_created"), before_created + 1);
    assert_eq!(sess.val_u64("snapshot_incremental_updates"), before_inc);

    // Blank the output while the pending target remains deferred. Blanked scene
    // admission bypasses queue saturation without retrying the pending target.
    let response = sess.ctl("omarchy-dpms disable");
    assert!(
        response.starts_with("ok"),
        "dpms disable failed: {response}"
    );
    let off = sess.wait_status(|s| s["dpms_status"] == "0", T, "dpms off");
    assert_eq!(
        off["wm_tx_pending"], "1",
        "dpms disable must not retry the pending target"
    );

    // Window B's unrelated 4x4 partial update is now evaluated while the
    // pending target still references A's snapshot: only its 64 bytes may copy.
    let before_copied = sess.val_u64("snapshot_bytes_copied");
    let before_inc = sess.val_u64("snapshot_incremental_updates");
    let before_full = sess.val_u64("snapshot_full_copies");
    let before_created = sess.val_u64("snapshots_created");
    let accepted_before_b = sess.val_u64("wm_tx_accepted");
    let deferred_before_b = sess.val_u64("wm_tx_deferred");
    let b_rect = (14u32, 14u32, 4u32, 4u32);
    b.commit_solid_region(E, W, H, b_rect, T)
        .expect("B partial while pending target references A");
    let after_b = sess.status();
    assert_eq!(
        after_b["wm_tx_pending"], "0",
        "pending target drains when B's commit retries it under blanking"
    );
    assert_eq!(
        sess.val_u64("snapshot_bytes_copied") - before_copied,
        patch_bytes(b_rect),
        "pending target referencing A must not force a full copy for unrelated B"
    );
    assert_eq!(sess.val_u64("snapshot_incremental_updates"), before_inc + 1);
    assert_eq!(sess.val_u64("snapshot_full_copies"), before_full);
    assert_eq!(sess.val_u64("snapshots_created"), before_created);
    assert_eq!(sess.val_u64("wm_tx_deferred"), deferred_before_b);
    assert!(sess.val_u64("wm_tx_accepted") > accepted_before_b);

    let response = sess.ctl("omarchy-dpms enable");
    assert!(response.starts_with("ok"), "dpms enable failed: {response}");
    sess.wait_status(|s| s["dpms_status"] == "1", T, "dpms on");
    release_from_marker(&marker);

    // Final pixels: B (initial D, saturation patch C, unrelated patch E) with
    // top layer A (F background, G patch) overlaid at the output origin.
    apply_patch(&mut expected, sat_rect, C);
    apply_patch(&mut expected, b_rect, E);
    fill_surface(&mut expected, LAYER_SIZE, LAYER_SIZE, F);
    apply_patch(&mut expected, (0, 0, 4, 4), G);
    sess.wait_output_raw(epoch0 + 1, &expected, T, "drained pending target output");
    quiet(&sess, "after pending target drained");
    assert_eq!(sess.status()["wm_tx_pending"], "0");

    // Once the pending target drained, A's own partial updates resume incremental.
    let before_copied = sess.val_u64("snapshot_bytes_copied");
    let before_inc = sess.val_u64("snapshot_incremental_updates");
    let before_full = sess.val_u64("snapshot_full_copies");
    let before_created = sess.val_u64("snapshots_created");
    let a_rect = (4u32, 4u32, 4u32, 4u32);
    let (seq_a3, rel_a3) = a
        .begin_solid_region(H_COL, LAYER_SIZE, LAYER_SIZE, a_rect)
        .expect("layer A partial after drain");
    a.wait_callback_and_release(seq_a3, rel_a3, T)
        .expect("layer A callback after drain");
    apply_patch(&mut expected, a_rect, H_COL);
    sess.wait_output_raw(
        epoch0 + 1,
        &expected,
        T,
        "A incremental after pending drain",
    );
    quiet(&sess, "A incremental quiet");
    assert_eq!(
        sess.val_u64("snapshot_bytes_copied") - before_copied,
        patch_bytes(a_rect)
    );
    assert_eq!(sess.val_u64("snapshot_incremental_updates"), before_inc + 1);
    assert_eq!(sess.val_u64("snapshot_full_copies"), before_full);
    assert_eq!(sess.val_u64("snapshots_created"), before_created);

    let epoch = sess.epoch();
    sess.kill_worker(Signal::KILL);
    sess.wait_epoch_running(epoch + 1, T);
    sess.wait_output_raw(epoch + 1, &expected, T, "recovery after pending target");
    quiet(&sess, "recovery quiet");
    assert_eq!(sess.status()["wm_tx_pending"], "0");
    sess.quit();
}
