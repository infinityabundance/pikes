//! Pure, deterministic minimal window-management state for M1.2.
//!
//! Owned by the session authority and independent of protocol objects, file
//! descriptors, renderer handles, clocks or unsafe code. It tracks a fixed
//! number of workspaces, stable window order per workspace, focus, and a
//! deterministic non-overlapping column tiling policy for the current workspace
//! (plus hidden workspaces, whose layout is still computed for when they are
//! shown again).
//!
//! Policy (documented in `docs/contracts.md` §21):
//! - Three workspaces, indexed `0..3` (reported 1-based in status).
//! - A mapped xdg_toplevel is appended to the current workspace's stable order
//!   and becomes that workspace's focused window.
//! - Visible windows are exactly the current workspace's windows. Other
//!   workspaces' windows stay tracked (order/focus/last committed contents are
//!   retained by the session/core) but are not presented or interactive.
//! - Layout for N >= 1 windows uses non-overlapping full-height columns in
//!   stable order. `base = output_width / N`; the first N-1 windows get width
//!   `base`, the last window gets `output_width - base * (N-1)` (so it absorbs
//!   the integer remainder). x positions are `base * index`. A single window
//!   therefore fills the output. If the output is narrower than N, `base` is 0
//!   and the earlier columns have zero width (empty tiles, not presented).
//!   There are no gaps, floating windows, or gaps configuration.
//! - Focus fallback on removal is deterministic: the window now at
//!   `min(old_index, new_len - 1)` becomes focused, else the workspace has no
//!   focus.
//! - Keyboard shortcuts are matched purely from authority-owned input keycodes
//!   and the depressed XKB modifier mask. Only Alt (`Mod1`, bit 3 / value 8)
//!   shortcuts are bound; Control suppresses them. `Alt+h`/`Alt+l` focus the
//!   previous/next tile, `Alt+Shift+h`/`Alt+Shift+l` swap with it,
//!   `Alt+1/2/3` switch workspace, and `Alt+Shift+1/2/3` move the focused
//!   window to that workspace. Bound presses and their matching releases are
//!   consumed by the authority and never forwarded to clients.
#![deny(unsafe_code)]

use std::collections::{BTreeMap, BTreeSet};

use super::input::MAX_KEYS_DOWN;
use super::{SurfaceKey, MAX_LAYERS};

/// Fixed workspace count for the minimal M1.2 WM.
pub const WORKSPACE_COUNT: usize = 3;

/// XKB modifier masks as delivered by `wl_keyboard.modifiers` depressed state.
pub const MOD_SHIFT: u32 = 1 << 0;
pub const MOD_CONTROL: u32 = 1 << 2;
pub const MOD_ALT: u32 = 1 << 3;

/// Linux input keycodes for keys present in the static keymap subset.
pub const KEY_1: u32 = 2;
pub const KEY_2: u32 = 3;
pub const KEY_3: u32 = 4;
pub const KEY_H: u32 = 35;
pub const KEY_L: u32 = 38;

/// Half-open integer tile rectangle in output coordinates.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TileRect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

impl TileRect {
    pub fn new(x: i32, y: i32, width: u32, height: u32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.width == 0 || self.height == 0
    }

    pub fn contains(&self, x: i32, y: i32) -> bool {
        let x = i64::from(x);
        let y = i64::from(y);
        let x0 = i64::from(self.x);
        let y0 = i64::from(self.y);
        let x1 = x0.saturating_add(i64::from(self.width));
        let y1 = y0.saturating_add(i64::from(self.height));
        x >= x0 && x < x1 && y >= y0 && y < y1
    }
}

/// Deterministic non-overlapping column layout for one workspace.
///
/// Returns tiles in the same order as `order`. Empty (zero-size) tiles are
/// included in the vector with zero width/height so the mapping to windows is
/// index-stable; callers must not present/interact with empty tiles.
pub fn layout_workspace(
    order: &[SurfaceKey],
    output_width: u32,
    output_height: u32,
) -> Vec<(SurfaceKey, TileRect)> {
    layout_workspace_in_area(order, TileRect::new(0, 0, output_width, output_height))
}

/// Deterministic non-overlapping column layout for one workspace inside a
/// usable output area (e.g. excluding layer-shell exclusive zones). A single
/// window fills the whole area; for N >= 2 windows columns are laid out from
/// `area.x`/`area.y` with the last window absorbing the integer remainder.
pub fn layout_workspace_in_area(
    order: &[SurfaceKey],
    area: TileRect,
) -> Vec<(SurfaceKey, TileRect)> {
    let n = order.len();
    if n == 0 || area.width == 0 || area.height == 0 {
        return order
            .iter()
            .map(|key| (*key, TileRect::default()))
            .collect();
    }
    if n == 1 {
        return vec![(order[0], area)];
    }
    let n_u32 = u32::try_from(n).unwrap_or(u32::MAX);
    let base = area.width / n_u32;
    let mut out = Vec::with_capacity(n);
    for (index, key) in order.iter().enumerate() {
        let index_u32 = u32::try_from(index).unwrap_or(u32::MAX);
        let offset = i64::from(base) * i64::from(index_u32);
        let x = i64::from(area.x) + offset;
        let x = x.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
        let width = if index == n - 1 {
            area.width.saturating_sub(base.saturating_mul(n_u32 - 1))
        } else {
            base
        };
        out.push((*key, TileRect::new(x, area.y, width, area.height)));
    }
    out
}

/// Keyboard-driven window-management commands bound by the authority.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WmCommand {
    FocusPrev,
    FocusNext,
    SwapPrev,
    SwapNext,
    SwitchWorkspace(usize),
    MoveFocusedToWorkspace(usize),
}

/// Match an authority-owned input keycode plus depressed modifier mask against
/// the documented minimal shortcut set. Unknown/unbound keys return `None`.
pub fn match_keybinding(keycode: u32, depressed: u32) -> Option<WmCommand> {
    if depressed & MOD_ALT == 0 || depressed & MOD_CONTROL != 0 {
        return None;
    }
    let shift = depressed & MOD_SHIFT != 0;
    match (keycode, shift) {
        (KEY_H, false) => Some(WmCommand::FocusPrev),
        (KEY_L, false) => Some(WmCommand::FocusNext),
        (KEY_H, true) => Some(WmCommand::SwapPrev),
        (KEY_L, true) => Some(WmCommand::SwapNext),
        (KEY_1, false) => Some(WmCommand::SwitchWorkspace(0)),
        (KEY_2, false) => Some(WmCommand::SwitchWorkspace(1)),
        (KEY_3, false) => Some(WmCommand::SwitchWorkspace(2)),
        (KEY_1, true) => Some(WmCommand::MoveFocusedToWorkspace(0)),
        (KEY_2, true) => Some(WmCommand::MoveFocusedToWorkspace(1)),
        (KEY_3, true) => Some(WmCommand::MoveFocusedToWorkspace(2)),
        _ => None,
    }
}

#[derive(Debug, Clone, Default)]
struct Workspace {
    /// Stable bottom-to-top window order (map order, modified by swap/move).
    order: Vec<SurfaceKey>,
    /// Remembered focused window for this workspace.
    focused: Option<SurfaceKey>,
}

/// Pure single-writer window/workspace/focus state.
#[derive(Debug, Clone)]
pub struct Wm {
    current: usize,
    workspaces: Vec<Workspace>,
    /// Membership map: window -> workspace index.
    windows: BTreeMap<SurfaceKey, usize>,
    /// Keys whose press was consumed as a WM shortcut and whose release must
    /// also be consumed instead of leaking to the focused client.
    consumed_keys: BTreeSet<u32>,
}

impl Default for Wm {
    fn default() -> Self {
        Self::new()
    }
}

impl Wm {
    pub fn new() -> Self {
        Self {
            current: 0,
            workspaces: vec![Workspace::default(); WORKSPACE_COUNT],
            windows: BTreeMap::new(),
            consumed_keys: BTreeSet::new(),
        }
    }

    pub fn current_workspace(&self) -> usize {
        self.current
    }

    pub fn contains(&self, surface: SurfaceKey) -> bool {
        self.windows.contains_key(&surface)
    }

    pub fn window_count(&self) -> usize {
        self.windows.len()
    }

    pub fn is_full(&self) -> bool {
        self.windows.len() >= MAX_LAYERS
    }

    pub fn workspace_of(&self, surface: SurfaceKey) -> Option<usize> {
        self.windows.get(&surface).copied()
    }

    /// Stable order of windows on one workspace, bottom to top.
    pub fn workspace_windows(&self, workspace: usize) -> &[SurfaceKey] {
        self.workspaces
            .get(workspace)
            .map(|w| w.order.as_slice())
            .unwrap_or(&[])
    }

    /// Windows on the current workspace in stable order (all visible).
    pub fn visible_windows(&self) -> Vec<SurfaceKey> {
        self.workspace_windows(self.current).to_vec()
    }

    /// Focused window of the current workspace, if any.
    pub fn focused(&self) -> Option<SurfaceKey> {
        let ws = self.workspaces.get(self.current)?;
        let focused = ws.focused?;
        ws.order.contains(&focused).then_some(focused)
    }

    /// Focused window remembered for an arbitrary workspace.
    pub fn focused_in(&self, workspace: usize) -> Option<SurfaceKey> {
        let ws = self.workspaces.get(workspace)?;
        let focused = ws.focused?;
        ws.order.contains(&focused).then_some(focused)
    }

    /// Tile rectangle of any tracked window in its workspace's layout.
    pub fn tile_for(
        &self,
        surface: SurfaceKey,
        output_width: u32,
        output_height: u32,
    ) -> Option<TileRect> {
        self.tile_for_area(surface, TileRect::new(0, 0, output_width, output_height))
    }

    /// Tile rectangle of a tracked window inside an explicit usable area.
    pub fn tile_for_area(&self, surface: SurfaceKey, area: TileRect) -> Option<TileRect> {
        let workspace = *self.windows.get(&surface)?;
        let order = &self.workspaces.get(workspace)?.order;
        layout_workspace_in_area(order, area)
            .into_iter()
            .find_map(|(key, rect)| (key == surface).then_some(rect))
    }

    /// Current layout of one workspace.
    pub fn layout(
        &self,
        workspace: usize,
        output_width: u32,
        output_height: u32,
    ) -> Vec<(SurfaceKey, TileRect)> {
        self.layout_in_area(workspace, TileRect::new(0, 0, output_width, output_height))
    }

    /// Current layout of one workspace inside an explicit usable area.
    pub fn layout_in_area(&self, workspace: usize, area: TileRect) -> Vec<(SurfaceKey, TileRect)> {
        let entries = self.workspace_windows(workspace);
        layout_workspace_in_area(entries, area)
    }

    /// Whether a window is part of the current workspace's presented scene.
    pub fn is_visible(&self, surface: SurfaceKey) -> bool {
        self.windows.get(&surface).copied() == Some(self.current)
    }

    fn ensure_workspace_focus(&mut self, workspace: usize) {
        let Some(ws) = self.workspaces.get_mut(workspace) else {
            return;
        };
        if let Some(focused) = ws.focused {
            if ws.order.contains(&focused) {
                return;
            }
        }
        ws.focused = ws.order.last().copied();
    }

    /// Track a newly mapped toplevel on the current workspace.
    pub fn map_window(&mut self, surface: SurfaceKey, _out_w: u32, _out_h: u32) -> bool {
        if self.windows.contains_key(&surface) || self.is_full() {
            return false;
        }
        let workspace = self.current;
        let Some(ws) = self.workspaces.get_mut(workspace) else {
            return false;
        };
        ws.order.push(surface);
        ws.focused = Some(surface);
        self.windows.insert(surface, workspace);
        true
    }

    /// Remove a window from its workspace (destroy/unmap/disconnect). Focus
    /// falls back deterministically to the window now at the same index, or the
    /// last remaining window, or none.
    pub fn remove_window(&mut self, surface: SurfaceKey) -> bool {
        let Some(workspace) = self.windows.remove(&surface) else {
            return false;
        };
        let Some(ws) = self.workspaces.get_mut(workspace) else {
            return true;
        };
        let Some(index) = ws.order.iter().position(|s| *s == surface) else {
            return true;
        };
        ws.order.remove(index);
        if ws.focused == Some(surface) {
            ws.focused = if ws.order.is_empty() {
                None
            } else {
                let next = index.min(ws.order.len() - 1);
                Some(ws.order[next])
            };
        } else if ws.focused.is_some_and(|f| !ws.order.contains(&f)) {
            ws.focused = ws.order.last().copied();
        }
        true
    }

    /// Switch the current workspace, restoring its remembered focus.
    pub fn switch_workspace(&mut self, workspace: usize) -> bool {
        if workspace >= WORKSPACE_COUNT || workspace == self.current {
            return false;
        }
        self.current = workspace;
        self.ensure_workspace_focus(workspace);
        true
    }

    pub fn focus_prev(&mut self) -> bool {
        self.focus_step(true)
    }

    pub fn focus_next(&mut self) -> bool {
        self.focus_step(false)
    }

    fn focus_step(&mut self, previous: bool) -> bool {
        let current = self.current;
        let Some(ws) = self.workspaces.get_mut(current) else {
            return false;
        };
        let n = ws.order.len();
        if n == 0 {
            return false;
        }
        let current_index = ws
            .focused
            .and_then(|f| ws.order.iter().position(|s| *s == f));
        let next_index = match (current_index, previous) {
            (Some(i), true) => (i + n - 1) % n,
            (Some(i), false) => (i + 1) % n,
            (None, true) => n - 1,
            (None, false) => 0,
        };
        let next = ws.order[next_index];
        if ws.focused == Some(next) {
            return false;
        }
        ws.focused = Some(next);
        true
    }

    pub fn swap_prev(&mut self) -> bool {
        self.swap_step(true)
    }

    pub fn swap_next(&mut self) -> bool {
        self.swap_step(false)
    }

    fn swap_step(&mut self, previous: bool) -> bool {
        let current = self.current;
        let Some(ws) = self.workspaces.get_mut(current) else {
            return false;
        };
        let n = ws.order.len();
        if n < 2 {
            return false;
        }
        let Some(focused) = ws.focused else {
            return false;
        };
        let Some(index) = ws.order.iter().position(|s| *s == focused) else {
            return false;
        };
        let neighbor = if previous {
            (index + n - 1) % n
        } else {
            (index + 1) % n
        };
        if neighbor == index {
            return false;
        }
        ws.order.swap(index, neighbor);
        // Focus stays with the same surface, now at the swapped position.
        ws.focused = Some(focused);
        true
    }

    /// Move one explicitly targeted window to `target`, appended at the top of
    /// that workspace's order. Moving to the source workspace is a no-op.
    /// Source focus falls back deterministically when the moved window was the
    /// source workspace's remembered focus; moving a non-focused window leaves
    /// the current focus unchanged. The target remembers the moved window when
    /// it had no focus or when the moved window was the current focused window;
    /// otherwise the target's remembered focus is preserved.
    pub fn move_window_to_workspace(&mut self, surface: SurfaceKey, target: usize) -> bool {
        if target >= WORKSPACE_COUNT {
            return false;
        }
        let Some(source) = self.windows.get(&surface).copied() else {
            return false;
        };
        if source == target {
            return false;
        }
        let source_was_focused = self
            .workspaces
            .get(source)
            .is_some_and(|ws| ws.focused == Some(surface));
        let Some(source_index) = self
            .workspaces
            .get(source)
            .and_then(|ws| ws.order.iter().position(|s| *s == surface))
        else {
            return false;
        };
        {
            let Some(src) = self.workspaces.get_mut(source) else {
                return false;
            };
            src.order.remove(source_index);
            if source_was_focused {
                src.focused = if src.order.is_empty() {
                    None
                } else {
                    Some(src.order[source_index.min(src.order.len() - 1)])
                };
            }
        }
        {
            let Some(dst) = self.workspaces.get_mut(target) else {
                return false;
            };
            dst.order.push(surface);
            let existing = dst
                .focused
                .filter(|f| dst.order.contains(f) && *f != surface);
            if existing.is_none() || (source == self.current && source_was_focused) {
                dst.focused = Some(surface);
            } else {
                dst.focused = existing;
            }
        }
        self.windows.insert(surface, target);
        true
    }

    /// Move the focused window of the current workspace to `target`, appended
    /// at the top of that workspace's order. Moving to the current workspace is
    /// a no-op.
    pub fn move_focused_to_workspace(&mut self, target: usize) -> bool {
        if target >= WORKSPACE_COUNT || target == self.current {
            return false;
        }
        let Some(surface) = self.focused() else {
            return false;
        };
        self.move_window_to_workspace(surface, target)
    }

    /// Apply a matched keyboard command to the pure state. Returns true when
    /// state changed.
    pub fn apply_command(&mut self, command: WmCommand) -> bool {
        match command {
            WmCommand::FocusPrev => self.focus_prev(),
            WmCommand::FocusNext => self.focus_next(),
            WmCommand::SwapPrev => self.swap_prev(),
            WmCommand::SwapNext => self.swap_next(),
            WmCommand::SwitchWorkspace(ws) => self.switch_workspace(ws),
            WmCommand::MoveFocusedToWorkspace(ws) => self.move_focused_to_workspace(ws),
        }
    }

    /// Remember that a key press was consumed as a WM shortcut. Bounded by the
    /// same maximum physical held-key count as the seat state.
    pub fn consume_key(&mut self, keycode: u32) -> bool {
        if self.consumed_keys.contains(&keycode) {
            return true;
        }
        if self.consumed_keys.len() >= MAX_KEYS_DOWN {
            return false;
        }
        self.consumed_keys.insert(keycode);
        true
    }

    /// Remove a consumed key on release. Returns true when the release belongs
    /// to a WM-consumed press and must not be forwarded to a client.
    pub fn release_consumed(&mut self, keycode: u32) -> bool {
        self.consumed_keys.remove(&keycode)
    }

    /// Drop all consumed-key markers (called when session lock activates so
    /// held physical keys are reported accurately to lock surfaces).
    pub fn clear_consumed(&mut self) {
        self.consumed_keys.clear();
    }

    /// Restore focus to a still-tracked window on its workspace when the
    /// workspace is current (used after lock unlock restoration).
    pub fn focus_surface(&mut self, surface: SurfaceKey) -> bool {
        let Some(workspace) = self.windows.get(&surface).copied() else {
            return false;
        };
        if workspace != self.current {
            return false;
        }
        let Some(ws) = self.workspaces.get_mut(workspace) else {
            return false;
        };
        if !ws.order.contains(&surface) {
            return false;
        }
        ws.focused = Some(surface);
        true
    }

    /// Copy the live transient consumed-key set from `other`.
    ///
    /// Layout/workspace/focus state may be transacted through a coalesced
    /// candidate cloned earlier, but bound-shortcut key tracking is live input
    /// state: accepting a stale snapshot must not drop a currently held key's
    /// release tracking or resurrect already released keys.
    pub fn copy_consumed_from(&mut self, other: &Wm) {
        self.consumed_keys = other.consumed_keys.clone();
    }

    pub fn consumed_keys(&self) -> &BTreeSet<u32> {
        &self.consumed_keys
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::ConnectionId;

    fn key(surface: u64) -> SurfaceKey {
        SurfaceKey {
            connection: ConnectionId(1),
            surface,
        }
    }

    #[test]
    fn layout_is_deterministic_non_overlapping_and_last_absorbs_remainder() {
        let empty: Vec<(SurfaceKey, TileRect)> = layout_workspace(&[], 320, 240);
        assert!(empty.is_empty());

        let one = layout_workspace(&[key(1)], 320, 240);
        assert_eq!(one, vec![(key(1), TileRect::new(0, 0, 320, 240))]);

        let two = layout_workspace(&[key(1), key(2)], 320, 240);
        assert_eq!(
            two,
            vec![
                (key(1), TileRect::new(0, 0, 160, 240)),
                (key(2), TileRect::new(160, 0, 160, 240)),
            ]
        );

        let three = layout_workspace(&[key(1), key(2), key(3)], 320, 240);
        assert_eq!(
            three,
            vec![
                (key(1), TileRect::new(0, 0, 106, 240)),
                (key(2), TileRect::new(106, 0, 106, 240)),
                (key(3), TileRect::new(212, 0, 108, 240)),
            ]
        );
        assert_eq!(106 + 106 + 108, 320);

        // Non-overlapping coverage for a range of counts, including remainder.
        for n in 1..=16usize {
            let order: Vec<SurfaceKey> = (0..n as u64).map(key).collect();
            let tiles = layout_workspace(&order, 320, 240);
            assert_eq!(tiles.len(), n);
            let mut cursor = 0i32;
            let mut covered = 0u32;
            for (i, (_, rect)) in tiles.iter().enumerate() {
                assert_eq!(rect.x, cursor);
                assert_eq!(rect.y, 0);
                assert_eq!(rect.height, 240);
                assert!(rect.width > 0);
                cursor += rect.width as i32;
                covered += rect.width;
                if i + 1 < n {
                    assert_eq!(rect.width, 320 / n as u32);
                }
            }
            assert_eq!(covered, 320);
            assert_eq!(cursor, 320);
        }

        // Narrower than window count: earlier columns are empty (not presented)
        // and the last column absorbs the width; zero rects cannot overlap.
        let narrow = layout_workspace(&[key(1), key(2), key(3)], 2, 10);
        assert_eq!(
            narrow,
            vec![
                (key(1), TileRect::new(0, 0, 0, 10)),
                (key(2), TileRect::new(0, 0, 0, 10)),
                (key(3), TileRect::new(0, 0, 2, 10)),
            ]
        );
        assert!(narrow[0].1.is_empty());
        assert!(narrow[2].1.contains(1, 5));
        assert!(!narrow[2].1.contains(2, 5));
    }

    #[test]
    fn map_focus_cycle_swap_remove_and_bounds() {
        let mut wm = Wm::new();
        assert_eq!(wm.focused(), None);
        assert!(wm.map_window(key(1), 320, 240));
        assert!(wm.map_window(key(2), 320, 240));
        assert!(wm.map_window(key(3), 320, 240));
        assert!(!wm.map_window(key(3), 320, 240));
        assert_eq!(wm.visible_windows(), vec![key(1), key(2), key(3)]);
        assert_eq!(wm.focused(), Some(key(3)));

        assert!(wm.focus_next());
        assert_eq!(wm.focused(), Some(key(1)));
        assert!(wm.focus_prev());
        assert_eq!(wm.focused(), Some(key(3)));
        assert!(wm.focus_prev());
        assert_eq!(wm.focused(), Some(key(2)));

        // Swap focused (key 2, index 1) with previous (key 1): order becomes
        // [2, 1, 3] and focus stays on key 2 at index 0.
        assert!(wm.swap_prev());
        assert_eq!(wm.visible_windows(), vec![key(2), key(1), key(3)]);
        assert_eq!(wm.focused(), Some(key(2)));
        assert_eq!(
            wm.tile_for(key(2), 320, 240),
            Some(TileRect::new(0, 0, 106, 240))
        );

        // Removing the focused window focuses the window now at the same index
        // (key 1), else the last remaining.
        assert!(wm.remove_window(key(2)));
        assert_eq!(wm.visible_windows(), vec![key(1), key(3)]);
        assert_eq!(wm.focused(), Some(key(1)));
        assert!(wm.remove_window(key(1)));
        assert_eq!(wm.focused(), Some(key(3)));
        assert!(wm.remove_window(key(3)));
        assert_eq!(wm.focused(), None);
        assert!(!wm.remove_window(key(3)));
        assert!(!wm.focus_next());

        // Bounded total window count (across workspaces) is MAX_LAYERS.
        let mut bounded = Wm::new();
        for i in 0..MAX_LAYERS {
            assert!(bounded.map_window(key(100 + i as u64), 320, 240));
        }
        assert!(bounded.is_full());
        assert!(!bounded.map_window(key(999), 320, 240));
        assert_eq!(bounded.window_count(), MAX_LAYERS);
    }

    #[test]
    fn workspaces_hide_and_restore_order_and_focus_memory() {
        let mut wm = Wm::new();
        wm.map_window(key(1), 320, 240);
        wm.map_window(key(2), 320, 240);
        assert_eq!(wm.current_workspace(), 0);
        assert_eq!(wm.visible_windows(), vec![key(1), key(2)]);
        assert_eq!(wm.focused(), Some(key(2)));
        assert!(wm.focus_prev());
        assert_eq!(wm.focused(), Some(key(1)));

        assert!(wm.switch_workspace(1));
        assert_eq!(wm.current_workspace(), 1);
        assert!(wm.visible_windows().is_empty());
        assert_eq!(wm.focused(), None);
        assert!(wm.map_window(key(3), 320, 240));
        assert_eq!(wm.visible_windows(), vec![key(3)]);
        assert_eq!(wm.focused(), Some(key(3)));
        // Hidden workspace retains membership and layout.
        assert_eq!(wm.workspace_of(key(1)), Some(0));
        assert!(!wm.is_visible(key(1)));
        assert!(wm.is_visible(key(3)));
        assert_eq!(
            wm.tile_for(key(1), 320, 240),
            Some(TileRect::new(0, 0, 160, 240))
        );

        // Switching back restores the remembered focus (key 1).
        assert!(wm.switch_workspace(0));
        assert!(wm.visible_windows() == vec![key(1), key(2)]);
        assert_eq!(wm.focused(), Some(key(1)));
        assert!(!wm.switch_workspace(0));
        assert!(!wm.switch_workspace(WORKSPACE_COUNT));
        assert_eq!(wm.current_workspace(), 0);
    }

    #[test]
    fn move_to_workspace_retiles_source_and_focuses_target_copy() {
        let mut wm = Wm::new();
        wm.map_window(key(1), 320, 240);
        wm.map_window(key(2), 320, 240);
        wm.map_window(key(3), 320, 240);
        assert_eq!(wm.focused(), Some(key(3)));
        assert!(wm.focus_prev()); // key 2
        assert_eq!(wm.focused(), Some(key(2)));

        assert!(wm.move_focused_to_workspace(1));
        assert_eq!(wm.visible_windows(), vec![key(1), key(3)]);
        // Removed index 1 -> fallback to window now at index 1 (key 3).
        assert_eq!(wm.focused(), Some(key(3)));
        assert_eq!(wm.workspace_of(key(2)), Some(1));
        assert_eq!(
            wm.tile_for(key(1), 320, 240),
            Some(TileRect::new(0, 0, 160, 240))
        );
        assert_eq!(
            wm.tile_for(key(3), 320, 240),
            Some(TileRect::new(160, 0, 160, 240))
        );
        assert!(!wm.move_focused_to_workspace(0));
        assert!(!wm.move_focused_to_workspace(WORKSPACE_COUNT));

        assert!(wm.switch_workspace(1));
        assert_eq!(wm.visible_windows(), vec![key(2)]);
        assert_eq!(wm.focused(), Some(key(2)));
        assert_eq!(
            wm.tile_for(key(2), 320, 240),
            Some(TileRect::new(0, 0, 320, 240))
        );

        // Moving to a third workspace from here.
        assert!(wm.move_focused_to_workspace(2));
        assert!(wm.visible_windows().is_empty());
        assert_eq!(wm.focused(), None);
        assert_eq!(wm.workspace_of(key(2)), Some(2));
        assert!(wm.switch_workspace(2));
        assert_eq!(wm.focused(), Some(key(2)));
        assert_eq!(wm.visible_windows(), vec![key(2)]);

        // Unknown surface operations are ignored safely.
        assert!(!wm.remove_window(key(999)));
        assert_eq!(wm.window_count(), 3);
    }

    #[test]
    fn keybindings_match_only_documented_alt_shortcuts() {
        assert_eq!(match_keybinding(KEY_H, MOD_ALT), Some(WmCommand::FocusPrev));
        assert_eq!(match_keybinding(KEY_L, MOD_ALT), Some(WmCommand::FocusNext));
        assert_eq!(
            match_keybinding(KEY_H, MOD_ALT | MOD_SHIFT),
            Some(WmCommand::SwapPrev)
        );
        assert_eq!(
            match_keybinding(KEY_L, MOD_ALT | MOD_SHIFT),
            Some(WmCommand::SwapNext)
        );
        assert_eq!(
            match_keybinding(KEY_1, MOD_ALT),
            Some(WmCommand::SwitchWorkspace(0))
        );
        assert_eq!(
            match_keybinding(KEY_2, MOD_ALT),
            Some(WmCommand::SwitchWorkspace(1))
        );
        assert_eq!(
            match_keybinding(KEY_3, MOD_ALT),
            Some(WmCommand::SwitchWorkspace(2))
        );
        assert_eq!(
            match_keybinding(KEY_1, MOD_ALT | MOD_SHIFT),
            Some(WmCommand::MoveFocusedToWorkspace(0))
        );
        assert_eq!(
            match_keybinding(KEY_3, MOD_ALT | MOD_SHIFT),
            Some(WmCommand::MoveFocusedToWorkspace(2))
        );
        // Unmodified, Control-suppressed, or unknown keys are forwarded.
        assert_eq!(match_keybinding(KEY_H, 0), None);
        assert_eq!(match_keybinding(KEY_H, MOD_SHIFT), None);
        assert_eq!(match_keybinding(KEY_H, MOD_ALT | MOD_CONTROL), None);
        assert_eq!(match_keybinding(KEY_1, 0), None);
        assert_eq!(match_keybinding(30, MOD_ALT), None); // 'a'
        assert_eq!(match_keybinding(u32::MAX, MOD_ALT), None);
        // Locked/latched bits do not suppress a depressed Mod1 shortcut.
        assert_eq!(
            match_keybinding(KEY_L, MOD_ALT | (1 << 1)),
            Some(WmCommand::FocusNext)
        );

        let mut wm = Wm::new();
        wm.map_window(key(1), 320, 240);
        wm.map_window(key(2), 320, 240);
        assert!(wm.apply_command(WmCommand::FocusPrev));
        assert_eq!(wm.focused(), Some(key(1)));
        // With two windows prev/next always wrap to the other window.
        assert!(wm.apply_command(WmCommand::FocusPrev));
        assert_eq!(wm.focused(), Some(key(2)));
        assert!(wm.apply_command(WmCommand::FocusNext));
        assert_eq!(wm.focused(), Some(key(1)));
        let mut single = Wm::new();
        single.map_window(key(1), 320, 240);
        assert!(!single.apply_command(WmCommand::FocusNext));
        assert!(!single.apply_command(WmCommand::FocusPrev));
        assert!(wm.apply_command(WmCommand::SwitchWorkspace(2)));
        assert!(wm.apply_command(WmCommand::SwitchWorkspace(0)));
        assert_eq!(wm.focused(), Some(key(1)));

        // Consumed key tracking is bounded and release-clears.
        assert!(wm.consume_key(KEY_L));
        assert!(wm.consume_key(KEY_L));
        assert_eq!(wm.consumed_keys().len(), 1);
        assert!(wm.release_consumed(KEY_L));
        assert!(!wm.release_consumed(KEY_L));
        for k in 0..(MAX_KEYS_DOWN as u32 + 4) {
            let _ = wm.consume_key(1000 + k);
        }
        assert!(wm.consumed_keys().len() <= MAX_KEYS_DOWN);
    }

    #[test]
    fn coalesced_candidate_inherits_live_consumed_keys() {
        let mut live = Wm::new();
        live.map_window(key(1), 320, 240);
        live.map_window(key(2), 320, 240);
        // A candidate snapshot carries the key that was held when it was made.
        assert!(live.consume_key(KEY_H));
        let mut candidate = live.clone();
        assert!(candidate.apply_command(WmCommand::SwapPrev));
        // That key is released; a different bound key is now held.
        assert!(live.release_consumed(KEY_H));
        assert!(live.consume_key(KEY_L));
        // Accepting the stale layout candidate must preserve live input state.
        candidate.copy_consumed_from(&live);
        live = candidate;
        assert!(live.consumed_keys().contains(&KEY_L));
        assert!(!live.consumed_keys().contains(&KEY_H));
        assert!(live.release_consumed(KEY_L));
        assert!(live.consumed_keys().is_empty());
    }
}
