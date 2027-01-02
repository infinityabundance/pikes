//! Pure, deterministic minimal window-management state for M1.2.
//!
//! Owned by the session authority and independent of protocol objects, file
//! descriptors, renderer handles, clocks or unsafe code. It tracks a fixed
//! number of workspaces, stable window order per workspace, focus, floating
//! and fullscreen flags, and deterministic tiling/floating/fullscreen geometry
//! for the current workspace (plus hidden workspaces, whose layout is still
//! computed for when they are shown again).
//!
//! Policy (documented in `docs/contracts.md` §21):
//! - Ten workspaces, indexed `0..10` (reported 1-based in status).
//! - A mapped xdg_toplevel is appended to the current workspace's stable order
//!   and becomes that workspace's focused window.
//! - Visible windows are exactly the current workspace's windows. Other
//!   workspaces' windows stay tracked (order/focus/last committed contents are
//!   retained by the session/core) but are not presented or interactive.
//! - Tiled windows form a deterministic binary dwindle tree per workspace.
//!   A new tiled window splits the focused (else previously focused) tiled
//!   anchor: side-by-side when the anchor box is wider than tall, otherwise
//!   top/bottom, with the existing leaf first and the new leaf second (pinned
//!   Hyprland/Omarchy `force_split=2`, `preserve_split=true`). Removal collapses
//!   a sibling into the parent box; swap exchanges tree leaves; float,
//!   fullscreen and workspace moves update membership.
//! - Geometry: the work area is the usable area inset by `gaps_out`. The
//!   dwindle tree splits the work area in exact floating-point halves and
//!   rounds each leaf box like Hyprutils `CBox::round` (x/y and x+w/y+h). Each
//!   leaf receives `gaps_in` on edges not touching the work area, then its
//!   content rect is inset by `border_size`. The layer border ring is drawn
//!   outside the content rect in the authoritative focus color (active or
//!   inactive). `WmConfig` defaults to zero gaps/border; the external Lua
//!   adapter can atomically install the pinned Omarchy style (gaps 5/10,
//!   border 2, active 33ccff, inactive 595959). Floating windows are excluded
//!   from tiling; each uses a deterministic content rect of `2/3` of the usable
//!   area centered and offset by `16 px * floating_index` (clamped inside the
//!   usable area). Floating size and position are canonical content
//!   coordinates; the border ring is drawn outside the content rect. A
//!   fullscreen window uses the full output rect (ignoring exclusive zones,
//!   gaps and borders) and is excluded from tiling. Stacking order within the
//!   regular layer is tiled (stable order) < floating (stable order) <
//!   fullscreen (stable order); layer-shell top/overlay surfaces still stack
//!   above regular windows.
//! - Focus fallback on removal is deterministic: the window now at
//!   `min(old_index, new_len - 1)` becomes focused, else the workspace has no
//!   focus.
//! - Directional focus picks the nearest other focusable visible window on the
//!   current workspace whose doubled rect-center lies strictly in the requested
//!   direction, ordered by primary axis gap, orthogonal gap and stable order
//!   index; ties resolve to the earlier stable order. No candidate leaves focus
//!   unchanged (no wrap; no focus is also unchanged).
//! - Focus visibility invariant: a focused window must not be completely
//!   covered by a higher-stacked visible regular window (in particular a
//!   fullscreen window covers every window below it), and must have a
//!   presentable non-empty rect within the output. Explicit focus commands
//!   (`FocusWindow`, `FocusPrev/Next`, `FocusDirection`) take over fullscreen:
//!   they atomically clear the covering fullscreen window(s) and transfer
//!   fullscreen to the focused target in one reducer transition. Mapping a
//!   new regular window while a fullscreen window covers the workspace matches
//!   the pinned Omarchy option-1 behavior: the new window is focused and takes
//!   over fullscreen atomically (clearing the covering fullscreen flag) in the
//!   same map transaction. A non-presentable (zero-area/off-output) new window
//!   never takes over; toggling/moving recomputes focus to the topmost
//!   focusable window so keyboard input is never routed to a hidden window.
//! - `MoveToWorkspace { window, target, follow }` removes the target from its
//!   source workspace and appends it to `target` in one atomic reducer step.
//!   With `follow` the active workspace switches to `target` in the same step
//!   and the moved window becomes focused (subject to the focus visibility
//!   invariant); without `follow` the active workspace stays and source focus
//!   falls back deterministically.
//! - Keyboard shortcuts are matched purely from authority-owned input keycodes
//!   and the depressed XKB modifier mask. Only Alt (`Mod1`, bit 3 / value 8)
//!   shortcuts are bound; Control suppresses them. `Alt+h`/`Alt+l` focus the
//!   previous/next tile, `Alt+Shift+h`/`Alt+Shift+l` swap with it,
//!   `Alt+Left/Right/Up/Down` focus directionally and with Shift swap
//!   directionally, `Alt+1..9/0` switch workspace 1..9/10,
//!   `Alt+Shift+1..9/0` move the focused window to that workspace (following
//!   it, matching Hyprland/Omarchy `movetoworkspace`), `Alt+q` closes,
//!   `Alt+f` toggles floating and `Alt+Return` toggles fullscreen. Bound
//!   presses and their matching releases are consumed by the authority and
//!   never forwarded to clients.
#![deny(unsafe_code)]

use crate::RetainCompact;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};

use super::input::MAX_KEYS_DOWN;
use super::{reject_if, SurfaceKey, MAX_LAYERS, OUTPUT_HEIGHT, OUTPUT_WIDTH};

/// Fixed workspace count for the minimal M1.2 WM (ten workspaces).
pub const WORKSPACE_COUNT: usize = 10;
/// Bounded named special workspaces per session (scratchpad/qconsole/...).
pub const MAX_SPECIAL_WORKSPACES: usize = 8;
/// Bounded special workspace name length.
pub const MAX_SPECIAL_NAME_BYTES: usize = 32;
/// Bounded window groups per workspace and members per group.
pub const MAX_GROUPS_PER_WORKSPACE: usize = 8;
pub const MAX_GROUP_MEMBERS: usize = 8;
/// Pinned Omarchy `default/hypr/qconsole.lua` `decoration.dim_special = 0.6`
/// rendered by Hyprland as a full-screen black overlay (alpha `round(0.6*255)`)
/// between the normal workspace and the active special workspace.
pub const SPECIAL_DIM_ALPHA: u8 = 153;

/// Validated bounded inline name for a named special workspace. `Copy` so the
/// shared `WmCommand` vocabulary stays value-typed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct SpecialWorkspaceName {
    bytes: [u8; MAX_SPECIAL_NAME_BYTES],
    len: u8,
}

impl SpecialWorkspaceName {
    pub fn parse(name: &str) -> Option<Self> {
        if name.is_empty()
            || name.len() > MAX_SPECIAL_NAME_BYTES
            || !name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
        {
            return None;
        }
        let mut bytes = [0u8; MAX_SPECIAL_NAME_BYTES];
        bytes[..name.len()].copy_from_slice(name.as_bytes());
        Some(Self {
            bytes,
            len: name.len() as u8,
        })
    }

    pub fn as_str(&self) -> &str {
        std::str::from_utf8(&self.bytes[..usize::from(self.len)]).unwrap_or("")
    }
}

/// Window fullscreen state matching pinned Hyprland `eFullscreenMode` values.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum FullscreenMode {
    #[default]
    None = 0,
    Maximized = 1,
    Fullscreen = 2,
}

/// Action of the pinned `hl.dsp.window.fullscreen_state` dispatcher.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FullscreenStateAction {
    Toggle,
    Set,
    Unset,
}
/// Deterministic floating-window cascade offset per floating index (pixels).
pub const FLOATING_CASCADE: i32 = 16;
/// Bounded rule-derived window tag limits (count, per-tag bytes, total bytes).
pub const MAX_WINDOW_TAGS: usize = 8;
pub const MAX_TAG_BYTES: usize = 32;
pub const MAX_TOTAL_TAG_BYTES: usize = 120;
/// Largest accepted rule-driven border override (matches config bound).
pub const MAX_WINDOW_BORDER: u32 = 20;
/// Bounded absolute floating geometry input limits (matching adapter/state).
pub const MAX_FLOAT_DIMENSION: u32 = 16384;
pub const MAX_FLOAT_COORD: i32 = 16384;
/// Bounded per-window opacity in thousandths (`0..=1000`; 985 = 0.985).
pub const MAX_WINDOW_OPACITY_MILLI: u16 = 1000;
pub const DEFAULT_WINDOW_OPACITY_MILLI: u16 = 1000;

/// Closed idle-inhibit rule mode (pinned Hyprland `idleinhibit` values).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum IdleInhibitMode {
    #[default]
    None,
    Always,
    Focus,
    Fullscreen,
}

/// Validated authority-owned pre-map placement policy for one new toplevel.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WindowPolicy {
    pub tags: Vec<String>,
    pub floating: bool,
    pub center: bool,
    pub size: Option<(u32, u32)>,
    pub move_to: Option<(i32, i32)>,
    pub fullscreen: FullscreenMode,
    pub border_size: Option<u32>,
    pub no_initial_focus: bool,
    /// Optional rule opacity `(active, inactive)` in thousandths.
    pub opacity: Option<(u16, u16)>,
    /// Rule pin request; applied only when the window is also floating.
    pub pinned: bool,
    pub no_follow_mouse: bool,
    pub no_dim: bool,
    pub idle_inhibit: IdleInhibitMode,
    pub keep_aspect_ratio: bool,
    pub no_screen_share: bool,
    /// Generic per-launch target workspace overlay (pinned exec rule workspace).
    pub workspace: Option<WorkspacePlacement>,
}

/// Closed launch-placement workspace target. `Slot` carries a zero-based
/// normal workspace index (`0..WORKSPACE_COUNT`); `silent` mirrors the pinned
/// Hyprland `silent`/`no_initial_focus` no-switch semantics.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorkspacePlacement {
    Slot {
        index: usize,
        silent: bool,
    },
    Special {
        name: SpecialWorkspaceName,
        silent: bool,
    },
}

impl WorkspacePlacement {
    /// Force the no-switch/no-activate form while a session lock is active.
    pub fn silent(self) -> Self {
        match self {
            Self::Slot { index, .. } => Self::Slot {
                index,
                silent: true,
            },
            Self::Special { name, .. } => Self::Special { name, silent: true },
        }
    }
}

/// Generic authority-owned launch placement from one spawned process (pinned
/// Hyprland exec rule subset). Fields only override the adapter-provided
/// window policy when explicitly present.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LaunchPlacement {
    pub floating: Option<bool>,
    pub no_initial_focus: Option<bool>,
    pub size: Option<(u32, u32)>,
    pub workspace: Option<WorkspacePlacement>,
}

impl LaunchPlacement {
    /// Apply this placement after the adapter policy in pinned rule order; an
    /// explicit unfloat clears pin so a launch-placed tiled window stays tiled.
    pub fn overlay(&self, mut base: WindowPolicy) -> WindowPolicy {
        if let Some(floating) = self.floating {
            base.floating = floating;
            if !floating {
                base.pinned = false;
            }
        }
        if let Some(no_initial_focus) = self.no_initial_focus {
            base.no_initial_focus = no_initial_focus;
        }
        if let Some(size) = self.size {
            base.size = Some(size);
        }
        if let Some(workspace) = self.workspace {
            base.workspace = Some(workspace);
        }
        base
    }
}

/// Deterministic content-box aspect fit matching the pinned DragController
/// selection (`width * ratio > height` keeps width, else keeps height) with
/// half-away-from-zero integer rounding and a bounded max clamp. Minimum is
/// one pixel per axis.
pub fn fit_aspect_ratio(base: (u32, u32), desired: (u32, u32), max: (u32, u32)) -> (u32, u32) {
    if base.0 == 0 || base.1 == 0 {
        return (desired.0.max(1), desired.1.max(1));
    }
    let (bw, bh) = (u64::from(base.0), u64::from(base.1));
    let dw = u64::from(desired.0.max(1));
    let dh = u64::from(desired.1.max(1));
    let round_div = |num: u64, den: u64| -> u64 { (num.saturating_add(den / 2)) / den };
    let (mut w, mut h) = if dw.saturating_mul(bh) > dh.saturating_mul(bw) {
        (dw, round_div(dw.saturating_mul(bh), bw).max(1))
    } else {
        (round_div(dh.saturating_mul(bw), bh).max(1), dh)
    };
    let mw = u64::from(max.0.max(1));
    let mh = u64::from(max.1.max(1));
    if w > mw || h > mh {
        let h_at_max_w = round_div(mw.saturating_mul(bh), bw).max(1);
        if h_at_max_w <= mh {
            w = mw;
            h = h_at_max_w;
        } else {
            let w_at_max_h = round_div(mh.saturating_mul(bw), bh).max(1);
            h = mh;
            w = w_at_max_h.min(mw).max(1);
        }
    }
    (
        w.min(u64::from(u32::MAX)) as u32,
        h.min(u64::from(u32::MAX)) as u32,
    )
}

/// The one canonical content-to-outer window-box conversion: expand a content
/// rectangle by `border` on every edge (the same 2*border difference used by
/// floating outer geometry, pointer hit testing and border rendering).
fn outer_rect_from_content(inner: TileRect, border: u32) -> TileRect {
    if inner.is_empty() || border == 0 {
        return inner;
    }
    let b = i64::from(border);
    let width = i64::from(inner.width).saturating_add(b * 2);
    let height = i64::from(inner.height).saturating_add(b * 2);
    TileRect::new(
        (i64::from(inner.x) - b).clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32,
        (i64::from(inner.y) - b).clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32,
        width.clamp(0, i64::from(u32::MAX)) as u32,
        height.clamp(0, i64::from(u32::MAX)) as u32,
    )
}

fn aspect_adjusted_content_size(
    meta: &WindowMeta,
    width: u32,
    height: u32,
    area: TileRect,
    current_dims: Option<(u32, u32)>,
) -> (u32, u32, Option<(u32, u32)>) {
    if !meta.keep_aspect_ratio {
        return (width, height, meta.aspect_base);
    }
    let base = meta
        .aspect_base
        .or(meta.float_size)
        .or_else(|| current_dims.map(|(w, h)| (w.max(1), h.max(1))));
    let Some(base) = base else {
        return (width, height, None);
    };
    let max = (
        area.width.clamp(1, MAX_FLOAT_DIMENSION),
        area.height.clamp(1, MAX_FLOAT_DIMENSION),
    );
    let fit = fit_aspect_ratio(base, (width, height), max);
    (fit.0, fit.1, Some(base))
}

/// Closed tag-name validation shared by authority acceptance and snapshots.
pub fn valid_window_tag(tag: &str) -> bool {
    !tag.is_empty()
        && tag.len() <= MAX_TAG_BYTES
        && tag
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.' | b'*'))
}

/// XKB modifier masks as delivered by `wl_keyboard.modifiers` depressed state.
pub const MOD_SHIFT: u32 = 1 << 0;
pub const MOD_CONTROL: u32 = 1 << 2;
pub const MOD_ALT: u32 = 1 << 3;

/// Linux input keycodes for keys present in the static keymap subset.
pub const KEY_1: u32 = 2;
pub const KEY_2: u32 = 3;
pub const KEY_3: u32 = 4;
pub const KEY_0: u32 = 11;
pub const KEY_Q: u32 = 16;
pub const KEY_RETURN: u32 = 28;
pub const KEY_F: u32 = 33;
pub const KEY_H: u32 = 35;
pub const KEY_L: u32 = 38;
pub const KEY_UP: u32 = 103;
pub const KEY_LEFT: u32 = 105;
pub const KEY_RIGHT: u32 = 106;
pub const KEY_DOWN: u32 = 108;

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

/// Closed authority tiled-layout selection per workspace. Floating remains a
/// per-window state (pinned Omarchy floats whole workspaces by floating/tagging
/// windows, not via a tiled layout).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum WorkspaceLayout {
    #[default]
    Dwindle,
    Scrolling,
}

impl WorkspaceLayout {
    pub fn label(self) -> &'static str {
        match self {
            Self::Dwindle => "dwindle",
            Self::Scrolling => "scrolling",
        }
    }

    pub fn from_label(label: &str) -> Option<Self> {
        match label {
            "dwindle" => Some(Self::Dwindle),
            "scrolling" => Some(Self::Scrolling),
            _ => None,
        }
    }

    pub const ALL: &'static [WorkspaceLayout] = &[Self::Dwindle, Self::Scrolling];
}

/// Fixed-point scrolling column width ratio (1/10000). Pinned Hyprland
/// `scrolling:column_width` defaults to 0.5; pinned Omarchy config sets 0.49.
/// Configuration validation accepts 0.10..=1.00 (`1000..=10000`).
pub const SCROLLING_WIDTH_SCALE: u32 = 10_000;
pub const DEFAULT_SCROLLING_COLUMN_WIDTH: u32 = 4_900;
pub const MIN_SCROLLING_CONFIG_WIDTH: u32 = 1_000;
pub const MAX_SCROLLING_COLUMN_WIDTH: u32 = 10_000;
/// Pinned Hyprland scrolling runtime resize floor (`MIN_COLUMN_WIDTH = 0.05`).
pub const MIN_SCROLLING_WIDTH: u32 = 500;
/// Per-column target height fractions sum to 1,000,000; stacked targets keep
/// at least 10% height (`MIN_ROW_HEIGHT`).
const SCROLL_TARGET_SCALE: u32 = 1_000_000;
const MIN_SCROLL_ROW_HEIGHT: u32 = 100_000;

/// Pure WM style/configuration (closed minimal surface shared with the
/// external Lua adapter).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WmConfig {
    pub gaps_in: u32,
    pub gaps_out: u32,
    pub border_size: u32,
    pub active_border: u32,
    pub inactive_border: u32,
    /// Pinned Hyprland `general:resize_on_border` / `general:extend_border_grab_area`
    /// and `binds:drag_threshold` interactive pointer policy (Hyprland defaults:
    /// false, 15, 0).
    pub resize_on_border: bool,
    pub extend_border_grab_area: u32,
    pub drag_threshold: u32,
    /// Default scrolling column width for newly created columns.
    pub scrolling_column_width: u32,
}

impl Default for WmConfig {
    fn default() -> Self {
        Self {
            gaps_in: 0,
            gaps_out: 0,
            border_size: 0,
            active_border: 0x00ff_ffff,
            inactive_border: 0x0044_4444,
            resize_on_border: false,
            extend_border_grab_area: 15,
            drag_threshold: 0,
            scrolling_column_width: DEFAULT_SCROLLING_COLUMN_WIDTH,
        }
    }
}

fn rect_from_edges(x0: i64, y0: i64, x1: i64, y1: i64) -> TileRect {
    if x1 <= x0 || y1 <= y0 {
        return TileRect::default();
    }
    let x = x0.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
    let y = y0.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
    let width = (x1 - x0).clamp(0, i64::from(u32::MAX)) as u32;
    let height = (y1 - y0).clamp(0, i64::from(u32::MAX)) as u32;
    TileRect::new(x, y, width, height)
}

fn inset_rect(rect: TileRect, left: u32, top: u32, right: u32, bottom: u32) -> TileRect {
    if rect.is_empty() {
        return TileRect::default();
    }
    let x0 = i64::from(rect.x) + i64::from(left);
    let y0 = i64::from(rect.y) + i64::from(top);
    let x1 = i64::from(rect.x) + i64::from(rect.width) - i64::from(right);
    let y1 = i64::from(rect.y) + i64::from(rect.height) - i64::from(bottom);
    rect_from_edges(x0, y0, x1, y1)
}

fn rounded_box(x: f64, y: f64, w: f64, h: f64) -> TileRect {
    if w <= 0.0 || h <= 0.0 {
        return TileRect::default();
    }
    let x0 = x.round();
    let y0 = y.round();
    let x1 = (x + w).round();
    let y1 = (y + h).round();
    if !x0.is_finite() || !y0.is_finite() || !x1.is_finite() || !y1.is_finite() {
        return TileRect::default();
    }
    rect_from_edges(x0 as i64, y0 as i64, x1 as i64, y1 as i64)
}

type FloatRect = (f64, f64, f64, f64);

fn float_rect(r: TileRect) -> FloatRect {
    (r.x.into(), r.y.into(), r.width.into(), r.height.into())
}

/// Fixed-point dwindle split ratio matching pinned Hyprland `splitRatio`
/// semantics: the first (left/top) child receives `ratio/2` of the parent
/// extent, default `1.0`, clamped to Hyprland's `0.1..=1.9` (5%..95%).
pub const SPLIT_RATIO_SCALE: u32 = 10_000;
const SPLIT_RATIO_DEFAULT: u32 = SPLIT_RATIO_SCALE;
const SPLIT_RATIO_MIN: u32 = SPLIT_RATIO_SCALE / 10;
const SPLIT_RATIO_MAX: u32 = SPLIT_RATIO_SCALE * 19 / 10;
/// Largest accepted relative keyboard resize delta per axis (pixels).
pub const MAX_RESIZE_PIXELS: i32 = 1024;
/// Largest accepted relative floating move delta per axis (pixels).
pub const MAX_FLOAT_REL_STEP: i32 = 1024;

fn split_boxes(
    split_top: bool,
    ratio: u32,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
) -> (FloatRect, FloatRect) {
    let fraction = f64::from(ratio) / (2.0 * f64::from(SPLIT_RATIO_SCALE));
    if split_top {
        let first = h * fraction;
        ((x, y, w, first), (x, y + first, w, h - first))
    } else {
        let first = w * fraction;
        ((x, y, first, h), (x + first, y, w - first, h))
    }
}

fn tiled_gaps_box(node: TileRect, work: TileRect, gaps: u32) -> TileRect {
    if node.is_empty() || work.is_empty() {
        return TileRect::default();
    }
    let g = i64::from(gaps);
    let nx0 = i64::from(node.x);
    let ny0 = i64::from(node.y);
    let nx1 = nx0 + i64::from(node.width);
    let ny1 = ny0 + i64::from(node.height);
    let wx0 = i64::from(work.x);
    let wy0 = i64::from(work.y);
    let wx1 = wx0 + i64::from(work.width);
    let wy1 = wy0 + i64::from(work.height);
    let left = if nx0 == wx0 {
        0
    } else if nx0 == wx1 {
        2 * g
    } else {
        g
    };
    let right = if nx1 == wx1 {
        0
    } else if nx1 == wx0 {
        2 * g
    } else {
        g
    };
    rect_from_edges(
        nx0 + left,
        ny0 + if ny0 == wy0 { 0 } else { g },
        nx1 - right,
        ny1 - if ny1 == wy1 { 0 } else { g },
    )
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum DwindleNode {
    Leaf(SurfaceKey),
    Split {
        split_top: bool,
        ratio: u32,
        first: Box<DwindleNode>,
        second: Box<DwindleNode>,
    },
}

impl DwindleNode {
    fn split(split_top: bool, ratio: u32, first: Self, second: Self) -> Self {
        Self::Split {
            split_top,
            ratio,
            first: Box::new(first),
            second: Box::new(second),
        }
    }

    fn contains(&self, key: SurfaceKey) -> bool {
        match self {
            Self::Leaf(k) => *k == key,
            Self::Split { first, second, .. } => first.contains(key) || second.contains(key),
        }
    }

    fn first_leaf(&self) -> Option<SurfaceKey> {
        match self {
            Self::Leaf(k) => Some(*k),
            Self::Split { first, .. } => first.first_leaf(),
        }
    }

    fn collect_leaves(&self, out: &mut Vec<SurfaceKey>) {
        match self {
            Self::Leaf(k) => out.push(*k),
            Self::Split { first, second, .. } => {
                first.collect_leaves(out);
                second.collect_leaves(out);
            }
        }
    }

    fn layout_boxes(&self, rect: FloatRect, out: &mut Vec<(SurfaceKey, TileRect)>) {
        let (x, y, w, h) = rect;
        match self {
            Self::Leaf(k) => out.push((*k, rounded_box(x, y, w, h))),
            Self::Split {
                split_top,
                ratio,
                first,
                second,
            } => {
                let (fb, sb) = split_boxes(*split_top, *ratio, x, y, w, h);
                first.layout_boxes(fb, out);
                second.layout_boxes(sb, out);
            }
        }
    }

    /// Insert `key` by splitting `anchor`'s leaf box using its current aspect.
    /// With a drop point `key` is the first (left/top) child before the box
    /// midpoint on the split axis and the second child otherwise, matching
    /// pinned Hyprland `CDwindleAlgorithm::addTarget`; without one it is second.
    fn insert_at(
        self,
        anchor: SurfaceKey,
        key: SurfaceKey,
        rect: FloatRect,
        drop: Option<(i32, i32)>,
    ) -> (Self, Option<bool>) {
        let (x, y, w, h) = rect;
        match self {
            Self::Leaf(k) if k == anchor => {
                let split_top = w <= h;
                let second = drop.is_none_or(|(px, py)| {
                    if split_top {
                        f64::from(py) >= y + h / 2.0
                    } else {
                        f64::from(px) >= x + w / 2.0
                    }
                });
                let (first, second_node) = if second {
                    (Self::Leaf(k), Self::Leaf(key))
                } else {
                    (Self::Leaf(key), Self::Leaf(k))
                };
                let node = Self::split(split_top, SPLIT_RATIO_DEFAULT, first, second_node);
                (node, Some(second))
            }
            Self::Split {
                split_top,
                ratio,
                first,
                second,
            } => {
                let (fb, sb) = split_boxes(split_top, ratio, x, y, w, h);
                if first.contains(anchor) {
                    let (first, placed) = first.insert_at(anchor, key, fb, drop);
                    (Self::split(split_top, ratio, first, *second), placed)
                } else if second.contains(anchor) {
                    let (second, placed) = second.insert_at(anchor, key, sb, drop);
                    (Self::split(split_top, ratio, *first, second), placed)
                } else {
                    (Self::split(split_top, ratio, *first, *second), None)
                }
            }
            other => (other, None),
        }
    }

    fn remove_leaf(self, key: SurfaceKey) -> Option<Self> {
        match self {
            Self::Leaf(k) if k == key => None,
            Self::Leaf(k) => Some(Self::Leaf(k)),
            Self::Split {
                split_top,
                ratio,
                first,
                second,
            } => match (first.remove_leaf(key), second.remove_leaf(key)) {
                (Some(first), Some(second)) => Some(Self::split(split_top, ratio, first, second)),
                (Some(only), None) | (None, Some(only)) => Some(only),
                (None, None) => None,
            },
        }
    }

    fn replace_leaf(self, old: SurfaceKey, new: SurfaceKey) -> Self {
        match self {
            Self::Leaf(k) => Self::Leaf(if k == old { new } else { k }),
            Self::Split {
                split_top,
                ratio,
                first,
                second,
            } => Self::split(
                split_top,
                ratio,
                first.replace_leaf(old, new),
                second.replace_leaf(old, new),
            ),
        }
    }

    fn swap_leaves(self, a: SurfaceKey, b: SurfaceKey) -> Self {
        match self {
            Self::Leaf(k) => Self::Leaf(if k == a {
                b
            } else if k == b {
                a
            } else {
                k
            }),
            Self::Split {
                split_top,
                ratio,
                first,
                second,
            } => Self::split(
                split_top,
                ratio,
                first.swap_leaves(a, b),
                second.swap_leaves(a, b),
            ),
        }
    }

    /// Toggle the split orientation of `key`'s immediate parent split in
    /// place. Returns whether a parent split existed (a lone leaf is unchanged).
    fn toggle_split_for(&mut self, key: SurfaceKey) -> bool {
        let Self::Split {
            split_top,
            first,
            second,
            ..
        } = self
        else {
            return false;
        };
        if matches!(first.as_ref(), Self::Leaf(k) if *k == key)
            || matches!(second.as_ref(), Self::Leaf(k) if *k == key)
        {
            *split_top = !*split_top;
            true
        } else {
            first.toggle_split_for(key) || second.toggle_split_for(key)
        }
    }

    /// Resize the focused leaf by adjusting the deepest ancestor split on the
    /// requested axis (`vertical=false` for x/width, `true` for y/height),
    /// matching pinned Hyprland dwindle relative resize ratio semantics.
    fn resize_axis_for(
        &mut self,
        key: SurfaceKey,
        vertical: bool,
        delta: i32,
        rect: FloatRect,
    ) -> Option<bool> {
        let (x, y, w, h) = rect;
        if delta == 0 {
            return None;
        }
        let Self::Split {
            split_top,
            ratio,
            first,
            second,
        } = self
        else {
            return None;
        };
        let (fb, sb) = split_boxes(*split_top, *ratio, x, y, w, h);
        let (child, cb) = if first.contains(key) {
            (first.as_mut(), fb)
        } else if second.contains(key) {
            (second.as_mut(), sb)
        } else {
            return None;
        };
        if let Some(changed) = child.resize_axis_for(key, vertical, delta, cb) {
            return Some(changed);
        }
        if *split_top != vertical {
            return None;
        }
        let extent = if vertical { h } else { w };
        if extent <= 0.0 {
            return Some(false);
        }
        let change = (f64::from(delta) * 2.0 * f64::from(SPLIT_RATIO_SCALE) / extent).round();
        if !change.is_finite() {
            return Some(false);
        }
        let updated = (i64::from(*ratio) + change as i64)
            .clamp(i64::from(SPLIT_RATIO_MIN), i64::from(SPLIT_RATIO_MAX))
            as u32;
        if updated == *ratio {
            return Some(false);
        }
        *ratio = updated;
        Some(true)
    }
}

/// Deterministic bounded floating rectangle for floating index `index`:
/// `2/3` of the usable area, centered and cascaded by `FLOATING_CASCADE`
/// pixels, clamped so the rectangle stays inside the usable area.
pub fn floating_rect(area: TileRect, index: usize) -> TileRect {
    if area.width == 0 || area.height == 0 {
        return TileRect::default();
    }
    let fw = (area.width.saturating_mul(2) / 3).max(1).min(area.width);
    let fh = (area.height.saturating_mul(2) / 3).max(1).min(area.height);
    let max_x = i64::from(area.x) + i64::from(area.width - fw);
    let max_y = i64::from(area.y) + i64::from(area.height - fh);
    let base_x = i64::from(area.x) + i64::from(area.width - fw) / 2;
    let base_y = i64::from(area.y) + i64::from(area.height - fh) / 2;
    let index_i64 = i64::try_from(index).unwrap_or(i64::MAX / 2);
    let offset = i64::from(FLOATING_CASCADE).saturating_mul(index_i64);
    let x = (base_x.saturating_add(offset))
        .min(max_x)
        .clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
    let y = (base_y.saturating_add(offset))
        .min(max_y)
        .clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
    TileRect::new(x, y, fw, fh)
}

label_enum! {
    /// Directional focus/move axis.
    pub enum Direction {
        Left => "left",
        Right => "right",
        Up => "up",
        Down => "down",
    }
}

impl Direction {
    pub fn from_label(label: &str) -> Option<Self> {
        match label {
            "left" => Some(Self::Left),
            "right" => Some(Self::Right),
            "up" => Some(Self::Up),
            "down" => Some(Self::Down),
            _ => None,
        }
    }
}

/// Closed shared native command vocabulary. Physical bindings use `None`/focused
/// targets resolved at dispatch time; explicit-target dispatch maps an
/// authority window id to a surface and uses the `Some(surface)` forms.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WmCommand {
    FocusPrev,
    FocusNext,
    FocusDirection(Direction),
    FocusWindow(SurfaceKey),
    SwapPrev,
    SwapNext,
    SwapDirection {
        window: Option<SurfaceKey>,
        direction: Direction,
    },
    SwitchWorkspace(usize),
    SwitchWorkspaceRelative(i32),
    SwitchWorkspacePrevious,
    MoveToWorkspace {
        window: Option<SurfaceKey>,
        target: usize,
        follow: bool,
    },
    ToggleSpecial(SpecialWorkspaceName),
    MoveToSpecial {
        window: Option<SurfaceKey>,
        target: SpecialWorkspaceName,
        follow: bool,
    },
    Close(Option<SurfaceKey>),
    ToggleFloat(Option<SurfaceKey>),
    ToggleFullscreen(Option<SurfaceKey>),
    ToggleMaximized(Option<SurfaceKey>),
    SetFullscreenMode {
        window: Option<SurfaceKey>,
        mode: FullscreenMode,
    },
    SetFullscreenState {
        window: Option<SurfaceKey>,
        internal: i32,
        client: i32,
        action: FullscreenStateAction,
    },
    SetWorkspaceLayout {
        workspace: usize,
        layout: WorkspaceLayout,
    },
    SetDefaultLayout(WorkspaceLayout),
    TagWindow {
        window: Option<SurfaceKey>,
        add: bool,
        tag: String,
    },
    SetWindowOpaque {
        window: Option<SurfaceKey>,
        opaque: Option<bool>,
    },
    GroupToggle,
    GroupNext,
    GroupPrev,
    GroupActive(usize),
    GroupMoveOut,
    MoveIntoGroup(Direction),
    ToggleSplit,
    Resize {
        x: i32,
        y: i32,
    },
    ResizeWindow {
        window: SurfaceKey,
        x: i32,
        y: i32,
    },
    SwapWindow {
        window: SurfaceKey,
        target: SurfaceKey,
    },
    DropWindow {
        window: SurfaceKey,
        target: SurfaceKey,
        x: i32,
        y: i32,
    },
    PinWindow {
        window: Option<SurfaceKey>,
        pinned: Option<bool>,
    },
    SetFloatSize {
        window: Option<SurfaceKey>,
        width: u32,
        height: u32,
    },
    SetFloatPosition {
        window: Option<SurfaceKey>,
        x: i32,
        y: i32,
    },
    SetFloatGeometry {
        window: Option<SurfaceKey>,
        x: i32,
        y: i32,
        width: u32,
        height: u32,
    },
    CenterFloat(Option<SurfaceKey>),
    AlterZorder {
        window: Option<SurfaceKey>,
        top: bool,
    },
    /// Focus the next/previous output by relative step (±1 only).
    FocusMonitorRelative(i32),
    /// Move the active workspace to the adjacent output in one direction.
    MoveWorkspaceToMonitor(Direction),
    /// Move the focused/explicit window to the adjacent output in one direction.
    MoveWindowToMonitor {
        window: Option<SurfaceKey>,
        direction: Direction,
    },
}

/// Outcome of applying one shared native command to pure WM state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommandOutcome {
    /// State unchanged (no-op, invalid target or missing focus).
    Unchanged,
    /// Layout/workspace/focus/floating/fullscreen state changed.
    Changed,
    /// Close request target resolved; no WM state mutation (the authority
    /// dispatches `xdg_toplevel.close`; removal is observed on destroy/unmap).
    Close(SurfaceKey),
}

impl CommandOutcome {
    pub fn changed(self) -> bool {
        matches!(self, Self::Changed)
    }
}

fn outcome(changed: bool) -> CommandOutcome {
    if changed {
        CommandOutcome::Changed
    } else {
        CommandOutcome::Unchanged
    }
}

/// Match an authority-owned input keycode plus depressed modifier mask against
/// the documented minimal shortcut set. Unknown/unbound keys return `None`.
pub fn match_keybinding(keycode: u32, depressed: u32) -> Option<WmCommand> {
    if depressed & MOD_ALT == 0 || depressed & MOD_CONTROL != 0 {
        return None;
    }
    let shift = depressed & MOD_SHIFT != 0;
    let direction = match keycode {
        KEY_LEFT => Some(Direction::Left),
        KEY_RIGHT => Some(Direction::Right),
        KEY_UP => Some(Direction::Up),
        KEY_DOWN => Some(Direction::Down),
        _ => None,
    };
    if let Some(direction) = direction {
        return Some(if shift {
            WmCommand::SwapDirection {
                window: None,
                direction,
            }
        } else {
            WmCommand::FocusDirection(direction)
        });
    }
    let digit = match keycode {
        KEY_1..=10 => Some((keycode - KEY_1) as usize),
        KEY_0 => Some(WORKSPACE_COUNT - 1),
        _ => None,
    };
    if let Some(target) = digit {
        return Some(if shift {
            WmCommand::MoveToWorkspace {
                window: None,
                target,
                follow: true,
            }
        } else {
            WmCommand::SwitchWorkspace(target)
        });
    }
    match (keycode, shift) {
        (KEY_H, false) => Some(WmCommand::FocusPrev),
        (KEY_L, false) => Some(WmCommand::FocusNext),
        (KEY_H, true) => Some(WmCommand::SwapPrev),
        (KEY_L, true) => Some(WmCommand::SwapNext),
        (KEY_Q, false) => Some(WmCommand::Close(None)),
        (KEY_F, false) => Some(WmCommand::ToggleFloat(None)),
        (KEY_RETURN, false) => Some(WmCommand::ToggleFullscreen(None)),
        _ => None,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct WindowMeta {
    workspace: usize,
    floating: bool,
    pinned: bool,
    fullscreen: FullscreenMode,
    client_fullscreen: FullscreenMode,
    tags: Vec<String>,
    float_size: Option<(u32, u32)>,
    float_move: Option<(i32, i32)>,
    float_center: bool,
    border_size: Option<u32>,
    opacity_active_milli: u16,
    opacity_inactive_milli: u16,
    opaque: bool,
    no_follow_mouse: bool,
    no_dim: bool,
    idle_inhibit: IdleInhibitMode,
    keep_aspect_ratio: bool,
    no_screen_share: bool,
    /// Canonical content-box dimensions for keep_aspect_ratio.
    aspect_base: Option<(u32, u32)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct WindowGroup {
    members: Vec<SurfaceKey>,
    active: SurfaceKey,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ScrollTarget {
    key: SurfaceKey,
    /// Height fraction in 1/1,000,000 of the column's usable height.
    size: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ScrollColumn {
    width: u32,
    targets: Vec<ScrollTarget>,
}

impl ScrollColumn {
    fn new(key: SurfaceKey, width: u32) -> Self {
        Self {
            width: width.clamp(MIN_SCROLLING_WIDTH, MAX_SCROLLING_COLUMN_WIDTH),
            targets: vec![ScrollTarget {
                key,
                size: SCROLL_TARGET_SCALE,
            }],
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Workspace {
    /// Stable bottom-to-top window order (map order, modified by swap/move).
    order: Vec<SurfaceKey>,
    /// Remembered focused window for this workspace.
    focused: Option<SurfaceKey>,
    /// Binary dwindle tree for non-floating windows on this workspace.
    tree: Option<DwindleNode>,
    /// Effective tiled layout for this workspace.
    layout: WorkspaceLayout,
    /// Explicit per-workspace layout override (`None` follows the session
    /// default layout). Special workspaces never carry an override.
    layout_override: Option<WorkspaceLayout>,
    /// Deterministic scrolling columns when `layout == Scrolling`.
    scroll_columns: Vec<ScrollColumn>,
    /// Camera offset in pixels (positive scrolls content left; fit/center
    /// adjustments are deterministic and animation-free).
    scroll_offset: i32,
    /// Bounded active window groups on this workspace.
    groups: Vec<WindowGroup>,
}

impl Workspace {
    fn group_index(&self, key: SurfaceKey) -> Option<usize> {
        self.groups
            .iter()
            .position(|group| group.members.contains(&key))
    }

    fn group_hidden(&self, key: SurfaceKey) -> bool {
        self.group_index(key)
            .is_some_and(|index| self.groups[index].active != key)
    }

    fn insert_dwindle(&mut self, key: SurfaceKey, hint: Option<SurfaceKey>, work: TileRect) {
        let Some(tree) = self.tree.take() else {
            self.tree = Some(DwindleNode::Leaf(key));
            return;
        };
        let anchor = hint
            .filter(|k| tree.contains(*k))
            .or_else(|| self.order.iter().rev().copied().find(|k| tree.contains(*k)))
            .or_else(|| tree.first_leaf());
        self.tree = Some(match anchor {
            Some(anchor) => tree.insert_at(anchor, key, float_rect(work), None).0,
            None => tree,
        });
    }

    fn scroll_find(&self, key: SurfaceKey) -> Option<(usize, usize)> {
        for (ci, column) in self.scroll_columns.iter().enumerate() {
            if let Some(ti) = column.targets.iter().position(|target| target.key == key) {
                return Some((ci, ti));
            }
        }
        None
    }

    fn scroll_contains(&self, key: SurfaceKey) -> bool {
        self.scroll_find(key).is_some()
    }

    fn scroll_widths(&self, usable_w: f64) -> Vec<f64> {
        if self.scroll_columns.len() == 1 {
            return vec![usable_w];
        }
        self.scroll_columns
            .iter()
            .map(|column| usable_w * f64::from(column.width) / f64::from(SCROLLING_WIDTH_SCALE))
            .collect()
    }

    fn scroll_offsets(&self, usable_w: f64) -> (Vec<f64>, f64) {
        let widths = self.scroll_widths(usable_w);
        let max_extent: f64 = widths.iter().sum();
        let offset = if self.scroll_columns.len() == 1 {
            0.0
        } else if max_extent < usable_w {
            ((max_extent - usable_w) / 2.0).round()
        } else {
            f64::from(self.scroll_offset).clamp(0.0, (max_extent - usable_w).max(0.0))
        };
        (widths, offset)
    }

    /// Pinned scrolling `fitCol`: keep the focused/new column within the
    /// viewport, clamping the camera offset deterministically.
    fn scroll_fit_col(&mut self, column: usize, usable_w: f64) {
        if usable_w <= 0.0 || column >= self.scroll_columns.len() {
            self.scroll_offset = 0;
            return;
        }
        let widths = self.scroll_widths(usable_w);
        let start: f64 = widths[..column].iter().sum();
        let size = widths[column];
        let lo = start - usable_w + size;
        let hi = start;
        let old = f64::from(self.scroll_offset);
        let next = if lo > hi {
            start - (usable_w - size) / 2.0
        } else {
            old.clamp(lo, hi)
        };
        self.scroll_offset = next.round() as i32;
    }

    fn insert_scroll_at(&mut self, index: usize, key: SurfaceKey, work: TileRect, width: u32) {
        self.scroll_columns.insert(
            index.min(self.scroll_columns.len()),
            ScrollColumn::new(key, width),
        );
        self.scroll_fit_col(index, f64::from(work.width));
    }

    fn insert_scroll_column(
        &mut self,
        key: SurfaceKey,
        hint: Option<SurfaceKey>,
        work: TileRect,
        width: u32,
    ) {
        let index = if self.scroll_columns.is_empty() {
            0
        } else {
            hint.and_then(|key| self.scroll_find(key).map(|(ci, _)| ci + 1))
                .unwrap_or(self.scroll_columns.len())
        };
        self.insert_scroll_at(index, key, work, width);
    }

    fn insert_tiled(
        &mut self,
        key: SurfaceKey,
        hint: Option<SurfaceKey>,
        work: TileRect,
        scroll_width: u32,
    ) {
        match self.layout {
            WorkspaceLayout::Dwindle => self.insert_dwindle(key, hint, work),
            WorkspaceLayout::Scrolling => self.insert_scroll_column(key, hint, work, scroll_width),
        }
    }

    fn remove_tiled(&mut self, key: SurfaceKey) {
        match self.layout {
            WorkspaceLayout::Dwindle => {
                if let Some(tree) = self.tree.take() {
                    self.tree = tree.remove_leaf(key);
                }
            }
            WorkspaceLayout::Scrolling => {
                if let Some((ci, ti)) = self.scroll_find(key) {
                    self.scroll_columns[ci].targets.remove(ti);
                    if self.scroll_columns[ci].targets.is_empty() {
                        self.scroll_columns.remove(ci);
                    }
                    self.scroll_offset = 0;
                }
            }
        }
    }

    fn replace_tiled(&mut self, old: SurfaceKey, new: SurfaceKey) {
        match self.layout {
            WorkspaceLayout::Dwindle => {
                if let Some(tree) = self.tree.take() {
                    self.tree = Some(tree.replace_leaf(old, new));
                }
            }
            WorkspaceLayout::Scrolling => self.scroll_replace(old, new),
        }
    }

    fn contains_tiled(&self, key: SurfaceKey) -> bool {
        match self.layout {
            WorkspaceLayout::Dwindle => self.tree.as_ref().is_some_and(|tree| tree.contains(key)),
            WorkspaceLayout::Scrolling => self.scroll_contains(key),
        }
    }

    fn first_tiled(&self) -> Option<SurfaceKey> {
        match self.layout {
            WorkspaceLayout::Dwindle => self.tree.as_ref().and_then(DwindleNode::first_leaf),
            WorkspaceLayout::Scrolling => self
                .scroll_columns
                .iter()
                .flat_map(|column| column.targets.iter())
                .map(|target| target.key)
                .next(),
        }
    }

    fn scroll_replace(&mut self, old: SurfaceKey, new: SurfaceKey) {
        if let Some((ci, ti)) = self.scroll_find(old) {
            self.scroll_columns[ci].targets[ti].key = new;
        }
    }

    fn scroll_swap_targets(&mut self, a: SurfaceKey, b: SurfaceKey) {
        let (Some((ca, ta)), Some((cb, tb))) = (self.scroll_find(a), self.scroll_find(b)) else {
            return;
        };
        let key_a = self.scroll_columns[ca].targets[ta].key;
        let key_b = self.scroll_columns[cb].targets[tb].key;
        self.scroll_columns[ca].targets[ta].key = key_b;
        self.scroll_columns[cb].targets[tb].key = key_a;
    }

    fn scroll_resize(&mut self, key: SurfaceKey, dx: i32, dy: i32, work: TileRect) -> bool {
        let Some((ci, ti)) = self.scroll_find(key) else {
            return false;
        };
        let mut changed = false;
        if dx != 0 && work.width > 0 {
            // Pinned stock keyboard resize uses negative x to expand leftwards
            // (SUPER+code:20) and positive x to shrink (SUPER+code:21).
            let change = (-f64::from(dx) * f64::from(SCROLLING_WIDTH_SCALE) / f64::from(work.width))
                .round() as i64;
            let column = &mut self.scroll_columns[ci];
            let updated = (i64::from(column.width) + change).clamp(
                i64::from(MIN_SCROLLING_WIDTH),
                i64::from(MAX_SCROLLING_COLUMN_WIDTH),
            ) as u32;
            if updated != column.width {
                column.width = updated;
                changed = true;
            }
        }
        if dy != 0 && work.height > 0 {
            let column = &mut self.scroll_columns[ci];
            let count = column.targets.len();
            if count > 1 {
                let neighbor = if ti + 1 < count { ti + 1 } else { ti - 1 };
                let change = (f64::from(dy) * f64::from(SCROLL_TARGET_SCALE)
                    / f64::from(work.height))
                .round() as i64;
                if change != 0 {
                    let current = i64::from(column.targets[ti].size);
                    let other = i64::from(column.targets[neighbor].size);
                    let total = current + other;
                    let min = i64::from(MIN_SCROLL_ROW_HEIGHT).min(total / 2);
                    let updated = (current + change).clamp(min, total - min);
                    if updated != current {
                        column.targets[ti].size = updated as u32;
                        column.targets[neighbor].size = (total - updated) as u32;
                        changed = true;
                    }
                }
            }
        }
        changed
    }
}

/// Generation-stamped authoritative layout cache for one output/usable-area
/// geometry, covering all workspaces (bounded by `MAX_LAYERS` total windows).
#[derive(Debug, Clone)]
struct LayoutCache {
    version: u64,
    output: TileRect,
    area: TileRect,
    workspaces: Vec<Vec<(SurfaceKey, TileRect)>>,
}

/// Pure single-writer window/workspace/focus state.
#[derive(Debug, Clone)]
pub struct Wm {
    pub current: usize,
    /// Previously focused normal workspace (single monitor model).
    last_workspace: Option<usize>,
    /// Normal workspaces `0..WORKSPACE_COUNT` followed by special workspaces
    /// in creation order; `specials[i]` names slot `WORKSPACE_COUNT + i`.
    workspaces: Vec<Workspace>,
    pub specials: Vec<SpecialWorkspaceName>,
    /// Active named special workspace overlay (index into `specials`); hidden
    /// normal workspace state in `current` is preserved while it is shown.
    active_special: Option<usize>,
    /// Window membership and per-window layout state.
    windows: BTreeMap<SurfaceKey, WindowMeta>,
    /// Keys whose press was consumed as a WM shortcut and whose release must
    /// also be consumed instead of leaking to the focused client.
    pub consumed_keys: BTreeSet<u32>,
    pub config: WmConfig,
    pub default_layout: WorkspaceLayout,
    pub layout_version: u64,
    layout_cache: RefCell<Option<LayoutCache>>,
    pub layout_recomputes: Cell<u64>,
    pub layout_cache_reuses: Cell<u64>,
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
            last_workspace: None,
            workspaces: vec![Workspace::default(); WORKSPACE_COUNT],
            specials: Vec::new(),
            active_special: None,
            windows: BTreeMap::new(),
            consumed_keys: BTreeSet::new(),
            config: WmConfig::default(),
            default_layout: WorkspaceLayout::Dwindle,
            layout_version: 0,
            layout_cache: RefCell::new(None),
            layout_recomputes: Cell::new(0),
            layout_cache_reuses: Cell::new(0),
        }
    }

    /// Global default tiled layout (pinned `general:layout`).
    pub fn layout_label(&self) -> &'static str {
        self.default_layout.label()
    }

    /// Effective tiled layout of one workspace slot (special workspaces follow
    /// the session default).
    pub fn workspace_layout_label(&self, workspace: usize) -> &'static str {
        self.workspaces
            .get(workspace)
            .map(|ws| ws.layout.label())
            .unwrap_or(self.default_layout.label())
    }

    /// Effective tiled layout of the displayed workspace (status policy).
    pub fn current_layout_label(&self) -> &'static str {
        self.workspace_layout_label(self.effective_workspace())
    }

    /// Explicit per-workspace layout overrides keyed by zero-based normal slot.
    pub fn workspace_layout_overrides(&self) -> BTreeMap<usize, WorkspaceLayout> {
        let mut out = BTreeMap::new();
        for (workspace, ws) in self.workspaces.iter().enumerate().take(WORKSPACE_COUNT) {
            if let Some(layout) = ws.layout_override {
                out.insert(workspace, layout);
            }
        }
        out
    }

    fn switch_workspace_layout_in(
        &mut self,
        workspace: usize,
        new_layout: WorkspaceLayout,
        area: TileRect,
    ) {
        let Some(ws) = self.workspaces.get(workspace) else {
            return;
        };
        if ws.layout == new_layout {
            return;
        }
        let old_layout = ws.layout;
        let focused = ws.focused;
        let work = self.workspace_work_area(workspace, area);
        let scroll_width = self.config.scrolling_column_width;
        match (old_layout, new_layout) {
            (WorkspaceLayout::Dwindle, WorkspaceLayout::Scrolling) => {
                let mut keys = Vec::new();
                if let Some(tree) = self.workspaces[workspace].tree.as_ref() {
                    tree.collect_leaves(&mut keys);
                }
                let Some(ws) = self.workspaces.get_mut(workspace) else {
                    return;
                };
                ws.tree = None;
                ws.scroll_columns.clear();
                ws.scroll_offset = 0;
                ws.layout = WorkspaceLayout::Scrolling;
                for key in keys {
                    ws.scroll_columns.push(ScrollColumn::new(key, scroll_width));
                }
                if let Some(key) = focused {
                    if let Some((ci, _)) = ws.scroll_find(key) {
                        ws.scroll_fit_col(ci, f64::from(work.width));
                    }
                }
            }
            (WorkspaceLayout::Scrolling, WorkspaceLayout::Dwindle) => {
                let keys: Vec<SurfaceKey> = self.workspaces[workspace]
                    .scroll_columns
                    .iter()
                    .flat_map(|column| column.targets.iter().map(|target| target.key))
                    .collect();
                let Some(ws) = self.workspaces.get_mut(workspace) else {
                    return;
                };
                ws.scroll_columns.clear();
                ws.scroll_offset = 0;
                ws.tree = None;
                ws.layout = WorkspaceLayout::Dwindle;
                let mut hint = None;
                for key in keys {
                    ws.insert_dwindle(key, hint, work);
                    hint = Some(key);
                }
            }
            _ => {}
        }
    }

    fn apply_layouts_in(
        &mut self,
        default: WorkspaceLayout,
        explicit: &BTreeMap<usize, WorkspaceLayout>,
        area: TileRect,
    ) -> bool {
        let mut changed = false;
        if self.default_layout != default {
            self.default_layout = default;
            changed = true;
        }
        let slots = self.workspaces.len();
        for workspace in 0..slots {
            let desired_override = if workspace < WORKSPACE_COUNT {
                explicit.get(&workspace).copied()
            } else {
                None
            };
            let desired_layout = desired_override.unwrap_or(default);
            if self.workspaces[workspace].layout_override != desired_override {
                self.workspaces[workspace].layout_override = desired_override;
                changed = true;
            }
            if self.workspaces[workspace].layout != desired_layout {
                self.switch_workspace_layout_in(workspace, desired_layout, area);
                changed = true;
            }
        }
        changed
    }

    /// Apply an adapter-installed config and workspace layout set atomically on
    /// a candidate state (initial install or reload).
    pub fn set_config_and_layouts_in(
        &mut self,
        config: WmConfig,
        default: WorkspaceLayout,
        explicit: &BTreeMap<usize, WorkspaceLayout>,
        _output: TileRect,
        area: TileRect,
    ) -> bool {
        let config_changed = self.config != config;
        if config_changed {
            self.config = config;
        }
        let layouts_changed = self.apply_layouts_in(default, explicit, area);
        if config_changed || layouts_changed {
            self.note_layout_intent();
            true
        } else {
            false
        }
    }

    fn set_workspace_layout_in(
        &mut self,
        workspace: usize,
        layout: WorkspaceLayout,
        area: TileRect,
    ) -> bool {
        if workspace >= WORKSPACE_COUNT || workspace >= self.workspaces.len() {
            return false;
        }
        let old_override = self.workspaces[workspace].layout_override;
        let old_layout = self.workspaces[workspace].layout;
        self.workspaces[workspace].layout_override = Some(layout);
        if old_layout != layout {
            self.switch_workspace_layout_in(workspace, layout, area);
        }
        if old_override == Some(layout) && old_layout == layout {
            return false;
        }
        self.note_layout_intent();
        true
    }

    fn set_default_layout_in(&mut self, layout: WorkspaceLayout, area: TileRect) -> bool {
        if self.default_layout == layout {
            return false;
        }
        self.default_layout = layout;
        for workspace in 0..self.workspaces.len() {
            if self.workspaces[workspace].layout_override.is_none()
                && self.workspaces[workspace].layout != layout
            {
                self.switch_workspace_layout_in(workspace, layout, area);
            }
        }
        self.note_layout_intent();
        true
    }

    pub fn set_config(&mut self, config: WmConfig) -> bool {
        if self.config == config {
            return false;
        }
        self.config = config;
        self.note_layout_intent();
        true
    }

    fn note_layout_intent(&mut self) {
        self.layout_version = self.layout_version.saturating_add(1);
        *self.layout_cache.borrow_mut() = None;
    }

    fn invalidate_layout_cache(&self) {
        *self.layout_cache.borrow_mut() = None;
    }

    pub fn active_special(&self) -> Option<&str> {
        self.active_special
            .and_then(|index| self.specials.get(index))
            .map(SpecialWorkspaceName::as_str)
    }

    pub fn active_special_workspace(&self) -> Option<usize> {
        self.active_special.map(|index| WORKSPACE_COUNT + index)
    }

    pub fn special_workspace_slot(&self, name: &str) -> Option<usize> {
        self.specials
            .iter()
            .position(|entry| entry.as_str() == name)
            .map(|index| WORKSPACE_COUNT + index)
    }

    pub fn special_name_for(&self, workspace: usize) -> Option<&str> {
        workspace
            .checked_sub(WORKSPACE_COUNT)
            .and_then(|index| self.specials.get(index))
            .map(SpecialWorkspaceName::as_str)
    }

    /// Total workspace slots: ten normal plus lazily created specials.
    pub fn workspace_slots(&self) -> usize {
        self.workspaces.len()
    }

    /// Workspace currently displayed on the single output (active special
    /// overlays the normal workspace when shown).
    pub fn effective_workspace(&self) -> usize {
        self.active_special_workspace().unwrap_or(self.current)
    }

    pub fn workspace_is_visible(&self, workspace: usize) -> bool {
        workspace == self.effective_workspace()
            || (self.active_special.is_some() && workspace == self.current)
    }

    pub fn special_dim(&self) -> u8 {
        if self.active_special.is_some() {
            SPECIAL_DIM_ALPHA
        } else {
            0
        }
    }

    fn group_hidden_in(&self, workspace: usize, key: SurfaceKey) -> bool {
        self.workspaces
            .get(workspace)
            .is_some_and(|ws| ws.group_hidden(key))
    }

    fn is_group_hidden(&self, key: SurfaceKey) -> bool {
        self.windows
            .get(&key)
            .is_some_and(|meta| self.group_hidden_in(meta.workspace, key))
    }

    fn is_qconsole_special(&self, workspace: usize) -> bool {
        self.special_name_for(workspace) == Some("qconsole")
    }

    fn qconsole_panel(&self, workspace: usize, area: TileRect) -> TileRect {
        if area.is_empty() {
            return TileRect::default();
        }
        let tall = area.height / 2;
        let tiled = self
            .workspace_windows(workspace)
            .iter()
            .filter(|key| self.windows.get(key).is_some_and(|meta| !meta.floating))
            .count();
        let wide = if tiled <= 1 {
            area.width.min(tall.saturating_mul(2))
        } else {
            area.width
        };
        let side = (area.width - wide) / 2;
        TileRect::new(area.x.saturating_add(side as i32), area.y, wide, tall)
    }

    fn workspace_work_area(&self, workspace: usize, area: TileRect) -> TileRect {
        if self.is_qconsole_special(workspace) {
            self.qconsole_panel(workspace, area)
        } else {
            let g = self.config.gaps_out;
            inset_rect(area, g, g, g, g)
        }
    }

    pub fn workspace_border_size(&self, workspace: usize) -> u32 {
        if self.is_qconsole_special(workspace) {
            0
        } else {
            self.config.border_size
        }
    }

    /// Effective border size for one tracked window: explicit rule override
    /// else the workspace/global style. Fullscreen/maximized remains borderless
    /// at the layer-style call sites.
    pub fn window_border_size(&self, surface: SurfaceKey) -> u32 {
        let Some(meta) = self.windows.get(&surface) else {
            return 0;
        };
        meta.border_size
            .unwrap_or_else(|| self.workspace_border_size(meta.workspace))
    }

    /// Authority-owned rule tags for one window (empty when none).
    pub fn window_tags(&self, surface: SurfaceKey) -> &[String] {
        self.windows
            .get(&surface)
            .map(|meta| meta.tags.as_slice())
            .unwrap_or(&[])
    }

    /// Authority-owned per-window opaque override (default false).
    pub fn window_opaque(&self, surface: SurfaceKey) -> bool {
        self.windows.get(&surface).is_some_and(|meta| meta.opaque)
    }

    pub fn window_no_follow_mouse(&self, surface: SurfaceKey) -> bool {
        self.windows
            .get(&surface)
            .is_some_and(|meta| meta.no_follow_mouse)
    }

    pub fn window_no_dim(&self, surface: SurfaceKey) -> bool {
        self.windows.get(&surface).is_some_and(|meta| meta.no_dim)
    }

    pub fn window_idle_inhibit(&self, surface: SurfaceKey) -> IdleInhibitMode {
        self.windows
            .get(&surface)
            .map(|meta| meta.idle_inhibit)
            .unwrap_or_default()
    }

    pub fn window_keep_aspect_ratio(&self, surface: SurfaceKey) -> bool {
        self.windows
            .get(&surface)
            .is_some_and(|meta| meta.keep_aspect_ratio)
    }

    pub fn window_aspect_base(&self, surface: SurfaceKey) -> Option<(u32, u32)> {
        self.windows.get(&surface).and_then(|meta| meta.aspect_base)
    }

    pub fn window_no_screen_share(&self, surface: SurfaceKey) -> bool {
        self.windows
            .get(&surface)
            .is_some_and(|meta| meta.no_screen_share)
    }

    pub fn window_keys(&self) -> Vec<SurfaceKey> {
        let mut out = Vec::new();
        for workspace in 0..self.workspaces.len() {
            out.extend_from_slice(self.workspace_windows(workspace));
        }
        out
    }

    /// Rule-derived active/inactive opacity in thousandths before the opaque
    /// override is applied.
    pub fn window_rule_opacity(&self, surface: SurfaceKey) -> (u16, u16) {
        self.windows
            .get(&surface)
            .map(|meta| (meta.opacity_active_milli, meta.opacity_inactive_milli))
            .unwrap_or((DEFAULT_WINDOW_OPACITY_MILLI, DEFAULT_WINDOW_OPACITY_MILLI))
    }

    /// Effective `(active, inactive)` opacity in thousandths: opaque forces
    /// `1000/1000`, otherwise the rule-derived values (default `1000/1000`).
    pub fn window_effective_opacity(&self, surface: SurfaceKey) -> (u16, u16) {
        let Some(meta) = self.windows.get(&surface) else {
            return (DEFAULT_WINDOW_OPACITY_MILLI, DEFAULT_WINDOW_OPACITY_MILLI);
        };
        if meta.opaque {
            (MAX_WINDOW_OPACITY_MILLI, MAX_WINDOW_OPACITY_MILLI)
        } else {
            (meta.opacity_active_milli, meta.opacity_inactive_milli)
        }
    }

    /// Effective scene opacity for one window given whether it currently owns
    /// actual ordinary focus (D188).
    pub fn window_opacity_for_focus(&self, surface: SurfaceKey, active: bool) -> u16 {
        let (active_milli, inactive_milli) = self.window_effective_opacity(surface);
        if active {
            active_milli
        } else {
            inactive_milli
        }
    }

    /// Apply bounded rule re-evaluation results (tags/opacity only) to an
    /// existing window: dynamic tags (without trailing `*`) are preserved,
    /// rule-applied tags are recomputed from `tags`, and opacity replaces the
    /// rule-derived pair (`None` resets to 1000/1000). Returns whether anything
    /// changed. Bounded: rejects overflow instead of truncating.
    pub fn apply_window_rule_eval(
        &mut self,
        surface: SurfaceKey,
        tags: &[String],
        opacity: Option<(u16, u16)>,
    ) -> bool {
        self.apply_window_rule_eval_inner(surface, tags, opacity, None, None, true)
    }

    /// Apply a full rule re-evaluation result: legacy tags/opacity plus the
    /// D234 closed policy flags (last matching rule wins). Missing rule values
    /// reset to defaults. `current_dims` supplies the current content-box size
    /// when a rule first enables keep_aspect_ratio without a configured size.
    pub fn apply_window_rule_policy_eval(
        &mut self,
        surface: SurfaceKey,
        policy: &WindowPolicy,
        current_dims: Option<(u32, u32)>,
    ) -> bool {
        self.apply_window_rule_eval_inner(
            surface,
            &policy.tags,
            policy.opacity,
            Some(policy),
            current_dims,
            true,
        )
    }

    /// Hot-reload re-evaluation of the D234 closed properties only. Existing
    /// legacy tag/opacity reload semantics remain unchanged (D201/§129).
    pub fn apply_window_rule_props_eval(
        &mut self,
        surface: SurfaceKey,
        policy: &WindowPolicy,
        current_dims: Option<(u32, u32)>,
    ) -> bool {
        self.apply_window_rule_eval_inner(surface, &[], None, Some(policy), current_dims, false)
    }

    fn apply_window_rule_eval_inner(
        &mut self,
        surface: SurfaceKey,
        tags: &[String],
        opacity: Option<(u16, u16)>,
        policy: Option<&WindowPolicy>,
        current_dims: Option<(u32, u32)>,
        update_legacy: bool,
    ) -> bool {
        let Some(meta) = self.windows.get(&surface) else {
            return false;
        };
        let (active_milli, inactive_milli) =
            opacity.unwrap_or((DEFAULT_WINDOW_OPACITY_MILLI, DEFAULT_WINDOW_OPACITY_MILLI));
        if active_milli > MAX_WINDOW_OPACITY_MILLI || inactive_milli > MAX_WINDOW_OPACITY_MILLI {
            return false;
        }
        if tags.iter().any(|tag| !valid_window_tag(tag)) {
            return false;
        }
        let (no_follow_mouse, no_dim, idle_inhibit, keep_aspect_ratio, no_screen_share, aspect) =
            if let Some(policy) = policy {
                let aspect = if policy.keep_aspect_ratio {
                    let existing = if meta.keep_aspect_ratio {
                        meta.aspect_base
                    } else {
                        None
                    };
                    policy
                        .size
                        .map(|(w, h)| (w.max(1), h.max(1)))
                        .or(existing)
                        .or(meta.float_size.map(|(w, h)| (w.max(1), h.max(1))))
                        .or(current_dims.map(|(w, h)| (w.max(1), h.max(1))))
                } else {
                    None
                };
                (
                    policy.no_follow_mouse,
                    policy.no_dim,
                    policy.idle_inhibit,
                    policy.keep_aspect_ratio,
                    policy.no_screen_share,
                    aspect,
                )
            } else {
                (
                    meta.no_follow_mouse,
                    meta.no_dim,
                    meta.idle_inhibit,
                    meta.keep_aspect_ratio,
                    meta.no_screen_share,
                    meta.aspect_base,
                )
            };
        // Preserve existing tag order: dynamic tags (no trailing `*`) always
        // stay; rule-applied tags stay only while the new rule result still
        // produces them. New rule tags append after existing tags.
        let next_tags: Vec<String> = if update_legacy {
            let mut next_tags: Vec<String> = Vec::new();
            let mut total = 0usize;
            for tag in &meta.tags {
                let keep = !tag.ends_with('*') || tags.iter().any(|next| next == tag);
                if keep && !next_tags.contains(tag) {
                    total = total.saturating_add(tag.len());
                    next_tags.push(tag.clone());
                }
            }
            for tag in tags {
                if !tag.ends_with('*') || next_tags.contains(tag) {
                    continue;
                }
                total = total.saturating_add(tag.len());
                next_tags.push(tag.clone());
            }
            if next_tags.len() > MAX_WINDOW_TAGS || total > MAX_TOTAL_TAG_BYTES {
                return false;
            }
            next_tags
        } else {
            meta.tags.clone()
        };
        let (active_milli, inactive_milli) = if update_legacy {
            (active_milli, inactive_milli)
        } else {
            (meta.opacity_active_milli, meta.opacity_inactive_milli)
        };
        let Some(meta) = self.windows.get_mut(&surface) else {
            return false;
        };
        let changed = meta.tags != next_tags
            || meta.opacity_active_milli != active_milli
            || meta.opacity_inactive_milli != inactive_milli
            || meta.no_follow_mouse != no_follow_mouse
            || meta.no_dim != no_dim
            || meta.idle_inhibit != idle_inhibit
            || meta.keep_aspect_ratio != keep_aspect_ratio
            || meta.no_screen_share != no_screen_share
            || meta.aspect_base != aspect;
        meta.tags = next_tags;
        meta.opacity_active_milli = active_milli;
        meta.opacity_inactive_milli = inactive_milli;
        meta.no_follow_mouse = no_follow_mouse;
        meta.no_dim = no_dim;
        meta.idle_inhibit = idle_inhibit;
        meta.keep_aspect_ratio = keep_aspect_ratio;
        meta.no_screen_share = no_screen_share;
        meta.aspect_base = aspect;
        changed
    }

    /// Apply deferred rule placement (floating size/move/center) once the
    /// window's real dimensions are known. Only resolved policy fields are
    /// applied; a missing field leaves the existing value untouched. Returns
    /// whether any tracked placement value changed.
    pub fn apply_window_rule_placement(
        &mut self,
        surface: SurfaceKey,
        policy: &WindowPolicy,
    ) -> bool {
        let Some(meta) = self.windows.get_mut(&surface) else {
            return false;
        };
        let mut changed = false;
        if let Some(size) = policy.size {
            if meta.float_size != Some(size) {
                meta.float_size = Some(size);
                changed = true;
            }
            if policy.keep_aspect_ratio {
                let aspect = Some((size.0.max(1), size.1.max(1)));
                if meta.aspect_base != aspect {
                    meta.aspect_base = aspect;
                    changed = true;
                }
            }
        }
        if let Some(move_to) = policy.move_to {
            if meta.float_move != Some(move_to) || meta.float_center {
                meta.float_move = Some(move_to);
                meta.float_center = false;
                changed = true;
            }
        } else if policy.center && !meta.float_center {
            meta.float_center = true;
            meta.float_move = None;
            changed = true;
        }
        if changed {
            self.note_layout_intent();
        }
        changed
    }

    fn set_window_opaque_in(&mut self, window: Option<SurfaceKey>, opaque: Option<bool>) -> bool {
        let Some(surface) = self.resolve_target(window) else {
            return false;
        };
        let Some(meta) = self.windows.get(&surface) else {
            return false;
        };
        let desired = opaque.unwrap_or(!meta.opaque);
        if desired == meta.opaque {
            return false;
        }
        if let Some(meta) = self.windows.get_mut(&surface) {
            meta.opaque = desired;
        }
        true
    }

    /// Validate a closed tag add/remove against D196 bounds without mutating.
    pub fn validate_window_tag(
        &self,
        surface: SurfaceKey,
        add: bool,
        tag: &str,
    ) -> Result<(), &'static str> {
        reject_if(!valid_window_tag(tag), "invalid tag")?;
        let meta = self.windows.get(&surface).ok_or("unknown window")?;
        if !add || meta.tags.iter().any(|existing| existing == tag) {
            return Ok(());
        }
        let total: usize = meta.tags.iter().map(String::len).sum();
        if meta.tags.len() >= MAX_WINDOW_TAGS
            || total.saturating_add(tag.len()) > MAX_TOTAL_TAG_BYTES
        {
            return Err("window tag limit");
        }
        Ok(())
    }

    fn tag_window_in(&mut self, window: Option<SurfaceKey>, add: bool, tag: &str) -> bool {
        let Some(surface) = self.resolve_target(window) else {
            return false;
        };
        if self.validate_window_tag(surface, add, tag).is_err() {
            return false;
        }
        let Some(meta) = self.windows.get_mut(&surface) else {
            return false;
        };
        if add {
            if meta.tags.iter().any(|existing| existing == tag) {
                return false;
            }
            meta.tags.push(tag.to_string());
            true
        } else {
            let before = meta.tags.len();
            meta.tags.retain_compact(|existing| existing != tag);
            meta.tags.len() != before
        }
    }

    fn ensure_special_workspace(&mut self, name: SpecialWorkspaceName) -> Option<usize> {
        if let Some(index) = self.specials.iter().position(|entry| *entry == name) {
            return Some(WORKSPACE_COUNT + index);
        }
        if self.specials.len() >= MAX_SPECIAL_WORKSPACES {
            return None;
        }
        self.specials.push(name);
        self.workspaces.push(Workspace {
            layout: self.default_layout,
            ..Workspace::default()
        });
        self.note_layout_intent();
        Some(WORKSPACE_COUNT + self.specials.len() - 1)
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
        self.windows.get(&surface).map(|meta| meta.workspace)
    }

    pub fn is_floating(&self, surface: SurfaceKey) -> bool {
        self.windows.get(&surface).is_some_and(|meta| meta.floating)
    }

    pub fn is_pinned(&self, surface: SurfaceKey) -> bool {
        self.windows.get(&surface).is_some_and(|meta| meta.pinned)
    }

    /// Whether a tracked window belongs to an active window group.
    pub fn window_grouped(&self, surface: SurfaceKey) -> bool {
        self.workspace_of(surface)
            .and_then(|workspace| self.workspaces.get(workspace))
            .is_some_and(|ws| ws.group_index(surface).is_some())
    }

    fn pinned_ordered(&self) -> Vec<SurfaceKey> {
        let mut out = Vec::new();
        for workspace in 0..self.workspaces.len() {
            for key in self.workspace_windows(workspace) {
                if self.is_pinned(*key) {
                    out.push(*key);
                }
            }
        }
        out
    }

    /// Canonical floating content rect: `float_size`/`float_move` are content
    /// dimensions and coordinates; the border ring is expanded outside this
    /// rect for rendering and hit testing.
    fn managed_floating_rect(meta: &WindowMeta, area: TileRect, index: usize) -> TileRect {
        if area.width == 0 || area.height == 0 {
            return TileRect::default();
        }
        let base = floating_rect(area, index);
        let (w, h) = match meta.float_size {
            Some((w, h)) => (w.clamp(1, area.width), h.clamp(1, area.height)),
            None => (base.width, base.height),
        };
        let (mut x, mut y) = if let Some((mx, my)) = meta.float_move {
            (mx, my)
        } else if meta.float_center {
            (
                area.x + (area.width - w) as i32 / 2,
                area.y + (area.height - h) as i32 / 2,
            )
        } else if meta.float_size.is_some() {
            (
                base.x + (base.width as i32 - w as i32) / 2,
                base.y + (base.height as i32 - h as i32) / 2,
            )
        } else {
            (base.x, base.y)
        };
        let max_x = i64::from(area.x) + i64::from(area.width - w);
        let max_y = i64::from(area.y) + i64::from(area.height - h);
        x = i64::from(x).min(max_x).max(i64::from(area.x)) as i32;
        y = i64::from(y).min(max_y).max(i64::from(area.y)) as i32;
        TileRect::new(x, y, w, h)
    }

    pub fn is_fullscreen(&self, surface: SurfaceKey) -> bool {
        self.fullscreen_mode(surface) != FullscreenMode::None
    }

    /// Internal layout fullscreen state (`None`, `Maximized`, `Fullscreen`).
    pub fn fullscreen_mode(&self, surface: SurfaceKey) -> FullscreenMode {
        self.windows
            .get(&surface)
            .map(|meta| meta.fullscreen)
            .unwrap_or_default()
    }

    /// Client xdg fullscreen state tracked separately from the internal mode.
    pub fn client_fullscreen_mode(&self, surface: SurfaceKey) -> FullscreenMode {
        self.windows
            .get(&surface)
            .map(|meta| meta.client_fullscreen)
            .unwrap_or_default()
    }

    /// Stable order of windows on one workspace, bottom to top.
    pub fn workspace_windows(&self, workspace: usize) -> &[SurfaceKey] {
        self.workspaces
            .get(workspace)
            .map(|w| w.order.as_slice())
            .unwrap_or(&[])
    }

    /// Windows on one workspace in regular-layer stacking order: tiled
    /// (stable order) < floating (stable order) < fullscreen (stable order)
    /// < pinned floating (stable order).
    pub fn stacked_windows(&self, workspace: usize) -> Vec<SurfaceKey> {
        let order = self.workspace_windows(workspace);
        let mut out = Vec::with_capacity(order.len());
        for rank in 0..4u8 {
            for key in order {
                let Some(meta) = self.windows.get(key) else {
                    continue;
                };
                let window_rank = if meta.pinned {
                    3
                } else if meta.fullscreen != FullscreenMode::None {
                    2
                } else if meta.floating {
                    1
                } else {
                    0
                };
                if window_rank == rank {
                    out.push(*key);
                }
            }
        }
        out
    }

    /// Composed-scene windows in regular-layer stacking order: the active
    /// special workspace overlays the current normal workspace, which stays
    /// visible underneath dimmed by `SPECIAL_DIM_ALPHA`.
    pub fn visible_with_dim(&self) -> Vec<(SurfaceKey, u8)> {
        let visible = |workspace: usize| {
            self.stacked_windows(workspace)
                .into_iter()
                .filter(move |key| !self.is_pinned(*key) && !self.group_hidden_in(workspace, *key))
        };
        let mut out: Vec<(SurfaceKey, u8)> = if let Some(special) = self.active_special_workspace()
        {
            let mut out: Vec<(SurfaceKey, u8)> = visible(self.current)
                .map(|key| (key, self.window_dim(key)))
                .collect();
            out.extend(visible(special).map(|key| (key, 0)));
            out
        } else {
            visible(self.current).map(|key| (key, 0)).collect()
        };
        // Pinned floating windows stay visible on every workspace above the
        // regular layers and are not dimmed by an active special overlay.
        out.extend(self.pinned_ordered().into_iter().map(|key| (key, 0)));
        out
    }

    /// Windows on the composed scene in regular-layer stacking order.
    pub fn visible_windows(&self) -> Vec<SurfaceKey> {
        self.visible_with_dim()
            .into_iter()
            .map(|(key, _)| key)
            .collect()
    }

    /// Windows of the effective (displayed/focusable) workspace plus pinned
    /// floating windows from any workspace.
    pub fn displayed_windows(&self) -> Vec<SurfaceKey> {
        let workspace = self.effective_workspace();
        let mut out: Vec<SurfaceKey> = self
            .stacked_windows(workspace)
            .into_iter()
            .filter(|key| !self.is_pinned(*key) && !self.group_hidden_in(workspace, *key))
            .collect();
        out.extend(self.pinned_ordered());
        out
    }

    pub fn window_dim(&self, surface: SurfaceKey) -> u8 {
        if self.is_pinned(surface) || self.window_no_dim(surface) {
            return 0;
        }
        if self.active_special.is_some() && self.workspace_of(surface) == Some(self.current) {
            SPECIAL_DIM_ALPHA
        } else {
            0
        }
    }

    fn covers(outer: TileRect, inner: TileRect) -> bool {
        Self::rect_contains(outer, inner)
    }

    /// Compute one workspace layout from current state without consulting the
    /// cache. Callers go through [`Wm::with_layout`] so all reads share one
    /// authoritative generation-stamped result.
    fn compute_layout_in_output(
        &self,
        workspace: usize,
        output: TileRect,
        area: TileRect,
    ) -> Vec<(SurfaceKey, TileRect)> {
        let order = self.workspace_windows(workspace);
        let config = self.config;
        let qconsole = self.is_qconsole_special(workspace);
        let work = self.workspace_work_area(workspace, area);
        let gaps_in = if qconsole { 0 } else { config.gaps_in };
        let mut tiled_rects: Vec<(SurfaceKey, TileRect)> = Vec::new();
        if !work.is_empty() {
            let ws = self.workspaces.get(workspace);
            match ws.map(|ws| ws.layout) {
                Some(WorkspaceLayout::Scrolling) => {
                    self.compute_scrolling_rects(ws.unwrap(), work, gaps_in, &mut tiled_rects);
                }
                _ => {
                    if let Some(tree) = ws.and_then(|w| w.tree.as_ref()) {
                        let mut boxes = Vec::new();
                        tree.layout_boxes(float_rect(work), &mut boxes);
                        for (key, node) in boxes {
                            let visual = tiled_gaps_box(node, work, gaps_in);
                            let bw = self.window_border_size(key);
                            tiled_rects.retain(|(surface, _)| *surface != key);
                            tiled_rects.push((key, inset_rect(visual, bw, bw, bw, bw)));
                        }
                    }
                }
            }
        }
        let mut out = Vec::with_capacity(order.len());
        let mut floating_index = 0usize;
        for key in order {
            let Some(meta) = self.windows.get(key) else {
                continue;
            };
            let hidden = self.group_hidden_in(workspace, *key);
            let rect = if hidden {
                TileRect::default()
            } else if meta.fullscreen == FullscreenMode::Fullscreen {
                output
            } else if meta.fullscreen == FullscreenMode::Maximized {
                work
            } else if meta.floating {
                let rect = Self::managed_floating_rect(meta, area, floating_index);
                floating_index += 1;
                rect
            } else {
                tiled_rects
                    .iter()
                    .rev()
                    .find(|(surface, _)| *surface == *key)
                    .map_or(TileRect::default(), |(_, rect)| *rect)
            };
            out.push((*key, rect));
        }
        out
    }

    fn compute_scrolling_rects(
        &self,
        ws: &Workspace,
        work: TileRect,
        gaps_in: u32,
        out: &mut Vec<(SurfaceKey, TileRect)>,
    ) {
        if ws.scroll_columns.is_empty() || work.is_empty() {
            return;
        }
        let usable_w = f64::from(work.width);
        let usable_h = f64::from(work.height);
        let (widths, offset) = ws.scroll_offsets(usable_w);
        let gaps = f64::from(gaps_in);
        let mut start = 0.0;
        for (column, width) in ws.scroll_columns.iter().zip(widths) {
            let x0 = f64::from(work.x) + start - offset;
            let x1 = x0 + width;
            let count = column.targets.len();
            let mut cumulative = 0u32;
            for (index, target) in column.targets.iter().enumerate() {
                let y0 = f64::from(work.y)
                    + usable_h * f64::from(cumulative) / f64::from(SCROLL_TARGET_SCALE);
                cumulative = cumulative.saturating_add(target.size);
                let y1 = f64::from(work.y)
                    + usable_h * f64::from(cumulative.min(SCROLL_TARGET_SCALE))
                        / f64::from(SCROLL_TARGET_SCALE);
                // Pinned scrolling horizontal-primary gap rules: left/right
                // gaps always apply; top/bottom only between stacked targets.
                let visual = rounded_box(
                    x0 + gaps,
                    y0 + if index > 0 { gaps } else { 0.0 },
                    (x1 - x0 - 2.0 * gaps).max(0.0),
                    (y1 - y0
                        - if index > 0 { gaps } else { 0.0 }
                        - if index + 1 < count { gaps } else { 0.0 })
                    .max(0.0),
                );
                let bw = self.window_border_size(target.key);
                out.retain(|(surface, _)| *surface != target.key);
                out.push((target.key, inset_rect(visual, bw, bw, bw, bw)));
            }
            start += width;
        }
    }

    fn with_layout<R>(
        &self,
        workspace: usize,
        output: TileRect,
        area: TileRect,
        f: impl FnOnce(&[(SurfaceKey, TileRect)]) -> R,
    ) -> R {
        let mut cache = self.layout_cache.borrow_mut();
        let stale = !matches!(
            cache.as_ref(),
            Some(c) if c.version == self.layout_version
                && c.output == output
                && c.area == area
                && c.workspaces.len() == self.workspaces.len()
        );
        if stale {
            let workspaces = (0..self.workspaces.len())
                .map(|ws| self.compute_layout_in_output(ws, output, area))
                .collect();
            *cache = Some(LayoutCache {
                version: self.layout_version,
                output,
                area,
                workspaces,
            });
            self.layout_recomputes
                .set(self.layout_recomputes.get().saturating_add(1));
        } else {
            self.layout_cache_reuses
                .set(self.layout_cache_reuses.get().saturating_add(1));
        }
        let layout = cache
            .as_ref()
            .and_then(|c| c.workspaces.get(workspace))
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        f(layout)
    }

    fn rect_contains(outer: TileRect, inner: TileRect) -> bool {
        if outer.is_empty() || inner.is_empty() {
            return false;
        }
        let ox0 = i64::from(outer.x);
        let oy0 = i64::from(outer.y);
        let ox1 = ox0.saturating_add(i64::from(outer.width));
        let oy1 = oy0.saturating_add(i64::from(outer.height));
        let ix0 = i64::from(inner.x);
        let iy0 = i64::from(inner.y);
        let ix1 = ix0.saturating_add(i64::from(inner.width));
        let iy1 = iy0.saturating_add(i64::from(inner.height));
        ox0 <= ix0 && oy0 <= iy0 && ox1 >= ix1 && oy1 >= iy1
    }

    fn presentable(rect: TileRect, output: TileRect) -> bool {
        Self::rect_contains(output, rect)
    }

    fn layout_rect_in(
        &self,
        surface: SurfaceKey,
        workspace: usize,
        output: TileRect,
        area: TileRect,
    ) -> Option<TileRect> {
        self.with_layout(workspace, output, area, |layout| {
            layout
                .iter()
                .find_map(|(key, rect)| (*key == surface).then_some(*rect))
        })
    }

    fn is_presentable_in(
        &self,
        surface: SurfaceKey,
        workspace: usize,
        output: TileRect,
        area: TileRect,
    ) -> bool {
        self.workspace_of(surface) == Some(workspace)
            && self
                .layout_rect_in(surface, workspace, output, area)
                .is_some_and(|rect| Self::presentable(rect, output))
    }

    /// Whether `surface` is completely obscured (or has no presentable rect)
    /// on its workspace by any higher-stacked visible regular window.
    pub fn is_obscured_in(&self, surface: SurfaceKey, output: TileRect, area: TileRect) -> bool {
        let Some(workspace) = self.workspace_of(surface) else {
            return true;
        };
        let stacked = self.stacked_windows(workspace);
        let Some(index) = stacked.iter().position(|key| *key == surface) else {
            return true;
        };
        self.with_layout(workspace, output, area, |layout| {
            let Some(rect) = layout
                .iter()
                .find_map(|(key, rect)| (*key == surface).then_some(*rect))
            else {
                return true;
            };
            if !Self::presentable(rect, output) {
                return true;
            }
            stacked[index + 1..].iter().any(|higher| {
                layout
                    .iter()
                    .find_map(|(key, other)| (*key == *higher).then_some(*other))
                    .is_some_and(|other| Self::covers(other, rect))
            })
        })
    }

    fn is_focusable_in(
        &self,
        surface: SurfaceKey,
        workspace: usize,
        output: TileRect,
        area: TileRect,
    ) -> bool {
        self.workspace_of(surface) == Some(workspace) && !self.is_obscured_in(surface, output, area)
    }

    /// Fullscreen takeover plan: when `surface` has a presentable rect and is
    /// obscured only by higher-stacked fullscreen windows, return those windows
    /// if clearing their fullscreen flag and transferring fullscreen to
    /// `surface` makes it focusable.
    fn reveal_plan_in(
        &self,
        surface: SurfaceKey,
        workspace: usize,
        output: TileRect,
        area: TileRect,
    ) -> Option<(Vec<SurfaceKey>, FullscreenMode)> {
        let rect = self.layout_rect_in(surface, workspace, output, area)?;
        if !Self::presentable(rect, output) {
            return None;
        }
        let stacked = self.stacked_windows(workspace);
        let index = stacked.iter().position(|key| *key == surface)?;
        let mut targets = Vec::new();
        for higher in &stacked[index + 1..] {
            let Some(other) = self.layout_rect_in(*higher, workspace, output, area) else {
                continue;
            };
            if !Self::covers(other, rect) {
                continue;
            }
            if !self
                .windows
                .get(higher)
                .is_some_and(|meta| meta.fullscreen != FullscreenMode::None)
            {
                return None;
            }
            targets.push(*higher);
        }
        if targets.is_empty() {
            return None;
        }
        let mode = targets
            .last()
            .copied()
            .map_or(FullscreenMode::Fullscreen, |key| self.fullscreen_mode(key));
        let mut trial = self.clone();
        trial.assign_fullscreen_targets(surface, &targets, mode);
        trial.note_layout_intent();
        trial
            .is_focusable_in(surface, workspace, output, area)
            .then_some((targets, mode))
    }

    /// Mapping takeover matching the pinned Omarchy option-1 configuration:
    /// a new presentable regular window mapped onto a workspace with a
    /// fullscreen window atomically clears fullscreen from the existing
    /// fullscreen window(s) and makes the new window fullscreen+focused in one
    /// layout-intent transition. An empty usable area or non-presentable new
    /// window never takes over.
    fn take_over_fullscreen_for_map(
        &mut self,
        surface: SurfaceKey,
        workspace: usize,
        output: TileRect,
        area: TileRect,
    ) -> bool {
        if !self.is_presentable_in(surface, workspace, output, area) {
            return false;
        }
        let targets: Vec<SurfaceKey> = self
            .workspace_windows(workspace)
            .iter()
            .copied()
            .filter(|key| {
                *key != surface
                    && self
                        .windows
                        .get(key)
                        .is_some_and(|meta| meta.fullscreen != FullscreenMode::None)
            })
            .collect();
        if targets.is_empty() {
            return false;
        }
        let mode = targets
            .last()
            .copied()
            .map_or(FullscreenMode::Fullscreen, |key| self.fullscreen_mode(key));
        self.assign_fullscreen_targets(surface, &targets, mode);
        true
    }

    fn assign_fullscreen_targets(
        &mut self,
        surface: SurfaceKey,
        targets: &[SurfaceKey],
        mode: FullscreenMode,
    ) {
        for key in targets {
            if let Some(meta) = self.windows.get_mut(key) {
                meta.fullscreen = FullscreenMode::None;
                meta.client_fullscreen = FullscreenMode::None;
            }
        }
        if let Some(meta) = self.windows.get_mut(&surface) {
            meta.fullscreen = mode;
            meta.client_fullscreen = mode;
        }
        self.invalidate_layout_cache();
    }

    /// Atomically transfer fullscreen from covering fullscreen windows to
    /// `surface` so it becomes focusable. `Some(true)` means fullscreen state
    /// changed, `Some(false)` means `surface` was already focusable, `None`
    /// means it cannot be focused.
    fn take_over_focus_in(
        &mut self,
        surface: SurfaceKey,
        workspace: usize,
        output: TileRect,
        area: TileRect,
    ) -> Option<bool> {
        if self.is_focusable_in(surface, workspace, output, area) {
            return Some(false);
        }
        let (targets, mode) = self.reveal_plan_in(surface, workspace, output, area)?;
        self.assign_fullscreen_targets(surface, &targets, mode);
        Some(true)
    }

    fn can_take_over_focus_in(
        &self,
        surface: SurfaceKey,
        workspace: usize,
        output: TileRect,
        area: TileRect,
    ) -> bool {
        self.is_focusable_in(surface, workspace, output, area)
            || self
                .reveal_plan_in(surface, workspace, output, area)
                .is_some()
    }

    fn fallback_focus_in(
        &self,
        workspace: usize,
        output: TileRect,
        area: TileRect,
    ) -> Option<SurfaceKey> {
        self.stacked_windows(workspace)
            .into_iter()
            .rev()
            .find(|key| self.is_focusable_in(*key, workspace, output, area))
    }

    /// Enforce the focus visibility invariant on every workspace: a remembered
    /// focus that is missing or completely obscured by a higher-stacked window
    /// falls back to the topmost focusable window (or none). Returns whether
    /// any remembered focus changed.
    pub fn enforce_focus_visibility(&mut self, output: TileRect, area: TileRect) -> bool {
        let mut changed = false;
        for workspace in 0..self.workspaces.len() {
            let desired = match self.focused_in(workspace) {
                Some(focused) if self.is_focusable_in(focused, workspace, output, area) => {
                    Some(focused)
                }
                _ => self.fallback_focus_in(workspace, output, area),
            };
            let Some(ws) = self.workspaces.get_mut(workspace) else {
                continue;
            };
            if ws.focused != desired {
                ws.focused = desired;
                changed = true;
            }
        }
        changed
    }

    /// Focused window of the displayed workspace, if any.
    pub fn focused(&self) -> Option<SurfaceKey> {
        self.focused_in(self.effective_workspace())
    }

    /// Focused window remembered for an arbitrary workspace.
    pub fn focused_in(&self, workspace: usize) -> Option<SurfaceKey> {
        let ws = self.workspaces.get(workspace)?;
        let focused = ws.focused?;
        ws.order.contains(&focused).then_some(focused)
    }

    /// Resolve a layout rectangle for `surface` given the full output rect and
    /// the usable area (exclusive zones excluded). Fullscreen uses the full
    /// output rect; floating uses its deterministic centered/cascaded rect;
    /// tiled windows share the usable area columns.
    pub fn rect_for(
        &self,
        surface: SurfaceKey,
        output: TileRect,
        area: TileRect,
    ) -> Option<TileRect> {
        let workspace = self.windows.get(&surface)?.workspace;
        self.layout_rect_in(surface, workspace, output, area)
    }

    /// Outer window rectangle of any tracked window (the effective content
    /// rect plus the per-window border on every edge; fullscreen/maximized
    /// windows draw no border and keep the content rect). This is the one
    /// canonical client-vs-outer geometry conversion for hit testing and
    /// pointer drop targets.
    pub fn outer_rect_for(
        &self,
        surface: SurfaceKey,
        output: TileRect,
        area: TileRect,
    ) -> Option<TileRect> {
        let inner = self.rect_for(surface, output, area)?;
        let border = if self.is_fullscreen(surface) {
            0
        } else {
            self.window_border_size(surface)
        };
        Some(outer_rect_from_content(inner, border))
    }

    /// Outer rectangle of a tracked floating window (the effective content
    /// rect plus the per-window border on every edge). Floating size and
    /// position are stored in canonical content coordinates; this expands the
    /// border outside for rendering and pointer hit/edge decisions.
    pub fn floating_outer_rect_for(
        &self,
        surface: SurfaceKey,
        output: TileRect,
        area: TileRect,
    ) -> Option<TileRect> {
        let meta = self.windows.get(&surface)?;
        if !meta.floating || meta.fullscreen != FullscreenMode::None {
            return None;
        }
        let inner = self.rect_for(surface, output, area)?;
        Some(outer_rect_from_content(
            inner,
            self.window_border_size(surface),
        ))
    }

    /// Tile rectangle of any tracked window in its workspace's layout.
    pub fn tile_for(
        &self,
        surface: SurfaceKey,
        output_width: u32,
        output_height: u32,
    ) -> Option<TileRect> {
        let rect = TileRect::new(0, 0, output_width, output_height);
        self.rect_for(surface, rect, rect)
    }

    /// Current layout of one workspace (tiled/floating/fullscreen rectangles).
    pub fn layout(
        &self,
        workspace: usize,
        output_width: u32,
        output_height: u32,
    ) -> Vec<(SurfaceKey, TileRect)> {
        let rect = TileRect::new(0, 0, output_width, output_height);
        self.layout_in_output(workspace, rect, rect)
    }

    /// Current layout of one workspace with an explicit full output rect and
    /// usable area. Returns entries in stable workspace order from the
    /// authoritative layout cache.
    pub fn layout_in_output(
        &self,
        workspace: usize,
        output: TileRect,
        area: TileRect,
    ) -> Vec<(SurfaceKey, TileRect)> {
        self.with_layout(workspace, output, area, |layout| layout.to_vec())
    }

    /// Whether a window is part of the composed scene (current normal
    /// workspace plus the active special workspace when shown).
    pub fn is_visible(&self, surface: SurfaceKey) -> bool {
        self.windows.get(&surface).is_some_and(|meta| {
            (meta.pinned || self.workspace_is_visible(meta.workspace))
                && !self.is_group_hidden(surface)
        })
    }

    /// Structural layout equality (workspace orders/focus/current workspace and
    /// floating/fullscreen flags). Live consumed-key tracking is ignored.
    pub fn layout_equal(&self, other: &Wm) -> bool {
        if self.current != other.current
            || self.last_workspace != other.last_workspace
            || self.specials != other.specials
            || self.active_special != other.active_special
            || self.windows.len() != other.windows.len()
            || self.config != other.config
            || self.default_layout != other.default_layout
        {
            return false;
        }
        for workspace in 0..self.workspaces.len() {
            if self.workspace_windows(workspace) != other.workspace_windows(workspace)
                || self.focused_in(workspace) != other.focused_in(workspace)
                || self.workspaces.get(workspace).map(|ws| &ws.tree)
                    != other.workspaces.get(workspace).map(|ws| &ws.tree)
                || self.workspaces.get(workspace).map(|ws| &ws.groups)
                    != other.workspaces.get(workspace).map(|ws| &ws.groups)
                || self.workspaces.get(workspace).map(|ws| {
                    (
                        ws.layout,
                        ws.layout_override,
                        &ws.scroll_columns,
                        ws.scroll_offset,
                    )
                }) != other.workspaces.get(workspace).map(|ws| {
                    (
                        ws.layout,
                        ws.layout_override,
                        &ws.scroll_columns,
                        ws.scroll_offset,
                    )
                })
            {
                return false;
            }
        }
        self.windows
            .iter()
            .all(|(key, meta)| other.windows.get(key) == Some(meta))
    }

    fn active_group_for_map(
        &self,
        workspace: usize,
        focus: Option<SurfaceKey>,
    ) -> Option<(usize, SurfaceKey)> {
        let focus = focus?;
        let ws = self.workspaces.get(workspace)?;
        let group = ws.group_index(focus)?;
        let entry = &ws.groups[group];
        let tiled = self
            .windows
            .get(&focus)
            .is_some_and(|meta| !meta.floating && meta.fullscreen == FullscreenMode::None);
        (tiled && entry.active == focus && entry.members.len() < MAX_GROUP_MEMBERS)
            .then_some((group, focus))
    }

    fn detach_group_member(&mut self, workspace: usize, surface: SurfaceKey) -> Option<SurfaceKey> {
        let ws = self.workspaces.get_mut(workspace)?;
        let group_index = ws.group_index(surface)?;
        let next = {
            let group = &mut ws.groups[group_index];
            let position = group.members.iter().position(|key| *key == surface)?;
            let was_active = group.active == surface;
            group.members.remove(position);
            if was_active && !group.members.is_empty() {
                let next = group.members[position.min(group.members.len() - 1)];
                group.active = next;
                Some(next)
            } else {
                None
            }
        };
        if let Some(next) = next {
            ws.replace_tiled(surface, next);
        }
        if ws.groups[group_index].members.len() <= 1 {
            ws.groups.remove(group_index);
        }
        next
    }

    fn set_group_active(&mut self, workspace: usize, group: usize, member: usize) -> bool {
        let (old, new) = {
            let Some(entry) = self
                .workspaces
                .get(workspace)
                .and_then(|ws| ws.groups.get(group))
            else {
                return false;
            };
            let Some(new) = entry.members.get(member).copied() else {
                return false;
            };
            if entry.active == new {
                return false;
            }
            (entry.active, new)
        };
        let Some(ws) = self.workspaces.get_mut(workspace) else {
            return false;
        };
        ws.groups[group].active = new;
        ws.replace_tiled(old, new);
        ws.focused = Some(new);
        self.note_layout_intent();
        true
    }

    fn toggle_group_in(&mut self, area: TileRect) -> bool {
        let Some(surface) = self.focused() else {
            return false;
        };
        let Some(workspace) = self.workspace_of(surface) else {
            return false;
        };
        let Some(meta) = self.windows.get(&surface) else {
            return false;
        };
        if meta.floating || meta.fullscreen != FullscreenMode::None {
            return false;
        }
        let existing = self
            .workspaces
            .get(workspace)
            .and_then(|ws| ws.group_index(surface));
        let Some(existing) = existing else {
            let Some(ws) = self.workspaces.get_mut(workspace) else {
                return false;
            };
            if ws.groups.len() >= MAX_GROUPS_PER_WORKSPACE {
                return false;
            }
            ws.groups.push(WindowGroup {
                members: vec![surface],
                active: surface,
            });
            self.note_layout_intent();
            return true;
        };
        let work = self.workspace_work_area(workspace, area);
        let scroll_width = self.config.scrolling_column_width;
        let Some(ws) = self.workspaces.get_mut(workspace) else {
            return false;
        };
        let group = ws.groups.remove(existing);
        let active = group.active;
        for member in group.members {
            if member != active && ws.order.contains(&member) {
                ws.insert_tiled(member, Some(active), work, scroll_width);
            }
        }
        self.note_layout_intent();
        true
    }

    fn group_step_in(&mut self, previous: bool) -> bool {
        let Some(surface) = self.focused() else {
            return false;
        };
        let Some(workspace) = self.workspace_of(surface) else {
            return false;
        };
        let Some((group, position, len)) = self.workspaces.get(workspace).and_then(|ws| {
            let group = ws.group_index(surface)?;
            let entry = &ws.groups[group];
            let position = entry.members.iter().position(|key| *key == surface)?;
            Some((group, position, entry.members.len()))
        }) else {
            return false;
        };
        if len < 2 {
            return false;
        }
        let member = if previous {
            (position + len - 1) % len
        } else {
            (position + 1) % len
        };
        self.set_group_active(workspace, group, member)
    }

    fn group_active_in(&mut self, index: usize) -> bool {
        let Some(surface) = self.focused() else {
            return false;
        };
        let Some(workspace) = self.workspace_of(surface) else {
            return false;
        };
        let Some(group) = self
            .workspaces
            .get(workspace)
            .and_then(|ws| ws.group_index(surface))
        else {
            return false;
        };
        self.set_group_active(workspace, group, index)
    }

    fn group_move_out_in(&mut self, area: TileRect) -> bool {
        let Some(surface) = self.focused() else {
            return false;
        };
        let Some(workspace) = self.workspace_of(surface) else {
            return false;
        };
        if self
            .workspaces
            .get(workspace)
            .and_then(|ws| ws.group_index(surface))
            .is_none()
        {
            return false;
        }
        let anchor = self.detach_group_member(workspace, surface);
        let work = self.workspace_work_area(workspace, area);
        let scroll_width = self.config.scrolling_column_width;
        let Some(ws) = self.workspaces.get_mut(workspace) else {
            return false;
        };
        let in_tree = ws.contains_tiled(surface);
        if !in_tree {
            let hint = anchor.or_else(|| ws.first_tiled());
            ws.insert_tiled(surface, hint, work, scroll_width);
        }
        ws.focused = Some(surface);
        self.note_layout_intent();
        true
    }

    fn move_into_group_in(
        &mut self,
        direction: Direction,
        output: TileRect,
        area: TileRect,
    ) -> bool {
        let Some(surface) = self.focused() else {
            return false;
        };
        let Some(meta) = self.windows.get(&surface).cloned() else {
            return false;
        };
        if meta.floating || meta.fullscreen != FullscreenMode::None {
            return false;
        }
        let workspace = meta.workspace;
        if self
            .workspaces
            .get(workspace)
            .and_then(|ws| ws.group_index(surface))
            .is_some()
        {
            return false;
        }
        let Some(neighbor) = self.directional_neighbor(surface, direction, output, area, false)
        else {
            return false;
        };
        if self.workspace_of(neighbor) != Some(workspace)
            || self.windows.get(&neighbor).is_some_and(|neighbor_meta| {
                neighbor_meta.floating || neighbor_meta.fullscreen != FullscreenMode::None
            })
        {
            return false;
        }
        let group = match self
            .workspaces
            .get(workspace)
            .and_then(|ws| ws.group_index(neighbor))
        {
            Some(group) => {
                if self
                    .workspaces
                    .get(workspace)
                    .and_then(|ws| ws.groups.get(group))
                    .is_some_and(|entry| entry.members.len() >= MAX_GROUP_MEMBERS)
                {
                    return false;
                }
                group
            }
            None => {
                let Some(ws) = self.workspaces.get_mut(workspace) else {
                    return false;
                };
                if ws.groups.len() >= MAX_GROUPS_PER_WORKSPACE {
                    return false;
                }
                ws.groups.push(WindowGroup {
                    members: vec![neighbor],
                    active: neighbor,
                });
                ws.groups.len() - 1
            }
        };
        let Some(ws) = self.workspaces.get_mut(workspace) else {
            return false;
        };
        let old_active = ws.groups[group].active;
        ws.groups[group].members.push(surface);
        ws.groups[group].active = surface;
        ws.remove_tiled(surface);
        ws.replace_tiled(old_active, surface);
        ws.focused = Some(surface);
        self.note_layout_intent();
        true
    }

    fn ensure_workspace_focus(&mut self, workspace: usize, output: TileRect, area: TileRect) {
        let valid = self
            .focused_in(workspace)
            .filter(|focused| self.is_focusable_in(*focused, workspace, output, area));
        let desired = valid.or_else(|| self.fallback_focus_in(workspace, output, area));
        if let Some(ws) = self.workspaces.get_mut(workspace) {
            ws.focused = desired;
        }
    }

    /// Track a newly mapped toplevel on the current workspace using the same
    /// output and usable-area geometry as scene/input/configure construction.
    pub fn map_window_in(&mut self, surface: SurfaceKey, output: TileRect, area: TileRect) -> bool {
        self.map_window_with_policy_in(surface, output, area, &WindowPolicy::default())
    }

    /// Resolve the map target workspace from the policy placement. A normal
    /// slot stays hidden when silent, `no_initial_focus`, or while a special
    /// overlay is active (pinned Window.cpp `workspaceSilent`); a special
    /// target is created lazily and activated only when not silent.
    fn resolve_launch_workspace(&mut self, policy: &WindowPolicy) -> usize {
        let Some(target) = policy.workspace else {
            return self.effective_workspace();
        };
        match target {
            WorkspacePlacement::Slot { index, silent } => {
                if index >= WORKSPACE_COUNT {
                    return self.effective_workspace();
                }
                if !silent
                    && !policy.no_initial_focus
                    && self.active_special.is_none()
                    && index != self.current
                {
                    self.enter_workspace(index);
                }
                index
            }
            WorkspacePlacement::Special { name, silent } => {
                let Some(slot) = self.ensure_special_workspace(name) else {
                    return self.effective_workspace();
                };
                if !silent {
                    self.active_special = Some(slot - WORKSPACE_COUNT);
                }
                slot
            }
        }
    }

    /// Track a newly mapped toplevel with a validated pre-map placement policy.
    /// Tags/geometry/border/focus/mode live in authority WM state so they are
    /// preserved across worker replacement; explicit floating rectangles are
    /// clamped to the current usable area.
    pub fn map_window_with_policy_in(
        &mut self,
        surface: SurfaceKey,
        output: TileRect,
        area: TileRect,
        policy: &WindowPolicy,
    ) -> bool {
        if self.windows.contains_key(&surface) || self.is_full() {
            return false;
        }
        let workspace = self.resolve_launch_workspace(policy);
        let previous_focus = self.focused_in(workspace);
        let work = self.workspace_work_area(workspace, area);
        let scroll_width = self.config.scrolling_column_width;
        let join = if policy.floating
            || policy.fullscreen != FullscreenMode::None
            || (policy.no_initial_focus && previous_focus.is_some())
        {
            None
        } else {
            self.active_group_for_map(workspace, previous_focus)
        };
        let aspect_base = if policy.keep_aspect_ratio {
            policy.size.map(|(w, h)| (w.max(1), h.max(1)))
        } else {
            None
        };
        let Some(ws) = self.workspaces.get_mut(workspace) else {
            return false;
        };
        if let Some((group, active)) = join {
            ws.replace_tiled(active, surface);
            ws.groups[group].members.push(surface);
            ws.groups[group].active = surface;
        } else if !policy.floating {
            ws.insert_tiled(surface, previous_focus, work, scroll_width);
        }
        ws.order.push(surface);
        if !(policy.no_initial_focus && previous_focus.is_some()) {
            ws.focused = Some(surface);
        }
        let tags = policy.tags.clone();
        let (opacity_active_milli, opacity_inactive_milli) = policy
            .opacity
            .filter(|(a, b)| *a <= MAX_WINDOW_OPACITY_MILLI && *b <= MAX_WINDOW_OPACITY_MILLI)
            .unwrap_or((DEFAULT_WINDOW_OPACITY_MILLI, DEFAULT_WINDOW_OPACITY_MILLI));
        self.windows.insert(
            surface,
            WindowMeta {
                workspace,
                floating: policy.floating,
                pinned: policy.pinned && policy.floating,
                fullscreen: FullscreenMode::None,
                client_fullscreen: FullscreenMode::None,
                tags,
                float_size: policy.size,
                float_move: policy.move_to,
                float_center: policy.center,
                border_size: policy.border_size,
                opacity_active_milli,
                opacity_inactive_milli,
                opaque: false,
                no_follow_mouse: policy.no_follow_mouse,
                no_dim: policy.no_dim,
                idle_inhibit: policy.idle_inhibit,
                keep_aspect_ratio: policy.keep_aspect_ratio,
                no_screen_share: policy.no_screen_share,
                aspect_base,
            },
        );
        self.note_layout_intent();
        if policy.fullscreen != FullscreenMode::None {
            let targets: Vec<SurfaceKey> = self
                .workspace_windows(workspace)
                .iter()
                .copied()
                .filter(|key| *key != surface)
                .collect();
            self.assign_fullscreen_targets(surface, &targets, policy.fullscreen);
        } else {
            let takeover = if self.take_over_fullscreen_for_map(surface, workspace, output, area) {
                Some(true)
            } else {
                self.take_over_focus_in(surface, workspace, output, area)
            };
            if takeover.is_none() {
                self.enforce_focus_visibility(output, area);
            }
        }
        if self.enforce_focus_visibility(output, area) {
            self.invalidate_layout_cache();
        }
        true
    }

    /// Track a newly mapped toplevel using the legacy full-output area.
    pub fn map_window(&mut self, surface: SurfaceKey, out_w: u32, out_h: u32) -> bool {
        let output = TileRect::new(0, 0, out_w, out_h);
        self.map_window_in(surface, output, output)
    }

    /// Remove a window from its workspace (destroy/unmap/disconnect). Focus
    /// falls back deterministically to the window now at the same index, or the
    /// last remaining window, or none.
    pub fn remove_window(&mut self, surface: SurfaceKey) -> bool {
        let output = TileRect::new(0, 0, OUTPUT_WIDTH, OUTPUT_HEIGHT);
        self.remove_window_in(surface, output, output)
    }

    /// Remove a window and recompute focus visibility against explicit output
    /// and usable-area geometry.
    pub fn remove_window_in(
        &mut self,
        surface: SurfaceKey,
        output: TileRect,
        area: TileRect,
    ) -> bool {
        let Some(meta) = self.windows.remove(&surface) else {
            return false;
        };
        let workspace = meta.workspace;
        let group_focus = self.detach_group_member(workspace, surface);
        self.note_layout_intent();
        let Some(ws) = self.workspaces.get_mut(workspace) else {
            return true;
        };
        let Some(index) = ws.order.iter().position(|s| *s == surface) else {
            return true;
        };
        ws.order.remove(index);
        ws.remove_tiled(surface);
        if ws.focused == Some(surface) {
            ws.focused = group_focus.filter(|k| ws.order.contains(k)).or_else(|| {
                if ws.order.is_empty() {
                    None
                } else {
                    let next = index.min(ws.order.len() - 1);
                    Some(ws.order[next])
                }
            });
        } else if ws.focused.is_some_and(|f| !ws.order.contains(&f)) {
            ws.focused = ws.order.last().copied();
        }
        if ws.order.is_empty() && self.active_special == workspace.checked_sub(WORKSPACE_COUNT) {
            self.active_special = None;
        }
        self.enforce_focus_visibility(output, area);
        true
    }

    fn enter_workspace(&mut self, workspace: usize) {
        if workspace != self.current {
            self.last_workspace = Some(self.current);
            self.current = workspace;
        }
        self.active_special = None;
    }

    fn switch_workspace_in(&mut self, workspace: usize, output: TileRect, area: TileRect) -> bool {
        if workspace >= WORKSPACE_COUNT {
            return false;
        }
        if workspace == self.current {
            if self.active_special.take().is_none() {
                return false;
            }
        } else {
            self.enter_workspace(workspace);
        }
        self.ensure_workspace_focus(workspace, output, area);
        true
    }

    fn toggle_special_in(
        &mut self,
        name: SpecialWorkspaceName,
        output: TileRect,
        area: TileRect,
    ) -> bool {
        let Some(slot) = self.ensure_special_workspace(name) else {
            return false;
        };
        let index = slot - WORKSPACE_COUNT;
        if self.active_special == Some(index) {
            self.active_special = None;
        } else {
            self.active_special = Some(index);
            self.ensure_workspace_focus(slot, output, area);
        }
        self.note_layout_intent();
        true
    }

    fn switch_workspace_relative_in(
        &mut self,
        delta: i32,
        output: TileRect,
        area: TileRect,
    ) -> bool {
        let count = WORKSPACE_COUNT as i64;
        let next = (self.current as i64 + i64::from(delta)).rem_euclid(count) as usize;
        self.switch_workspace_in(next, output, area)
    }

    /// Switch the current workspace, restoring its remembered focus.
    pub fn switch_workspace(&mut self, workspace: usize) -> bool {
        let output = TileRect::new(0, 0, OUTPUT_WIDTH, OUTPUT_HEIGHT);
        self.switch_workspace_in(workspace, output, output)
    }

    pub fn focus_prev(&mut self) -> bool {
        let output = TileRect::new(0, 0, OUTPUT_WIDTH, OUTPUT_HEIGHT);
        self.focus_step_in(true, output, output)
    }

    pub fn focus_next(&mut self) -> bool {
        let output = TileRect::new(0, 0, OUTPUT_WIDTH, OUTPUT_HEIGHT);
        self.focus_step_in(false, output, output)
    }

    fn focus_step_in(&mut self, previous: bool, output: TileRect, area: TileRect) -> bool {
        let current = self.effective_workspace();
        let candidates: Vec<SurfaceKey> = self
            .workspace_windows(current)
            .iter()
            .copied()
            .filter(|key| self.can_take_over_focus_in(*key, current, output, area))
            .collect();
        let n = candidates.len();
        if n == 0 {
            return false;
        }
        let current_focused = self.workspaces.get(current).and_then(|ws| ws.focused);
        let current_index = current_focused.and_then(|f| candidates.iter().position(|s| *s == f));
        let next_index = match (current_index, previous) {
            (Some(i), true) => (i + n - 1) % n,
            (Some(i), false) => (i + 1) % n,
            (None, true) => n - 1,
            (None, false) => 0,
        };
        let next = candidates[next_index];
        if self.workspaces.get(current).and_then(|ws| ws.focused) == Some(next) {
            return false;
        }
        let Some(changed) = self.take_over_focus_in(next, current, output, area) else {
            return false;
        };
        if changed {
            self.note_layout_intent();
        }
        if let Some(ws) = self.workspaces.get_mut(current) {
            ws.focused = Some(next);
            true
        } else {
            false
        }
    }

    pub fn swap_prev(&mut self) -> bool {
        self.swap_step(true)
    }

    pub fn swap_next(&mut self) -> bool {
        self.swap_step(false)
    }

    fn swap_step(&mut self, previous: bool) -> bool {
        let current = self.effective_workspace();
        let (focused, neighbor) = {
            let Some(ws) = self.workspaces.get(current) else {
                return false;
            };
            let visible: Vec<SurfaceKey> = ws
                .order
                .iter()
                .copied()
                .filter(|key| !ws.group_hidden(*key))
                .collect();
            let n = visible.len();
            if n < 2 {
                return false;
            }
            let Some(focused) = ws.focused else {
                return false;
            };
            let Some(index) = visible.iter().position(|s| *s == focused) else {
                return false;
            };
            let neighbor = if previous {
                visible[(index + n - 1) % n]
            } else {
                visible[(index + 1) % n]
            };
            (focused, neighbor)
        };
        self.swap_placed_in(current, focused, neighbor)
    }

    fn swap_placed_in(&mut self, workspace: usize, a: SurfaceKey, b: SurfaceKey) -> bool {
        if a == b {
            return false;
        }
        let (Some(a_meta), Some(b_meta)) =
            (self.windows.get(&a).cloned(), self.windows.get(&b).cloned())
        else {
            return false;
        };
        if a_meta.workspace != workspace || b_meta.workspace != workspace {
            return false;
        }
        if a_meta.pinned || b_meta.pinned {
            return false;
        }
        let a_floating = a_meta.floating;
        let b_floating = b_meta.floating;
        let Some(ws) = self.workspaces.get_mut(workspace) else {
            return false;
        };
        let (Some(ai), Some(bi)) = (
            ws.order.iter().position(|s| *s == a),
            ws.order.iter().position(|s| *s == b),
        ) else {
            return false;
        };
        ws.order.swap(ai, bi);
        match ws.layout {
            WorkspaceLayout::Dwindle => {
                let a_tree = !a_floating && ws.tree.as_ref().is_some_and(|t| t.contains(a));
                let b_tree = !b_floating && ws.tree.as_ref().is_some_and(|t| t.contains(b));
                if let Some(tree) = ws.tree.take() {
                    ws.tree = Some(match (a_tree, b_tree) {
                        (true, true) => tree.swap_leaves(a, b),
                        (true, false) => tree.replace_leaf(a, b),
                        (false, true) => tree.replace_leaf(b, a),
                        (false, false) => tree,
                    });
                }
            }
            WorkspaceLayout::Scrolling => {
                let a_scroll = !a_floating && ws.scroll_contains(a);
                let b_scroll = !b_floating && ws.scroll_contains(b);
                match (a_scroll, b_scroll) {
                    (true, true) => ws.scroll_swap_targets(a, b),
                    (true, false) => {
                        ws.scroll_replace(a, b);
                    }
                    (false, true) => {
                        ws.scroll_replace(b, a);
                    }
                    (false, false) => {}
                }
            }
        }
        if let Some(meta) = self.windows.get_mut(&a) {
            meta.floating = b_floating;
        }
        if let Some(meta) = self.windows.get_mut(&b) {
            meta.floating = a_floating;
        }
        self.note_layout_intent();
        true
    }

    /// Drop a tiled window onto another tiled window on the same workspace.
    /// The source is removed first so dwindle splits the target box of the
    /// remaining tree by the drop point like pinned Hyprland `addTarget`;
    /// scrolling inserts an adjacent bounded-width column instead of swapping.
    /// Invalid, ineligible or missing drops are atomic no-ops.
    fn drop_window_in(
        &mut self,
        window: SurfaceKey,
        target: SurfaceKey,
        px: i32,
        py: i32,
        area: TileRect,
    ) -> bool {
        let (Some(source), Some(drop)) = (self.windows.get(&window), self.windows.get(&target))
        else {
            return false;
        };
        let workspace = source.workspace;
        let tileable =
            |m: &WindowMeta| !m.floating && !m.pinned && m.fullscreen == FullscreenMode::None;
        if window == target
            || drop.workspace != workspace
            || !tileable(source)
            || !tileable(drop)
            || !self.is_visible(window)
            || !self.is_visible(target)
            || self.window_grouped(window)
            || self.window_grouped(target)
        {
            return false;
        }
        let work = self.workspace_work_area(workspace, area);
        let rect = float_rect(work);
        let Some(ws) = self.workspaces.get_mut(workspace) else {
            return false;
        };
        if !ws.contains_tiled(window) || !ws.contains_tiled(target) {
            return false;
        }
        let after = match ws.layout {
            WorkspaceLayout::Dwindle => {
                let Some(tree) = ws.tree.clone() else {
                    return false;
                };
                let Some(rest) = tree.remove_leaf(window) else {
                    return false;
                };
                let (tree, Some(after)) = rest.insert_at(target, window, rect, Some((px, py)))
                else {
                    return false;
                };
                ws.tree = Some(tree);
                after
            }
            WorkspaceLayout::Scrolling => {
                let Some((source_col, _)) = ws.scroll_find(window) else {
                    return false;
                };
                let width = ws.scroll_columns[source_col].width;
                let Some((target_col, _)) = ws.scroll_find(target) else {
                    return false;
                };
                let single = ws.scroll_columns[source_col].targets.len() == 1;
                let ci = target_col - usize::from(source_col < target_col && single);
                ws.remove_tiled(window);
                let (widths, offset) = ws.scroll_offsets(rect.2);
                let midpoint =
                    rect.0 + widths[..ci].iter().sum::<f64>() - offset + widths[ci] / 2.0;
                let after = f64::from(px) >= midpoint;
                ws.insert_scroll_at(ci + usize::from(after), window, work, width);
                after
            }
        };
        if let Some(index) = ws.order.iter().position(|s| *s == window) {
            ws.order.remove(index);
        }
        if let Some(index) = ws.order.iter().position(|s| *s == target) {
            ws.order.insert(index + usize::from(after), window);
        }
        ws.focused = Some(window);
        self.note_layout_intent();
        true
    }

    /// Nearest other focusable visible window on `surface`'s workspace whose
    /// doubled rect center lies strictly in `direction`; bounded deterministic
    /// tie-break by primary gap, orthogonal gap and stable order index.
    fn directional_neighbor(
        &self,
        surface: SurfaceKey,
        direction: Direction,
        output: TileRect,
        area: TileRect,
        allow_takeover: bool,
    ) -> Option<SurfaceKey> {
        let workspace = self.workspace_of(surface)?;
        let source_ok = if allow_takeover {
            self.is_focusable_in(surface, workspace, output, area)
        } else {
            self.is_presentable_in(surface, workspace, output, area)
        };
        if !source_ok {
            return None;
        }
        let layout = self.layout_in_output(workspace, output, area);
        let source = layout
            .iter()
            .find_map(|(key, rect)| (*key == surface).then_some(*rect))?;
        let src_cx = i64::from(source.x) * 2 + i64::from(source.width);
        let src_cy = i64::from(source.y) * 2 + i64::from(source.height);
        let sx0 = i64::from(source.x);
        let sy0 = i64::from(source.y);
        let sx1 = sx0 + i64::from(source.width);
        let sy1 = sy0 + i64::from(source.height);
        let interval_gap = |a0: i64, a1: i64, b0: i64, b1: i64| -> i64 {
            if a1 <= b0 {
                b0 - a1
            } else if b1 <= a0 {
                a0 - b1
            } else {
                0
            }
        };
        let consider = |best: &mut Option<(SurfaceKey, i64, i64, usize)>,
                        key: SurfaceKey,
                        primary: i64,
                        secondary: i64,
                        index: usize| {
            if best.is_none_or(|b| (primary, secondary, index) < (b.1, b.2, b.3)) {
                *best = Some((key, primary, secondary, index));
            }
        };
        let mut edge_best: Option<(SurfaceKey, i64, i64, usize)> = None;
        let mut center_best: Option<(SurfaceKey, i64, i64, usize)> = None;
        for (index, (key, rect)) in layout.iter().enumerate() {
            if *key == surface || rect.is_empty() {
                continue;
            }
            let candidate_ok = if allow_takeover {
                self.can_take_over_focus_in(*key, workspace, output, area)
            } else {
                self.is_presentable_in(*key, workspace, output, area)
            };
            if !candidate_ok {
                continue;
            }
            let cx0 = i64::from(rect.x);
            let cy0 = i64::from(rect.y);
            let cx1 = cx0 + i64::from(rect.width);
            let cy1 = cy0 + i64::from(rect.height);
            let (edge_gap, orth) = match direction {
                Direction::Left => (sx0 - cx1, interval_gap(cy0, cy1, sy0, sy1)),
                Direction::Right => (cx0 - sx1, interval_gap(cy0, cy1, sy0, sy1)),
                Direction::Up => (sy0 - cy1, interval_gap(cx0, cx1, sx0, sx1)),
                Direction::Down => (cy0 - sy1, interval_gap(cx0, cx1, sx0, sx1)),
            };
            if edge_gap >= 0 {
                consider(&mut edge_best, *key, edge_gap, orth, index);
            }
            let cx = cx0 * 2 + i64::from(rect.width);
            let cy = cy0 * 2 + i64::from(rect.height);
            let (primary, secondary) = match direction {
                Direction::Left => (src_cx - cx, (src_cy - cy).abs()),
                Direction::Right => (cx - src_cx, (src_cy - cy).abs()),
                Direction::Up => (src_cy - cy, (src_cx - cx).abs()),
                Direction::Down => (cy - src_cy, (src_cx - cx).abs()),
            };
            if primary > 0 {
                consider(&mut center_best, *key, primary, secondary, index);
            }
        }
        edge_best.or(center_best).map(|(key, ..)| key)
    }

    /// Pinned scrolling directional focus neighbor. Left/right move between
    /// columns (wrapping by default, `wrap_focus=true`); up/down move within
    /// the current column (wrapping within the column via no-focus-fallback).
    /// Stacked-column candidates pick the nearest vertical centre.
    fn scrolling_direction_neighbor(
        &self,
        surface: SurfaceKey,
        direction: Direction,
        output: TileRect,
        area: TileRect,
        wrap: bool,
    ) -> Option<SurfaceKey> {
        let workspace = self.workspace_of(surface)?;
        let ws = self.workspaces.get(workspace)?;
        if ws.layout != WorkspaceLayout::Scrolling {
            return None;
        }
        if self.windows.get(&surface).is_some_and(|meta| meta.floating) {
            return None;
        }
        let (ci, ti) = ws.scroll_find(surface)?;
        let columns = &ws.scroll_columns;
        match direction {
            Direction::Left | Direction::Right => {
                let count = columns.len();
                if count == 0 {
                    return None;
                }
                let target_col = match direction {
                    Direction::Left if ci > 0 => Some(ci - 1),
                    Direction::Left if wrap => Some(count - 1),
                    Direction::Right if ci + 1 < count => Some(ci + 1),
                    Direction::Right if wrap => Some(0),
                    _ => None,
                }?;
                let column = &columns[target_col];
                if column.targets.is_empty() {
                    return None;
                }
                let layout = self.layout_in_output(workspace, output, area);
                let center = |key: SurfaceKey| -> Option<i64> {
                    layout.iter().find_map(|(candidate, rect)| {
                        (*candidate == key && !rect.is_empty())
                            .then_some(i64::from(rect.y) * 2 + i64::from(rect.height))
                    })
                };
                let source_cy = center(surface)?;
                let mut best: Option<(SurfaceKey, i64, usize)> = None;
                for (index, target) in column.targets.iter().enumerate() {
                    let Some(cy) = center(target.key) else {
                        continue;
                    };
                    let distance = (cy - source_cy).abs();
                    if best.is_none_or(|candidate| (distance, index) < (candidate.1, candidate.2)) {
                        best = Some((target.key, distance, index));
                    }
                }
                best.map(|(key, ..)| key).or_else(|| {
                    column
                        .targets
                        .get(ti.min(column.targets.len() - 1))
                        .map(|t| t.key)
                })
            }
            Direction::Up | Direction::Down => {
                let column = &columns[ci];
                let count = column.targets.len();
                if count <= 1 {
                    return Some(surface);
                }
                let index = match direction {
                    Direction::Up if ti > 0 => ti - 1,
                    Direction::Up if wrap => count - 1,
                    Direction::Down if ti + 1 < count => ti + 1,
                    Direction::Down if wrap => 0,
                    _ => return None,
                };
                Some(column.targets[index].key)
            }
        }
    }

    fn is_scrolling_tiled_source(&self, surface: SurfaceKey) -> Option<usize> {
        let workspace = self.workspace_of(surface)?;
        let ws = self.workspaces.get(workspace)?;
        (ws.layout == WorkspaceLayout::Scrolling
            && !self.windows.get(&surface).is_some_and(|meta| meta.floating)
            && ws.scroll_contains(surface))
        .then_some(workspace)
    }

    /// Directional focus across the current workspace. Dwindle/floating keep
    /// deterministic no-wrap directional focus; scrolling follows pinned
    /// column/stack focus with default wrap and fits the focused column.
    pub fn focus_direction(
        &mut self,
        direction: Direction,
        output: TileRect,
        area: TileRect,
    ) -> bool {
        let Some(source) = self.focused() else {
            return false;
        };
        let current = self.effective_workspace();
        let scrolling = self.is_scrolling_tiled_source(source).is_some();
        let target = if scrolling {
            match self.scrolling_direction_neighbor(source, direction, output, area, true) {
                Some(target) if target != source => target,
                _ => return false,
            }
        } else {
            let Some(target) = self.directional_neighbor(source, direction, output, area, true)
            else {
                return false;
            };
            target
        };
        if self.workspaces.get(current).and_then(|ws| ws.focused) == Some(target) {
            return false;
        }
        if scrolling {
            // Pinned dispatch focus fits the target column before the
            // presentability/focus-visibility check, so off-screen columns can
            // be focused and scrolled into view.
            let work = self.workspace_work_area(current, area);
            if let Some(ws) = self.workspaces.get_mut(current) {
                if let Some((ci, _)) = ws.scroll_find(target) {
                    ws.scroll_fit_col(ci, f64::from(work.width));
                }
            }
            self.note_layout_intent();
        }
        let Some(changed) = self.take_over_focus_in(target, current, output, area) else {
            return false;
        };
        if changed {
            self.note_layout_intent();
        }
        let Some(ws) = self.workspaces.get_mut(current) else {
            return false;
        };
        ws.focused = Some(target);
        true
    }

    /// Swap an explicit or focused window with its directional neighbor in
    /// stable order; focus stays with the same surface.
    pub fn swap_direction(
        &mut self,
        window: Option<SurfaceKey>,
        direction: Direction,
        output: TileRect,
        area: TileRect,
    ) -> bool {
        let Some(surface) = self.resolve_target(window) else {
            return false;
        };
        let scrolling = self.is_scrolling_tiled_source(surface).is_some();
        let neighbor = if scrolling {
            match self.scrolling_direction_neighbor(surface, direction, output, area, false) {
                Some(neighbor) if neighbor != surface => neighbor,
                _ => return false,
            }
        } else {
            let Some(neighbor) = self.directional_neighbor(surface, direction, output, area, false)
            else {
                return false;
            };
            neighbor
        };
        let Some(workspace) = self.workspace_of(surface) else {
            return false;
        };
        if self.workspace_of(neighbor) != Some(workspace) {
            return false;
        }
        self.swap_placed_in(workspace, surface, neighbor)
    }

    fn focus_window_in(&mut self, surface: SurfaceKey, output: TileRect, area: TileRect) -> bool {
        let Some(meta) = self.windows.get(&surface).cloned() else {
            return false;
        };
        let workspace = meta.workspace;
        let activate = self.workspaces.get(workspace).and_then(|ws| {
            let group = ws.group_index(surface)?;
            let entry = &ws.groups[group];
            (entry.active != surface).then_some((group, entry.active))
        });
        if let Some((group, old)) = activate {
            if let Some(ws) = self.workspaces.get_mut(workspace) {
                ws.groups[group].active = surface;
                ws.replace_tiled(old, surface);
            }
            self.note_layout_intent();
        }
        let Some(mut changed) = self.take_over_focus_in(surface, workspace, output, area) else {
            return false;
        };
        if changed || activate.is_some() {
            changed = true;
            self.note_layout_intent();
        }
        if workspace >= WORKSPACE_COUNT {
            let index = workspace - WORKSPACE_COUNT;
            if self.active_special != Some(index) {
                self.active_special = Some(index);
                changed = true;
            }
        } else if workspace != self.current || self.active_special.is_some() {
            self.enter_workspace(workspace);
            changed = true;
        }
        let Some(ws) = self.workspaces.get_mut(workspace) else {
            return false;
        };
        if !ws.order.contains(&surface) {
            return false;
        }
        if ws.focused != Some(surface) {
            ws.focused = Some(surface);
            changed = true;
        }
        changed
    }

    /// Focus an explicit tracked window; switches to its workspace when hidden
    /// and rejects targets completely obscured by a higher-stacked window.
    pub fn focus_window(&mut self, surface: SurfaceKey) -> bool {
        let output = TileRect::new(0, 0, OUTPUT_WIDTH, OUTPUT_HEIGHT);
        self.focus_window_in(surface, output, output)
    }

    /// Toggle floating state of an explicit or focused window.
    pub fn toggle_floating(&mut self, window: Option<SurfaceKey>) -> bool {
        let output = TileRect::new(0, 0, OUTPUT_WIDTH, OUTPUT_HEIGHT);
        self.toggle_floating_in(window, output, output)
    }

    fn toggle_floating_in(
        &mut self,
        window: Option<SurfaceKey>,
        _output: TileRect,
        area: TileRect,
    ) -> bool {
        let Some(surface) = self.resolve_target(window) else {
            return false;
        };
        let Some(meta) = self.windows.get(&surface).cloned() else {
            return false;
        };
        let workspace = meta.workspace;
        let now_floating = !meta.floating;
        let work = self.workspace_work_area(workspace, area);
        let scroll_width = self.config.scrolling_column_width;
        if now_floating {
            let _ = self.detach_group_member(workspace, surface);
            if let Some(ws) = self.workspaces.get_mut(workspace) {
                ws.remove_tiled(surface);
            }
        } else {
            let hint = self.focused_in(workspace).filter(|f| *f != surface);
            if let Some(ws) = self.workspaces.get_mut(workspace) {
                ws.insert_tiled(surface, hint, work, scroll_width);
            }
        }
        if let Some(meta) = self.windows.get_mut(&surface) {
            meta.floating = now_floating;
            if !now_floating {
                meta.pinned = false;
            }
        }
        self.note_layout_intent();
        true
    }

    fn float_target(&self, window: Option<SurfaceKey>) -> Option<SurfaceKey> {
        let surface = self.resolve_target(window)?;
        let meta = self.windows.get(&surface)?;
        (meta.floating && meta.fullscreen == FullscreenMode::None).then_some(surface)
    }

    fn pin_window_in(&mut self, window: Option<SurfaceKey>, pinned: Option<bool>) -> bool {
        let Some(surface) = self.resolve_target(window) else {
            return false;
        };
        let Some(meta) = self.windows.get(&surface) else {
            return false;
        };
        let desired = pinned.unwrap_or(!meta.pinned);
        if desired == meta.pinned {
            return false;
        }
        if desired && (!meta.floating || meta.fullscreen != FullscreenMode::None) {
            return false;
        }
        if let Some(meta) = self.windows.get_mut(&surface) {
            meta.pinned = desired;
        }
        self.note_layout_intent();
        true
    }

    fn set_float_size_in(
        &mut self,
        window: Option<SurfaceKey>,
        width: u32,
        height: u32,
        area: TileRect,
        current_dims: Option<(u32, u32)>,
    ) -> bool {
        if width == 0 || height == 0 || width > MAX_FLOAT_DIMENSION || height > MAX_FLOAT_DIMENSION
        {
            return false;
        }
        let Some(surface) = self.float_target(window) else {
            return false;
        };
        let (width, height, aspect) = {
            let Some(meta) = self.windows.get(&surface) else {
                return false;
            };
            aspect_adjusted_content_size(meta, width, height, area, current_dims)
        };
        let Some(meta) = self.windows.get_mut(&surface) else {
            return false;
        };
        let changed = meta.float_size != Some((width, height)) || meta.aspect_base != aspect;
        if !changed {
            return false;
        }
        meta.float_size = Some((width, height));
        meta.aspect_base = aspect;
        self.note_layout_intent();
        true
    }

    fn move_float_in(&mut self, window: Option<SurfaceKey>, x: i32, y: i32) -> bool {
        if x.unsigned_abs() > MAX_FLOAT_COORD as u32 || y.unsigned_abs() > MAX_FLOAT_COORD as u32 {
            return false;
        }
        let Some(surface) = self.float_target(window) else {
            return false;
        };
        let Some(meta) = self.windows.get_mut(&surface) else {
            return false;
        };
        if meta.float_move == Some((x, y)) && !meta.float_center {
            return false;
        }
        meta.float_move = Some((x, y));
        meta.float_center = false;
        self.note_layout_intent();
        true
    }

    #[allow(clippy::too_many_arguments)]
    fn set_float_geometry_in(
        &mut self,
        window: Option<SurfaceKey>,
        x: i32,
        y: i32,
        width: u32,
        height: u32,
        area: TileRect,
        current_dims: Option<(u32, u32)>,
    ) -> bool {
        if width == 0
            || height == 0
            || width > MAX_FLOAT_DIMENSION
            || height > MAX_FLOAT_DIMENSION
            || x.unsigned_abs() > MAX_FLOAT_COORD as u32
            || y.unsigned_abs() > MAX_FLOAT_COORD as u32
        {
            return false;
        }
        let Some(surface) = self.float_target(window) else {
            return false;
        };
        let (width, height, aspect) = {
            let Some(meta) = self.windows.get(&surface) else {
                return false;
            };
            aspect_adjusted_content_size(meta, width, height, area, current_dims)
        };
        let Some(meta) = self.windows.get_mut(&surface) else {
            return false;
        };
        if meta.float_size == Some((width, height))
            && meta.float_move == Some((x, y))
            && !meta.float_center
            && meta.aspect_base == aspect
        {
            return false;
        }
        meta.float_size = Some((width, height));
        meta.float_move = Some((x, y));
        meta.float_center = false;
        meta.aspect_base = aspect;
        self.note_layout_intent();
        true
    }

    fn center_float_in(&mut self, window: Option<SurfaceKey>) -> bool {
        let Some(surface) = self.float_target(window) else {
            return false;
        };
        let Some(meta) = self.windows.get_mut(&surface) else {
            return false;
        };
        if meta.float_center && meta.float_move.is_none() {
            return false;
        }
        meta.float_center = true;
        meta.float_move = None;
        self.note_layout_intent();
        true
    }

    fn alter_zorder_in(&mut self, window: Option<SurfaceKey>, top: bool) -> bool {
        let Some(surface) = self.resolve_target(window) else {
            return false;
        };
        let Some(meta) = self.windows.get(&surface) else {
            return false;
        };
        if !meta.floating || meta.fullscreen != FullscreenMode::None {
            return false;
        }
        let Some(ws) = self.workspaces.get_mut(meta.workspace) else {
            return false;
        };
        let Some(index) = ws.order.iter().position(|key| *key == surface) else {
            return false;
        };
        let target = if top { ws.order.len() - 1 } else { 0 };
        if index == target {
            return false;
        }
        ws.order.remove(index);
        let insert = if top { ws.order.len() } else { 0 };
        ws.order.insert(insert, surface);
        self.note_layout_intent();
        true
    }

    /// Toggle the split orientation of the focused tiled window's immediate
    /// parent split (pinned Hyprland dwindle `togglesplit`). A lone tiled
    /// window, floating window or fullscreen window is unchanged.
    fn toggle_split_in(&mut self) -> bool {
        let Some(surface) = self.focused() else {
            return false;
        };
        let Some(meta) = self.windows.get(&surface).cloned() else {
            return false;
        };
        if meta.floating || meta.fullscreen != FullscreenMode::None {
            return false;
        }
        let Some(ws) = self.workspaces.get_mut(meta.workspace) else {
            return false;
        };
        let Some(tree) = ws.tree.as_mut() else {
            return false;
        };
        if !tree.toggle_split_for(surface) {
            return false;
        }
        self.note_layout_intent();
        true
    }

    /// Relative keyboard resize of the focused tiled window (pinned Hyprland
    /// `window.resize({x,y,relative=true})`): adjust the deepest ancestor
    /// split matching each non-zero axis by bounded pixel deltas, clamping the
    /// split ratio to `0.1..=1.9`. Lone, floating, fullscreen/maximized and
    /// inactive-axis windows are unchanged.

    fn resize_target_in(&mut self, surface: SurfaceKey, dx: i32, dy: i32, area: TileRect) -> bool {
        if (dx == 0 && dy == 0)
            || dx.unsigned_abs() > MAX_RESIZE_PIXELS as u32
            || dy.unsigned_abs() > MAX_RESIZE_PIXELS as u32
        {
            return false;
        }
        let Some(meta) = self.windows.get(&surface).cloned() else {
            return false;
        };
        if meta.floating || meta.fullscreen != FullscreenMode::None {
            return false;
        }
        let work = self.workspace_work_area(meta.workspace, area);
        if work.is_empty() {
            return false;
        }
        let Some(ws) = self.workspaces.get_mut(meta.workspace) else {
            return false;
        };
        if ws.layout == WorkspaceLayout::Scrolling {
            let changed = ws.scroll_resize(surface, dx, dy, work);
            if changed {
                self.note_layout_intent();
            }
            return changed;
        }
        let Some(tree) = ws.tree.as_mut() else {
            return false;
        };
        let rect = float_rect(work);
        let changed_x = tree
            .resize_axis_for(surface, false, dx, rect)
            .unwrap_or(false);
        let changed_y = tree
            .resize_axis_for(surface, true, dy, rect)
            .unwrap_or(false);
        if changed_x || changed_y {
            self.note_layout_intent();
            true
        } else {
            false
        }
    }

    fn set_fullscreen_pair(
        &mut self,
        surface: SurfaceKey,
        internal: FullscreenMode,
        client: FullscreenMode,
    ) -> bool {
        let Some(meta) = self.windows.get_mut(&surface) else {
            return false;
        };
        if meta.fullscreen == internal && meta.client_fullscreen == client {
            return false;
        }
        let internal_changed = meta.fullscreen != internal;
        meta.fullscreen = internal;
        meta.client_fullscreen = client;
        if internal_changed {
            self.note_layout_intent();
        }
        true
    }

    /// Set a synced fullscreen mode on an explicit or focused window (the
    /// pinned single-mode `fullscreen` action with default sync semantics).
    pub fn set_fullscreen_mode(
        &mut self,
        window: Option<SurfaceKey>,
        mode: FullscreenMode,
    ) -> bool {
        let Some(surface) = self.resolve_target(window) else {
            return false;
        };
        self.set_fullscreen_pair(surface, mode, mode)
    }

    /// Pinned `fullscreen_state` two-axis transition: `-1` keeps an axis,
    /// other values clamp to 0..=2, matching the full past pair toggles both
    /// axes off, and unset/set compare the raw requested pair. Pikes has one
    /// fullscreen handler, so `layout_aware` does not alter this transition.
    pub fn set_fullscreen_state(
        &mut self,
        window: Option<SurfaceKey>,
        internal: i32,
        client: i32,
        action: FullscreenStateAction,
    ) -> bool {
        let Some(surface) = self.resolve_target(window) else {
            return false;
        };
        let Some(meta) = self.windows.get(&surface) else {
            return false;
        };
        let (old_internal, old_client) = (meta.fullscreen, meta.client_fullscreen);
        let matches = |mode: FullscreenMode, raw: i32| i32::from(mode as u8) == raw;
        let at_desired = matches(old_internal, internal) && matches(old_client, client);
        let toggle = |mode: FullscreenMode, raw: i32| if matches(mode, raw) { 0 } else { raw };
        let (want_internal, want_client) = match action {
            FullscreenStateAction::Toggle => {
                (toggle(old_internal, internal), toggle(old_client, client))
            }
            FullscreenStateAction::Set if !at_desired => (internal, client),
            FullscreenStateAction::Unset if at_desired => (internal, client),
            _ => return false,
        };
        let clamp = |raw: i32| match raw.clamp(0, 2) {
            0 => FullscreenMode::None,
            1 => FullscreenMode::Maximized,
            _ => FullscreenMode::Fullscreen,
        };
        let desired = (clamp(want_internal), clamp(want_client));
        if (old_internal, old_client) == desired {
            return self.set_fullscreen_pair(surface, FullscreenMode::None, FullscreenMode::None);
        }
        let keep =
            |raw: i32, old: FullscreenMode, new: FullscreenMode| if raw == -1 { old } else { new };
        let next = (
            keep(want_internal, old_internal, desired.0),
            keep(want_client, old_client, desired.1),
        );
        self.set_fullscreen_pair(surface, next.0, next.1)
    }

    fn toggle_fullscreen_mode(&mut self, window: Option<SurfaceKey>, mode: FullscreenMode) -> bool {
        let Some(surface) = self.resolve_target(window) else {
            return false;
        };
        let next = if self.fullscreen_mode(surface) == mode {
            FullscreenMode::None
        } else {
            mode
        };
        self.set_fullscreen_mode(Some(surface), next)
    }

    /// Toggle fullscreen state of an explicit or focused window.
    pub fn toggle_fullscreen(&mut self, window: Option<SurfaceKey>) -> bool {
        self.toggle_fullscreen_mode(window, FullscreenMode::Fullscreen)
    }

    /// Toggle maximized state (pinned Omarchy `SUPER+ALT+F`, Hyprland
    /// `fullscreen({ mode = "maximized" })`): fills the workspace work area
    /// (usable area minus `gaps_out`), stacks and takes focus like fullscreen,
    /// and restores the prior tiled/floating rect when toggled back.
    pub fn toggle_maximized(&mut self, window: Option<SurfaceKey>) -> bool {
        self.toggle_fullscreen_mode(window, FullscreenMode::Maximized)
    }

    /// Move one explicitly targeted window to `target`, appended at the top of
    /// that workspace's order. Moving to the source workspace is a no-op.
    /// Source focus falls back deterministically when the moved window was the
    /// source workspace's remembered focus; moving a non-focused window leaves
    /// the current focus unchanged. The target remembers the moved window when
    /// it had no focus or when the moved window was the current focused window;
    /// otherwise the target's remembered focus is preserved. With `follow` the
    /// active workspace switches to `target` and the moved window becomes the
    /// target focus in the same atomic transition (subject to the visibility
    /// invariant); without `follow` the active workspace is unchanged.
    fn move_window_to_workspace_in(
        &mut self,
        surface: SurfaceKey,
        target: usize,
        follow: bool,
        output: TileRect,
        area: TileRect,
    ) -> bool {
        if target >= WORKSPACE_COUNT {
            return false;
        }
        self.move_window_to_slot_in(surface, target, follow, output, area)
    }

    fn move_window_to_special_in(
        &mut self,
        surface: SurfaceKey,
        target: SpecialWorkspaceName,
        follow: bool,
        output: TileRect,
        area: TileRect,
    ) -> bool {
        let Some(slot) = self.ensure_special_workspace(target) else {
            return false;
        };
        self.move_window_to_slot_in(surface, slot, follow, output, area)
    }

    fn move_window_to_slot_in(
        &mut self,
        surface: SurfaceKey,
        target: usize,
        follow: bool,
        output: TileRect,
        area: TileRect,
    ) -> bool {
        let Some(meta) = self.windows.get(&surface).cloned() else {
            return false;
        };
        let source = meta.workspace;
        if source == target || target >= self.workspaces.len() {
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
        let group_focus = self.detach_group_member(source, surface);
        let work = self.workspace_work_area(target, area);
        let scroll_width = self.config.scrolling_column_width;
        let target_hint = self.focused_in(target);
        {
            let Some(src) = self.workspaces.get_mut(source) else {
                return false;
            };
            src.order.remove(source_index);
            src.remove_tiled(surface);
            if source_was_focused {
                src.focused = group_focus.filter(|k| src.order.contains(k)).or_else(|| {
                    if src.order.is_empty() {
                        None
                    } else {
                        Some(src.order[source_index.min(src.order.len() - 1)])
                    }
                });
            }
        }
        {
            let Some(dst) = self.workspaces.get_mut(target) else {
                return false;
            };
            dst.order.push(surface);
            if !meta.floating {
                dst.insert_tiled(surface, target_hint, work, scroll_width);
            }
            let existing = dst
                .focused
                .filter(|f| dst.order.contains(f) && *f != surface);
            if follow || existing.is_none() || (source == self.current && source_was_focused) {
                dst.focused = Some(surface);
            } else {
                dst.focused = existing;
            }
        }
        if let Some(meta) = self.windows.get_mut(&surface) {
            meta.workspace = target;
        }
        self.note_layout_intent();
        if follow {
            if target >= WORKSPACE_COUNT {
                self.active_special = Some(target - WORKSPACE_COUNT);
                self.ensure_workspace_focus(target, output, area);
            } else {
                self.enter_workspace(target);
            }
        }
        if self.workspace_windows(source).is_empty()
            && self.active_special == source.checked_sub(WORKSPACE_COUNT)
        {
            self.active_special = None;
        }
        self.enforce_workspace_focus(source, output, area);
        self.enforce_workspace_focus(target, output, area);
        true
    }

    fn enforce_workspace_focus(
        &mut self,
        workspace: usize,
        output: TileRect,
        area: TileRect,
    ) -> bool {
        let focused = self.focused_in(workspace);
        let desired = match focused {
            Some(key) if self.is_focusable_in(key, workspace, output, area) => Some(key),
            _ => self.fallback_focus_in(workspace, output, area),
        };
        if let Some(ws) = self.workspaces.get_mut(workspace) {
            if ws.focused != desired {
                ws.focused = desired;
                return true;
            }
        }
        false
    }

    pub fn move_window_to_workspace(&mut self, surface: SurfaceKey, target: usize) -> bool {
        let output = TileRect::new(0, 0, OUTPUT_WIDTH, OUTPUT_HEIGHT);
        self.move_window_to_workspace_in(surface, target, false, output, output)
    }

    /// Move the focused window of the current workspace to `target` without
    /// following it. Moving to the current workspace is a no-op.
    pub fn move_focused_to_workspace(&mut self, target: usize) -> bool {
        if target >= WORKSPACE_COUNT || target == self.current {
            return false;
        }
        let Some(surface) = self.focused() else {
            return false;
        };
        self.move_window_to_workspace(surface, target)
    }

    /// Resolve an optional explicit target or the focused window.
    pub fn resolve_target(&self, window: Option<SurfaceKey>) -> Option<SurfaceKey> {
        let surface = window.or_else(|| self.focused())?;
        self.contains(surface).then_some(surface)
    }

    /// Apply a matched keyboard command to the pure state using the fixed
    /// headless output geometry.
    pub fn apply_command(&mut self, command: WmCommand) -> CommandOutcome {
        let output = TileRect::new(0, 0, OUTPUT_WIDTH, OUTPUT_HEIGHT);
        self.apply_command_in(command, output, output)
    }

    /// Apply one shared native command against explicit output/usable geometry.
    pub fn apply_command_in(
        &mut self,
        command: WmCommand,
        output: TileRect,
        area: TileRect,
    ) -> CommandOutcome {
        let result = match command {
            WmCommand::FocusPrev => outcome(self.focus_step_in(true, output, area)),
            WmCommand::FocusNext => outcome(self.focus_step_in(false, output, area)),
            WmCommand::FocusDirection(direction) => {
                outcome(self.focus_direction(direction, output, area))
            }
            WmCommand::FocusWindow(surface) => outcome(self.focus_window_in(surface, output, area)),
            WmCommand::SwapPrev => outcome(self.swap_prev()),
            WmCommand::SwapNext => outcome(self.swap_next()),
            WmCommand::SwapDirection { window, direction } => {
                outcome(self.swap_direction(window, direction, output, area))
            }
            WmCommand::SwitchWorkspace(workspace) => {
                outcome(self.switch_workspace_in(workspace, output, area))
            }
            WmCommand::SwitchWorkspaceRelative(delta) => {
                outcome(self.switch_workspace_relative_in(delta, output, area))
            }
            WmCommand::SwitchWorkspacePrevious => {
                let switched = match self.last_workspace {
                    Some(previous) => self.switch_workspace_in(previous, output, area),
                    None => self.active_special.take().is_some(),
                };
                outcome(switched)
            }
            WmCommand::MoveToWorkspace {
                window,
                target,
                follow,
            } => {
                let Some(surface) = self.resolve_target(window) else {
                    return CommandOutcome::Unchanged;
                };
                outcome(self.move_window_to_workspace_in(surface, target, follow, output, area))
            }
            WmCommand::ToggleSpecial(name) => outcome(self.toggle_special_in(name, output, area)),
            WmCommand::MoveToSpecial {
                window,
                target,
                follow,
            } => {
                let Some(surface) = self.resolve_target(window) else {
                    return CommandOutcome::Unchanged;
                };
                outcome(self.move_window_to_special_in(surface, target, follow, output, area))
            }
            WmCommand::Close(target) => match self.resolve_target(target) {
                Some(surface) => CommandOutcome::Close(surface),
                None => CommandOutcome::Unchanged,
            },
            WmCommand::ToggleFloat(target) => {
                outcome(self.toggle_floating_in(target, output, area))
            }
            WmCommand::ToggleFullscreen(target) => outcome(self.toggle_fullscreen(target)),
            WmCommand::ToggleMaximized(target) => outcome(self.toggle_maximized(target)),
            WmCommand::SetFullscreenMode { window, mode } => {
                outcome(self.set_fullscreen_mode(window, mode))
            }
            WmCommand::SetFullscreenState {
                window,
                internal,
                client,
                action,
            } => outcome(self.set_fullscreen_state(window, internal, client, action)),
            WmCommand::SetWorkspaceLayout { workspace, layout } => {
                outcome(self.set_workspace_layout_in(workspace, layout, area))
            }
            WmCommand::SetDefaultLayout(layout) => {
                outcome(self.set_default_layout_in(layout, area))
            }
            WmCommand::ToggleSplit => outcome(self.toggle_split_in()),
            WmCommand::Resize { x, y } => {
                let resized = self
                    .focused()
                    .is_some_and(|surface| self.resize_target_in(surface, x, y, area));
                outcome(resized)
            }
            WmCommand::ResizeWindow { window, x, y } => {
                let resized =
                    self.focused() == Some(window) && self.resize_target_in(window, x, y, area);
                outcome(resized)
            }
            WmCommand::SwapWindow { window, target } => outcome(
                self.workspace_of(window)
                    .is_some_and(|workspace| self.swap_placed_in(workspace, window, target)),
            ),
            WmCommand::DropWindow {
                window,
                target,
                x,
                y,
            } => outcome(self.drop_window_in(window, target, x, y, area)),
            WmCommand::PinWindow { window, pinned } => outcome(self.pin_window_in(window, pinned)),
            WmCommand::SetFloatSize {
                window,
                width,
                height,
            } => {
                let current = self
                    .float_target(window)
                    .and_then(|surface| self.rect_for(surface, output, area))
                    .map(|rect| (rect.width.max(1), rect.height.max(1)));
                outcome(self.set_float_size_in(window, width, height, area, current))
            }
            WmCommand::SetFloatPosition { window, x, y } => {
                outcome(self.move_float_in(window, x, y))
            }
            WmCommand::SetFloatGeometry {
                window,
                x,
                y,
                width,
                height,
            } => {
                let current = self
                    .float_target(window)
                    .and_then(|surface| self.rect_for(surface, output, area))
                    .map(|rect| (rect.width.max(1), rect.height.max(1)));
                outcome(self.set_float_geometry_in(window, x, y, width, height, area, current))
            }
            WmCommand::CenterFloat(window) => outcome(self.center_float_in(window)),
            WmCommand::AlterZorder { window, top } => outcome(self.alter_zorder_in(window, top)),
            // Single-output authority identity operations: retain step/direction
            // for future multi-output support and never drop the bound chord.
            WmCommand::FocusMonitorRelative(_step) => CommandOutcome::Unchanged,
            WmCommand::MoveWorkspaceToMonitor(_direction) => CommandOutcome::Unchanged,
            WmCommand::MoveWindowToMonitor { .. } => CommandOutcome::Unchanged,
            WmCommand::TagWindow { window, add, tag } => {
                outcome(self.tag_window_in(window, add, &tag))
            }
            WmCommand::SetWindowOpaque { window, opaque } => {
                outcome(self.set_window_opaque_in(window, opaque))
            }
            WmCommand::GroupToggle => outcome(self.toggle_group_in(area)),
            WmCommand::GroupNext => outcome(self.group_step_in(false)),
            WmCommand::GroupPrev => outcome(self.group_step_in(true)),
            WmCommand::GroupActive(index) => outcome(self.group_active_in(index)),
            WmCommand::GroupMoveOut => outcome(self.group_move_out_in(area)),
            WmCommand::MoveIntoGroup(direction) => {
                outcome(self.move_into_group_in(direction, output, area))
            }
        };
        if !matches!(result, CommandOutcome::Close(_))
            && self.enforce_focus_visibility(output, area)
        {
            return CommandOutcome::Changed;
        }
        result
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

    /// Restore focus to a still-tracked window on its workspace when it
    /// workspace is current, using explicit output/usable geometry.
    pub fn focus_surface_in(
        &mut self,
        surface: SurfaceKey,
        output: TileRect,
        area: TileRect,
    ) -> bool {
        let Some(workspace) = self.workspace_of(surface) else {
            return false;
        };
        if workspace != self.effective_workspace()
            || !self.is_focusable_in(surface, workspace, output, area)
        {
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

    fn dwindle_layout(
        count: usize,
        output: TileRect,
        config: WmConfig,
    ) -> Vec<(SurfaceKey, TileRect)> {
        let mut wm = Wm::new();
        wm.set_config(config);
        for i in 1..=count as u64 {
            assert!(wm.map_window_in(key(i), output, output));
        }
        wm.layout_in_output(0, output, output)
    }

    #[test]
    fn dwindle_layout_matches_pinned_omarchy_reference_geometry() {
        let output = TileRect::new(0, 0, 320, 240);
        let config = WmConfig {
            gaps_in: 5,
            gaps_out: 10,
            border_size: 2,
            active_border: 0x33ccff,
            inactive_border: 0x595959,
            ..WmConfig::default()
        };
        let one = dwindle_layout(1, output, config);
        assert_eq!(one, vec![(key(1), TileRect::new(12, 12, 296, 216))]);
        let two = dwindle_layout(2, output, config);
        assert_eq!(
            two,
            vec![
                (key(1), TileRect::new(12, 12, 141, 216)),
                (key(2), TileRect::new(167, 12, 141, 216)),
            ]
        );
        let three = dwindle_layout(3, output, config);
        assert_eq!(
            three,
            vec![
                (key(1), TileRect::new(12, 12, 141, 216)),
                (key(2), TileRect::new(167, 12, 141, 101)),
                (key(3), TileRect::new(167, 127, 141, 101)),
            ]
        );
        let four = dwindle_layout(4, output, config);
        assert_eq!(
            four,
            vec![
                (key(1), TileRect::new(12, 12, 141, 216)),
                (key(2), TileRect::new(167, 12, 141, 101)),
                (key(3), TileRect::new(167, 127, 61, 101)),
                (key(4), TileRect::new(242, 127, 66, 101)),
            ]
        );
        let five = dwindle_layout(5, output, config);
        assert_eq!(
            five,
            vec![
                (key(1), TileRect::new(12, 12, 141, 216)),
                (key(2), TileRect::new(167, 12, 141, 101)),
                (key(3), TileRect::new(167, 127, 61, 101)),
                (key(4), TileRect::new(242, 127, 66, 41)),
                (key(5), TileRect::new(242, 182, 66, 46)),
            ]
        );
        // Default zero gaps/border still uses the dwindle tree.
        let d3 = dwindle_layout(3, output, WmConfig::default());
        assert_eq!(
            d3,
            vec![
                (key(1), TileRect::new(0, 0, 160, 240)),
                (key(2), TileRect::new(160, 0, 160, 120)),
                (key(3), TileRect::new(160, 120, 160, 120)),
            ]
        );
        // 1280x720 reference-sized dwindle tree with the same pinned style.
        let big = TileRect::new(0, 0, 1280, 720);
        let big3 = dwindle_layout(3, big, config);
        assert_eq!(
            big3,
            vec![
                (key(1), TileRect::new(12, 12, 621, 696)),
                (key(2), TileRect::new(647, 12, 621, 341)),
                (key(3), TileRect::new(647, 367, 621, 341)),
            ]
        );
        // Odd dimensions use reference edge rounding; non-empty and bounded.
        let odd = dwindle_layout(4, TileRect::new(0, 0, 321, 241), WmConfig::default());
        for (_, rect) in &odd {
            assert!(!rect.is_empty());
            assert!(rect.x >= 0 && rect.y >= 0);
            assert!(rect.x + rect.width as i32 <= 321);
            assert!(rect.y + rect.height as i32 <= 241);
        }
        // Empty usable area produces no presentable tiles.
        let empty = dwindle_layout(3, TileRect::new(0, 0, 0, 0), WmConfig::default());
        assert!(empty.iter().all(|(_, rect)| rect.is_empty()));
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
            Some(TileRect::new(0, 0, 160, 240))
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
        assert_eq!(WORKSPACE_COUNT, 10);
        wm.map_window(key(1), 320, 240);
        wm.map_window(key(2), 320, 240);
        assert_eq!(wm.current, 0);
        assert_eq!(wm.visible_windows(), vec![key(1), key(2)]);
        assert_eq!(wm.focused(), Some(key(2)));
        assert!(wm.focus_prev());
        assert_eq!(wm.focused(), Some(key(1)));

        assert!(wm.switch_workspace(1));
        assert_eq!(wm.current, 1);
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
        assert_eq!(wm.current, 0);
        // Highest workspace (10) is reachable and retained.
        assert!(wm.switch_workspace(9));
        assert!(wm.map_window(key(9), 320, 240));
        assert!(wm.switch_workspace(0));
        assert_eq!(wm.workspace_of(key(9)), Some(9));
        assert!(wm.switch_workspace(9));
        assert_eq!(wm.focused(), Some(key(9)));
        assert!(!wm.switch_workspace(WORKSPACE_COUNT));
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
            match_keybinding(KEY_LEFT, MOD_ALT),
            Some(WmCommand::FocusDirection(Direction::Left))
        );
        assert_eq!(
            match_keybinding(KEY_RIGHT, MOD_ALT | MOD_SHIFT),
            Some(WmCommand::SwapDirection {
                window: None,
                direction: Direction::Right
            })
        );
        assert_eq!(
            match_keybinding(KEY_UP, MOD_ALT),
            Some(WmCommand::FocusDirection(Direction::Up))
        );
        assert_eq!(
            match_keybinding(KEY_DOWN, MOD_ALT | MOD_SHIFT),
            Some(WmCommand::SwapDirection {
                window: None,
                direction: Direction::Down
            })
        );
        assert_eq!(
            match_keybinding(KEY_Q, MOD_ALT),
            Some(WmCommand::Close(None))
        );
        assert_eq!(
            match_keybinding(KEY_F, MOD_ALT),
            Some(WmCommand::ToggleFloat(None))
        );
        assert_eq!(
            match_keybinding(KEY_RETURN, MOD_ALT),
            Some(WmCommand::ToggleFullscreen(None))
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
            Some(WmCommand::MoveToWorkspace {
                window: None,
                target: 0,
                follow: true
            })
        );
        assert_eq!(
            match_keybinding(KEY_3, MOD_ALT | MOD_SHIFT),
            Some(WmCommand::MoveToWorkspace {
                window: None,
                target: 2,
                follow: true
            })
        );
        assert_eq!(
            match_keybinding(9, MOD_ALT),
            Some(WmCommand::SwitchWorkspace(7))
        );
        assert_eq!(
            match_keybinding(10, MOD_ALT | MOD_SHIFT),
            Some(WmCommand::MoveToWorkspace {
                window: None,
                target: 8,
                follow: true
            })
        );
        assert_eq!(
            match_keybinding(KEY_0, MOD_ALT),
            Some(WmCommand::SwitchWorkspace(9))
        );
        assert_eq!(
            match_keybinding(KEY_0, MOD_ALT | MOD_SHIFT),
            Some(WmCommand::MoveToWorkspace {
                window: None,
                target: 9,
                follow: true
            })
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
        assert!(wm.apply_command(WmCommand::FocusPrev).changed());
        assert_eq!(wm.focused(), Some(key(1)));
        // With two windows prev/next always wrap to the other window.
        assert!(wm.apply_command(WmCommand::FocusPrev).changed());
        assert_eq!(wm.focused(), Some(key(2)));
        assert!(wm.apply_command(WmCommand::FocusNext).changed());
        assert_eq!(wm.focused(), Some(key(1)));
        let mut single = Wm::new();
        single.map_window(key(1), 320, 240);
        assert!(!single.apply_command(WmCommand::FocusNext).changed());
        assert!(!single.apply_command(WmCommand::FocusPrev).changed());
        assert!(wm.apply_command(WmCommand::SwitchWorkspace(2)).changed());
        assert!(wm.apply_command(WmCommand::SwitchWorkspace(0)).changed());
        assert_eq!(wm.focused(), Some(key(1)));

        // Consumed key tracking is bounded and release-clears.
        assert!(wm.consume_key(KEY_L));
        assert!(wm.consume_key(KEY_L));
        assert_eq!(wm.consumed_keys.len(), 1);
        assert!(wm.consumed_keys.remove(&KEY_L));
        assert!(!wm.consumed_keys.remove(&KEY_L));
        for k in 0..(MAX_KEYS_DOWN as u32 + 4) {
            let _ = wm.consume_key(1000 + k);
        }
        assert!(wm.consumed_keys.len() <= MAX_KEYS_DOWN);
    }

    #[test]
    fn floating_fullscreen_geometry_stacking_and_toggle_restore() {
        let mut wm = Wm::new();
        wm.map_window(key(1), 320, 240);
        wm.map_window(key(2), 320, 240);
        // Two tiled columns.
        assert_eq!(
            wm.tile_for(key(1), 320, 240),
            Some(TileRect::new(0, 0, 160, 240))
        );
        assert_eq!(
            wm.tile_for(key(2), 320, 240),
            Some(TileRect::new(160, 0, 160, 240))
        );
        // Floating window 2 leaves window 1 filling the output; floating rect
        // is 2/3 of the usable area centered (213x160 at 53,40).
        assert!(wm.toggle_floating(Some(key(2))));
        assert_eq!(wm.visible_windows(), vec![key(1), key(2)]);
        assert_eq!(
            wm.tile_for(key(1), 320, 240),
            Some(TileRect::new(0, 0, 320, 240))
        );
        assert_eq!(
            wm.tile_for(key(2), 320, 240),
            Some(TileRect::new(53, 40, 213, 160))
        );
        // A second floating window cascades by 16 px and stacks above the first.
        let mut third = Wm::new();
        third.map_window(key(1), 320, 240);
        third.map_window(key(2), 320, 240);
        third.map_window(key(3), 320, 240);
        assert!(third.toggle_floating(Some(key(2))));
        assert!(third.toggle_floating(Some(key(3))));
        assert_eq!(third.visible_windows(), vec![key(1), key(2), key(3)]);
        assert_eq!(
            third.tile_for(key(2), 320, 240),
            Some(TileRect::new(53, 40, 213, 160))
        );
        assert_eq!(
            third.tile_for(key(3), 320, 240),
            Some(TileRect::new(69, 56, 213, 160))
        );
        assert_eq!(
            third.tile_for(key(1), 320, 240),
            Some(TileRect::new(0, 0, 320, 240))
        );
        // Fullscreen uses the full output and stacks above floating windows.
        assert!(third.toggle_fullscreen(Some(key(1))));
        assert_eq!(third.visible_windows(), vec![key(2), key(3), key(1)]);
        assert_eq!(
            third.tile_for(key(1), 320, 240),
            Some(TileRect::new(0, 0, 320, 240))
        );
        // Explicit usable area: fullscreen still covers full output.
        let output = TileRect::new(0, 0, 320, 240);
        let area = TileRect::new(0, 24, 320, 216);
        assert_eq!(
            third.rect_for(key(1), output, area),
            Some(TileRect::new(0, 0, 320, 240))
        );
        // Toggle back restores deterministic tiling excluding floating windows.
        assert!(third.toggle_fullscreen(Some(key(1))));
        assert!(third.toggle_floating(Some(key(2))));
        assert_eq!(third.visible_windows(), vec![key(1), key(2), key(3)]);
        assert_eq!(
            third.tile_for(key(1), 320, 240),
            Some(TileRect::new(0, 0, 160, 240))
        );
        assert_eq!(
            third.tile_for(key(2), 320, 240),
            Some(TileRect::new(160, 0, 160, 240))
        );
        assert_eq!(
            third.tile_for(key(3), 320, 240),
            Some(TileRect::new(53, 40, 213, 160))
        );
        // Toggling unknown/absent targets is a no-op.
        assert!(!third.toggle_floating(Some(key(999))));
        assert!(!third.toggle_fullscreen(Some(key(999))));
        let mut empty = Wm::new();
        assert!(!empty.toggle_floating(None));
        assert!(!empty.toggle_fullscreen(None));
        // Flags survive workspace moves and are removed with the window.
        assert!(third.move_window_to_workspace(key(3), 4));
        assert!(third.is_floating(key(3)));
        assert!(!third.is_floating(key(1)));
        assert!(third.remove_window(key(3)));
        assert!(!third.is_floating(key(3)));
        assert_eq!(third.workspace_of(key(3)), None);
    }

    #[test]
    fn toggle_maximized_fills_work_area_and_restores_tiled_state() {
        let output = TileRect::new(0, 0, 320, 240);
        let config = WmConfig {
            gaps_in: 5,
            gaps_out: 10,
            border_size: 2,
            active_border: 0x33ccff,
            inactive_border: 0x595959,
            ..WmConfig::default()
        };
        let mut wm = Wm::new();
        wm.set_config(config);
        assert!(wm.map_window_in(key(1), output, output));
        assert!(wm.map_window_in(key(2), output, output));
        assert_eq!(wm.fullscreen_mode(key(2)), FullscreenMode::None);
        let tiled = wm.clone();
        let version = wm.layout_version;
        assert!(wm
            .apply_command_in(WmCommand::ToggleMaximized(None), output, output)
            .changed());
        assert_eq!(wm.layout_version, version + 1);
        assert_eq!(wm.fullscreen_mode(key(2)), FullscreenMode::Maximized);
        assert!(wm.is_fullscreen(key(2)));
        assert!(!wm.layout_equal(&tiled));
        assert_eq!(wm.visible_windows(), vec![key(1), key(2)]);
        assert_eq!(
            wm.rect_for(key(2), output, output),
            Some(TileRect::new(10, 10, 300, 220))
        );
        // Explicit usable area: maximized fills that work area (minus gaps).
        let area = TileRect::new(0, 24, 320, 216);
        assert_eq!(
            wm.rect_for(key(2), output, area),
            Some(TileRect::new(10, 34, 300, 196))
        );
        // Fullscreen still covers the full output; toggle back restores tiling.
        assert!(wm
            .apply_command_in(WmCommand::ToggleFullscreen(None), output, output)
            .changed());
        assert_eq!(wm.fullscreen_mode(key(2)), FullscreenMode::Fullscreen);
        assert_eq!(
            wm.rect_for(key(2), output, output),
            Some(TileRect::new(0, 0, 320, 240))
        );
        assert!(wm
            .apply_command_in(WmCommand::ToggleFullscreen(None), output, output)
            .changed());
        assert_eq!(wm.fullscreen_mode(key(2)), FullscreenMode::None);
        assert!(wm
            .apply_command_in(WmCommand::ToggleMaximized(None), output, output)
            .changed());
        assert!(wm
            .apply_command_in(WmCommand::ToggleMaximized(None), output, output)
            .changed());
        assert_eq!(wm.fullscreen_mode(key(2)), FullscreenMode::None);
        assert!(wm.layout_equal(&tiled));
        assert_eq!(
            wm.rect_for(key(2), output, output),
            tiled.rect_for(key(2), output, output)
        );
        // Unknown targets and empty state are no-ops.
        assert!(!wm.toggle_maximized(Some(key(999))));
        let mut empty = Wm::new();
        assert!(!empty.toggle_maximized(None));
    }

    #[test]
    fn fullscreen_takeover_preserves_maximized_mode_for_focus_and_map() {
        let output = TileRect::new(0, 0, 320, 240);
        let area = TileRect::new(0, 24, 320, 216);
        let mut wm = Wm::new();
        wm.set_config(WmConfig {
            gaps_in: 5,
            gaps_out: 10,
            border_size: 2,
            active_border: 0x33ccff,
            inactive_border: 0x595959,
            ..WmConfig::default()
        });
        assert!(wm.map_window_in(key(1), output, area));
        assert!(wm.map_window_in(key(2), output, area));
        assert!(wm.set_fullscreen_mode(Some(key(2)), FullscreenMode::Maximized));
        assert!(!wm.set_fullscreen_mode(Some(key(2)), FullscreenMode::Maximized));
        assert_eq!(
            wm.rect_for(key(2), output, area),
            Some(TileRect::new(10, 34, 300, 196))
        );
        // Explicit focus under a maximized window transfers the mode.
        assert!(wm
            .apply_command_in(WmCommand::FocusWindow(key(1)), output, area)
            .changed());
        assert_eq!(wm.focused(), Some(key(1)));
        assert_eq!(wm.fullscreen_mode(key(2)), FullscreenMode::None);
        assert_eq!(wm.fullscreen_mode(key(1)), FullscreenMode::Maximized);
        assert_eq!(
            wm.rect_for(key(1), output, area),
            Some(TileRect::new(10, 34, 300, 196))
        );
        // Mapping a new window while maximized transfers the mode too.
        assert!(wm.map_window_in(key(3), output, area));
        assert_eq!(wm.focused(), Some(key(3)));
        assert_eq!(wm.fullscreen_mode(key(1)), FullscreenMode::None);
        assert_eq!(wm.fullscreen_mode(key(3)), FullscreenMode::Maximized);
        assert_eq!(
            wm.rect_for(key(3), output, area),
            Some(TileRect::new(10, 34, 300, 196))
        );
        // Fullscreen takeover still transfers full-output fullscreen.
        assert!(wm.set_fullscreen_mode(Some(key(3)), FullscreenMode::Fullscreen));
        assert!(wm
            .apply_command_in(WmCommand::FocusWindow(key(1)), output, area)
            .changed());
        assert_eq!(wm.fullscreen_mode(key(3)), FullscreenMode::None);
        assert_eq!(wm.fullscreen_mode(key(1)), FullscreenMode::Fullscreen);
        assert_eq!(wm.rect_for(key(1), output, area), Some(output));
    }

    #[test]
    fn toggle_split_toggles_focused_parent_split_and_rejects_non_tiled() {
        let mut empty = Wm::new();
        assert!(!empty.apply_command(WmCommand::ToggleSplit).changed());
        let mut single = Wm::new();
        single.map_window(key(1), 320, 240);
        assert!(!single.apply_command(WmCommand::ToggleSplit).changed());

        let mut wm = Wm::new();
        wm.map_window(key(1), 320, 240);
        wm.map_window(key(2), 320, 240);
        assert_eq!(wm.focused(), Some(key(2)));
        assert_eq!(
            wm.tile_for(key(1), 320, 240),
            Some(TileRect::new(0, 0, 160, 240))
        );
        assert_eq!(
            wm.tile_for(key(2), 320, 240),
            Some(TileRect::new(160, 0, 160, 240))
        );
        let version = wm.layout_version;
        assert!(wm.apply_command(WmCommand::ToggleSplit).changed());
        assert_eq!(wm.layout_version, version + 1);
        assert_eq!(
            wm.tile_for(key(1), 320, 240),
            Some(TileRect::new(0, 0, 320, 120))
        );
        assert_eq!(
            wm.tile_for(key(2), 320, 240),
            Some(TileRect::new(0, 120, 320, 120))
        );
        assert!(wm.apply_command(WmCommand::ToggleSplit).changed());
        assert_eq!(
            wm.tile_for(key(1), 320, 240),
            Some(TileRect::new(0, 0, 160, 240))
        );
        assert_eq!(
            wm.tile_for(key(2), 320, 240),
            Some(TileRect::new(160, 0, 160, 240))
        );

        // Only the focused leaf's immediate parent split flips; ancestors and
        // the other split stay intact. Layout equality sees the change.
        let mut nested = Wm::new();
        nested.map_window(key(1), 320, 240);
        nested.map_window(key(2), 320, 240);
        nested.map_window(key(3), 320, 240);
        assert_eq!(nested.focused(), Some(key(3)));
        let before_toggle = nested.clone();
        assert!(nested.apply_command(WmCommand::ToggleSplit).changed());
        assert!(!nested.layout_equal(&before_toggle));
        assert_eq!(
            nested.tile_for(key(1), 320, 240),
            Some(TileRect::new(0, 0, 160, 240))
        );
        assert_eq!(
            nested.tile_for(key(2), 320, 240),
            Some(TileRect::new(160, 0, 80, 240))
        );
        assert_eq!(
            nested.tile_for(key(3), 320, 240),
            Some(TileRect::new(240, 0, 80, 240))
        );
        assert!(nested.apply_command(WmCommand::ToggleSplit).changed());
        assert!(nested.layout_equal(&before_toggle));
        assert_eq!(
            nested.tile_for(key(2), 320, 240),
            Some(TileRect::new(160, 0, 160, 120))
        );
        assert_eq!(
            nested.tile_for(key(3), 320, 240),
            Some(TileRect::new(160, 120, 160, 120))
        );

        // Focusing a direct child of the root split toggles the root split.
        assert!(nested.focus_window(key(1)));
        assert!(nested.apply_command(WmCommand::ToggleSplit).changed());
        assert_eq!(
            nested.tile_for(key(1), 320, 240),
            Some(TileRect::new(0, 0, 320, 120))
        );
        assert_eq!(
            nested.tile_for(key(2), 320, 240),
            Some(TileRect::new(0, 120, 320, 60))
        );
        assert_eq!(
            nested.tile_for(key(3), 320, 240),
            Some(TileRect::new(0, 180, 320, 60))
        );

        // Fullscreen and floating focused windows have no tiled split parent.
        let mut blocked = Wm::new();
        blocked.map_window(key(1), 320, 240);
        blocked.map_window(key(2), 320, 240);
        assert!(blocked.toggle_fullscreen(Some(key(2))));
        let fullscreen_state = blocked.clone();
        assert!(!blocked.apply_command(WmCommand::ToggleSplit).changed());
        assert!(blocked.layout_equal(&fullscreen_state));
        assert!(blocked.toggle_fullscreen(Some(key(2))));
        assert!(blocked.toggle_floating(Some(key(2))));
        let floating_state = blocked.clone();
        assert!(!blocked.apply_command(WmCommand::ToggleSplit).changed());
        assert!(blocked.layout_equal(&floating_state));
        assert!(blocked.toggle_floating(Some(key(2))));
        assert!(blocked.apply_command(WmCommand::ToggleSplit).changed());
    }

    #[test]
    fn relative_and_previous_workspace_commands_wrap_and_track_history() {
        let mut wm = Wm::new();
        assert!(!wm
            .apply_command(WmCommand::SwitchWorkspacePrevious)
            .changed());
        assert!(!wm
            .apply_command(WmCommand::SwitchWorkspaceRelative(0))
            .changed());
        assert!(!wm
            .apply_command(WmCommand::SwitchWorkspaceRelative(10))
            .changed());
        assert!(!wm
            .apply_command(WmCommand::SwitchWorkspaceRelative(-10))
            .changed());
        assert!(wm.switch_workspace(9));
        assert!(wm
            .apply_command(WmCommand::SwitchWorkspaceRelative(1))
            .changed());
        assert_eq!(wm.current, 0);
        assert!(wm
            .apply_command(WmCommand::SwitchWorkspaceRelative(-1))
            .changed());
        assert_eq!(wm.current, 9);

        let mut history = Wm::new();
        assert!(history.switch_workspace(3));
        assert!(history.switch_workspace(5));
        assert!(history
            .apply_command(WmCommand::SwitchWorkspacePrevious)
            .changed());
        assert_eq!(history.current, 3);
        assert!(history
            .apply_command(WmCommand::SwitchWorkspacePrevious)
            .changed());
        assert_eq!(history.current, 5);

        // Focus of a hidden window and follow-moves update the previous
        // workspace history too.
        let mut hidden = Wm::new();
        hidden.map_window(key(1), 320, 240);
        assert!(hidden.move_window_to_workspace(key(1), 4));
        assert!(hidden.switch_workspace(2));
        assert!(hidden.focus_window(key(1)));
        assert_eq!(hidden.current, 4);
        assert!(hidden
            .apply_command(WmCommand::SwitchWorkspacePrevious)
            .changed());
        assert_eq!(hidden.current, 2);

        let mut follow = Wm::new();
        follow.map_window(key(1), 320, 240);
        assert!(follow.switch_workspace(1));
        assert!(follow.switch_workspace(2));
        assert!(follow
            .apply_command(WmCommand::MoveToWorkspace {
                window: Some(key(1)),
                target: 5,
                follow: true,
            })
            .changed());
        assert_eq!(follow.current, 5);
        assert!(follow
            .apply_command(WmCommand::SwitchWorkspacePrevious)
            .changed());
        assert_eq!(follow.current, 2);

        let mut a = Wm::new();
        assert!(a.switch_workspace(1));
        let b = a.clone();
        assert!(a.layout_equal(&b));
        assert!(a
            .apply_command(WmCommand::SwitchWorkspacePrevious)
            .changed());
        assert!(!a.layout_equal(&b));
    }

    #[test]
    fn directional_focus_and_swap_use_deterministic_geometry() {
        let mut wm = Wm::new();
        wm.map_window(key(1), 320, 240);
        wm.map_window(key(2), 320, 240);
        wm.map_window(key(3), 320, 240);
        assert_eq!(wm.focused(), Some(key(3)));
        let output = TileRect::new(0, 0, 320, 240);
        // Dwindle geometry: key 1 left full-height; key 2 top-right; key 3
        // bottom-right. Directional focus uses authoritative edge geometry and
        // falls back to center ordering for overlapping floating windows.
        assert!(wm.focus_direction(Direction::Left, output, output));
        assert_eq!(wm.focused(), Some(key(1)));
        assert!(!wm.focus_direction(Direction::Left, output, output));
        assert_eq!(wm.focused(), Some(key(1)));
        assert!(wm.focus_direction(Direction::Right, output, output));
        assert_eq!(wm.focused(), Some(key(2)));
        assert!(wm.focus_direction(Direction::Down, output, output));
        assert_eq!(wm.focused(), Some(key(3)));
        assert!(wm.focus_direction(Direction::Up, output, output));
        assert_eq!(wm.focused(), Some(key(2)));
        assert!(!wm.focus_direction(Direction::Right, output, output));
        assert_eq!(wm.focused(), Some(key(2)));

        // Floating windows cascade down/right, enabling up/down directional
        // focus and directional swap.
        let mut floats = Wm::new();
        floats.map_window(key(1), 320, 240);
        floats.map_window(key(2), 320, 240);
        assert!(floats.toggle_floating(Some(key(1))));
        assert!(floats.toggle_floating(Some(key(2))));
        // key(2) is floating index 1: (69,56) center right/below key(1) (53,40).
        assert_eq!(floats.focused(), Some(key(2)));
        assert!(floats.focus_direction(Direction::Left, output, output));
        assert_eq!(floats.focused(), Some(key(1)));
        assert!(floats.focus_direction(Direction::Right, output, output));
        assert_eq!(floats.focused(), Some(key(2)));
        assert!(floats.focus_direction(Direction::Up, output, output));
        assert_eq!(floats.focused(), Some(key(1)));
        assert!(floats.focus_direction(Direction::Down, output, output));
        assert_eq!(floats.focused(), Some(key(2)));

        // Explicit-target swap moves an unfocused window with its neighbor.
        let mut swap = Wm::new();
        swap.map_window(key(1), 320, 240);
        swap.map_window(key(2), 320, 240);
        assert!(swap.swap_direction(Some(key(1)), Direction::Right, output, output));
        assert_eq!(swap.workspace_windows(0), &[key(2), key(1)]);
        // No directional neighbor: unchanged.
        assert!(!swap.swap_direction(Some(key(1)), Direction::Right, output, output));
        // FocusWindow switches workspace and focuses the target.
        let mut focus = Wm::new();
        focus.map_window(key(1), 320, 240);
        assert!(focus.move_window_to_workspace(key(1), 7));
        assert!(focus.focus_window(key(1)));
        assert_eq!(focus.current, 7);
        assert_eq!(focus.focused(), Some(key(1)));
        assert!(!focus.focus_window(key(999)));
        // Close resolves focused or explicit targets without mutating state.
        assert_eq!(
            focus.apply_command(WmCommand::Close(None)),
            CommandOutcome::Close(key(1))
        );
        assert_eq!(
            focus.apply_command(WmCommand::Close(Some(key(1)))),
            CommandOutcome::Close(key(1))
        );
        assert_eq!(
            focus.apply_command(WmCommand::Close(Some(key(999)))),
            CommandOutcome::Unchanged
        );
        assert_eq!(focus.window_count(), 1);
    }

    #[test]
    fn move_to_workspace_follow_is_one_atomic_visible_transition() {
        let mut wm = Wm::new();
        wm.map_window(key(1), 320, 240);
        wm.map_window(key(2), 320, 240);
        wm.map_window(key(3), 320, 240);
        assert!(wm.focus_prev());
        assert_eq!(wm.focused(), Some(key(2)));
        // Without follow: active workspace stays, source focus falls back,
        // target remembers the moved window.
        assert_eq!(
            wm.apply_command(WmCommand::MoveToWorkspace {
                window: None,
                target: 1,
                follow: false,
            }),
            CommandOutcome::Changed
        );
        assert_eq!(wm.current, 0);
        assert_eq!(wm.focused(), Some(key(3)));
        assert_eq!(wm.focused_in(1), Some(key(2)));
        // With follow: move and workspace switch are one reducer transition;
        // the moved window is visible and focused on the target.
        assert_eq!(
            wm.apply_command(WmCommand::MoveToWorkspace {
                window: None,
                target: 2,
                follow: true,
            }),
            CommandOutcome::Changed
        );
        assert_eq!(wm.current, 2);
        assert_eq!(wm.focused(), Some(key(3)));
        assert_eq!(wm.workspace_of(key(3)), Some(2));
        assert_eq!(wm.workspace_of(key(1)), Some(0));
        assert_eq!(wm.focused_in(0), Some(key(1)));
        // Follow into a workspace with a covering fullscreen window keeps the
        // visibility invariant: focus lands on the topmost fullscreen window.
        let mut target = Wm::new();
        target.map_window(key(10), 320, 240);
        target.switch_workspace(1);
        target.map_window(key(11), 320, 240);
        assert!(target.toggle_fullscreen(Some(key(11))));
        target.switch_workspace(0);
        target.map_window(key(12), 320, 240);
        target.apply_command(WmCommand::MoveToWorkspace {
            window: None,
            target: 1,
            follow: true,
        });
        assert_eq!(target.current, 1);
        assert_eq!(target.focused(), Some(key(11)));
        assert_eq!(target.workspace_of(key(12)), Some(1));
    }

    #[test]
    fn fullscreen_focus_takeover_transfers_fullscreen_atomically_and_preserves_invariant() {
        let output = TileRect::new(0, 0, 320, 240);
        let mut wm = Wm::new();
        wm.map_window(key(1), 320, 240);
        wm.map_window(key(2), 320, 240);
        // Toggling fullscreen on an explicitly targeted background window
        // moves focus to the covering fullscreen window deterministically.
        assert_eq!(
            wm.apply_command_in(WmCommand::ToggleFullscreen(Some(key(1))), output, output),
            CommandOutcome::Changed
        );
        assert_eq!(wm.focused(), Some(key(1)));
        assert!(wm.is_obscured_in(key(2), output, output));
        assert!(!wm.is_obscured_in(key(1), output, output));
        // Mapping a new regular window while fullscreen takes over fullscreen
        // and focus atomically in one layout-intent transition (pinned
        // Omarchy option-1 behavior).
        let version = wm.layout_version;
        assert!(wm.map_window(key(3), 320, 240));
        assert_eq!(wm.layout_version, version + 1);
        assert_eq!(wm.focused(), Some(key(3)));
        assert!(wm.is_fullscreen(key(3)));
        assert!(!wm.is_fullscreen(key(1)));
        assert!(!wm.is_obscured_in(key(3), output, output));
        // Explicit focus takeover transfers fullscreen to the target atomically.
        assert_eq!(
            wm.apply_command_in(WmCommand::FocusWindow(key(2)), output, output),
            CommandOutcome::Changed
        );
        assert_eq!(wm.focused(), Some(key(2)));
        assert!(!wm.is_fullscreen(key(1)));
        assert!(wm.is_fullscreen(key(2)));
        assert!(!wm.is_obscured_in(key(2), output, output));
        // Cycle and directional focus take over the same way.
        assert!(wm
            .apply_command_in(WmCommand::ToggleFullscreen(Some(key(3))), output, output)
            .changed());
        assert_eq!(wm.focused(), Some(key(3)));
        assert!(wm.is_fullscreen(key(3)));
        let before = wm.layout_version;
        assert!(wm
            .apply_command_in(WmCommand::FocusNext, output, output)
            .changed());
        assert!(wm.layout_version > before);
        assert_eq!(wm.focused(), Some(key(1)));
        assert!(wm.is_fullscreen(key(1)));
        assert!(!wm.is_fullscreen(key(2)));
        assert!(!wm.is_fullscreen(key(3)));
        assert!(wm
            .apply_command_in(WmCommand::ToggleFullscreen(Some(key(1))), output, output)
            .changed());
        assert!(!wm.is_fullscreen(key(1)));
        assert_eq!(wm.focused(), Some(key(1)));
        assert!(wm
            .apply_command_in(WmCommand::ToggleFullscreen(Some(key(3))), output, output)
            .changed());
        assert_eq!(wm.focused(), Some(key(3)));
        assert!(wm
            .apply_command_in(WmCommand::FocusDirection(Direction::Left), output, output)
            .changed());
        assert_eq!(wm.focused(), Some(key(1)));
        assert!(wm.is_fullscreen(key(1)));
        assert!(!wm.is_fullscreen(key(3)));
        // Swap never moves focus onto an obscured window under fullscreen.
        assert!(wm
            .apply_command_in(WmCommand::ToggleFullscreen(Some(key(2))), output, output)
            .changed());
        let focused = wm.focused().expect("fullscreen focus");
        assert_eq!(focused, key(2));
        assert!(wm.is_fullscreen(focused));
        let _ = wm.apply_command_in(WmCommand::SwapNext, output, output);
        assert_eq!(wm.focused(), Some(focused));
        assert!(wm.is_fullscreen(focused));
        // Leaving fullscreen on each fullscreen window restores tiled focus.
        assert!(wm
            .apply_command_in(WmCommand::ToggleFullscreen(Some(focused)), output, output)
            .changed());
        let focused = wm.focused().expect("remaining fullscreen focus");
        assert!(wm
            .apply_command_in(WmCommand::ToggleFullscreen(Some(focused)), output, output)
            .changed());
        assert!(wm.focused().is_some());
        for key in [key(1), key(2), key(3)] {
            assert!(!wm.is_obscured_in(key, output, output));
            assert!(!wm.is_fullscreen(key));
        }
    }

    #[test]
    fn fullscreen_map_takeover_is_single_transaction_and_skips_empty_area() {
        let output = TileRect::new(0, 0, 320, 240);
        let empty = TileRect::new(0, 240, 320, 0);
        let mut wm = Wm::new();
        assert!(wm.map_window(key(1), 320, 240));
        assert_eq!(
            wm.apply_command_in(WmCommand::ToggleFullscreen(Some(key(1))), output, output),
            CommandOutcome::Changed
        );
        let version = wm.layout_version;
        assert!(wm.map_window(key(2), 320, 240));
        assert_eq!(wm.layout_version, version + 1);
        assert!(wm.is_fullscreen(key(2)));
        assert!(!wm.is_fullscreen(key(1)));
        assert_eq!(wm.focused(), Some(key(2)));
        // A new window with an exhausted usable area is not presentable and
        // must not steal fullscreen or focus from the existing fullscreen.
        let mut zero = Wm::new();
        assert!(zero.map_window_in(key(1), output, empty));
        assert!(zero
            .apply_command_in(WmCommand::ToggleFullscreen(Some(key(1))), output, empty)
            .changed());
        let version = zero.layout_version;
        assert!(zero.map_window_in(key(2), output, empty));
        assert_eq!(zero.layout_version, version + 1);
        assert!(zero.is_fullscreen(key(1)));
        assert!(!zero.is_fullscreen(key(2)));
        assert_ne!(zero.focused(), Some(key(2)));
    }

    #[test]
    fn usable_area_geometry_controls_map_and_focus_presentability() {
        let output = TileRect::new(0, 0, 320, 240);
        let mut zero = Wm::new();
        let empty = TileRect::new(0, 240, 320, 0);
        assert!(zero.map_window_in(key(1), output, empty));
        assert_eq!(zero.focused(), None);
        assert_eq!(
            zero.rect_for(key(1), output, empty),
            Some(TileRect::default())
        );
        assert!(zero.is_obscured_in(key(1), output, empty));
        assert!(!zero
            .apply_command_in(WmCommand::FocusNext, output, empty)
            .changed());
        assert!(!zero
            .apply_command_in(WmCommand::FocusWindow(key(1)), output, empty)
            .changed());
        // Fullscreen covers the full output even with exhausted usable area.
        assert!(zero
            .apply_command_in(WmCommand::ToggleFullscreen(Some(key(1))), output, empty)
            .changed());
        assert_eq!(zero.focused(), Some(key(1)));
        assert_eq!(zero.rect_for(key(1), output, empty), Some(output));
        assert!(zero
            .apply_command_in(WmCommand::ToggleFullscreen(Some(key(1))), output, empty)
            .changed());
        assert_eq!(zero.focused(), None);
        // Exhausted work area after gaps_out: tiles are empty and unfocusable.
        let narrow = TileRect::new(0, 0, 1, 10);
        let mut tiny = Wm::new();
        tiny.set_config(WmConfig {
            gaps_out: 5,
            ..WmConfig::default()
        });
        assert!(tiny.map_window_in(key(1), output, narrow));
        assert!(tiny.map_window_in(key(2), output, narrow));
        assert_eq!(tiny.focused(), None);
        assert!(tiny.is_obscured_in(key(1), output, narrow));
        assert!(tiny.is_obscured_in(key(2), output, narrow));
        assert!(!tiny
            .apply_command_in(WmCommand::FocusWindow(key(1)), output, narrow)
            .changed());
        assert!(!tiny
            .apply_command_in(WmCommand::FocusPrev, output, narrow)
            .changed());
        // Off-output/negative-area geometry is never focusable.
        let off = TileRect::new(400, 0, 10, 10);
        let mut outside = Wm::new();
        assert!(outside.map_window_in(key(9), output, off));
        assert_eq!(outside.focused(), None);
        assert!(outside.is_obscured_in(key(9), output, off));
    }

    fn assert_layout_matches_uncached_oracle(wm: &Wm, output: TileRect, area: TileRect) {
        for workspace in 0..WORKSPACE_COUNT {
            let expected = wm.compute_layout_in_output(workspace, output, area);
            assert_eq!(
                wm.layout_in_output(workspace, output, area),
                expected,
                "workspace {workspace} cached layout mismatch"
            );
            for (key, rect) in &expected {
                assert_eq!(wm.rect_for(*key, output, area), Some(*rect));
            }
        }
    }

    #[test]
    fn cached_layout_matches_uncached_oracle_and_invalidates_only_on_intent() {
        let mut wm = Wm::new();
        let output = TileRect::new(0, 0, 320, 240);
        let area = TileRect::new(0, 24, 320, 216);
        wm.map_window(key(1), 320, 240);
        wm.map_window(key(2), 320, 240);
        assert_layout_matches_uncached_oracle(&wm, output, area);
        let before = wm.layout_recomputes.get();
        assert_layout_matches_uncached_oracle(&wm, output, area);
        assert_eq!(
            wm.layout_recomputes.get(),
            before,
            "unchanged layout must not recompute"
        );
        let reuses = wm.layout_cache_reuses.get();
        let version = wm.layout_version;
        // Focus/workspace-only transitions do not change per-workspace geometry
        // and therefore do not invalidate the layout cache when evaluated with
        // the same configured output/usable geometry.
        assert!(wm
            .apply_command_in(WmCommand::FocusPrev, output, area)
            .changed());
        assert!(wm
            .apply_command_in(WmCommand::SwitchWorkspace(1), output, area)
            .changed());
        assert!(wm
            .apply_command_in(WmCommand::SwitchWorkspace(0), output, area)
            .changed());
        assert_eq!(wm.layout_version, version);
        assert_layout_matches_uncached_oracle(&wm, output, area);
        assert_eq!(wm.layout_recomputes.get(), before);
        assert!(wm.layout_cache_reuses.get() > reuses);

        // Each layout-intent mutation invalidates the cache and recomputes once
        // per geometry; the cached result equals the uncached scalar oracle.
        let check_change = |wm: &mut Wm, label: &str, changed: bool| {
            assert!(changed, "{label}: expected change");
            assert_layout_matches_uncached_oracle(wm, output, area);
            let prev_recomputes = wm.layout_recomputes.get();
            assert_layout_matches_uncached_oracle(wm, output, area);
            assert_eq!(
                wm.layout_recomputes.get(),
                prev_recomputes,
                "{label}: cached oracle must reuse one layout"
            );
        };
        let version = wm.layout_version;
        let changed = wm.toggle_floating(Some(key(2)));
        assert!(wm.layout_version > version, "toggle_floating version");
        check_change(&mut wm, "toggle_floating", changed);
        let version = wm.layout_version;
        let changed = wm.toggle_floating(Some(key(2)));
        assert!(wm.layout_version > version, "toggle_floating restore");
        check_change(&mut wm, "toggle_floating restore", changed);
        let version = wm.layout_version;
        let changed = wm.toggle_fullscreen(Some(key(1)));
        assert!(wm.layout_version > version, "toggle_fullscreen version");
        check_change(&mut wm, "toggle_fullscreen", changed);
        let version = wm.layout_version;
        let changed = wm.swap_prev();
        assert!(wm.layout_version > version, "swap version");
        check_change(&mut wm, "swap", changed);
        let version = wm.layout_version;
        let changed = wm.move_window_to_workspace(key(1), 3);
        assert!(wm.layout_version > version, "move version");
        check_change(&mut wm, "move workspace", changed);
        let version = wm.layout_version;
        let changed = wm.remove_window_in(key(2), output, area);
        assert!(wm.layout_version > version, "remove version");
        check_change(&mut wm, "remove_window_in", changed);
        let version = wm.layout_version;
        let changed = wm.map_window(key(9), 320, 240);
        assert!(wm.layout_version > version, "map version");
        check_change(&mut wm, "map", changed);

        // Geometry change invalidates without a layout-intent version bump.
        for (w, h, ax, ay, aw, ah) in [
            (640u32, 480u32, 0i32, 0i32, 640u32, 480u32),
            (500, 300, 0, 30, 500, 270),
            (640, 480, 10, 0, 630, 480),
            (320, 240, 0, 24, 320, 216),
        ] {
            let out = TileRect::new(0, 0, w, h);
            let ar = TileRect::new(ax, ay, aw, ah);
            let prev = wm.layout_recomputes.get();
            assert_layout_matches_uncached_oracle(&wm, out, ar);
            assert_eq!(wm.layout_recomputes.get(), prev + 1, "geometry recompute");
        }

        // Deterministic mixed transition sequence across workspaces/geometries.
        let geometries = [
            (TileRect::new(0, 0, 320, 240), TileRect::new(0, 0, 320, 240)),
            (
                TileRect::new(0, 0, 640, 480),
                TileRect::new(0, 24, 640, 456),
            ),
            (
                TileRect::new(0, 0, 500, 300),
                TileRect::new(20, 0, 480, 300),
            ),
        ];
        let mut seed = 0x9E37_79B9u64;
        for step in 0..400u32 {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            let pick = (seed >> 33) as u32 % 10;
            match pick {
                0 => {
                    let _ = wm.map_window(key(100 + u64::from(step % 64)), 320, 240);
                }
                1 => {
                    let _ = wm.remove_window(key(100 + u64::from((seed >> 45) as u32 % 70)));
                }
                2 => {
                    let _ = wm.toggle_floating(Some(key(1 + u64::from(step % 12))));
                }
                3 => {
                    let _ = wm.toggle_fullscreen(Some(key(1 + u64::from(step % 12))));
                }
                4 => {
                    let _ = wm.swap_prev();
                }
                5 => {
                    let _ = wm.swap_next();
                }
                6 => {
                    let _ = wm.focus_direction(Direction::Right, geometries[0].0, geometries[0].1);
                }
                7 => {
                    let _ = wm.move_window_to_workspace(
                        key(1 + u64::from(step % 10)),
                        (step % 10) as usize,
                    );
                }
                8 => {
                    let _ = wm.switch_workspace((step % WORKSPACE_COUNT as u32) as usize);
                }
                _ => {
                    let _ = wm.focus_window(key(1 + u64::from((seed >> 29) as u32 % 12)));
                }
            }
            let (out, ar) = geometries[(seed >> 27) as usize % geometries.len()];
            assert_layout_matches_uncached_oracle(&wm, out, ar);
        }
        // Cloned candidates carry a coherent cache that invalidates after a
        // layout-intent mutation in the clone only.
        let mut candidate = wm.clone();
        assert_layout_matches_uncached_oracle(&candidate, output, area);
        let _ = candidate.toggle_fullscreen(None);
        assert_layout_matches_uncached_oracle(&candidate, output, area);
        assert_layout_matches_uncached_oracle(&wm, output, area);
    }

    #[test]
    fn coalesced_candidate_inherits_live_consumed_keys() {
        let mut live = Wm::new();
        live.map_window(key(1), 320, 240);
        live.map_window(key(2), 320, 240);
        // A candidate snapshot carries the key that was held when it was made.
        assert!(live.consume_key(KEY_H));
        let mut candidate = live.clone();
        assert!(candidate.apply_command(WmCommand::SwapPrev).changed());
        // That key is released; a different bound key is now held.
        assert!(live.consumed_keys.remove(&KEY_H));
        assert!(live.consume_key(KEY_L));
        // Accepting the stale layout candidate must preserve live input state.
        candidate.consumed_keys = live.consumed_keys.clone();
        live = candidate;
        assert!(live.consumed_keys.contains(&KEY_L));
        assert!(!live.consumed_keys.contains(&KEY_H));
        assert!(live.consumed_keys.remove(&KEY_L));
        assert!(live.consumed_keys.is_empty());
    }

    fn special(name: &str) -> SpecialWorkspaceName {
        SpecialWorkspaceName::parse(name).expect("valid special name")
    }

    fn wm_area() -> (TileRect, TileRect) {
        let area = TileRect::new(0, 0, OUTPUT_WIDTH, OUTPUT_HEIGHT);
        (area, area)
    }

    #[test]
    fn special_workspace_toggle_visibility_move_and_layout_equality() {
        let (output, area) = wm_area();
        let mut wm = Wm::new();
        assert!(wm.map_window_in(key(1), output, area));
        assert!(wm.map_window_in(key(2), output, area));
        assert_eq!(wm.visible_windows(), vec![key(1), key(2)]);
        assert_eq!(wm.focused(), Some(key(2)));

        // Toggling an empty scratchpad keeps the underlying normal workspace
        // visible (dimmed) without losing its order/focus.
        assert!(wm
            .apply_command_in(
                WmCommand::ToggleSpecial(special("scratchpad")),
                output,
                area
            )
            .changed());
        assert_eq!(wm.active_special(), Some("scratchpad"));
        assert_eq!(wm.active_special_workspace(), Some(WORKSPACE_COUNT));
        assert_eq!(wm.effective_workspace(), WORKSPACE_COUNT);
        assert_eq!(wm.workspace_slots(), WORKSPACE_COUNT + 1);
        assert_eq!(wm.visible_windows(), vec![key(1), key(2)]);
        assert_eq!(
            wm.visible_with_dim(),
            vec![(key(1), SPECIAL_DIM_ALPHA), (key(2), SPECIAL_DIM_ALPHA)]
        );
        assert_eq!(wm.focused(), None);
        assert!(wm.is_visible(key(1)) && wm.workspace_is_visible(0));
        assert!(wm.workspace_is_visible(WORKSPACE_COUNT));
        assert!(wm.displayed_windows().is_empty());
        assert_eq!(wm.current, 0);

        // Toggling it off restores the normal scene and remembered focus.
        assert!(wm
            .apply_command_in(
                WmCommand::ToggleSpecial(special("scratchpad")),
                output,
                area
            )
            .changed());
        assert_eq!(wm.active_special(), None);
        assert_eq!(wm.effective_workspace(), 0);
        assert_eq!(wm.visible_windows(), vec![key(1), key(2)]);
        assert_eq!(wm.focused(), Some(key(2)));

        // Moving the focused window to a new special with follow=false hides
        // it, keeps normal focus, and retains its per-special layout.
        assert!(wm
            .apply_command_in(
                WmCommand::MoveToSpecial {
                    window: None,
                    target: special("scratchpad"),
                    follow: false,
                },
                output,
                area,
            )
            .changed());
        assert_eq!(wm.workspace_of(key(2)), Some(WORKSPACE_COUNT));
        assert_eq!(wm.visible_windows(), vec![key(1)]);
        assert_eq!(wm.focused(), Some(key(1)));
        assert_eq!(wm.active_special(), None);
        assert!(!wm.is_visible(key(2)));
        assert_eq!(
            wm.layout_in_output(WORKSPACE_COUNT, output, area),
            vec![(key(2), TileRect::new(0, 0, 320, 240))]
        );
        let normal_layout = wm.layout_in_output(0, output, area);
        assert_eq!(normal_layout, vec![(key(1), TileRect::new(0, 0, 320, 240))]);

        // Showing scratchpad composes the dimmed normal window below the
        // undimmed special window, with focus on the special window.
        assert!(wm
            .apply_command_in(
                WmCommand::ToggleSpecial(special("scratchpad")),
                output,
                area
            )
            .changed());
        assert_eq!(wm.visible_windows(), vec![key(1), key(2)]);
        assert_eq!(
            wm.visible_with_dim(),
            vec![(key(1), SPECIAL_DIM_ALPHA), (key(2), 0)]
        );
        assert_eq!(wm.focused(), Some(key(2)));
        assert!(wm.is_visible(key(2)) && wm.is_visible(key(1)));
        assert_eq!(wm.displayed_windows(), vec![key(2)]);
        assert_eq!(wm.layout_in_output(0, output, area), normal_layout);

        // Structural layout equality reflects active/membership changes.
        let shown = wm.clone();
        assert!(shown.layout_equal(&wm));
        let mut hidden = wm.clone();
        assert!(hidden
            .apply_command_in(
                WmCommand::ToggleSpecial(special("scratchpad")),
                output,
                area
            )
            .changed());
        assert!(!shown.layout_equal(&hidden));
        let mut renamed = shown.clone();
        assert!(renamed
            .apply_command_in(WmCommand::ToggleSpecial(special("qconsole")), output, area)
            .changed());
        assert!(!shown.layout_equal(&renamed));
        assert_eq!(renamed.specials.len(), 2);
        assert_eq!(renamed.special_workspace_slot("scratchpad"), Some(10));
        assert_eq!(renamed.special_workspace_slot("qconsole"), Some(11));
        assert_eq!(renamed.special_name_for(11), Some("qconsole"));
        assert_eq!(renamed.special_name_for(10), Some("scratchpad"));
        assert_eq!(renamed.special_name_for(1), None);

        // Switching directly between named specials is independent.
        assert!(renamed
            .apply_command_in(
                WmCommand::ToggleSpecial(special("scratchpad")),
                output,
                area
            )
            .changed());
        assert_eq!(renamed.active_special(), Some("scratchpad"));
        assert_eq!(renamed.visible_windows(), vec![key(1), key(2)]);
        assert_eq!(
            renamed.visible_with_dim(),
            vec![(key(1), SPECIAL_DIM_ALPHA), (key(2), 0)]
        );

        // Focus cycling/swap operate on the displayed special workspace.
        let mut two = Wm::new();
        assert!(two.map_window_in(key(1), output, area));
        assert!(two.map_window_in(key(2), output, area));
        assert!(two
            .apply_command_in(
                WmCommand::MoveToSpecial {
                    window: Some(key(1)),
                    target: special("scratchpad"),
                    follow: false,
                },
                output,
                area,
            )
            .changed());
        assert!(two
            .apply_command_in(
                WmCommand::MoveToSpecial {
                    window: None,
                    target: special("scratchpad"),
                    follow: false,
                },
                output,
                area,
            )
            .changed());
        assert!(two
            .apply_command_in(
                WmCommand::ToggleSpecial(special("scratchpad")),
                output,
                area
            )
            .changed());
        assert_eq!(two.visible_windows(), vec![key(1), key(2)]);
        assert_eq!(two.focused(), Some(key(2)));
        assert!(two.focus_prev());
        assert_eq!(two.focused(), Some(key(1)));
        assert!(two.swap_prev());
        assert_eq!(two.visible_windows(), vec![key(2), key(1)]);
        assert_eq!(two.focused(), Some(key(1)));
        assert_eq!(
            two.layout_in_output(WORKSPACE_COUNT, output, area),
            vec![
                (key(2), TileRect::new(0, 0, 160, 240)),
                (key(1), TileRect::new(160, 0, 160, 240)),
            ]
        );

        // Switching normal workspace clears the special overlay and does not
        // disturb special membership.
        assert!(two
            .apply_command_in(WmCommand::SwitchWorkspace(1), output, area)
            .changed());
        assert_eq!(two.current, 1);
        assert_eq!(two.active_special(), None);
        assert!(two.visible_windows().is_empty());
        assert!(two
            .apply_command_in(WmCommand::SwitchWorkspace(0), output, area)
            .changed());
        assert!(two.visible_windows().is_empty());
        assert!(two
            .apply_command_in(
                WmCommand::ToggleSpecial(special("scratchpad")),
                output,
                area
            )
            .changed());
        assert_eq!(two.visible_windows(), vec![key(2), key(1)]);
        assert_eq!(two.focused(), Some(key(1)));
    }

    #[test]
    fn special_workspace_qconsole_geometry_matches_pinned_rule() {
        let (output, area) = wm_area();
        let style = WmConfig {
            gaps_in: 5,
            gaps_out: 10,
            border_size: 2,
            active_border: 0x33ccff,
            inactive_border: 0x595959,
            ..WmConfig::default()
        };
        let mut wm = Wm::new();
        wm.set_config(style);
        assert!(wm
            .apply_command_in(WmCommand::ToggleSpecial(special("qconsole")), output, area)
            .changed());
        let qconsole = WORKSPACE_COUNT;
        assert_eq!(wm.workspace_border_size(qconsole), 0);
        assert!(wm.map_window_in(key(1), output, area));
        assert_eq!(
            wm.layout_in_output(qconsole, output, area),
            vec![(key(1), TileRect::new(40, 0, 240, 120))]
        );
        assert!(wm.map_window_in(key(2), output, area));
        assert_eq!(
            wm.layout_in_output(qconsole, output, area),
            vec![
                (key(1), TileRect::new(0, 0, 160, 120)),
                (key(2), TileRect::new(160, 0, 160, 120)),
            ]
        );
        // Scratchpad uses the global gaps/border, not the qconsole panel.
        let mut scratch = Wm::new();
        scratch.set_config(style);
        assert!(scratch
            .apply_command_in(
                WmCommand::ToggleSpecial(special("scratchpad")),
                output,
                area
            )
            .changed());
        assert!(scratch.map_window_in(key(1), output, area));
        assert_eq!(
            scratch.layout_in_output(WORKSPACE_COUNT, output, area),
            vec![(key(1), TileRect::new(12, 12, 296, 216))]
        );
        // Floating qconsole window keeps the bounded floating rect and no border.
        assert!(wm.toggle_floating(Some(key(2))));
        let rect = wm
            .rect_for(key(2), output, area)
            .expect("floating qconsole rect");
        assert_eq!(rect, TileRect::new(53, 40, 213, 160));
        // Floating scratchpad windows retain floating geometry across show/hide.
        let mut floating = Wm::new();
        floating.set_config(style);
        assert!(floating.map_window_in(key(1), output, area));
        assert!(floating.toggle_floating(Some(key(1))));
        assert!(floating.is_floating(key(1)));
        assert!(floating
            .apply_command_in(
                WmCommand::MoveToSpecial {
                    window: Some(key(1)),
                    target: special("scratchpad"),
                    follow: true,
                },
                output,
                area,
            )
            .changed());
        assert_eq!(floating.active_special(), Some("scratchpad"));
        assert!(floating.is_floating(key(1)));
        assert_eq!(
            floating.rect_for(key(1), output, area),
            Some(TileRect::new(53, 40, 213, 160))
        );
        assert!(floating
            .apply_command_in(
                WmCommand::ToggleSpecial(special("scratchpad")),
                output,
                area
            )
            .changed());
        assert_eq!(floating.active_special(), None);
        assert!(floating.is_floating(key(1)));
        assert_eq!(
            floating.rect_for(key(1), output, area),
            Some(TileRect::new(53, 40, 213, 160))
        );
    }

    #[test]
    fn special_workspace_names_bounds_cleanup_and_empty_auto_hide() {
        assert_eq!(SpecialWorkspaceName::parse(""), None);
        assert_eq!(SpecialWorkspaceName::parse("bad name"), None);
        assert_eq!(SpecialWorkspaceName::parse("special:x"), None);
        assert_eq!(SpecialWorkspaceName::parse("slash/name"), None);
        assert_eq!(
            SpecialWorkspaceName::parse(&"a".repeat(MAX_SPECIAL_NAME_BYTES + 1)),
            None
        );
        assert_eq!(special("scratchpad").as_str(), "scratchpad");
        assert_eq!(special("qconsole").as_str(), "qconsole");
        assert_eq!(special("a_b-C9").as_str(), "a_b-C9");

        let (output, area) = wm_area();
        let mut wm = Wm::new();
        assert!(wm.map_window_in(key(1), output, area));
        let mut names = Vec::new();
        for index in 0..MAX_SPECIAL_WORKSPACES {
            let name = format!("s{index}");
            names.push(name.clone());
            assert!(wm
                .apply_command_in(WmCommand::ToggleSpecial(special(&name)), output, area)
                .changed());
        }
        assert_eq!(wm.specials.len(), MAX_SPECIAL_WORKSPACES);
        assert_eq!(
            wm.workspace_slots(),
            WORKSPACE_COUNT + MAX_SPECIAL_WORKSPACES
        );
        // A ninth distinct special is bounded and changes nothing.
        assert_eq!(
            wm.apply_command_in(WmCommand::ToggleSpecial(special("overflow")), output, area),
            CommandOutcome::Unchanged
        );
        assert_eq!(
            wm.apply_command_in(
                WmCommand::MoveToSpecial {
                    window: Some(key(1)),
                    target: special("overflow"),
                    follow: false,
                },
                output,
                area,
            ),
            CommandOutcome::Unchanged
        );
        assert_eq!(wm.specials.len(), MAX_SPECIAL_WORKSPACES);
        assert_eq!(wm.workspace_of(key(1)), Some(0));
        // Existing names still toggle normally at the limit.
        let last = names.last().expect("last special name");
        assert_eq!(wm.active_special(), Some(last.as_str()));
        assert!(wm
            .apply_command_in(WmCommand::ToggleSpecial(special(last)), output, area)
            .changed());
        assert_eq!(wm.active_special(), None);
        assert!(wm
            .apply_command_in(WmCommand::ToggleSpecial(special(last)), output, area)
            .changed());
        assert_eq!(wm.active_special(), Some(last.as_str()));

        // Move into a fresh special, show it, then move the last window out
        // silently: the active special auto-hides and the normal scene returns.
        let mut wm = Wm::new();
        assert!(wm.map_window_in(key(1), output, area));
        assert!(wm.map_window_in(key(2), output, area));
        assert!(wm
            .apply_command_in(
                WmCommand::MoveToSpecial {
                    window: None,
                    target: special("scratchpad"),
                    follow: false,
                },
                output,
                area,
            )
            .changed());
        assert!(wm
            .apply_command_in(
                WmCommand::ToggleSpecial(special("scratchpad")),
                output,
                area
            )
            .changed());
        assert_eq!(wm.focused(), Some(key(2)));
        assert!(wm
            .apply_command_in(
                WmCommand::MoveToWorkspace {
                    window: Some(key(2)),
                    target: 1,
                    follow: false,
                },
                output,
                area,
            )
            .changed());
        assert_eq!(wm.active_special(), None);
        assert_eq!(wm.effective_workspace(), 0);
        assert_eq!(wm.visible_windows(), vec![key(1)]);
        assert_eq!(wm.workspace_of(key(2)), Some(1));
        assert_eq!(wm.specials.len(), 1);

        // Closing the only window in an active special also hides it.
        assert!(wm
            .apply_command_in(
                WmCommand::MoveToSpecial {
                    window: None,
                    target: special("qconsole"),
                    follow: true,
                },
                output,
                area,
            )
            .changed());
        assert_eq!(wm.active_special(), Some("qconsole"));
        assert_eq!(wm.focused(), Some(key(1)));
        assert!(wm.remove_window_in(key(1), output, area));
        assert_eq!(wm.active_special(), None);
        assert_eq!(wm.effective_workspace(), 0);
        assert!(wm.visible_windows().is_empty());
        assert_eq!(wm.focused(), None);
        assert_eq!(wm.workspace_of(key(1)), None);

        // No focused window: implicit special move is a no-op.
        let mut empty = Wm::new();
        assert_eq!(
            empty.apply_command_in(
                WmCommand::MoveToSpecial {
                    window: None,
                    target: special("scratchpad"),
                    follow: false,
                },
                output,
                area,
            ),
            CommandOutcome::Unchanged
        );
        assert!(empty.specials.is_empty());
    }

    #[test]
    fn resize_split_ratio_geometry_clamps_and_preserves_coverage() {
        let output = TileRect::new(0, 0, 320, 240);
        let mut wm = Wm::new();
        assert!(wm.map_window_in(key(1), output, output));
        assert_eq!(
            wm.apply_command_in(WmCommand::Resize { x: -80, y: 0 }, output, output),
            CommandOutcome::Unchanged
        );
        assert!(wm.map_window_in(key(2), output, output));
        assert_eq!(wm.focused(), Some(key(2)));
        assert_eq!(
            wm.layout_in_output(0, output, output),
            vec![
                (key(1), TileRect::new(0, 0, 160, 240)),
                (key(2), TileRect::new(160, 0, 160, 240)),
            ]
        );
        let before = wm.clone();
        let version = wm.layout_version;
        assert!(wm
            .apply_command_in(WmCommand::Resize { x: -80, y: 0 }, output, output)
            .changed());
        assert_eq!(wm.layout_version, version + 1);
        assert!(!wm.layout_equal(&before));
        assert_eq!(
            wm.layout_in_output(0, output, output),
            vec![
                (key(1), TileRect::new(0, 0, 80, 240)),
                (key(2), TileRect::new(80, 0, 240, 240)),
            ]
        );
        assert!(wm
            .apply_command_in(WmCommand::Resize { x: -80, y: 0 }, output, output)
            .changed());
        assert_eq!(
            wm.layout_in_output(0, output, output),
            vec![
                (key(1), TileRect::new(0, 0, 16, 240)),
                (key(2), TileRect::new(16, 0, 304, 240)),
            ]
        );
        assert_eq!(
            wm.apply_command_in(WmCommand::Resize { x: -80, y: 0 }, output, output),
            CommandOutcome::Unchanged
        );
        assert_eq!(
            wm.apply_command_in(WmCommand::Resize { x: 9999, y: 0 }, output, output),
            CommandOutcome::Unchanged
        );
        assert_eq!(
            wm.apply_command_in(WmCommand::Resize { x: 0, y: 0 }, output, output),
            CommandOutcome::Unchanged
        );
        let mut a = before.clone();
        let mut b = before.clone();
        for _ in 0..2 {
            a.apply_command_in(WmCommand::Resize { x: -80, y: 0 }, output, output);
            b.apply_command_in(WmCommand::Resize { x: -80, y: 0 }, output, output);
        }
        assert!(a.layout_equal(&b));
        assert_eq!(
            a.layout_in_output(0, output, output),
            b.layout_in_output(0, output, output)
        );
        assert!(wm
            .apply_command_in(WmCommand::Resize { x: 300, y: 0 }, output, output)
            .changed());
        assert_eq!(
            wm.layout_in_output(0, output, output),
            vec![
                (key(1), TileRect::new(0, 0, 304, 240)),
                (key(2), TileRect::new(304, 0, 16, 240)),
            ]
        );
        assert_eq!(
            wm.apply_command_in(WmCommand::Resize { x: 300, y: 0 }, output, output),
            CommandOutcome::Unchanged
        );
        let mut vertical = Wm::new();
        assert!(vertical.map_window_in(key(1), output, output));
        assert!(vertical.map_window_in(key(2), output, output));
        assert!(vertical
            .apply_command_in(WmCommand::ToggleSplit, output, output)
            .changed());
        assert_eq!(
            vertical.layout_in_output(0, output, output),
            vec![
                (key(1), TileRect::new(0, 0, 320, 120)),
                (key(2), TileRect::new(0, 120, 320, 120)),
            ]
        );
        assert!(vertical
            .apply_command_in(WmCommand::Resize { x: 0, y: 60 }, output, output)
            .changed());
        assert_eq!(
            vertical.layout_in_output(0, output, output),
            vec![
                (key(1), TileRect::new(0, 0, 320, 180)),
                (key(2), TileRect::new(0, 180, 320, 60)),
            ]
        );
        assert_eq!(
            vertical.apply_command_in(WmCommand::Resize { x: 10, y: 0 }, output, output),
            CommandOutcome::Unchanged
        );
        assert_eq!(
            vertical.apply_command_in(WmCommand::Resize { x: 0, y: 300 }, output, output),
            CommandOutcome::Changed
        );
        assert_eq!(
            vertical.layout_in_output(0, output, output),
            vec![
                (key(1), TileRect::new(0, 0, 320, 228)),
                (key(2), TileRect::new(0, 228, 320, 12)),
            ]
        );
    }

    #[test]
    fn resize_pinned_style_nested_special_and_ineligible_windows() {
        let output = TileRect::new(0, 0, 320, 240);
        let pinned = WmConfig {
            gaps_in: 5,
            gaps_out: 10,
            border_size: 2,
            active_border: 0x33ccff,
            inactive_border: 0x595959,
            ..WmConfig::default()
        };
        let mut wm = Wm::new();
        wm.set_config(pinned);
        assert!(wm.map_window_in(key(1), output, output));
        assert!(wm.map_window_in(key(2), output, output));
        assert_eq!(
            wm.layout_in_output(0, output, output),
            vec![
                (key(1), TileRect::new(12, 12, 141, 216)),
                (key(2), TileRect::new(167, 12, 141, 216)),
            ]
        );
        assert!(wm
            .apply_command_in(WmCommand::Resize { x: -100, y: 0 }, output, output)
            .changed());
        let resized = wm.layout_in_output(0, output, output);
        assert_eq!(
            resized,
            vec![
                (key(1), TileRect::new(12, 12, 41, 216)),
                (key(2), TileRect::new(67, 12, 241, 216)),
            ]
        );
        assert!(wm
            .apply_command_in(WmCommand::Resize { x: 100, y: 0 }, output, output)
            .changed());
        assert_eq!(
            wm.layout_in_output(0, output, output),
            vec![
                (key(1), TileRect::new(12, 12, 141, 216)),
                (key(2), TileRect::new(167, 12, 141, 216)),
            ]
        );
        assert!(wm.apply_command(WmCommand::ToggleFloat(None)).changed());
        assert_eq!(
            wm.apply_command_in(WmCommand::Resize { x: -100, y: 0 }, output, output),
            CommandOutcome::Unchanged
        );
        assert!(wm.apply_command(WmCommand::ToggleFloat(None)).changed());
        assert!(wm
            .apply_command(WmCommand::ToggleFullscreen(None))
            .changed());
        assert_eq!(
            wm.apply_command_in(WmCommand::Resize { x: -100, y: 0 }, output, output),
            CommandOutcome::Unchanged
        );
        assert!(wm
            .apply_command(WmCommand::ToggleFullscreen(None))
            .changed());
        let mut nested = Wm::new();
        for i in 1..=3 {
            assert!(nested.map_window_in(key(i), output, output));
        }
        assert_eq!(nested.focused(), Some(key(3)));
        assert!(nested
            .apply_command_in(WmCommand::Resize { x: -80, y: 0 }, output, output)
            .changed());
        assert_eq!(
            nested.layout_in_output(0, output, output),
            vec![
                (key(1), TileRect::new(0, 0, 80, 240)),
                (key(2), TileRect::new(80, 0, 240, 120)),
                (key(3), TileRect::new(80, 120, 240, 120)),
            ]
        );
        assert!(nested
            .apply_command_in(WmCommand::Resize { x: 0, y: -60 }, output, output)
            .changed());
        assert_eq!(
            nested.layout_in_output(0, output, output),
            vec![
                (key(1), TileRect::new(0, 0, 80, 240)),
                (key(2), TileRect::new(80, 0, 240, 60)),
                (key(3), TileRect::new(80, 60, 240, 180)),
            ]
        );
        let mut special_wm = Wm::new();
        for i in 1..=3 {
            assert!(special_wm.map_window_in(key(i), output, output));
        }
        assert!(special_wm
            .apply_command_in(
                WmCommand::MoveToSpecial {
                    window: Some(key(2)),
                    target: special("scratchpad"),
                    follow: false,
                },
                output,
                output,
            )
            .changed());
        assert!(special_wm
            .apply_command_in(
                WmCommand::MoveToSpecial {
                    window: Some(key(1)),
                    target: special("scratchpad"),
                    follow: true,
                },
                output,
                output,
            )
            .changed());
        assert_eq!(special_wm.active_special(), Some("scratchpad"));
        assert_eq!(special_wm.focused(), Some(key(1)));
        assert!(special_wm
            .apply_command_in(WmCommand::Resize { x: -80, y: 0 }, output, output)
            .changed());
        let resized_special = special_wm.layout_in_output(WORKSPACE_COUNT, output, output);
        assert_eq!(
            resized_special,
            vec![
                (key(2), TileRect::new(0, 0, 80, 240)),
                (key(1), TileRect::new(80, 0, 240, 240)),
            ]
        );
        assert_eq!(
            special_wm.layout_in_output(0, output, output),
            vec![(key(3), TileRect::new(0, 0, 320, 240))]
        );
        assert!(special_wm
            .apply_command_in(
                WmCommand::ToggleSpecial(special("scratchpad")),
                output,
                output
            )
            .changed());
        assert!(special_wm
            .apply_command_in(
                WmCommand::ToggleSpecial(special("scratchpad")),
                output,
                output
            )
            .changed());
        assert_eq!(
            special_wm.layout_in_output(WORKSPACE_COUNT, output, output),
            resized_special
        );
    }

    #[test]
    fn explicit_resize_window_targets_only_focused_tiled_window() {
        let output = TileRect::new(0, 0, 320, 240);
        let mut wm = Wm::new();
        assert!(wm.map_window_in(key(1), output, output));
        assert!(wm.map_window_in(key(2), output, output));
        assert_eq!(wm.focused(), Some(key(2)));
        assert_eq!(
            wm.layout_in_output(0, output, output),
            vec![
                (key(1), TileRect::new(0, 0, 160, 240)),
                (key(2), TileRect::new(160, 0, 160, 240)),
            ]
        );
        let baseline = wm.clone();
        assert!(!wm
            .apply_command_in(
                WmCommand::ResizeWindow {
                    window: key(1),
                    x: -80,
                    y: 0,
                },
                output,
                output,
            )
            .changed());
        assert!(wm.layout_equal(&baseline));
        assert!(!wm
            .apply_command_in(
                WmCommand::ResizeWindow {
                    window: key(2),
                    x: 0,
                    y: 0,
                },
                output,
                output,
            )
            .changed());
        assert!(!wm
            .apply_command_in(
                WmCommand::ResizeWindow {
                    window: key(2),
                    x: 1025,
                    y: 0,
                },
                output,
                output,
            )
            .changed());
        assert!(wm
            .apply_command_in(
                WmCommand::ResizeWindow {
                    window: key(2),
                    x: -80,
                    y: 0,
                },
                output,
                output,
            )
            .changed());
        assert_eq!(
            wm.layout_in_output(0, output, output),
            vec![
                (key(1), TileRect::new(0, 0, 80, 240)),
                (key(2), TileRect::new(80, 0, 240, 240)),
            ]
        );
        assert_eq!(wm.focused(), Some(key(2)));
        assert!(!wm
            .apply_command_in(
                WmCommand::ResizeWindow {
                    window: key(999),
                    x: 10,
                    y: 0
                },
                output,
                output
            )
            .changed());
    }

    #[test]
    fn resize_repeated_bounded_deltas_preserve_full_coverage_and_determinism() {
        let output = TileRect::new(0, 0, 320, 240);
        let mut base = Wm::new();
        assert!(base.map_window_in(key(1), output, output));
        assert!(base.map_window_in(key(2), output, output));
        assert!(base.map_window_in(key(3), output, output));
        assert_eq!(base.focused(), Some(key(3)));
        let mut a = base.clone();
        let mut b = base.clone();
        let deltas = [
            (1024, 0),
            (-1024, 0),
            (-300, 0),
            (25, 0),
            (-25, 0),
            (0, 1024),
            (0, -1024),
            (0, 300),
            (0, -300),
        ];
        for step in 0..72 {
            let (x, y) = deltas[step % deltas.len()];
            let command = WmCommand::Resize { x, y };
            let outcome_a = a.apply_command_in(command.clone(), output, output);
            let outcome_b = b.apply_command_in(command, output, output);
            assert_eq!(outcome_a, outcome_b);
            assert!(a.layout_equal(&b));
            assert_eq!(a.focused(), Some(key(3)));
            let layout = a.layout_in_output(0, output, output);
            assert_eq!(layout.len(), 3);
            let mut area = 0u64;
            for (index, (_, rect)) in layout.iter().enumerate() {
                assert!(!rect.is_empty(), "empty tile at step {step}: {rect:?}");
                assert!(rect.x >= 0 && rect.y >= 0);
                assert!(rect.x + rect.width as i32 <= output.width as i32);
                assert!(rect.y + rect.height as i32 <= output.height as i32);
                area += u64::from(rect.width) * u64::from(rect.height);
                for (_, other) in &layout[index + 1..] {
                    let x_overlap = rect.x < other.x + other.width as i32
                        && other.x < rect.x + rect.width as i32;
                    let y_overlap = rect.y < other.y + other.height as i32
                        && other.y < rect.y + rect.height as i32;
                    assert!(!(x_overlap && y_overlap), "overlap at step {step}");
                }
            }
            assert_eq!(area, u64::from(output.width) * u64::from(output.height));
        }
    }

    #[test]
    fn window_tag_commands_add_remove_idempotently_and_enforce_bounds() {
        let output = TileRect::new(0, 0, 320, 240);
        let mut wm = Wm::new();
        assert!(wm.map_window_in(key(1), output, output));
        let layout = wm.layout_in_output(0, output, output);
        let tag = |add: bool, name: &str| WmCommand::TagWindow {
            window: Some(key(1)),
            add,
            tag: name.to_string(),
        };
        assert!(wm
            .apply_command(tag(true, "omarchy-minimized-from-1"))
            .changed());
        assert_eq!(
            wm.window_tags(key(1)),
            &["omarchy-minimized-from-1".to_string()]
        );
        assert_eq!(wm.layout_in_output(0, output, output), layout);
        assert_eq!(wm.focused(), Some(key(1)));
        assert!(!wm
            .apply_command(tag(true, "omarchy-minimized-from-1"))
            .changed());
        assert!(!wm.apply_command(tag(false, "absent")).changed());
        assert!(wm
            .apply_command(tag(true, "omarchy-minimized-from-2"))
            .changed());
        assert!(wm
            .apply_command(tag(false, "omarchy-minimized-from-1"))
            .changed());
        assert_eq!(
            wm.window_tags(key(1)),
            &["omarchy-minimized-from-2".to_string()]
        );
        assert!(wm
            .apply_command(tag(false, "omarchy-minimized-from-2"))
            .changed());
        for index in 0..MAX_WINDOW_TAGS {
            let name = format!("tag-{index}");
            assert!(wm.apply_command(tag(true, &name)).changed());
        }
        assert_eq!(wm.window_tags(key(1)).len(), MAX_WINDOW_TAGS);
        assert_eq!(
            wm.validate_window_tag(key(1), true, "tag-overflow"),
            Err("window tag limit")
        );
        assert!(!wm.apply_command(tag(true, "tag-overflow")).changed());
        assert_eq!(
            wm.validate_window_tag(key(1), true, "bad tag"),
            Err("invalid tag")
        );
        assert_eq!(
            wm.validate_window_tag(key(1), true, &"a".repeat(MAX_TAG_BYTES + 1)),
            Err("invalid tag")
        );
        assert_eq!(
            wm.validate_window_tag(key(999), true, "ok"),
            Err("unknown window")
        );
        let mut bytes = Wm::new();
        assert!(bytes.map_window_in(key(2), output, output));
        let wide = "a".repeat(MAX_TAG_BYTES - 1);
        for tag in [format!("b{wide}"), format!("c{wide}"), format!("d{wide}")] {
            assert!(bytes
                .apply_command(WmCommand::TagWindow {
                    window: Some(key(2)),
                    add: true,
                    tag,
                })
                .changed());
        }
        assert_eq!(
            bytes.validate_window_tag(key(2), true, &format!("e{wide}")),
            Err("window tag limit")
        );
    }

    #[test]
    fn wm_groups_toggle_cycle_active_move_and_collapse() {
        let output = TileRect::new(0, 0, 320, 240);
        let mut wm = Wm::new();
        assert!(wm.map_window_in(key(1), output, output));
        assert!(wm.map_window_in(key(2), output, output));
        assert_eq!(wm.focused(), Some(key(2)));
        assert!(wm.apply_command(WmCommand::GroupToggle).changed());
        assert!(!wm.apply_command(WmCommand::GroupNext).changed());
        assert!(!wm.apply_command(WmCommand::GroupPrev).changed());
        assert!(!wm.apply_command(WmCommand::GroupActive(1)).changed());
        // Map joins the active group (pinned Omarchy grouping behavior).
        assert!(wm.map_window_in(key(3), output, output));
        assert_eq!(wm.focused(), Some(key(3)));
        let ws = &wm.workspaces[0];
        assert_eq!(
            ws.groups,
            vec![WindowGroup {
                members: vec![key(2), key(3)],
                active: key(3),
            }]
        );
        assert_eq!(wm.visible_windows(), vec![key(1), key(3)]);
        assert_eq!(wm.displayed_windows(), vec![key(1), key(3)]);
        assert!(wm.is_group_hidden(key(2)));
        let hidden_rect = wm.rect_for(key(2), output, output).unwrap();
        assert!(hidden_rect.is_empty());
        let cell = wm.rect_for(key(3), output, output).unwrap();
        assert!(!cell.is_empty());
        // Cycle within the group keeps the cell geometry and toggles visibility.
        assert!(wm.apply_command(WmCommand::GroupNext).changed());
        assert_eq!(wm.focused(), Some(key(2)));
        assert_eq!(wm.rect_for(key(2), output, output), Some(cell));
        assert!(wm.rect_for(key(3), output, output).unwrap().is_empty());
        assert_eq!(wm.visible_windows(), vec![key(1), key(2)]);
        assert!(wm.apply_command(WmCommand::GroupPrev).changed());
        assert_eq!(wm.focused(), Some(key(3)));
        assert_eq!(wm.rect_for(key(3), output, output), Some(cell));
        assert!(wm.apply_command(WmCommand::GroupNext).changed());
        assert!(wm.apply_command(WmCommand::GroupNext).changed());
        assert_eq!(wm.focused(), Some(key(3)));
        assert!(wm.apply_command(WmCommand::GroupActive(0)).changed());
        assert_eq!(wm.focused(), Some(key(2)));
        assert!(!wm.apply_command(WmCommand::GroupActive(0)).changed());
        assert!(!wm.apply_command(WmCommand::GroupActive(9)).changed());
        assert!(!wm
            .apply_command(WmCommand::GroupActive(MAX_GROUP_MEMBERS + 3))
            .changed());
        // Focus of a hidden member activates it first.
        assert!(wm.apply_command(WmCommand::FocusWindow(key(3))).changed());
        assert_eq!(wm.focused(), Some(key(3)));
        assert_eq!(wm.visible_windows(), vec![key(1), key(3)]);
        // Moving the active member out collapses the one-member remainder.
        assert!(wm.apply_command(WmCommand::GroupMoveOut).changed());
        assert_eq!(wm.focused(), Some(key(3)));
        assert_eq!(wm.workspaces[0].groups.len(), 0);
        assert!(!wm.is_group_hidden(key(2)));
        assert!(wm.is_visible(key(2)) && wm.is_visible(key(3)));
        let layout = wm.layout_in_output(0, output, output);
        assert_eq!(layout.len(), 3);
        assert!(layout.iter().all(|(_, rect)| !rect.is_empty()));
        // Disassemble restores independent tiled cells and determinism.
        let saved = wm.clone();
        assert!(wm.apply_command(WmCommand::GroupToggle).changed());
        assert!(wm.apply_command(WmCommand::GroupToggle).changed());
        assert!(wm.layout_equal(&saved));
        // Invalid targets are bounded no-ops.
        assert!(!wm.apply_command(WmCommand::GroupMoveOut).changed());
        let floating = wm.clone();
        let mut floating = floating;
        assert!(floating
            .apply_command(WmCommand::ToggleFloat(Some(key(3))))
            .changed());
        assert!(!floating.apply_command(WmCommand::GroupToggle).changed());
        assert!(!floating
            .apply_command(WmCommand::MoveIntoGroup(Direction::Left))
            .changed());
    }

    #[test]
    fn wm_groups_move_into_group_direction_close_and_bounds() {
        let output = TileRect::new(0, 0, 320, 240);
        let mut wm = Wm::new();
        assert!(wm.map_window_in(key(1), output, output));
        assert!(wm.map_window_in(key(2), output, output));
        assert_eq!(wm.focused(), Some(key(2)));
        // Create a target group around the right window.
        assert!(wm.apply_command(WmCommand::GroupToggle).changed());
        assert!(wm.apply_command(WmCommand::FocusWindow(key(1))).changed());
        assert!(wm
            .apply_command(WmCommand::MoveIntoGroup(Direction::Right))
            .changed());
        assert_eq!(wm.focused(), Some(key(1)));
        assert!(wm.is_group_hidden(key(2)));
        assert_eq!(wm.visible_windows(), vec![key(1)]);
        let cell = wm.rect_for(key(1), output, output).unwrap();
        assert!(wm.rect_for(key(2), output, output).unwrap().is_empty());
        // Closing the active member selects the remaining member and collapses.
        assert!(wm.remove_window_in(key(1), output, output));
        assert_eq!(wm.focused(), Some(key(2)));
        assert_eq!(wm.workspaces[0].groups.len(), 0);
        assert_eq!(wm.rect_for(key(2), output, output), Some(cell));
        // Move into an ungrouped neighbor creates a group; closing inactive member collapses.
        assert!(wm.map_window_in(key(3), output, output));
        assert!(wm.apply_command(WmCommand::FocusWindow(key(2))).changed());
        assert!(wm
            .apply_command(WmCommand::MoveIntoGroup(Direction::Right))
            .changed());
        assert_eq!(wm.focused(), Some(key(2)));
        assert!(wm.is_group_hidden(key(3)));
        assert!(wm.remove_window_in(key(3), output, output));
        assert_eq!(wm.workspaces[0].groups.len(), 0);
        assert!(wm.is_visible(key(2)));
        // Group bounds: explicit groups per workspace and members per group.
        let mut bounded = Wm::new();
        for i in 1..=(MAX_GROUP_MEMBERS as u64 + 2) {
            assert!(bounded.map_window_in(key(i), output, output));
        }
        assert!(bounded.apply_command(WmCommand::GroupToggle).changed());
        // Focus each ungrouped window and create a group until the workspace bound.
        for i in 1..=(MAX_GROUPS_PER_WORKSPACE as u64 + 2) {
            if !bounded.contains(key(i)) {
                break;
            }
            let _ = bounded.apply_command(WmCommand::FocusWindow(key(i)));
            if !bounded.is_group_hidden(key(i)) {
                let _ = bounded.apply_command(WmCommand::GroupToggle);
            }
            assert!(bounded.workspaces[0].groups.len() <= MAX_GROUPS_PER_WORKSPACE);
        }
        let mut members = Wm::new();
        for i in 1..=(MAX_GROUP_MEMBERS as u64 + 1) {
            assert!(members.map_window_in(key(i), output, output));
        }
        let mut target = Wm::new();
        assert!(target.map_window_in(key(1), output, output));
        assert!(target.apply_command(WmCommand::GroupToggle).changed());
        for i in 2..=(MAX_GROUP_MEMBERS as u64 + 1) {
            assert!(target.map_window_in(key(i), output, output));
        }
        assert_eq!(target.workspaces[0].groups.len(), 1);
        assert_eq!(
            target.workspaces[0].groups[0].members.len(),
            MAX_GROUP_MEMBERS
        );
        // Overflowing tiled map remains independent/visible (not hidden).
        assert!(!target.is_group_hidden(key(MAX_GROUP_MEMBERS as u64 + 1)));
        assert_eq!(target.focused(), Some(key(MAX_GROUP_MEMBERS as u64 + 1)));
    }

    #[test]
    fn wm_groups_float_workspace_special_recovery_and_layout_equality() {
        let output = TileRect::new(0, 0, 320, 240);
        let mut wm = Wm::new();
        assert!(wm.map_window_in(key(1), output, output));
        assert!(wm.map_window_in(key(2), output, output));
        assert!(wm.apply_command(WmCommand::GroupToggle).changed());
        assert!(wm.map_window_in(key(3), output, output));
        assert_eq!(wm.workspaces[0].groups[0].members.len(), 2);
        // Floating one member detaches it and collapses a one-member remainder.
        assert!(wm
            .apply_command(WmCommand::ToggleFloat(Some(key(3))))
            .changed());
        assert_eq!(wm.workspaces[0].groups.len(), 0);
        assert!(wm.is_visible(key(2)) && wm.is_visible(key(3)) && wm.is_visible(key(1)));
        assert!(wm.is_floating(key(3)));
        // Moving a grouped window to another workspace detaches it there.
        assert!(wm
            .apply_command(WmCommand::ToggleFloat(Some(key(3))))
            .changed());
        assert!(wm.apply_command(WmCommand::FocusWindow(key(2))).changed());
        assert!(wm.apply_command(WmCommand::GroupToggle).changed());
        assert!(wm.map_window_in(key(4), output, output));
        assert_eq!(wm.workspaces[0].groups[0].members.len(), 2);
        assert!(wm
            .apply_command(WmCommand::MoveToWorkspace {
                window: Some(key(4)),
                target: 1,
                follow: false,
            })
            .changed());
        assert_eq!(wm.workspaces[0].groups.len(), 0);
        assert_eq!(wm.workspace_of(key(4)), Some(1));
        assert!(!wm.is_group_hidden(key(2)));
        assert!(wm.apply_command(WmCommand::FocusWindow(key(4))).changed());
        assert!(wm.apply_command(WmCommand::GroupToggle).changed());
        assert!(wm.map_window_in(key(5), output, output));
        assert_eq!(wm.workspaces[1].groups[0].members.len(), 2);
        // Special-workspace groups preserve membership while hidden.
        let showing = special("scratchpad");
        assert!(wm
            .apply_command_in(
                WmCommand::MoveToSpecial {
                    window: Some(key(5)),
                    target: showing,
                    follow: true,
                },
                output,
                output
            )
            .changed());
        assert_eq!(wm.workspace_of(key(5)), Some(WORKSPACE_COUNT));
        assert!(wm.apply_command(WmCommand::GroupToggle).changed());
        assert!(wm.map_window_in(key(6), output, output));
        assert_eq!(wm.workspaces[WORKSPACE_COUNT].groups[0].members.len(), 2);
        assert!(wm.is_group_hidden(key(5)));
        assert_eq!(wm.visible_windows(), vec![key(4), key(6)]);
        assert!(wm
            .apply_command_in(WmCommand::ToggleSpecial(showing), output, output)
            .changed());
        assert!(!wm.is_visible(key(6)));
        // Clone/recovery retains group membership, active member and exact layout.
        let recovered = wm.clone();
        let mut recovered = recovered;
        assert!(recovered.layout_equal(&wm));
        assert!(recovered
            .apply_command_in(WmCommand::ToggleSpecial(showing), output, output)
            .changed());
        assert_eq!(recovered.focused(), Some(key(6)));
        assert!(recovered.is_visible(key(6)));
        assert!(recovered.is_group_hidden(key(5)));
        assert!(recovered.apply_command(WmCommand::GroupNext).changed());
        assert_eq!(recovered.focused(), Some(key(5)));
        assert_eq!(recovered.visible_windows(), vec![key(4), key(5)]);
    }

    #[test]
    fn pinned_float_visibility_geometry_zorder_and_recovery() {
        let output = TileRect::new(0, 0, 320, 240);
        let mut wm = Wm::new();
        assert!(wm.map_window_in(key(1), output, output));
        assert!(wm.map_window_in(key(2), output, output));
        // Pin requires a floating, non-fullscreen window.
        assert!(!wm
            .apply_command(WmCommand::PinWindow {
                window: Some(key(1)),
                pinned: None,
            })
            .changed());
        assert!(!wm.is_pinned(key(1)));
        assert!(wm
            .apply_command(WmCommand::ToggleFloat(Some(key(1))))
            .changed());
        assert!(wm
            .apply_command(WmCommand::PinWindow {
                window: Some(key(1)),
                pinned: None,
            })
            .changed());
        assert!(wm.is_pinned(key(1)));
        assert!(!wm
            .apply_command(WmCommand::PinWindow {
                window: Some(key(1)),
                pinned: Some(true),
            })
            .changed());
        assert!(wm
            .apply_command(WmCommand::PinWindow {
                window: Some(key(1)),
                pinned: Some(false),
            })
            .changed());
        assert!(!wm.is_pinned(key(1)));
        assert!(wm
            .apply_command(WmCommand::PinWindow {
                window: Some(key(1)),
                pinned: Some(true),
            })
            .changed());

        // Absolute floating size clamps to the usable area and centers within it.
        assert!(wm
            .apply_command(WmCommand::SetFloatSize {
                window: Some(key(1)),
                width: 200,
                height: 120,
            })
            .changed());
        assert!(wm
            .apply_command(WmCommand::CenterFloat(Some(key(1))))
            .changed());
        assert_eq!(
            wm.rect_for(key(1), output, output),
            Some(TileRect::new(60, 60, 200, 120))
        );
        assert!(wm
            .apply_command(WmCommand::SetFloatPosition {
                window: Some(key(1)),
                x: 300,
                y: 300,
            })
            .changed());
        assert_eq!(
            wm.rect_for(key(1), output, output),
            Some(TileRect::new(120, 120, 200, 120))
        );
        assert!(wm
            .apply_command(WmCommand::SetFloatSize {
                window: Some(key(1)),
                width: 1300,
                height: 900,
            })
            .changed());
        assert_eq!(
            wm.rect_for(key(1), output, output),
            Some(TileRect::new(0, 0, 320, 240))
        );
        assert!(wm
            .apply_command(WmCommand::SetFloatSize {
                window: Some(key(1)),
                width: 200,
                height: 120,
            })
            .changed());
        assert!(wm
            .apply_command(WmCommand::CenterFloat(Some(key(1))))
            .changed());
        assert_eq!(
            wm.rect_for(key(1), output, output),
            Some(TileRect::new(60, 60, 200, 120))
        );
        assert!(!wm
            .apply_command(WmCommand::SetFloatSize {
                window: Some(key(1)),
                width: 0,
                height: 10,
            })
            .changed());
        assert!(!wm
            .apply_command(WmCommand::SetFloatSize {
                window: Some(key(1)),
                width: MAX_FLOAT_DIMENSION + 1,
                height: 10,
            })
            .changed());
        assert!(!wm
            .apply_command(WmCommand::SetFloatPosition {
                window: Some(key(1)),
                x: MAX_FLOAT_COORD + 1,
                y: 0,
            })
            .changed());
        assert!(!wm
            .apply_command(WmCommand::SetFloatSize {
                window: Some(key(2)),
                width: 100,
                height: 100,
            })
            .changed());
        assert!(!wm
            .apply_command(WmCommand::CenterFloat(Some(key(2))))
            .changed());
        assert!(!wm
            .apply_command(WmCommand::AlterZorder {
                window: Some(key(2)),
                top: true,
            })
            .changed());

        // Pinned stays visible across workspaces and above tiled/floating/fullscreen.
        assert!(wm.map_window_in(key(3), output, output));
        assert!(wm.map_window_in(key(4), output, output));
        assert!(wm
            .apply_command(WmCommand::ToggleFloat(Some(key(3))))
            .changed());
        assert!(wm
            .apply_command(WmCommand::ToggleFloat(Some(key(4))))
            .changed());
        let stacked = wm.stacked_windows(0);
        assert_eq!(stacked.last().copied(), Some(key(1)));
        assert!(wm
            .apply_command(WmCommand::AlterZorder {
                window: Some(key(3)),
                top: true,
            })
            .changed());
        let after_top = wm.stacked_windows(0);
        assert_eq!(after_top.last().copied(), Some(key(1)));
        assert!(
            after_top.iter().position(|k| *k == key(4))
                < after_top.iter().position(|k| *k == key(3))
        );
        assert!(
            after_top.iter().position(|k| *k == key(4))
                < after_top.iter().position(|k| *k == key(3))
        );
        assert!(wm
            .apply_command(WmCommand::AlterZorder {
                window: Some(key(3)),
                top: false,
            })
            .changed());
        let after_bottom = wm.stacked_windows(0);
        assert_eq!(after_bottom.last().copied(), Some(key(1)));
        let pos3 = after_bottom.iter().position(|k| *k == key(3)).unwrap();
        let pos4 = after_bottom.iter().position(|k| *k == key(4)).unwrap();
        assert!(
            pos3 < pos4,
            "alter_zorder bottom must lower floating window"
        );
        assert_eq!(wm.focused(), Some(key(4)));
        assert!(wm.apply_command(WmCommand::SwitchWorkspace(1)).changed());
        assert!(wm.visible_windows().contains(&key(1)));
        assert!(!wm.is_visible(key(2)) && !wm.is_visible(key(3)));
        assert!(wm.is_visible(key(1)));
        assert_eq!(wm.displayed_windows(), vec![key(1)]);
        // Special overlay dims regular layers but not the pinned window.
        assert!(wm
            .apply_command_in(
                WmCommand::ToggleSpecial(special("scratchpad")),
                output,
                output
            )
            .changed());
        let dims = wm.visible_with_dim();
        assert_eq!(dims.last().copied(), Some((key(1), 0)));
        assert!(!dims.iter().any(|(k, dim)| *k == key(1) && *dim != 0));
        assert!(wm
            .apply_command_in(
                WmCommand::ToggleSpecial(special("scratchpad")),
                output,
                output
            )
            .changed());

        // Clone/recovery preserves pin, geometry, stacking and visibility.
        let recovered = wm.clone();
        assert!(recovered.layout_equal(&wm));
        assert!(recovered.is_pinned(key(1)));
        assert_eq!(
            recovered.rect_for(key(1), output, output),
            wm.rect_for(key(1), output, output)
        );
        assert_eq!(recovered.visible_windows(), wm.visible_windows());

        // Returning to tiled clears pinned and hidden-workspace visibility.
        assert!(wm.apply_command(WmCommand::FocusWindow(key(1))).changed());
        assert!(wm
            .apply_command(WmCommand::ToggleFloat(Some(key(1))))
            .changed());
        assert!(!wm.is_pinned(key(1)));
        assert!(!wm.is_floating(key(1)));
        assert!(wm.apply_command(WmCommand::SwitchWorkspace(1)).changed());
        assert!(!wm.is_visible(key(1)));
    }

    #[test]
    fn window_opacity_rules_opaque_toggle_and_rule_reeval_are_bounded() {
        let output = TileRect::new(0, 0, OUTPUT_WIDTH, OUTPUT_HEIGHT);
        let key = key(1);
        let mut wm = Wm::new();
        let policy = WindowPolicy {
            tags: vec!["terminal*".to_string(), "transparent-window*".to_string()],
            opacity: Some((985, 960)),
            ..WindowPolicy::default()
        };
        assert!(wm.map_window_with_policy_in(key, output, output, &policy));
        assert_eq!(wm.window_rule_opacity(key), (985, 960));
        assert_eq!(wm.window_effective_opacity(key), (985, 960));
        assert_eq!(wm.window_opacity_for_focus(key, true), 985);
        assert_eq!(wm.window_opacity_for_focus(key, false), 960);
        assert!(!wm.window_opaque(key));

        assert!(wm
            .apply_command(WmCommand::SetWindowOpaque {
                window: Some(key),
                opaque: Some(true),
            })
            .changed());
        assert!(wm.window_opaque(key));
        assert_eq!(wm.window_effective_opacity(key), (1000, 1000));
        assert_eq!(wm.window_rule_opacity(key), (985, 960));
        assert!(!wm
            .apply_command(WmCommand::SetWindowOpaque {
                window: Some(key),
                opaque: Some(true),
            })
            .changed());
        assert!(wm
            .apply_command(WmCommand::SetWindowOpaque {
                window: Some(key),
                opaque: None,
            })
            .changed());
        assert!(!wm.window_opaque(key));
        assert_eq!(wm.window_effective_opacity(key), (985, 960));

        // Rule re-evaluation preserves dynamic tags, recomputes rule tags and
        // opacity, and rejects overflow instead of truncating.
        assert!(wm
            .apply_command(WmCommand::TagWindow {
                window: Some(key),
                add: true,
                tag: "transparent".to_string(),
            })
            .changed());
        assert!(wm.apply_window_rule_eval(
            key,
            &[
                "transparent".to_string(),
                "terminal*".to_string(),
                "transparent-window*".to_string(),
            ],
            Some((1000, 1000))
        ));
        assert_eq!(
            wm.window_tags(key),
            &[
                "terminal*".to_string(),
                "transparent-window*".to_string(),
                "transparent".to_string()
            ]
        );
        assert_eq!(wm.window_rule_opacity(key), (1000, 1000));
        assert!(!wm.apply_window_rule_eval(key, &["transparent".to_string()], Some((1001, 1000))));
        assert!(!wm.apply_window_rule_eval(key, &["x".repeat(33)], None));
        let too_many: Vec<String> = (0..9).map(|i| format!("tag{i}*")).collect();
        assert!(!wm.apply_window_rule_eval(key, &too_many, None));
        assert_eq!(wm.window_tags(key).len(), 3);
    }

    #[test]
    fn rule_policy_pin_is_floating_only_and_visible_across_workspaces() {
        let output = TileRect::new(0, 0, OUTPUT_WIDTH, OUTPUT_HEIGHT);
        let mut wm = Wm::new();
        let pinned = WindowPolicy {
            floating: true,
            pinned: true,
            size: Some((38, 43)),
            move_to: Some((242, 157)),
            ..WindowPolicy::default()
        };
        assert!(wm.map_window_with_policy_in(key(1), output, output, &pinned));
        assert!(wm.is_pinned(key(1)));
        assert!(wm.is_floating(key(1)));
        assert_eq!(
            wm.rect_for(key(1), output, output),
            Some(TileRect::new(242, 157, 38, 43))
        );
        assert!(wm.apply_command(WmCommand::SwitchWorkspace(1)).changed());
        assert!(wm.is_visible(key(1)));
        assert_eq!(
            wm.rect_for(key(1), output, output),
            Some(TileRect::new(242, 157, 38, 43))
        );

        let unpinned_float = WindowPolicy {
            floating: true,
            pinned: false,
            ..WindowPolicy::default()
        };
        assert!(wm.map_window_with_policy_in(key(2), output, output, &unpinned_float));
        assert!(!wm.is_pinned(key(2)));
        let tiled_pin = WindowPolicy {
            floating: false,
            pinned: true,
            ..WindowPolicy::default()
        };
        assert!(wm.map_window_with_policy_in(key(3), output, output, &tiled_pin));
        assert!(!wm.is_pinned(key(3)));
        assert!(!wm.is_floating(key(3)));
    }

    #[test]
    fn floating_outer_rect_for_reconstructs_bordered_outer_coordinates() {
        let output = TileRect::new(0, 0, 320, 240);
        let mut wm = Wm::new();
        wm.set_config(WmConfig {
            border_size: 2,
            ..WmConfig::default()
        });
        assert!(wm.map_window_in(key(1), output, output));
        assert!(wm
            .apply_command(WmCommand::ToggleFloat(Some(key(1))))
            .changed());
        assert!(wm
            .apply_command(WmCommand::SetFloatSize {
                window: Some(key(1)),
                width: 200,
                height: 120,
            })
            .changed());
        assert!(wm
            .apply_command(WmCommand::CenterFloat(Some(key(1))))
            .changed());
        assert_eq!(
            wm.rect_for(key(1), output, output),
            Some(TileRect::new(60, 60, 200, 120))
        );
        assert_eq!(
            wm.floating_outer_rect_for(key(1), output, output),
            Some(TileRect::new(58, 58, 204, 124))
        );
        assert!(wm
            .apply_command(WmCommand::SetFullscreenMode {
                window: Some(key(1)),
                mode: FullscreenMode::Fullscreen,
            })
            .changed());
        assert_eq!(wm.floating_outer_rect_for(key(1), output, output), None);
        assert!(wm
            .apply_command(WmCommand::ToggleFloat(Some(key(1))))
            .changed());
        assert_eq!(wm.floating_outer_rect_for(key(1), output, output), None);
    }

    #[test]
    fn set_float_geometry_updates_outer_position_and_size_atomically() {
        let output = TileRect::new(0, 0, 320, 240);
        let mut wm = Wm::new();
        wm.set_config(WmConfig {
            border_size: 2,
            resize_on_border: true,
            extend_border_grab_area: 8,
            drag_threshold: 3,
            ..WmConfig::default()
        });
        assert_eq!(
            wm.config,
            WmConfig {
                border_size: 2,
                resize_on_border: true,
                extend_border_grab_area: 8,
                drag_threshold: 3,
                ..WmConfig::default()
            }
        );
        assert!(wm.map_window_in(key(1), output, output));
        assert_eq!(
            wm.apply_command(WmCommand::SetFloatGeometry {
                window: Some(key(1)),
                x: 20,
                y: 30,
                width: 100,
                height: 80,
            }),
            CommandOutcome::Unchanged
        );
        assert!(wm
            .apply_command(WmCommand::ToggleFloat(Some(key(1))))
            .changed());
        assert_eq!(
            wm.apply_command(WmCommand::SetFloatGeometry {
                window: Some(key(1)),
                x: 20,
                y: 30,
                width: 100,
                height: 80,
            }),
            CommandOutcome::Changed
        );
        assert_eq!(
            wm.rect_for(key(1), output, output),
            Some(TileRect::new(20, 30, 100, 80))
        );
        assert_eq!(
            wm.floating_outer_rect_for(key(1), output, output),
            Some(TileRect::new(18, 28, 104, 84))
        );
        assert_eq!(
            wm.apply_command(WmCommand::SetFloatGeometry {
                window: Some(key(1)),
                x: 20,
                y: 30,
                width: 100,
                height: 80,
            }),
            CommandOutcome::Unchanged
        );
        for bad in [
            WmCommand::SetFloatGeometry {
                window: Some(key(1)),
                x: 20,
                y: 30,
                width: 0,
                height: 80,
            },
            WmCommand::SetFloatGeometry {
                window: Some(key(1)),
                x: 20,
                y: 30,
                width: MAX_FLOAT_DIMENSION + 1,
                height: 80,
            },
            WmCommand::SetFloatGeometry {
                window: Some(key(1)),
                x: MAX_FLOAT_COORD + 1,
                y: 30,
                width: 100,
                height: 80,
            },
        ] {
            assert_eq!(wm.apply_command(bad), CommandOutcome::Unchanged);
        }
        // The layout still clamps to the usable area exactly like existing
        // float move/resize commands.
        assert!(wm
            .apply_command(WmCommand::SetFloatGeometry {
                window: Some(key(1)),
                x: 300,
                y: 200,
                width: 200,
                height: 120,
            })
            .changed());
        assert_eq!(
            wm.rect_for(key(1), output, output),
            Some(TileRect::new(120, 120, 200, 120))
        );
        assert_eq!(
            wm.floating_outer_rect_for(key(1), output, output),
            Some(TileRect::new(118, 118, 204, 124))
        );
    }

    #[test]
    fn floating_size_is_canonical_content_size_with_borders() {
        let output = TileRect::new(0, 0, 1280, 800);
        let mut wm = Wm::new();
        wm.set_config(WmConfig {
            border_size: 2,
            ..WmConfig::default()
        });
        assert!(wm.map_window_in(key(1), output, output));
        assert!(wm
            .apply_command(WmCommand::ToggleFloat(Some(key(1))))
            .changed());
        assert!(wm
            .apply_command(WmCommand::SetFloatSize {
                window: Some(key(1)),
                width: 800,
                height: 600,
            })
            .changed());
        assert!(wm
            .apply_command(WmCommand::CenterFloat(Some(key(1))))
            .changed());
        assert_eq!(
            wm.rect_for(key(1), output, output),
            Some(TileRect::new(240, 100, 800, 600))
        );
        assert_eq!(
            wm.outer_rect_for(key(1), output, output),
            Some(TileRect::new(238, 98, 804, 604))
        );
        assert_eq!(
            wm.floating_outer_rect_for(key(1), output, output),
            Some(TileRect::new(238, 98, 804, 604))
        );
    }

    fn scrolling_wm() -> Wm {
        let output = TileRect::new(0, 0, 320, 240);
        let mut wm = Wm::new();
        wm.set_config(WmConfig {
            gaps_in: 5,
            gaps_out: 10,
            border_size: 2,
            active_border: 0x33ccff,
            inactive_border: 0x595959,
            ..WmConfig::default()
        });
        assert!(wm
            .apply_command_in(
                WmCommand::SetDefaultLayout(WorkspaceLayout::Scrolling),
                output,
                output
            )
            .changed());
        wm
    }

    #[test]
    fn scrolling_layout_matches_pinned_column_width_gaps_and_rounding() {
        let output = TileRect::new(0, 0, 320, 240);
        let mut wm = scrolling_wm();
        assert_eq!(wm.layout_label(), "scrolling");
        for i in 1..=3u64 {
            assert!(wm.map_window_in(key(i), output, output));
        }
        let layout = wm.layout_in_output(0, output, output);
        assert_eq!(
            layout,
            vec![
                (key(1), TileRect::new(-124, 12, 133, 216)),
                (key(2), TileRect::new(23, 12, 133, 216)),
                (key(3), TileRect::new(170, 12, 133, 216)),
            ]
        );
        // Removing the last column resets the camera offset and re-centers the
        // remaining two columns deterministically.
        assert!(wm.remove_window_in(key(3), output, output));
        assert_eq!(
            wm.layout_in_output(0, output, output),
            vec![
                (key(1), TileRect::new(20, 12, 133, 216)),
                (key(2), TileRect::new(167, 12, 133, 216)),
            ]
        );
        // A single column spans the full usable width
        // (`fullscreen_on_one_column=true` default), with horizontal gaps.
        assert!(wm.remove_window_in(key(2), output, output));
        assert_eq!(
            wm.layout_in_output(0, output, output),
            vec![(key(1), TileRect::new(17, 12, 286, 216))]
        );
        // Odd dimensions use the same edge-rounding convention.
        let odd_output = TileRect::new(0, 0, 321, 241);
        let mut odd = Wm::new();
        odd.apply_command_in(
            WmCommand::SetDefaultLayout(WorkspaceLayout::Scrolling),
            odd_output,
            odd_output,
        );
        odd.map_window_in(key(1), odd_output, odd_output);
        odd.map_window_in(key(2), odd_output, odd_output);
        assert_eq!(
            odd.layout_in_output(0, odd_output, odd_output),
            vec![
                (key(1), TileRect::new(3, 0, 157, 241)),
                (key(2), TileRect::new(160, 0, 158, 241)),
            ]
        );
    }

    #[test]
    fn scrolling_focus_wrap_swap_resize_and_mode_switching_are_deterministic() {
        let output = TileRect::new(0, 0, 320, 240);
        let mut wm = scrolling_wm();
        wm.map_window_in(key(1), output, output);
        wm.map_window_in(key(2), output, output);
        // Focus 1 (left) -> right focuses 2, right again wraps to 1.
        assert!(wm.focus_window_in(key(1), output, output));
        assert!(wm.focus_direction(Direction::Right, output, output));
        assert_eq!(wm.focused(), Some(key(2)));
        assert!(wm.focus_direction(Direction::Right, output, output));
        assert_eq!(wm.focused(), Some(key(1)));
        // Left wraps to the last column too.
        assert!(wm.focus_direction(Direction::Left, output, output));
        assert_eq!(wm.focused(), Some(key(2)));
        // Vertical focus in a single-target column is unchanged (no wrap to
        // another column).
        assert!(!wm.focus_direction(Direction::Up, output, output));
        assert_eq!(wm.focused(), Some(key(2)));

        // Swap left moves focused key 2 into the left column; focus follows the
        // same surface and order swaps.
        assert!(wm.swap_direction(Some(key(2)), Direction::Left, output, output));
        assert_eq!(wm.workspace_windows(0), &[key(2), key(1)]);
        assert_eq!(
            wm.layout_in_output(0, output, output),
            vec![
                (key(2), TileRect::new(20, 12, 133, 216)),
                (key(1), TileRect::new(167, 12, 133, 216)),
            ]
        );
        assert_eq!(wm.focused(), Some(key(2)));

        // Relative resize adjusts the focused column width fraction; at the
        // 0.49 default two columns are centered, while a widened column makes
        // the total extent exceed the viewport from offset 0.
        assert!(wm
            .apply_command_in(WmCommand::Resize { x: -30, y: 0 }, output, output)
            .changed());
        assert_eq!(
            wm.layout_in_output(0, output, output)[0].1,
            TileRect::new(17, 12, 163, 216)
        );
        let width_ratio = wm.workspaces[0].scroll_columns[0].width;
        assert_eq!(width_ratio, 5_900);
        for _ in 0..20 {
            wm.apply_command_in(WmCommand::Resize { x: 1024, y: 0 }, output, output);
        }
        assert_eq!(
            wm.workspaces[0].scroll_columns[0].width,
            MIN_SCROLLING_WIDTH
        );

        // Switching back to dwindle rebuilds the deterministic split tree.
        let mut two = scrolling_wm();
        two.map_window_in(key(1), output, output);
        two.map_window_in(key(2), output, output);
        assert!(two
            .apply_command_in(
                WmCommand::SetWorkspaceLayout {
                    workspace: 0,
                    layout: WorkspaceLayout::Dwindle,
                },
                output,
                output
            )
            .changed());
        assert_eq!(
            two.layout_in_output(0, output, output),
            vec![
                (key(1), TileRect::new(12, 12, 141, 216)),
                (key(2), TileRect::new(167, 12, 141, 216)),
            ]
        );
        // Back to scrolling keeps each tiled window as its own 0.49 column.
        assert!(two
            .apply_command_in(
                WmCommand::SetWorkspaceLayout {
                    workspace: 0,
                    layout: WorkspaceLayout::Scrolling,
                },
                output,
                output
            )
            .changed());
        assert_eq!(
            two.layout_in_output(0, output, output),
            vec![
                (key(1), TileRect::new(20, 12, 133, 216)),
                (key(2), TileRect::new(167, 12, 133, 216)),
            ]
        );
    }

    #[test]
    fn scrolling_fullscreen_floating_group_and_special_interactions() {
        let output = TileRect::new(0, 0, 320, 240);
        let mut wm = scrolling_wm();
        wm.map_window_in(key(1), output, output);
        wm.map_window_in(key(2), output, output);
        // Fullscreen covers the output; the other scrolling column remains.
        assert!(wm.set_fullscreen_mode(Some(key(2)), FullscreenMode::Fullscreen));
        assert_eq!(
            wm.rect_for(key(2), output, output),
            Some(TileRect::new(0, 0, 320, 240))
        );
        assert_eq!(
            wm.rect_for(key(1), output, output),
            Some(TileRect::new(20, 12, 133, 216))
        );
        assert!(wm.set_fullscreen_mode(Some(key(2)), FullscreenMode::None));
        // Floating removes the window from columns; tiling it again appends a
        // deterministic new column after the focused window.
        assert!(wm.toggle_floating_in(Some(key(1)), output, output));
        assert!(wm.windows[&key(1)].floating);
        assert_eq!(
            wm.rect_for(key(2), output, output),
            Some(TileRect::new(17, 12, 286, 216))
        );
        assert!(wm.toggle_floating_in(Some(key(1)), output, output));
        assert!(!wm.windows[&key(1)].floating);
        assert_eq!(
            wm.workspaces[0]
                .scroll_columns
                .iter()
                .map(|c| c.targets[0].key)
                .collect::<Vec<_>>(),
            vec![key(2), key(1)]
        );

        // Group membership replaces the active slot in place and keeps a
        // single column; cycling the active member swaps the visible target.
        assert!(wm.focus_window_in(key(1), output, output));
        assert!(wm.move_into_group_in(Direction::Left, output, output));
        let layout = wm.layout_in_output(0, output, output);
        assert_eq!(layout.len(), 2);
        assert_eq!(
            layout.iter().find(|(k, _)| *k == key(2)).map(|(_, r)| *r),
            Some(TileRect::default())
        );
        assert_eq!(
            layout.iter().find(|(k, _)| *k == key(1)).map(|(_, r)| *r),
            Some(TileRect::new(17, 12, 286, 216))
        );
        assert!(wm.group_step_in(false));
        assert_eq!(
            wm.layout_in_output(0, output, output)
                .iter()
                .find(|(k, _)| *k == key(1))
                .map(|(_, r)| *r),
            Some(TileRect::default())
        );
        assert_eq!(
            wm.layout_in_output(0, output, output)
                .iter()
                .find(|(k, _)| *k == key(2))
                .map(|(_, r)| *r),
            Some(TileRect::new(17, 12, 286, 216))
        );

        // Special workspaces follow the session default scrolling layout.
        let special = SpecialWorkspaceName::parse("scratch").unwrap();
        assert!(wm.toggle_special_in(special, output, output));
        let slot = wm.active_special_workspace().unwrap();
        wm.map_window_in(key(9), output, output);
        assert_eq!(wm.workspace_of(key(9)), Some(slot));
        assert_eq!(
            wm.layout_in_output(slot, output, output),
            vec![(key(9), TileRect::new(17, 12, 286, 216))]
        );
        // Per-workspace overrides survive default layout changes.
        assert!(wm
            .apply_command_in(
                WmCommand::SetWorkspaceLayout {
                    workspace: 0,
                    layout: WorkspaceLayout::Dwindle,
                },
                output,
                output
            )
            .changed());
        assert_eq!(wm.workspace_layout_label(0), "dwindle");
        assert_eq!(wm.workspace_layout_label(slot), "scrolling");
        assert!(wm
            .apply_command_in(
                WmCommand::SetDefaultLayout(WorkspaceLayout::Dwindle),
                output,
                output
            )
            .changed());
        assert_eq!(wm.workspace_layout_label(0), "dwindle");
        assert_eq!(wm.workspace_layout_label(slot), "dwindle");
    }

    #[test]
    fn d234_rule_flags_no_dim_idle_no_follow_no_share_reeval_and_recovery() {
        let output = TileRect::new(0, 0, 320, 240);
        let mut wm = Wm::new();
        wm.set_config(WmConfig {
            border_size: 2,
            ..WmConfig::default()
        });
        let policy = WindowPolicy {
            floating: true,
            size: Some((200, 120)),
            no_follow_mouse: true,
            no_dim: true,
            idle_inhibit: IdleInhibitMode::Always,
            keep_aspect_ratio: true,
            no_screen_share: true,
            ..WindowPolicy::default()
        };
        assert!(wm.map_window_with_policy_in(key(1), output, output, &policy));
        assert!(wm.map_window_in(key(2), output, output));
        assert!(wm.window_no_follow_mouse(key(1)));
        assert!(wm.window_no_dim(key(1)));
        assert_eq!(wm.window_idle_inhibit(key(1)), IdleInhibitMode::Always);
        assert!(wm.window_keep_aspect_ratio(key(1)));
        assert!(wm.window_no_screen_share(key(1)));
        assert_eq!(wm.window_aspect_base(key(1)), Some((200, 120)));
        assert!(!wm.window_no_follow_mouse(key(2)));
        assert_eq!(wm.window_idle_inhibit(key(2)), IdleInhibitMode::None);

        let special = SpecialWorkspaceName::parse("scratch").unwrap();
        assert!(wm.toggle_special_in(special, output, output));
        assert_eq!(wm.window_dim(key(1)), 0, "no_dim window never dims");
        assert_eq!(wm.window_dim(key(2)), SPECIAL_DIM_ALPHA);
        let dims = wm.visible_with_dim();
        assert!(dims.contains(&(key(1), 0)));
        assert!(dims.contains(&(key(2), SPECIAL_DIM_ALPHA)));

        let recovered = wm.clone();
        assert!(recovered.layout_equal(&wm));
        assert!(recovered.window_no_follow_mouse(key(1)));
        assert_eq!(
            recovered.window_idle_inhibit(key(1)),
            IdleInhibitMode::Always
        );
        assert!(recovered.window_no_screen_share(key(1)));
        assert_eq!(recovered.window_dim(key(1)), 0);

        // Re-evaluation with no matching rule resets every closed flag and
        // clears the aspect base; re-enabling restores it from current dims.
        assert!(wm.apply_window_rule_policy_eval(
            key(1),
            &WindowPolicy::default(),
            Some((200, 120))
        ));
        assert!(!wm.window_no_follow_mouse(key(1)));
        assert!(!wm.window_no_dim(key(1)));
        assert_eq!(wm.window_idle_inhibit(key(1)), IdleInhibitMode::None);
        assert!(!wm.window_keep_aspect_ratio(key(1)));
        assert!(!wm.window_no_screen_share(key(1)));
        assert_eq!(wm.window_aspect_base(key(1)), None);
        assert_eq!(wm.window_dim(key(1)), SPECIAL_DIM_ALPHA);
        let mut again = WindowPolicy {
            idle_inhibit: IdleInhibitMode::Fullscreen,
            keep_aspect_ratio: true,
            ..WindowPolicy::default()
        };
        again.tags = vec!["rule-tag*".to_string()];
        assert!(wm.apply_window_rule_policy_eval(key(1), &again, Some((200, 120))));
        assert_eq!(wm.window_idle_inhibit(key(1)), IdleInhibitMode::Fullscreen);
        assert_eq!(wm.window_aspect_base(key(1)), Some((200, 120)));
        assert_eq!(wm.window_tags(key(1)), &["rule-tag*".to_string()]);
        assert!(!wm.window_no_dim(key(1)));
        assert!(!wm.apply_window_rule_eval(key(1), &["rule-tag*".to_string()], None));
    }

    #[test]
    fn d234_keep_aspect_ratio_float_resize_preserves_content_ratio_and_clamps() {
        let output = TileRect::new(0, 0, 640, 480);
        assert_eq!(
            fit_aspect_ratio((5, 3), (120, 100), (1000, 1000)),
            (167, 100)
        );
        assert_eq!(fit_aspect_ratio((5, 3), (100, 20), (1000, 1000)), (100, 60));
        assert_eq!(fit_aspect_ratio((5, 3), (200, 100), (120, 120)), (120, 72));
        assert_eq!(
            fit_aspect_ratio((196, 116), (246, 96), (1000, 1000)),
            (246, 146)
        );
        assert_eq!(fit_aspect_ratio((20, 20), (0, 0), (100, 100)), (1, 1));
        assert_eq!(fit_aspect_ratio((1, 3), (10, 10), (4, 100)), (4, 12));

        let mut wm = Wm::new();
        wm.set_config(WmConfig {
            border_size: 2,
            ..WmConfig::default()
        });
        let aspect = WindowPolicy {
            floating: true,
            size: Some((200, 120)),
            keep_aspect_ratio: true,
            ..WindowPolicy::default()
        };
        assert!(wm.map_window_with_policy_in(key(1), output, output, &aspect));
        assert_eq!(wm.window_aspect_base(key(1)), Some((200, 120)));
        let first = wm.rect_for(key(1), output, output).unwrap();
        assert_eq!((first.width, first.height), (200, 120));
        // Absolute resize anchors on the configured content ratio.
        assert!(wm
            .apply_command_in(
                WmCommand::SetFloatSize {
                    window: Some(key(1)),
                    width: 250,
                    height: 100,
                },
                output,
                output
            )
            .changed());
        let rect = wm.rect_for(key(1), output, output).unwrap();
        assert_eq!((rect.width, rect.height), (250, 150));
        assert_eq!(
            wm.floating_outer_rect_for(key(1), output, output)
                .map(|r| (r.width, r.height)),
            Some((254, 154))
        );
        // SetFloatGeometry keeps the ratio, clamps to area preserving ratio.
        assert!(wm
            .apply_command_in(
                WmCommand::SetFloatGeometry {
                    window: Some(key(1)),
                    x: 20,
                    y: 30,
                    width: 300,
                    height: 100,
                },
                output,
                output
            )
            .changed());
        let rect = wm.rect_for(key(1), output, output).unwrap();
        assert_eq!((rect.x, rect.y), (20, 30));
        assert_eq!((rect.width, rect.height), (300, 180));
        assert!(wm
            .apply_command_in(
                WmCommand::SetFloatGeometry {
                    window: Some(key(1)),
                    x: 20,
                    y: 30,
                    width: 900,
                    height: 900,
                },
                output,
                output
            )
            .changed());
        let rect = wm.rect_for(key(1), output, output).unwrap();
        assert_eq!((rect.width, rect.height), (640, 384));
        assert!(rect.width <= 640 && rect.height <= 480);

        // Disabling the rule restores exact unconstrained absolute resize.
        assert!(wm.apply_window_rule_policy_eval(
            key(1),
            &WindowPolicy {
                floating: true,
                ..WindowPolicy::default()
            },
            Some((rect.width, rect.height))
        ));
        assert!(!wm.window_keep_aspect_ratio(key(1)));
        assert!(wm
            .apply_command_in(
                WmCommand::SetFloatSize {
                    window: Some(key(1)),
                    width: 200,
                    height: 100,
                },
                output,
                output
            )
            .changed());
        assert_eq!(
            wm.rect_for(key(1), output, output)
                .map(|r| (r.width, r.height)),
            Some((200, 100))
        );

        // Tiled and fullscreen windows are unaffected by keep_aspect_ratio.
        let tiled_aspect = WindowPolicy {
            floating: false,
            keep_aspect_ratio: true,
            ..WindowPolicy::default()
        };
        assert!(wm.map_window_with_policy_in(key(2), output, output, &tiled_aspect));
        let before = wm.rect_for(key(2), output, output).unwrap();
        assert!(!wm
            .apply_command_in(
                WmCommand::SetFloatSize {
                    window: Some(key(2)),
                    width: 200,
                    height: 100,
                },
                output,
                output
            )
            .changed());
        assert_eq!(wm.rect_for(key(2), output, output), Some(before));
    }

    #[test]
    fn outer_rect_for_is_one_canonical_client_outer_conversion() {
        let output = TileRect::new(0, 0, 320, 240);
        let mut wm = Wm::new();
        wm.set_config(WmConfig {
            gaps_in: 5,
            gaps_out: 10,
            border_size: 2,
            ..WmConfig::default()
        });
        assert!(wm.map_window_in(key(1), output, output));
        assert!(wm.map_window_in(key(2), output, output));
        let inner = wm.rect_for(key(1), output, output).unwrap();
        let outer = wm.outer_rect_for(key(1), output, output).unwrap();
        assert_eq!(inner, TileRect::new(12, 12, 141, 216));
        assert_eq!(outer, TileRect::new(10, 10, 145, 220));
        assert_eq!(outer.width - inner.width, 4);
        assert_eq!(outer.height - inner.height, 4);
        // Floating outer reconstruction matches the same canonical helper.
        assert!(wm
            .apply_command(WmCommand::ToggleFloat(Some(key(2))))
            .changed());
        assert!(wm
            .apply_command(WmCommand::SetFloatSize {
                window: Some(key(2)),
                width: 200,
                height: 120,
            })
            .changed());
        assert!(wm
            .apply_command(WmCommand::CenterFloat(Some(key(2))))
            .changed());
        assert_eq!(
            wm.outer_rect_for(key(2), output, output),
            wm.floating_outer_rect_for(key(2), output, output)
        );
        assert_eq!(
            wm.rect_for(key(2), output, output),
            Some(TileRect::new(60, 60, 200, 120))
        );
        assert_eq!(
            wm.outer_rect_for(key(2), output, output),
            Some(TileRect::new(58, 58, 204, 124))
        );
        // Fullscreen and maximized windows draw no border: outer == content.
        assert!(wm
            .apply_command(WmCommand::SetFullscreenMode {
                window: Some(key(2)),
                mode: FullscreenMode::Fullscreen,
            })
            .changed());
        assert_eq!(
            wm.outer_rect_for(key(2), output, output),
            Some(TileRect::new(0, 0, 320, 240))
        );
        assert!(wm
            .apply_command(WmCommand::SetFullscreenMode {
                window: Some(key(2)),
                mode: FullscreenMode::Maximized,
            })
            .changed());
        assert_eq!(
            wm.outer_rect_for(key(2), output, output),
            Some(TileRect::new(10, 10, 300, 220))
        );
    }

    #[test]
    fn swap_window_command_reorders_tiles_atomically_and_rejects_invalid_targets() {
        let output = TileRect::new(0, 0, 320, 240);
        let mut wm = Wm::new();
        wm.set_config(WmConfig {
            border_size: 2,
            ..WmConfig::default()
        });
        for key in [key(1), key(2), key(3)] {
            assert!(wm.map_window_in(key, output, output));
        }
        assert_eq!(wm.focused(), Some(key(3)));
        let before_layout = wm.layout_in_output(0, output, output);
        let before_one = wm.rect_for(key(1), output, output).unwrap();
        let before_three = wm.rect_for(key(3), output, output).unwrap();
        let version = wm.layout_version;
        assert!(wm
            .apply_command_in(
                WmCommand::SwapWindow {
                    window: key(1),
                    target: key(3),
                },
                output,
                output,
            )
            .changed());
        assert_eq!(wm.layout_version, version + 1);
        assert_eq!(wm.focused(), Some(key(3)));
        assert_eq!(wm.rect_for(key(1), output, output), Some(before_three));
        assert_eq!(wm.rect_for(key(3), output, output), Some(before_one));
        assert_eq!(wm.workspace_windows(0), &[key(3), key(2), key(1)]);
        // Rejected targets are atomic no-ops (self, unknown, cross-workspace,
        // pinned/floating swap rejection and unchanged layout version).
        let baseline = wm.clone();
        for command in [
            WmCommand::SwapWindow {
                window: key(1),
                target: key(1),
            },
            WmCommand::SwapWindow {
                window: key(1),
                target: key(999),
            },
            WmCommand::SwapWindow {
                window: key(999),
                target: key(1),
            },
        ] {
            assert_eq!(
                wm.apply_command_in(command, output, output),
                CommandOutcome::Unchanged
            );
            assert!(wm.layout_equal(&baseline));
        }
        assert!(wm
            .apply_command_in(
                WmCommand::MoveToWorkspace {
                    window: Some(key(2)),
                    target: 1,
                    follow: false,
                },
                output,
                output,
            )
            .changed());
        let cross = wm.clone();
        assert_eq!(
            wm.apply_command_in(
                WmCommand::SwapWindow {
                    window: key(1),
                    target: key(2),
                },
                output,
                output,
            ),
            CommandOutcome::Unchanged
        );
        assert!(wm.layout_equal(&cross));
        // Pinned windows cannot be swapped by the shared swap primitive.
        let mut pinned = Wm::new();
        pinned.set_config(WmConfig {
            border_size: 2,
            ..WmConfig::default()
        });
        assert!(pinned.map_window_in(key(1), output, output));
        assert!(pinned.map_window_in(key(2), output, output));
        assert!(pinned
            .apply_command(WmCommand::ToggleFloat(Some(key(2))))
            .changed());
        assert!(pinned
            .apply_command(WmCommand::PinWindow {
                window: Some(key(2)),
                pinned: Some(true),
            })
            .changed());
        let pinned_before = pinned.clone();
        assert_eq!(
            pinned.apply_command_in(
                WmCommand::SwapWindow {
                    window: key(1),
                    target: key(2),
                },
                output,
                output,
            ),
            CommandOutcome::Unchanged
        );
        assert!(pinned.layout_equal(&pinned_before));
        assert!(!before_layout.is_empty());
    }

    #[test]
    fn nested_split_resize_adjusts_only_matching_axis_and_restores() {
        let output = TileRect::new(0, 0, 320, 240);
        let mut wm = Wm::new();
        for i in 1..=3 {
            assert!(wm.map_window_in(key(i), output, output));
        }
        assert_eq!(wm.focused(), Some(key(3)));
        let initial = vec![
            (key(1), TileRect::new(0, 0, 160, 240)),
            (key(2), TileRect::new(160, 0, 160, 120)),
            (key(3), TileRect::new(160, 120, 160, 120)),
        ];
        assert_eq!(wm.layout_in_output(0, output, output), initial);
        assert!(wm
            .apply_command_in(
                WmCommand::ResizeWindow {
                    window: key(3),
                    x: -80,
                    y: 0,
                },
                output,
                output,
            )
            .changed());
        assert_eq!(
            wm.layout_in_output(0, output, output),
            vec![
                (key(1), TileRect::new(0, 0, 80, 240)),
                (key(2), TileRect::new(80, 0, 240, 120)),
                (key(3), TileRect::new(80, 120, 240, 120)),
            ]
        );
        assert!(wm
            .apply_command_in(
                WmCommand::ResizeWindow {
                    window: key(3),
                    x: 80,
                    y: 0,
                },
                output,
                output,
            )
            .changed());
        assert_eq!(wm.layout_in_output(0, output, output), initial);
        assert!(wm
            .apply_command_in(
                WmCommand::ResizeWindow {
                    window: key(3),
                    x: 0,
                    y: -60,
                },
                output,
                output,
            )
            .changed());
        assert_eq!(
            wm.layout_in_output(0, output, output),
            vec![
                (key(1), TileRect::new(0, 0, 160, 240)),
                (key(2), TileRect::new(160, 0, 160, 60)),
                (key(3), TileRect::new(160, 60, 160, 180)),
            ]
        );
        assert!(wm
            .apply_command_in(
                WmCommand::ResizeWindow {
                    window: key(3),
                    x: 0,
                    y: 60,
                },
                output,
                output,
            )
            .changed());
        assert_eq!(wm.layout_in_output(0, output, output), initial);
    }

    #[test]
    fn drop_window_splits_target_in_dwindle_tree_and_rejects_invalid_atomically() {
        let output = TileRect::new(0, 0, 320, 240);
        let three = || {
            let mut wm = Wm::new();
            for i in 1..=3 {
                assert!(wm.map_window_in(key(i), output, output));
            }
            wm
        };
        let baseline = three();
        assert_eq!(baseline.focused(), Some(key(3)));
        assert_eq!(
            baseline.layout_in_output(0, output, output),
            vec![
                (key(1), TileRect::new(0, 0, 160, 240)),
                (key(2), TileRect::new(160, 0, 160, 120)),
                (key(3), TileRect::new(160, 120, 160, 120)),
            ]
        );
        let drop = |wm: &mut Wm, window: u64, target: u64, x: i32, y: i32| {
            wm.apply_command_in(
                WmCommand::DropWindow {
                    window: key(window),
                    target: key(target),
                    x,
                    y,
                },
                output,
                output,
            )
        };
        // Source 1 removed first leaves the vertical 2/3 split; target 2's
        // box is full-width 120px high so the drop splits it horizontally.
        // Left half puts source first and 2 down one level instead of swapping.
        let mut wm = three();
        let version = wm.layout_version;
        assert!(drop(&mut wm, 1, 2, 40, 60).changed());
        assert_eq!(wm.layout_version, version + 1);
        assert_eq!(wm.focused(), Some(key(1)));
        assert_eq!(wm.workspace_windows(0), &[key(1), key(2), key(3)]);
        assert_eq!(
            wm.workspaces[0].tree,
            Some(DwindleNode::split(
                true,
                SPLIT_RATIO_DEFAULT,
                DwindleNode::split(
                    false,
                    SPLIT_RATIO_DEFAULT,
                    DwindleNode::Leaf(key(1)),
                    DwindleNode::Leaf(key(2)),
                ),
                DwindleNode::Leaf(key(3)),
            ))
        );
        assert_eq!(
            wm.layout_in_output(0, output, output),
            vec![
                (key(1), TileRect::new(0, 0, 160, 120)),
                (key(2), TileRect::new(160, 0, 160, 120)),
                (key(3), TileRect::new(0, 120, 320, 120)),
            ]
        );
        // Right half places source second after the target in tree/order/focus.
        let mut wm = three();
        assert!(drop(&mut wm, 1, 2, 280, 60).changed());
        assert_eq!(wm.focused(), Some(key(1)));
        assert_eq!(wm.workspace_windows(0), &[key(2), key(1), key(3)]);
        assert_eq!(
            wm.workspaces[0].tree,
            Some(DwindleNode::split(
                true,
                SPLIT_RATIO_DEFAULT,
                DwindleNode::split(
                    false,
                    SPLIT_RATIO_DEFAULT,
                    DwindleNode::Leaf(key(2)),
                    DwindleNode::Leaf(key(1)),
                ),
                DwindleNode::Leaf(key(3)),
            ))
        );
        assert_eq!(
            wm.layout_in_output(0, output, output),
            vec![
                (key(2), TileRect::new(0, 0, 160, 120)),
                (key(1), TileRect::new(160, 0, 160, 120)),
                (key(3), TileRect::new(0, 120, 320, 120)),
            ]
        );
        // Removing 3 leaves the horizontal 1/2 split: target 1 is 160x240
        // (taller than wide) so top/bottom drops split vertically.
        let mut wm = three();
        assert!(drop(&mut wm, 3, 1, 40, 60).changed());
        assert_eq!(wm.focused(), Some(key(3)));
        assert_eq!(wm.workspace_windows(0), &[key(3), key(1), key(2)]);
        assert_eq!(
            wm.workspaces[0].tree,
            Some(DwindleNode::split(
                false,
                SPLIT_RATIO_DEFAULT,
                DwindleNode::split(
                    true,
                    SPLIT_RATIO_DEFAULT,
                    DwindleNode::Leaf(key(3)),
                    DwindleNode::Leaf(key(1)),
                ),
                DwindleNode::Leaf(key(2)),
            ))
        );
        assert_eq!(
            wm.layout_in_output(0, output, output),
            vec![
                (key(3), TileRect::new(0, 0, 160, 120)),
                (key(1), TileRect::new(0, 120, 160, 120)),
                (key(2), TileRect::new(160, 0, 160, 240)),
            ]
        );
        let mut wm = three();
        assert!(drop(&mut wm, 3, 1, 40, 200).changed());
        assert_eq!(wm.focused(), Some(key(3)));
        assert_eq!(wm.workspace_windows(0), &[key(1), key(3), key(2)]);
        assert_eq!(
            wm.workspaces[0].tree,
            Some(DwindleNode::split(
                false,
                SPLIT_RATIO_DEFAULT,
                DwindleNode::split(
                    true,
                    SPLIT_RATIO_DEFAULT,
                    DwindleNode::Leaf(key(1)),
                    DwindleNode::Leaf(key(3)),
                ),
                DwindleNode::Leaf(key(2)),
            ))
        );
        assert_eq!(
            wm.layout_in_output(0, output, output),
            vec![
                (key(1), TileRect::new(0, 0, 160, 120)),
                (key(3), TileRect::new(0, 120, 160, 120)),
                (key(2), TileRect::new(160, 0, 160, 240)),
            ]
        );
        // Invalid identities and cross-workspace drops are atomic no-ops.
        for (window, target) in [(1, 1), (1, 999), (999, 1)] {
            let mut invalid = three();
            assert_eq!(
                drop(&mut invalid, window, target, 40, 60),
                CommandOutcome::Unchanged
            );
            assert!(invalid.layout_equal(&baseline));
        }
        let mut cross = three();
        assert!(cross
            .apply_command_in(
                WmCommand::MoveToWorkspace {
                    window: Some(key(2)),
                    target: 1,
                    follow: false,
                },
                output,
                output,
            )
            .changed());
        let cross_before = cross.clone();
        assert_eq!(drop(&mut cross, 1, 2, 40, 60), CommandOutcome::Unchanged);
        assert!(cross.layout_equal(&cross_before));
        // Floating, fullscreen, pinned and grouped sources/targets are rejected.
        let mut floating = three();
        assert!(floating
            .apply_command_in(WmCommand::ToggleFloat(Some(key(2))), output, output)
            .changed());
        let before = floating.clone();
        assert_eq!(drop(&mut floating, 1, 2, 40, 60), CommandOutcome::Unchanged);
        assert!(floating.layout_equal(&before));
        let mut full = three();
        assert!(full
            .apply_command_in(WmCommand::ToggleFullscreen(Some(key(2))), output, output)
            .changed());
        let before = full.clone();
        assert_eq!(drop(&mut full, 1, 2, 40, 60), CommandOutcome::Unchanged);
        assert_eq!(drop(&mut full, 2, 1, 40, 60), CommandOutcome::Unchanged);
        assert!(full.layout_equal(&before));
        let mut pinned = three();
        assert!(pinned
            .apply_command_in(WmCommand::ToggleFloat(Some(key(2))), output, output)
            .changed());
        assert!(pinned
            .apply_command_in(
                WmCommand::PinWindow {
                    window: Some(key(2)),
                    pinned: Some(true),
                },
                output,
                output,
            )
            .changed());
        let before = pinned.clone();
        assert_eq!(drop(&mut pinned, 1, 2, 40, 60), CommandOutcome::Unchanged);
        assert_eq!(drop(&mut pinned, 2, 1, 40, 60), CommandOutcome::Unchanged);
        assert!(pinned.layout_equal(&before));
        let mut grouped = three();
        assert!(grouped
            .apply_command_in(WmCommand::GroupToggle, output, output)
            .changed());
        let before = grouped.clone();
        assert_eq!(drop(&mut grouped, 1, 3, 40, 60), CommandOutcome::Unchanged);
        assert_eq!(drop(&mut grouped, 3, 1, 40, 60), CommandOutcome::Unchanged);
        assert!(grouped.layout_equal(&before));
    }

    #[test]
    fn scrolling_drop_inserts_adjacent_column_with_preserved_width_not_swap() {
        let output = TileRect::new(0, 0, 320, 240);
        let three = || {
            let mut wm = Wm::new();
            assert!(wm
                .apply_command_in(
                    WmCommand::SetDefaultLayout(WorkspaceLayout::Scrolling),
                    output,
                    output,
                )
                .changed());
            for i in 1..=3 {
                assert!(wm.map_window_in(key(i), output, output));
            }
            wm
        };
        let drop = |wm: &mut Wm, window: u64, target: u64, x: i32| {
            wm.apply_command_in(
                WmCommand::DropWindow {
                    window: key(window),
                    target: key(target),
                    x,
                    y: 120,
                },
                output,
                output,
            )
        };
        let mut wm = three();
        assert!(wm
            .apply_command_in(WmCommand::FocusWindow(key(2)), output, output)
            .changed());
        assert!(wm
            .apply_command_in(
                WmCommand::ResizeWindow {
                    window: key(2),
                    x: -32,
                    y: 0,
                },
                output,
                output,
            )
            .changed());
        assert_eq!(wm.workspaces[0].scroll_columns[1].width, 5_900);
        let version = wm.layout_version;
        // Source 2 is removed first; its preserved 0.59 column width is
        // inserted before target 1 (columns [2, 1, 3]) rather than swapping.
        assert!(drop(&mut wm, 2, 1, 40).changed());
        assert_eq!(wm.layout_version, version + 1);
        assert_eq!(wm.focused(), Some(key(2)));
        assert_eq!(wm.workspace_windows(0), &[key(2), key(1), key(3)]);
        let columns = &wm.workspaces[0].scroll_columns;
        assert_eq!(
            columns.iter().map(|c| c.targets[0].key).collect::<Vec<_>>(),
            vec![key(2), key(1), key(3)]
        );
        assert_eq!(
            columns.iter().map(|c| c.width).collect::<Vec<_>>(),
            vec![5_900, 4_900, 4_900]
        );
        // Right of the target midpoint inserts after target 3 and fits the
        // camera deterministically; source 2 remains right of both others.
        let mut after = three();
        assert!(drop(&mut after, 2, 3, 300).changed());
        assert_eq!(after.focused(), Some(key(2)));
        assert_eq!(after.workspace_windows(0), &[key(1), key(3), key(2)]);
        let columns = &after.workspaces[0].scroll_columns;
        assert_eq!(
            columns.iter().map(|c| c.targets[0].key).collect::<Vec<_>>(),
            vec![key(1), key(3), key(2)]
        );
        assert_eq!(
            columns.iter().map(|c| c.width).collect::<Vec<_>>(),
            vec![4_900, 4_900, 4_900]
        );
        let layout = after.layout_in_output(0, output, output);
        let rect = |k| layout.iter().find(|(key, _)| *key == k).unwrap().1;
        assert!(rect(key(2)).x > rect(key(3)).x);
        assert!(rect(key(3)).x > rect(key(1)).x);
        // The same eligibility rejection path is atomic in scrolling layout.
        let mut floating = three();
        assert!(floating
            .apply_command_in(WmCommand::ToggleFloat(Some(key(3))), output, output)
            .changed());
        let before = floating.clone();
        assert_eq!(drop(&mut floating, 2, 3, 100), CommandOutcome::Unchanged);
        assert!(floating.layout_equal(&before));
    }

    #[test]
    fn launch_placement_slot_special_overlay_focus_and_qconsole_geometry() {
        let output = TileRect::new(0, 0, 640, 480);
        let base = WindowPolicy {
            floating: true,
            pinned: true,
            no_initial_focus: true,
            size: Some((100, 100)),
            border_size: Some(1),
            ..WindowPolicy::default()
        };
        let placement = LaunchPlacement {
            floating: Some(false),
            no_initial_focus: Some(false),
            size: Some((1280, 800)),
            workspace: Some(WorkspacePlacement::Slot {
                index: 3,
                silent: true,
            }),
        };
        let effective = placement.overlay(base.clone());
        assert!(!effective.floating && !effective.pinned);
        assert!(!effective.no_initial_focus);
        assert_eq!(effective.size, Some((1280, 800)));
        assert_eq!(
            effective.workspace,
            Some(WorkspacePlacement::Slot {
                index: 3,
                silent: true
            })
        );
        assert_eq!(effective.border_size, Some(1));
        assert!(base.floating && base.pinned);

        let mut wm = Wm::new();
        assert!(wm.map_window_in(key(1), output, output));
        let silent_slot = LaunchPlacement {
            workspace: Some(WorkspacePlacement::Slot {
                index: 4,
                silent: true,
            }),
            ..LaunchPlacement::default()
        };
        assert!(wm.map_window_with_policy_in(
            key(2),
            output,
            output,
            &silent_slot.overlay(WindowPolicy::default())
        ));
        assert_eq!(wm.current, 0);
        assert_eq!(wm.workspace_of(key(2)), Some(4));
        assert!(!wm.is_visible(key(2)));
        assert_eq!(wm.focused(), Some(key(1)));

        let focused_slot = LaunchPlacement {
            workspace: Some(WorkspacePlacement::Slot {
                index: 2,
                silent: false,
            }),
            ..LaunchPlacement::default()
        };
        assert!(wm.map_window_with_policy_in(
            key(3),
            output,
            output,
            &focused_slot.overlay(WindowPolicy::default())
        ));
        assert_eq!(wm.current, 2);
        assert_eq!(wm.workspace_of(key(3)), Some(2));
        assert!(wm.is_visible(key(3)));
        assert_eq!(wm.focused(), Some(key(3)));

        let nofocus_slot = LaunchPlacement {
            no_initial_focus: Some(true),
            workspace: Some(WorkspacePlacement::Slot {
                index: 5,
                silent: false,
            }),
            ..LaunchPlacement::default()
        };
        assert!(wm.map_window_with_policy_in(
            key(4),
            output,
            output,
            &nofocus_slot.overlay(WindowPolicy::default())
        ));
        assert_eq!(wm.current, 2);
        assert_eq!(wm.workspace_of(key(4)), Some(5));
        assert!(!wm.is_visible(key(4)));

        let mut qconsole = Wm::new();
        let float_special = LaunchPlacement {
            floating: Some(true),
            no_initial_focus: Some(true),
            size: Some((200, 120)),
            workspace: Some(WorkspacePlacement::Special {
                name: special("qconsole"),
                silent: false,
            }),
        };
        assert!(qconsole.map_window_with_policy_in(
            key(1),
            output,
            output,
            &float_special.overlay(WindowPolicy::default())
        ));
        assert_eq!(qconsole.active_special(), Some("qconsole"));
        assert_eq!(qconsole.effective_workspace(), WORKSPACE_COUNT);
        assert_eq!(qconsole.workspace_of(key(1)), Some(WORKSPACE_COUNT));
        assert!(qconsole.is_floating(key(1)));
        assert_eq!(
            qconsole
                .rect_for(key(1), output, output)
                .map(|rect| (rect.width, rect.height)),
            Some((200, 120))
        );
        assert!(qconsole.is_visible(key(1)));

        let mut hidden = Wm::new();
        assert!(hidden.map_window_in(key(1), output, output));
        let hidden_special = LaunchPlacement {
            workspace: Some(WorkspacePlacement::Special {
                name: special("qconsole"),
                silent: true,
            }),
            ..LaunchPlacement::default()
        };
        assert!(hidden.map_window_with_policy_in(
            key(2),
            output,
            output,
            &hidden_special.overlay(WindowPolicy::default())
        ));
        assert_eq!(hidden.active_special(), None);
        assert_eq!(hidden.current, 0);
        assert_eq!(hidden.workspace_of(key(2)), Some(WORKSPACE_COUNT));
        assert!(!hidden.is_visible(key(2)));
        assert_eq!(hidden.focused(), Some(key(1)));
        assert_eq!(
            hidden.rect_for(key(2), output, output),
            Some(TileRect::new(80, 0, 480, 240))
        );

        // A normal target stays silent while a special overlay is active.
        assert!(hidden
            .apply_command_in(
                WmCommand::ToggleSpecial(special("scratchpad")),
                output,
                output
            )
            .changed());
        assert_eq!(hidden.active_special(), Some("scratchpad"));
        let normal = LaunchPlacement {
            workspace: Some(WorkspacePlacement::Slot {
                index: 3,
                silent: false,
            }),
            ..LaunchPlacement::default()
        };
        assert!(hidden.map_window_with_policy_in(
            key(3),
            output,
            output,
            &normal.overlay(WindowPolicy::default())
        ));
        assert_eq!(hidden.current, 0);
        assert_eq!(hidden.active_special(), Some("scratchpad"));
        assert_eq!(hidden.workspace_of(key(3)), Some(3));
    }

    #[test]
    fn monitor_identity_commands_leave_single_output_state_unchanged() {
        let output = TileRect::new(0, 0, 320, 240);
        let mut wm = Wm::new();
        assert!(wm.map_window_in(key(1), output, output));
        assert!(wm.map_window_in(key(2), output, output));
        let before_order = wm.workspace_windows(0).to_vec();
        let before_focus = wm.focused();
        let before_layout_version = wm.layout_version;
        for command in [
            WmCommand::FocusMonitorRelative(1),
            WmCommand::FocusMonitorRelative(-1),
            WmCommand::MoveWorkspaceToMonitor(Direction::Left),
            WmCommand::MoveWindowToMonitor {
                window: None,
                direction: Direction::Down,
            },
            WmCommand::MoveWindowToMonitor {
                window: Some(key(1)),
                direction: Direction::Up,
            },
        ] {
            assert_eq!(
                wm.apply_command_in(command, output, output),
                CommandOutcome::Unchanged
            );
            assert_eq!(wm.workspace_windows(0), before_order.as_slice());
            assert_eq!(wm.focused(), before_focus);
            assert_eq!(wm.layout_version, before_layout_version);
            assert_eq!(wm.current, 0);
        }
    }

    #[test]
    fn dual_fullscreen_modes_internal_layout_client_state_and_actions() {
        let output = TileRect::new(0, 0, 320, 240);
        let mut wm = Wm::new();
        assert!(wm.map_window_in(key(1), output, output));
        assert!(wm.map_window_in(key(2), output, output));
        let tiled_two = wm.rect_for(key(2), output, output).expect("tiled rect");
        let modes = |wm: &Wm, surface| {
            (
                wm.fullscreen_mode(surface),
                wm.client_fullscreen_mode(surface),
            )
        };
        assert_eq!(
            modes(&wm, key(2)),
            (FullscreenMode::None, FullscreenMode::None)
        );

        // Client-only fullscreen leaves the internal layout tiled.
        assert!(wm.set_fullscreen_state(Some(key(2)), 0, 2, FullscreenStateAction::Set));
        assert_eq!(
            modes(&wm, key(2)),
            (FullscreenMode::None, FullscreenMode::Fullscreen)
        );
        assert_eq!(wm.rect_for(key(2), output, output), Some(tiled_two));
        assert!(!wm.is_fullscreen(key(2)));

        // Keep client (-1) while changing the internal layout mode.
        assert!(wm.set_fullscreen_state(Some(key(2)), 2, -1, FullscreenStateAction::Set));
        assert_eq!(
            modes(&wm, key(2)),
            (FullscreenMode::Fullscreen, FullscreenMode::Fullscreen)
        );
        assert_eq!(wm.rect_for(key(2), output, output), Some(output));

        // Keep client and clear only the internal axis.
        assert!(wm.set_fullscreen_state(Some(key(2)), 0, -1, FullscreenStateAction::Set));
        assert_eq!(
            modes(&wm, key(2)),
            (FullscreenMode::None, FullscreenMode::Fullscreen)
        );
        assert_eq!(wm.rect_for(key(2), output, output), Some(tiled_two));

        // Unset away from the exact raw pair is a no-op; unset on the exact
        // pair matches past == new and clears both axes.
        assert!(!wm.set_fullscreen_state(Some(key(2)), 2, -1, FullscreenStateAction::Unset));
        assert!(wm.set_fullscreen_state(Some(key(2)), 0, 2, FullscreenStateAction::Unset));
        assert_eq!(
            modes(&wm, key(2)),
            (FullscreenMode::None, FullscreenMode::None)
        );

        // Raw -1 keep and raw clamp equality use the pre-clamp requested pair.
        assert!(wm.set_fullscreen_state(Some(key(2)), -1, 2, FullscreenStateAction::Set));
        assert_eq!(
            modes(&wm, key(2)),
            (FullscreenMode::None, FullscreenMode::Fullscreen)
        );
        assert!(wm.set_fullscreen_state(Some(key(2)), -1, 2, FullscreenStateAction::Set));
        assert_eq!(
            modes(&wm, key(2)),
            (FullscreenMode::None, FullscreenMode::None)
        );
        assert!(wm.set_fullscreen_state(Some(key(2)), 3, 3, FullscreenStateAction::Set));
        assert_eq!(
            modes(&wm, key(2)),
            (FullscreenMode::Fullscreen, FullscreenMode::Fullscreen)
        );
        assert_eq!(wm.rect_for(key(2), output, output), Some(output));
        assert!(!wm.set_fullscreen_state(Some(key(2)), 2, 2, FullscreenStateAction::Set));
        assert!(wm.set_fullscreen_state(Some(key(2)), 2, 2, FullscreenStateAction::Toggle));
        assert_eq!(
            modes(&wm, key(2)),
            (FullscreenMode::None, FullscreenMode::None)
        );
        assert_eq!(wm.rect_for(key(2), output, output), Some(tiled_two));

        // Legacy single-mode set/toggle syncs both axes through the reducer.
        assert!(wm
            .apply_command_in(
                WmCommand::SetFullscreenMode {
                    window: Some(key(2)),
                    mode: FullscreenMode::Maximized,
                },
                output,
                output,
            )
            .changed());
        assert_eq!(
            modes(&wm, key(2)),
            (FullscreenMode::Maximized, FullscreenMode::Maximized)
        );
        assert!(wm
            .apply_command_in(WmCommand::ToggleFullscreen(Some(key(2))), output, output)
            .changed());
        assert_eq!(
            modes(&wm, key(2)),
            (FullscreenMode::Fullscreen, FullscreenMode::Fullscreen)
        );

        // Map takeover transfers both axes and clears both on the old window.
        assert!(wm.map_window_in(key(3), output, output));
        assert_eq!(
            modes(&wm, key(2)),
            (FullscreenMode::None, FullscreenMode::None)
        );
        assert_eq!(
            modes(&wm, key(3)),
            (FullscreenMode::Fullscreen, FullscreenMode::Fullscreen)
        );
        let state_window = key(3);
        assert!(wm
            .apply_command_in(
                WmCommand::SetFullscreenState {
                    window: Some(state_window),
                    internal: 0,
                    client: 2,
                    action: FullscreenStateAction::Set,
                },
                output,
                output,
            )
            .changed());
        assert_eq!(
            modes(&wm, state_window),
            (FullscreenMode::None, FullscreenMode::Fullscreen)
        );
    }
}
