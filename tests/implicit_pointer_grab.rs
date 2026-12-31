//! Bounded implicit pointer grab semantics in the pure input state machine.
//!
//! While any pointer button is held, motion and every button event stay on the
//! surface that received the first press. Releasing the last button reconciles
//! pointer focus with what is actually under the cursor.

use pikes::core::input::{InputRect, InputResult, InputState, LayerInputSurface};
use pikes::core::layer::{KeyboardInteractivity, LayerKind};
use pikes::core::{ConnectionId, SurfaceKey};

fn skey(connection: u64, surface: u64) -> SurfaceKey {
    SurfaceKey {
        connection: ConnectionId(connection),
        surface,
    }
}

fn layer(surface: SurfaceKey, rect: InputRect, order: u64) -> LayerInputSurface {
    LayerInputSurface {
        surface,
        rect,
        input_region: None,
        layer: LayerKind::Overlay,
        keyboard: KeyboardInteractivity::None,
        order,
    }
}

#[test]
fn release_goes_to_pressed_window_after_dragging_over_another() {
    let mut input = InputState::new();
    let a = skey(1, 1);
    let b = skey(2, 1);
    input
        .map_toplevel(a, InputRect::new(0, 0, 100, 100), None)
        .unwrap();
    input
        .map_toplevel(b, InputRect::new(100, 0, 100, 100), None)
        .unwrap();
    input.move_pointer(10, 10).unwrap();
    assert_eq!(input.pointer_focus(), Some(a));
    assert_eq!(input.press_button(272), Ok(InputResult::Applied));

    // Motion over B stays on grabbed A and is reported as local motion.
    let delta = input.move_pointer(150, 20).unwrap();
    assert_eq!(delta.pointer_leave, None);
    assert_eq!(delta.pointer_enter, None);
    assert!(delta.pointer_motion);
    assert_eq!(input.pointer_focus(), Some(a));
    assert_eq!(input.pointer_local(a), Some((150, 20)));

    // The release target remains A; only after the release is reconciled does
    // pointer focus move to B with a leave/enter pair.
    assert_eq!(input.release_button(272), Ok(InputResult::Applied));
    assert_eq!(input.pointer_focus(), Some(a));
    let delta = input.move_pointer(150, 20).unwrap();
    assert_eq!(delta.pointer_leave, Some(a));
    assert_eq!(delta.pointer_enter, Some(b));
    assert_eq!(input.pointer_focus(), Some(b));
}

#[test]
fn layer_overlay_or_bar_mapped_mid_press_cannot_steal_the_grab() {
    let mut input = InputState::new();
    let a = skey(1, 1);
    let menu = skey(3, 1);
    input
        .map_toplevel(a, InputRect::new(0, 0, 320, 240), None)
        .unwrap();
    input.move_pointer(10, 10).unwrap();
    assert_eq!(input.press_button(272), Ok(InputResult::Applied));

    // A top/overlay layer mapped while the button is held (bar menu, popup)
    // must not receive motion or the pending release.
    let delta = input.sync_layer_surfaces(
        vec![layer(menu, InputRect::new(0, 0, 320, 240), 1)],
        Vec::new(),
    );
    assert_eq!(delta.pointer_leave, None);
    assert_eq!(delta.pointer_enter, None);
    assert_eq!(input.pointer_focus(), Some(a));
    let delta = input.move_pointer(20, 20).unwrap();
    assert_eq!(delta.pointer_leave, None);
    assert_eq!(delta.pointer_enter, None);
    assert!(delta.pointer_motion);
    assert_eq!(input.pointer_focus(), Some(a));

    assert_eq!(input.release_button(272), Ok(InputResult::Applied));
    assert_eq!(input.pointer_focus(), Some(a));
    let delta = input.move_pointer(20, 20).unwrap();
    assert_eq!(delta.pointer_leave, Some(a));
    assert_eq!(delta.pointer_enter, Some(menu));
}

#[test]
fn held_buttons_keep_grab_until_the_last_release() {
    let mut input = InputState::new();
    let a = skey(1, 1);
    let b = skey(2, 1);
    input
        .map_toplevel(a, InputRect::new(0, 0, 100, 100), None)
        .unwrap();
    input
        .map_toplevel(b, InputRect::new(100, 0, 100, 100), None)
        .unwrap();
    input.move_pointer(10, 10).unwrap();
    assert_eq!(input.press_button(272), Ok(InputResult::Applied));
    input.move_pointer(150, 10).unwrap();
    assert_eq!(input.press_button(273), Ok(InputResult::Applied));
    assert_eq!(input.release_button(272), Ok(InputResult::Applied));
    assert_eq!(input.pointer_focus(), Some(a));
    assert_eq!(input.press_button(272), Ok(InputResult::Applied));
    assert_eq!(input.release_button(272), Ok(InputResult::Applied));
    assert_eq!(input.pointer_focus(), Some(a));
    assert_eq!(input.release_button(273), Ok(InputResult::Applied));
    let delta = input.move_pointer(150, 10).unwrap();
    assert_eq!(delta.pointer_leave, Some(a));
    assert_eq!(delta.pointer_enter, Some(b));
}

#[test]
fn removing_or_locking_the_pressed_surface_drops_the_grab() {
    let mut input = InputState::new();
    let a = skey(2, 1);
    let b = skey(1, 1);
    input
        .map_toplevel(b, InputRect::new(0, 0, 100, 100), None)
        .unwrap();
    input
        .map_toplevel(a, InputRect::new(0, 0, 100, 100), None)
        .unwrap();
    input.move_pointer(10, 10).unwrap();
    assert_eq!(input.press_button(272), Ok(InputResult::Applied));
    let delta = input.remove_toplevel(a);
    assert_eq!(delta.pointer_leave, Some(a));
    assert_eq!(input.pointer_focus(), Some(b));
    assert_eq!(input.release_button(272), Ok(InputResult::Applied));

    // Lock activation clears implicit grab and ordinary focus immediately.
    input.move_pointer(10, 10).unwrap();
    assert_eq!(input.press_button(272), Ok(InputResult::Applied));
    let delta = input.set_lock_active(true);
    assert_eq!(delta.pointer_leave, Some(b));
    assert_eq!(input.pointer_focus(), None);
    assert_eq!(input.release_button(272), Ok(InputResult::NoFocus));
    let delta = input.set_lock_active(false);
    assert_eq!(delta.pointer_enter, Some(b));
}
