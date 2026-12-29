//! Authority-owned validated XKB keymap descriptor and bounded staged install.
//!
//! The authority implements no layout engine. A trusted external input source
//! (a nested parent compositor or native seat adapter) supplies bounded XKB
//! text; installation is atomic and retains the last-known-good sealed memfd.
//! Modifier roles are canonicalised against the installed keymap's real
//! modifier declarations. A compact self-contained US keymap is the lazy
//! fallback used before any external keymap is installed.
#![deny(unsafe_code)]

use super::*;
use std::fmt::Write as _;

/// Reserved Wayland/input keycode base for temporary layout-independent text
/// injection. Sits above Linux input KEY_MAX (0x2ff) and below the reserved
/// mouse binding pseudo-keycodes (0x3fd/0x3fe); XKB keycodes are +8.
pub(super) const TEXT_KEYCODE_BASE: u32 = 0x300;
const TEXT_XKB_KEYCODE_BASE: u32 = TEXT_KEYCODE_BASE + 8;

/// Maximum keymap text accepted from the trusted input source (NUL excluded).
pub(super) const MAX_KEYMAP_BYTES: usize = 256 * 1024;
/// Maximum decoded bytes carried by one hex protocol line (line bound 2048).
const MAX_KEYMAP_CHUNK_BYTES: usize = 900;

/// Canonical XKB real-modifier bits used by the authority's binding reducer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ModifierMap {
    pub shift: u32,
    pub control: u32,
    pub alt: u32,
    pub super_mask: u32,
}

impl Default for ModifierMap {
    fn default() -> Self {
        Self {
            shift: 1,
            control: 4,
            alt: 8,
            super_mask: 64,
        }
    }
}

impl ModifierMap {
    /// Derive role masks from the installed keymap's `modifier_map` declarations.
    /// XKB real modifier bit positions are fixed by the protocol (Shift=0,
    /// Control=2, Mod1=3, Mod4=6); absent declarations yield no mask.
    fn from_keymap(text: &str) -> Option<Self> {
        let mut found = [false; 4];
        let mut rest = text;
        while let Some(at) = rest.find("modifier_map") {
            rest = &rest[at + "modifier_map".len()..];
            let name = rest
                .trim_start()
                .split(|ch: char| ch.is_whitespace() || ch == '{')
                .next()
                .unwrap_or("");
            match name {
                "Shift" => found[0] = true,
                "Control" => found[1] = true,
                "Mod1" => found[2] = true,
                "Mod4" => found[3] = true,
                _ => {}
            }
        }
        found.iter().any(|seen| *seen).then(|| Self {
            shift: if found[0] { 1 } else { 0 },
            control: if found[1] { 4 } else { 0 },
            alt: if found[2] { 8 } else { 0 },
            super_mask: if found[3] { 64 } else { 0 },
        })
    }

    pub(super) fn canonical(self, raw: u32) -> u32 {
        let mut out = 0;
        for (mask, bit) in [
            (self.shift, 1),
            (self.control, 4),
            (self.alt, 8),
            (self.super_mask, 64),
        ] {
            if raw & mask != 0 {
                out |= bit;
            }
        }
        out
    }
}

/// One retained validated keymap descriptor: a sealed memfd and metadata.
pub(super) struct KeymapDescriptor {
    file: File,
    size: u32,
    pub modifiers: ModifierMap,
}

impl KeymapDescriptor {
    fn new(text: &[u8]) -> Result<Self, &'static str> {
        if text.is_empty() || text.len() > MAX_KEYMAP_BYTES {
            return Err("keymap_size");
        }
        let body = std::str::from_utf8(text).map_err(|_| "keymap_encoding")?;
        if body
            .chars()
            .any(|ch| ch.is_control() && !matches!(ch, '\n' | '\r' | '\t'))
        {
            return Err("keymap_bytes");
        }
        if !body.contains("xkb_keymap") || !body.contains("xkb_symbols") {
            return Err("keymap_structure");
        }
        let modifiers = ModifierMap::from_keymap(body).ok_or("keymap_modifiers")?;
        let mut bytes = Vec::with_capacity(text.len() + 1);
        bytes.extend_from_slice(text);
        bytes.push(0);
        let size = u32::try_from(bytes.len()).map_err(|_| "keymap_size")?;
        let fd = memfd_create(
            "pikes-keymap",
            MemfdFlags::CLOEXEC | MemfdFlags::ALLOW_SEALING,
        )
        .map_err(|_| "keymap_memfd")?;
        ftruncate(&fd, u64::from(size)).map_err(|_| "keymap_truncate")?;
        let file = File::from(fd);
        file.write_all_at(&bytes, 0).map_err(|_| "keymap_write")?;
        fcntl_add_seals(
            &file,
            SealFlags::SHRINK | SealFlags::GROW | SealFlags::WRITE | SealFlags::SEAL,
        )
        .map_err(|_| "keymap_seal")?;
        Ok(Self {
            file,
            size,
            modifiers,
        })
    }

    /// Open an independent file description for the retained sealed memfd.
    /// Passing the stored descriptor directly would share its file offset
    /// across clients (SCM_RIGHTS) so one client's read could starve the next.
    pub(super) fn fresh_fd(&self) -> std::io::Result<File> {
        File::open(format!("/proc/self/fd/{}", self.file.as_raw_fd()))
    }

    pub(super) fn size(&self) -> u32 {
        self.size
    }
}

/// Authority-owned keymap state: retained descriptor, generation, bounded
/// staged chunk buffer and reject/install diagnostics.
pub(super) struct KeymapState {
    active: Option<KeymapDescriptor>,
    generation: u64,
    pending: Vec<u8>,
    pending_total: usize,
    installed: u64,
    rejected: u64,
    last_error: Option<&'static str>,
}

impl Default for KeymapState {
    fn default() -> Self {
        Self::new()
    }
}

impl KeymapState {
    pub(super) fn new() -> Self {
        Self {
            active: None,
            generation: 0,
            pending: Vec::new(),
            pending_total: 0,
            installed: 0,
            rejected: 0,
            last_error: None,
        }
    }

    fn ensure_default(&mut self) -> Result<(), &'static str> {
        if self.active.is_none() {
            let descriptor = KeymapDescriptor::new(DEFAULT_KEYMAP_TEXT.as_bytes())?;
            self.active = Some(descriptor);
            self.generation = self.generation.max(1);
        }
        Ok(())
    }

    pub(super) fn descriptor(&mut self) -> Option<&KeymapDescriptor> {
        if let Err(reason) = self.ensure_default() {
            self.last_error = Some(reason);
            return None;
        }
        self.active.as_ref()
    }

    pub(super) fn canonical_modifiers(&self, raw: u32) -> u32 {
        self.active
            .as_ref()
            .map(|descriptor| descriptor.modifiers)
            .unwrap_or_default()
            .canonical(raw)
    }

    /// Discard an incomplete staged transfer (if any) while retaining the
    /// active sealed descriptor. Called on input-source retirement,
    /// replacement, disconnect and reset so partial bytes can never splice
    /// into a later transfer; records one bounded `keymap_interrupted`.
    pub(super) fn discard_pending(&mut self) {
        if !self.pending.is_empty() || self.pending_total != 0 {
            self.abandon_staging();
            self.note_rejected("keymap_interrupted");
        }
    }

    fn abandon_staging(&mut self) {
        self.pending.clear();
        self.pending_total = 0;
    }

    /// Accept one offset-tagged hex chunk. Offset 0 explicitly starts a new
    /// transfer and discards any previous partial; later chunks must match the
    /// staged total and exact expected offset. Returns true when a complete
    /// valid keymap was atomically installed; invalid input abandons the
    /// partial transfer, retains the previous descriptor and records a
    /// bounded rejection reason.
    pub(super) fn accept_chunk(&mut self, total: usize, offset: usize, hex: &[u8]) -> bool {
        if total == 0
            || total > MAX_KEYMAP_BYTES
            || offset >= total
            || hex.is_empty()
            || !hex.len().is_multiple_of(2)
            || hex.len() / 2 > MAX_KEYMAP_CHUNK_BYTES
        {
            self.abandon_staging();
            self.note_rejected("keymap_chunk");
            return false;
        }
        let Some(chunk) = decode_hex(hex) else {
            self.note_rejected("keymap_hex");
            return false;
        };
        if offset == 0 {
            self.pending.clear();
            self.pending_total = total;
        } else if self.pending_total != total || offset != self.pending.len() {
            let reason = if self.pending_total == total {
                "keymap_offset"
            } else {
                "keymap_interrupted"
            };
            self.abandon_staging();
            self.note_rejected(reason);
            return false;
        }
        if self.pending.len().saturating_add(chunk.len()) > total {
            self.abandon_staging();
            self.note_rejected("keymap_overflow");
            return false;
        }
        self.pending.extend_from_slice(&chunk);
        if self.pending.len() < total {
            return false;
        }
        let text = std::mem::take(&mut self.pending);
        self.pending_total = 0;
        match KeymapDescriptor::new(&text) {
            Ok(descriptor) => {
                self.active = Some(descriptor);
                self.generation = self.generation.saturating_add(1).max(1);
                self.installed = self.installed.saturating_add(1);
                self.last_error = None;
                true
            }
            Err(reason) => {
                self.note_rejected(reason);
                false
            }
        }
    }

    fn note_rejected(&mut self, reason: &'static str) {
        self.rejected = self.rejected.saturating_add(1);
        self.last_error = Some(reason);
    }

    pub(super) fn generation(&self) -> u64 {
        self.generation
    }

    pub(super) fn installed_count(&self) -> u64 {
        self.installed
    }

    pub(super) fn rejected_count(&self) -> u64 {
        self.rejected
    }

    pub(super) fn last_error(&self) -> &'static str {
        self.last_error.unwrap_or("-")
    }
}

fn decode_hex(hex: &[u8]) -> Option<Vec<u8>> {
    let digit = |byte: u8| match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    };
    let mut out = Vec::with_capacity(hex.len() / 2);
    for pair in hex.as_chunks::<2>().0 {
        out.push((digit(pair[0])? << 4) | digit(pair[1])?);
    }
    Some(out)
}

/// Build the deterministic temporary ONE_LEVEL keymap for a CLI-resolved
/// bounded text payload. Reserved keycodes map one-to-one to distinct
/// characters; `\n`/`\t` map to Return/Tab and every other scalar uses the
/// XKB Unicode keysym name `UXXXX`. A separate never-pressed modifier key
/// satisfies the structural modifier_map check without making text keys
/// modifiers. The result is validated/sealed by `KeymapDescriptor::new`.
pub(super) fn text_keymap(keys: &str, sequence: &[u8]) -> Result<KeymapDescriptor, &'static str> {
    let symbols: Vec<char> = keys.chars().collect();
    if symbols.is_empty()
        || symbols.len() > crate::core::control::MAX_INPUT_TEXT_BYTES
        || sequence.is_empty()
        || sequence.len() > crate::core::control::MAX_INPUT_TEXT_BYTES
    {
        return Err("text_keymap_bounds");
    }
    for (index, ch) in symbols.iter().enumerate() {
        if (ch.is_control() && *ch != '\n' && *ch != '\t') || symbols[..index].contains(ch) {
            return Err("text_keymap_symbols");
        }
    }
    if sequence
        .iter()
        .any(|&index| usize::from(index) >= symbols.len())
    {
        return Err("text_keymap_sequence");
    }
    let dummy = TEXT_XKB_KEYCODE_BASE + symbols.len() as u32;
    let mut text = String::with_capacity(256 + symbols.len() * 48);
    text.push_str("xkb_keymap{xkb_keycodes \"pikes_text\" {minimum=8;maximum=");
    let _ = write!(text, "{dummy};");
    for index in 0..symbols.len() {
        let _ = write!(text, "<K{index}>={};", TEXT_XKB_KEYCODE_BASE + index as u32);
    }
    let _ = write!(text, "<M>={dummy};}};");
    text.push_str(
        "xkb_types \"pikes_text\" {type \"ONE_LEVEL\" {modifiers=None;map[None]=Level1;};};",
    );
    text.push_str("xkb_compatibility \"pikes_text\" {interpret Any+Any {action=NoAction();};};");
    text.push_str("xkb_symbols \"pikes_text\" {");
    for (index, ch) in symbols.iter().enumerate() {
        let symbol = match ch {
            '\n' => "Return".to_string(),
            '\t' => "Tab".to_string(),
            other => format!("U{:04X}", *other as u32),
        };
        let _ = write!(text, "key <K{index}> {{type=\"ONE_LEVEL\",[{}]}};", symbol);
    }
    text.push_str("key <M> {type=\"ONE_LEVEL\",[Shift_L]};modifier_map Shift {<M>};};};");
    KeymapDescriptor::new(text.as_bytes())
}

/// Compact self-contained US fallback keymap with everyday typing keys:
/// letters/digits/punctuation, editing/navigation, F1..F12, Print/Pause/Menu,
/// keypad, modifiers (including Mod4/Super) and common media keys.
const DEFAULT_KEYMAP_TEXT: &str = r#"xkb_keymap {
xkb_keycodes "pikes" {
minimum = 8; maximum = 709;
<ESC> = 9; <AE01> = 10; <AE02> = 11; <AE03> = 12; <AE04> = 13; <AE05> = 14; <AE06> = 15; <AE07> = 16; <AE08> = 17; <AE09> = 18; <AE10> = 19; <AE11> = 20; <AE12> = 21; <BKSP> = 22; <TAB> = 23;
<AD01> = 24; <AD02> = 25; <AD03> = 26; <AD04> = 27; <AD05> = 28; <AD06> = 29; <AD07> = 30; <AD08> = 31; <AD09> = 32; <AD10> = 33; <AD11> = 34; <AD12> = 35; <RTRN> = 36; <LCTL> = 37;
<AC01> = 38; <AC02> = 39; <AC03> = 40; <AC04> = 41; <AC05> = 42; <AC06> = 43; <AC07> = 44; <AC08> = 45; <AC09> = 46; <AC10> = 47; <AC11> = 48; <TLDE> = 49; <LFSH> = 50; <BKSL> = 51;
<AB01> = 52; <AB02> = 53; <AB03> = 54; <AB04> = 55; <AB05> = 56; <AB06> = 57; <AB07> = 58; <AB08> = 59; <AB09> = 60; <AB10> = 61; <RTSH> = 62; <KPMU> = 63; <LALT> = 64; <SPCE> = 65; <CAPS> = 66;
<FK01> = 67; <FK02> = 68; <FK03> = 69; <FK04> = 70; <FK05> = 71; <FK06> = 72; <FK07> = 73; <FK08> = 74; <FK09> = 75; <FK10> = 76; <NMLK> = 77; <SCLK> = 78; <KP7> = 79; <KP8> = 80; <KP9> = 81;
<KPSU> = 82; <KP4> = 83; <KP5> = 84; <KP6> = 85; <KPAD> = 86; <KP1> = 87; <KP2> = 88; <KP3> = 89; <KP0> = 90; <KPDL> = 91; <FK11> = 95; <FK12> = 96; <KPDV> = 106; <PRSC> = 107; <RALT> = 108;
<HOME> = 110; <UP> = 111; <PGUP> = 112; <LEFT> = 113; <RGHT> = 114; <END> = 115; <DOWN> = 116; <PGDN> = 117; <INS> = 118; <DELE> = 119; <MUTE> = 121; <VOLD> = 122; <VOLU> = 123; <POWR> = 124; <KPEQ> = 125; <PAUS> = 127;
<LWIN> = 133; <RWIN> = 134; <COMP> = 135; <CALC> = 148; <EJECT> = 169; <NEXT> = 171; <PLAY> = 172; <PREV> = 173; <STOP> = 174; <PAUSEABS> = 209; <BRID> = 232; <BRIU> = 233; <DISP> = 235; <KBDLT> = 236; <KBDLD> = 237; <KBDLU> = 238; <MICM> = 256; <TPTOG> = 538; <TPON> = 539; <TPOFF> = 540;
};
xkb_types "pikes" {
type "ONE_LEVEL" { modifiers = None; map[None] = Level1; level_name[Level1] = "Any"; };
type "TWO_LEVEL" { modifiers = Shift; map[Shift] = Level2; level_name[Level1] = "Base"; level_name[Level2] = "Shift"; };
};
xkb_compatibility "pikes" {
interpret Any + Any { action = NoAction(); };
};
xkb_symbols "pikes" {
key <ESC> { type[Group1] = "ONE_LEVEL", [ Escape ] }; key <AE01> { type[Group1] = "TWO_LEVEL", [ 1, exclam ] }; key <AE02> { type[Group1] = "TWO_LEVEL", [ 2, at ] }; key <AE03> { type[Group1] = "TWO_LEVEL", [ 3, numbersign ] }; key <AE04> { type[Group1] = "TWO_LEVEL", [ 4, dollar ] }; key <AE05> { type[Group1] = "TWO_LEVEL", [ 5, percent ] }; key <AE06> { type[Group1] = "TWO_LEVEL", [ 6, asciicircum ] }; key <AE07> { type[Group1] = "TWO_LEVEL", [ 7, ampersand ] }; key <AE08> { type[Group1] = "TWO_LEVEL", [ 8, asterisk ] }; key <AE09> { type[Group1] = "TWO_LEVEL", [ 9, parenleft ] }; key <AE10> { type[Group1] = "TWO_LEVEL", [ 0, parenright ] }; key <AE11> { type[Group1] = "TWO_LEVEL", [ minus, underscore ] }; key <AE12> { type[Group1] = "TWO_LEVEL", [ equal, plus ] };
key <BKSP> { type[Group1] = "ONE_LEVEL", [ BackSpace ] }; key <TAB> { type[Group1] = "ONE_LEVEL", [ Tab ] }; key <AD01> { type[Group1] = "TWO_LEVEL", [ q, Q ] }; key <AD02> { type[Group1] = "TWO_LEVEL", [ w, W ] }; key <AD03> { type[Group1] = "TWO_LEVEL", [ e, E ] }; key <AD04> { type[Group1] = "TWO_LEVEL", [ r, R ] }; key <AD05> { type[Group1] = "TWO_LEVEL", [ t, T ] }; key <AD06> { type[Group1] = "TWO_LEVEL", [ y, Y ] }; key <AD07> { type[Group1] = "TWO_LEVEL", [ u, U ] }; key <AD08> { type[Group1] = "TWO_LEVEL", [ i, I ] }; key <AD09> { type[Group1] = "TWO_LEVEL", [ o, O ] }; key <AD10> { type[Group1] = "TWO_LEVEL", [ p, P ] }; key <AD11> { type[Group1] = "TWO_LEVEL", [ bracketleft, braceleft ] }; key <AD12> { type[Group1] = "TWO_LEVEL", [ bracketright, braceright ] };
key <RTRN> { type[Group1] = "ONE_LEVEL", [ Return ] }; key <LCTL> { type[Group1] = "ONE_LEVEL", [ Control_L ] }; key <AC01> { type[Group1] = "TWO_LEVEL", [ a, A ] }; key <AC02> { type[Group1] = "TWO_LEVEL", [ s, S ] }; key <AC03> { type[Group1] = "TWO_LEVEL", [ d, D ] }; key <AC04> { type[Group1] = "TWO_LEVEL", [ f, F ] }; key <AC05> { type[Group1] = "TWO_LEVEL", [ g, G ] }; key <AC06> { type[Group1] = "TWO_LEVEL", [ h, H ] }; key <AC07> { type[Group1] = "TWO_LEVEL", [ j, J ] }; key <AC08> { type[Group1] = "TWO_LEVEL", [ k, K ] }; key <AC09> { type[Group1] = "TWO_LEVEL", [ l, L ] }; key <AC10> { type[Group1] = "TWO_LEVEL", [ semicolon, colon ] }; key <AC11> { type[Group1] = "TWO_LEVEL", [ apostrophe, quotedbl ] }; key <TLDE> { type[Group1] = "TWO_LEVEL", [ grave, asciitilde ] }; key <LFSH> { type[Group1] = "ONE_LEVEL", [ Shift_L ] }; key <BKSL> { type[Group1] = "TWO_LEVEL", [ backslash, bar ] };
key <AB01> { type[Group1] = "TWO_LEVEL", [ z, Z ] }; key <AB02> { type[Group1] = "TWO_LEVEL", [ x, X ] }; key <AB03> { type[Group1] = "TWO_LEVEL", [ c, C ] }; key <AB04> { type[Group1] = "TWO_LEVEL", [ v, V ] }; key <AB05> { type[Group1] = "TWO_LEVEL", [ b, B ] }; key <AB06> { type[Group1] = "TWO_LEVEL", [ n, N ] }; key <AB07> { type[Group1] = "TWO_LEVEL", [ m, M ] }; key <AB08> { type[Group1] = "TWO_LEVEL", [ comma, less ] }; key <AB09> { type[Group1] = "TWO_LEVEL", [ period, greater ] }; key <AB10> { type[Group1] = "TWO_LEVEL", [ slash, question ] }; key <RTSH> { type[Group1] = "ONE_LEVEL", [ Shift_R ] }; key <LALT> { type[Group1] = "ONE_LEVEL", [ Alt_L ] }; key <RALT> { type[Group1] = "ONE_LEVEL", [ Alt_R ] }; key <SPCE> { type[Group1] = "ONE_LEVEL", [ space ] }; key <CAPS> { type[Group1] = "ONE_LEVEL", [ Caps_Lock ] };
key <FK01> { type[Group1] = "ONE_LEVEL", [ F1 ] }; key <FK02> { type[Group1] = "ONE_LEVEL", [ F2 ] }; key <FK03> { type[Group1] = "ONE_LEVEL", [ F3 ] }; key <FK04> { type[Group1] = "ONE_LEVEL", [ F4 ] }; key <FK05> { type[Group1] = "ONE_LEVEL", [ F5 ] }; key <FK06> { type[Group1] = "ONE_LEVEL", [ F6 ] }; key <FK07> { type[Group1] = "ONE_LEVEL", [ F7 ] }; key <FK08> { type[Group1] = "ONE_LEVEL", [ F8 ] }; key <FK09> { type[Group1] = "ONE_LEVEL", [ F9 ] }; key <FK10> { type[Group1] = "ONE_LEVEL", [ F10 ] }; key <FK11> { type[Group1] = "ONE_LEVEL", [ F11 ] }; key <FK12> { type[Group1] = "ONE_LEVEL", [ F12 ] };
key <PRSC> { type[Group1] = "ONE_LEVEL", [ Print ] }; key <PAUS> { type[Group1] = "ONE_LEVEL", [ Pause ] }; key <INS> { type[Group1] = "ONE_LEVEL", [ Insert ] }; key <HOME> { type[Group1] = "ONE_LEVEL", [ Home ] }; key <PGUP> { type[Group1] = "ONE_LEVEL", [ Prior ] }; key <DELE> { type[Group1] = "ONE_LEVEL", [ Delete ] }; key <END> { type[Group1] = "ONE_LEVEL", [ End ] }; key <PGDN> { type[Group1] = "ONE_LEVEL", [ Next ] }; key <UP> { type[Group1] = "ONE_LEVEL", [ Up ] }; key <LEFT> { type[Group1] = "ONE_LEVEL", [ Left ] }; key <RGHT> { type[Group1] = "ONE_LEVEL", [ Right ] }; key <DOWN> { type[Group1] = "ONE_LEVEL", [ Down ] }; key <COMP> { type[Group1] = "ONE_LEVEL", [ Menu ] };
key <NMLK> { type[Group1] = "ONE_LEVEL", [ Num_Lock ] }; key <SCLK> { type[Group1] = "ONE_LEVEL", [ Scroll_Lock ] }; key <KP7> { type[Group1] = "ONE_LEVEL", [ KP_7 ] }; key <KP8> { type[Group1] = "ONE_LEVEL", [ KP_8 ] }; key <KP9> { type[Group1] = "ONE_LEVEL", [ KP_9 ] }; key <KPSU> { type[Group1] = "ONE_LEVEL", [ KP_Subtract ] }; key <KP4> { type[Group1] = "ONE_LEVEL", [ KP_4 ] }; key <KP5> { type[Group1] = "ONE_LEVEL", [ KP_5 ] }; key <KP6> { type[Group1] = "ONE_LEVEL", [ KP_6 ] }; key <KPAD> { type[Group1] = "ONE_LEVEL", [ KP_Add ] }; key <KP1> { type[Group1] = "ONE_LEVEL", [ KP_1 ] }; key <KP2> { type[Group1] = "ONE_LEVEL", [ KP_2 ] }; key <KP3> { type[Group1] = "ONE_LEVEL", [ KP_3 ] }; key <KP0> { type[Group1] = "ONE_LEVEL", [ KP_0 ] }; key <KPDL> { type[Group1] = "ONE_LEVEL", [ KP_Decimal ] }; key <KPDV> { type[Group1] = "ONE_LEVEL", [ KP_Divide ] }; key <KPMU> { type[Group1] = "ONE_LEVEL", [ KP_Multiply ] }; key <KPEQ> { type[Group1] = "ONE_LEVEL", [ KP_Equal ] }; key <LWIN> { type[Group1] = "ONE_LEVEL", [ Super_L ] }; key <RWIN> { type[Group1] = "ONE_LEVEL", [ Super_R ] };
key <MUTE> { type[Group1] = "ONE_LEVEL", [ XF86AudioMute ] }; key <VOLD> { type[Group1] = "ONE_LEVEL", [ XF86AudioLowerVolume ] }; key <VOLU> { type[Group1] = "ONE_LEVEL", [ XF86AudioRaiseVolume ] }; key <POWR> { type[Group1] = "ONE_LEVEL", [ XF86PowerOff ] }; key <CALC> { type[Group1] = "ONE_LEVEL", [ XF86Calculator ] }; key <EJECT> { type[Group1] = "ONE_LEVEL", [ XF86Eject ] }; key <NEXT> { type[Group1] = "ONE_LEVEL", [ XF86AudioNext ] }; key <PLAY> { type[Group1] = "ONE_LEVEL", [ XF86AudioPlay ] }; key <PREV> { type[Group1] = "ONE_LEVEL", [ XF86AudioPrev ] }; key <STOP> { type[Group1] = "ONE_LEVEL", [ XF86AudioStop ] }; key <PAUSEABS> { type[Group1] = "ONE_LEVEL", [ XF86AudioPause ] }; key <BRID> { type[Group1] = "ONE_LEVEL", [ XF86MonBrightnessDown ] }; key <BRIU> { type[Group1] = "ONE_LEVEL", [ XF86MonBrightnessUp ] }; key <DISP> { type[Group1] = "ONE_LEVEL", [ XF86Display ] }; key <KBDLT> { type[Group1] = "ONE_LEVEL", [ XF86KbdLightOnOff ] }; key <KBDLD> { type[Group1] = "ONE_LEVEL", [ XF86KbdBrightnessDown ] }; key <KBDLU> { type[Group1] = "ONE_LEVEL", [ XF86KbdBrightnessUp ] }; key <MICM> { type[Group1] = "ONE_LEVEL", [ XF86AudioMicMute ] }; key <TPTOG> { type[Group1] = "ONE_LEVEL", [ XF86TouchpadToggle ] }; key <TPON> { type[Group1] = "ONE_LEVEL", [ XF86TouchpadOn ] }; key <TPOFF> { type[Group1] = "ONE_LEVEL", [ XF86TouchpadOff ] };
modifier_map Shift { <LFSH>, <RTSH> }; modifier_map Lock { <CAPS> }; modifier_map Control { <LCTL> }; modifier_map Mod1 { <LALT>, <RALT> }; modifier_map Mod2 { <NMLK> }; modifier_map Mod4 { <LWIN>, <RWIN> };
};
};
"#;

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write as _};
    use std::process::{Command, Stdio};

    fn hex_encode(bytes: &[u8]) -> String {
        const DIGITS: &[u8; 16] = b"0123456789abcdef";
        let mut out = String::with_capacity(bytes.len() * 2);
        for byte in bytes {
            out.push(DIGITS[(byte >> 4) as usize] as char);
            out.push(DIGITS[(byte & 15) as usize] as char);
        }
        out
    }

    fn install_text(state: &mut KeymapState, text: &[u8]) -> bool {
        let mut installed = false;
        let mut offset = 0;
        for chunk in text.chunks(MAX_KEYMAP_CHUNK_BYTES) {
            let hex = hex_encode(chunk);
            installed = state.accept_chunk(text.len(), offset, hex.as_bytes());
            offset += chunk.len();
        }
        installed
    }

    fn compiled_layout(layout: &str) -> String {
        let mut child = Command::new("xkbcli")
            .args(["compile-keymap", "--no-pretty", "--layout", layout])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn xkbcli compile-keymap");
        let mut stdout = child.stdout.take().expect("xkbcli stdout");
        let mut bytes = Vec::new();
        stdout.read_to_end(&mut bytes).expect("read xkbcli output");
        let mut attempts = 0u32;
        let exit = loop {
            match child.try_wait().expect("try_wait xkbcli") {
                Some(status) => break status,
                None => {
                    attempts += 1;
                    assert!(attempts < 1_000_000, "xkbcli did not exit");
                    std::thread::yield_now();
                }
            }
        };
        assert!(exit.success(), "xkbcli compile-keymap {layout} failed");
        while bytes.last() == Some(&0) {
            bytes.pop();
        }
        String::from_utf8(bytes).expect("compiled keymap utf8")
    }

    #[test]
    fn modifier_map_resolves_default_and_real_xkbcli_layouts() {
        let expected = ModifierMap {
            shift: 1,
            control: 4,
            alt: 8,
            super_mask: 64,
        };
        assert_eq!(
            ModifierMap::from_keymap(DEFAULT_KEYMAP_TEXT),
            Some(expected)
        );
        assert_eq!(expected.canonical(1 | 4 | 8 | 64 | 2 | 128), 1 | 4 | 8 | 64);
        assert_eq!(expected.canonical(64), 64);
        assert_eq!(
            ModifierMap {
                shift: 1,
                control: 4,
                alt: 8,
                super_mask: 0,
            }
            .canonical(64),
            0
        );
        for layout in ["us", "de"] {
            let text = compiled_layout(layout);
            let map = ModifierMap::from_keymap(&text).expect("modifier_map declarations");
            assert_eq!(map, expected, "layout {layout} modifier masks");
            let descriptor = KeymapDescriptor::new(text.as_bytes()).expect("descriptor");
            assert_eq!(
                descriptor.modifiers.canonical(64),
                64,
                "SUPER layout {layout}"
            );
        }
    }

    #[test]
    fn retained_descriptor_stages_atomically_retains_good_and_reuses_fresh_fds() {
        let mut state = KeymapState::new();
        assert!(install_text(&mut state, DEFAULT_KEYMAP_TEXT.as_bytes()));
        assert_eq!(state.generation(), 1);
        assert_eq!(state.installed_count(), 1);
        assert_eq!(state.canonical_modifiers(64), 64);
        let good = state.descriptor().expect("descriptor").size() as usize;

        // Invalid complete text is rejected atomically and keeps the descriptor.
        assert!(!install_text(&mut state, b"not a keymap"));
        assert_eq!(state.generation(), 1);
        assert_eq!(state.installed_count(), 1);
        assert_eq!(state.rejected_count(), 1);
        assert_eq!(state.last_error(), "keymap_structure");
        assert_eq!(
            state.descriptor().expect("descriptor").size() as usize,
            good
        );

        // Missing modifier declarations fail safely instead of guessing masks.
        let no_modifiers = b"xkb_keymap { xkb_symbols \"x\" { }; };";
        assert!(!install_text(&mut state, no_modifiers));
        assert_eq!(state.last_error(), "keymap_modifiers");
        assert_eq!(state.generation(), 1);

        // Overflow and offset-tagged staging reject without replacing good state.
        let hex = hex_encode(b"abcd");
        assert!(!state.accept_chunk(2, 0, hex.as_bytes()));
        assert_eq!(state.last_error(), "keymap_overflow");
        assert!(!state.accept_chunk(4, 2, b"6162"));
        assert_eq!(state.last_error(), "keymap_interrupted");
        assert_eq!(state.generation(), 1);

        // Explicit offsets: offset 0 starts/resets, mismatches and duplicates
        // reject and abandon, completion installs atomically and post-completion
        // chunks cannot append.
        let tiny = b"xkb_keymap { xkb_symbols \"t\" { }; modifier_map Shift { }; };";
        let part = tiny.len() / 3;
        let (first, rest) = tiny.split_at(part);
        let (second, third) = rest.split_at(part);
        assert!(!state.accept_chunk(tiny.len(), 0, hex_encode(first).as_bytes()));
        assert!(!state.accept_chunk(tiny.len(), part, hex_encode(second).as_bytes()));
        assert!(
            !state.accept_chunk(tiny.len(), part, hex_encode(second).as_bytes()),
            "duplicate offset rejected"
        );
        assert_eq!(state.last_error(), "keymap_offset");
        assert!(!state.accept_chunk(tiny.len(), part * 2, hex_encode(third).as_bytes()));
        assert_eq!(state.last_error(), "keymap_interrupted");
        assert!(!state.accept_chunk(tiny.len(), 0, hex_encode(first).as_bytes()));
        assert!(!state.accept_chunk(tiny.len(), part + 1, hex_encode(second).as_bytes()));
        assert_eq!(state.last_error(), "keymap_offset");
        assert!(install_text(&mut state, tiny));
        assert_eq!(state.generation(), 2);
        assert_eq!(state.installed_count(), 2);
        assert_eq!(state.last_error(), "-");
        assert!(!state.accept_chunk(tiny.len(), part, hex_encode(second).as_bytes()));
        assert_eq!(state.last_error(), "keymap_interrupted");
        assert_eq!(state.generation(), 2);

        // Lifecycle discard clears an incomplete transfer but retains the
        // active descriptor; stale continuation is then rejected.
        let rejected = state.rejected_count();
        assert!(!state.accept_chunk(tiny.len(), 0, hex_encode(first).as_bytes()));
        state.discard_pending();
        assert_eq!(state.rejected_count(), rejected + 1);
        assert_eq!(state.last_error(), "keymap_interrupted");
        assert_eq!(state.generation(), 2);
        state.discard_pending();
        assert_eq!(state.rejected_count(), rejected + 1);
        assert!(!state.accept_chunk(tiny.len(), part, hex_encode(second).as_bytes()));
        assert_eq!(state.last_error(), "keymap_interrupted");
        assert_eq!(state.generation(), 2);

        // Each send gets an independent offset; one reader cannot starve another.
        let good = state.descriptor().expect("descriptor").size() as usize;
        let descriptor = state.descriptor().expect("descriptor");
        let mut first = descriptor.fresh_fd().expect("first fresh fd");
        let mut drained = Vec::new();
        first.read_to_end(&mut drained).expect("drain first fd");
        assert_eq!(drained.len(), good);
        let mut second = descriptor.fresh_fd().expect("second fresh fd");
        let mut reused = vec![0u8; good];
        second.read_exact(&mut reused).expect("read second fd");
        assert_eq!(reused, drained);
    }

    #[test]
    fn text_keymap_is_bounded_one_level_and_real_xkbcommon_valid() {
        let keys = "aß @€\n\t";
        let sequence = [0u8, 1, 2, 3, 3, 2, 4, 5, 6];
        let descriptor = text_keymap(keys, &sequence).expect("text keymap descriptor");
        let mut file = descriptor.fresh_fd().expect("fresh fd");
        let mut text = String::new();
        file.read_to_string(&mut text).expect("read keymap text");
        assert_eq!(text.pop(), Some('\0'), "descriptor must be NUL-terminated");
        assert!(text.contains("minimum=8;maximum=783;<"), "{text}");
        assert!(text.contains("<K0>=776"), "{text}");
        assert!(text.contains("<K6>=782"), "{text}");
        assert!(text.contains("<M>=783"), "{text}");
        assert!(text.contains("type \"ONE_LEVEL\""), "{text}");
        for expected in [
            "[U0061]", "[U00DF]", "[U0020]", "[U0040]", "[U20AC]", "[Return]", "[Tab]",
        ] {
            assert!(text.contains(expected), "missing {expected}: {text}");
        }
        assert!(text.contains("modifier_map Shift {<M>};"), "{text}");
        assert!(!text.contains("key <K0> {type=\"ONE_LEVEL\",[U0061]};;"));
        let mut child = Command::new("xkbcli")
            .args(["compile-keymap", "--from-xkb", "-", "--test"])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn xkbcli compile-keymap");
        child
            .stdin
            .take()
            .expect("xkbcli stdin")
            .write_all(text.as_bytes())
            .expect("write text keymap");
        let output = child.wait_with_output().expect("wait xkbcli");
        assert!(
            output.status.success(),
            "text keymap failed xkbcommon: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(text_keymap("aa", &[0]).err(), Some("text_keymap_symbols"));
        assert_eq!(
            text_keymap("a\u{1}", &[0]).err(),
            Some("text_keymap_symbols")
        );
        assert_eq!(text_keymap("a", &[1]).err(), Some("text_keymap_sequence"));
        assert_eq!(text_keymap("", &[0]).err(), Some("text_keymap_bounds"));
        assert_eq!(text_keymap("a", &[]).err(), Some("text_keymap_bounds"));
    }
}
