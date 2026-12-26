//! Pure typed native keybinding records for the opt-in authority WM.
//!
//! The persistent authority owns the active binding table. Configuration is
//! translated outside the authority by the external compatibility adapter and
//! installed atomically as validated records:
//!
//! - chord: XKB modifier mask (Shift/Control/Alt/Super) plus a Linux input
//!   keycode supported by the authority's static keymap;
//! - action: a closed enum of native WM commands or a bounded opaque alias
//!   token that the authority forwards asynchronously to the adapter.
//!
//! No Lua, command string, shell text or arbitrary dispatch is represented
//! here. Hardcoded `Alt` shortcuts remain the fallback for chords not
//! overridden by installed records; a configured record for the same chord
//! shadows the default. Duplicate chords inside one installation are rejected,
//! and an invalid installation leaves the previous table intact.
#![deny(unsafe_code)]

use std::collections::BTreeSet;

use super::wm::{WmCommand, MOD_ALT, MOD_CONTROL, MOD_SHIFT, WORKSPACE_COUNT};

/// XKB `Mod4` (Super/Logo) modifier bit as delivered in depressed modifiers.
pub const MOD_SUPER: u32 = 1 << 6;
/// Modifier bits accepted in validated binding chords.
pub const MOD_ALLOWED_MASK: u32 = MOD_SHIFT | MOD_CONTROL | MOD_ALT | MOD_SUPER;

/// Bounded number of installed configured binding records.
pub const MAX_BINDINGS: usize = 128;
/// Bounded opaque adapter dispatch alias length (ASCII token).
pub const MAX_ALIAS_BYTES: usize = 64;

/// Closed native action plus adapter alias dispatch action.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BindingAction {
    Native(WmCommand),
    DispatchAlias(String),
}

/// One validated configured keybinding record.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BindingRecord {
    pub keycode: u32,
    pub modifiers: u32,
    pub action: BindingAction,
}

/// Validation/installation failure reasons (bounded labels for IPC/status).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BindError {
    TooManyBindings,
    DuplicateChord,
    InvalidModifiers,
    InvalidKeycode,
    InvalidAction,
    InvalidAlias,
    InvalidWorkspace,
}

impl BindError {
    pub fn label(self) -> &'static str {
        match self {
            Self::TooManyBindings => "too_many_bindings",
            Self::DuplicateChord => "duplicate_chord",
            Self::InvalidModifiers => "invalid_modifiers",
            Self::InvalidKeycode => "invalid_keycode",
            Self::InvalidAction => "invalid_action",
            Self::InvalidAlias => "invalid_alias",
            Self::InvalidWorkspace => "invalid_workspace",
        }
    }
}

/// Successful installation summary (authority generations are monotonic).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InstallSummary {
    pub generation: u64,
    pub records: usize,
    pub native: usize,
    pub aliases: usize,
}

/// Whether a Linux input keycode is present in the authority's static keymap.
/// Includes US letters/digits/punctuation, modifiers, Escape/Tab/Return/
/// BackSpace/Space/Caps Lock and the four arrow keys added for the WM subset.
pub fn supported_keycode(keycode: u32) -> bool {
    matches!(keycode, 1..=54 | 56..=58 | 103 | 105 | 106 | 108)
}

/// Validate a modifier mask and a keycode for a binding chord.
pub fn validate_chord(keycode: u32, modifiers: u32) -> Result<(), BindError> {
    if modifiers == 0 || modifiers & !MOD_ALLOWED_MASK != 0 {
        return Err(BindError::InvalidModifiers);
    }
    if !supported_keycode(keycode) {
        return Err(BindError::InvalidKeycode);
    }
    Ok(())
}

/// Validate an opaque adapter dispatch alias token.
pub fn validate_alias(alias: &str) -> Result<(), BindError> {
    if alias.is_empty()
        || alias.len() > MAX_ALIAS_BYTES
        || !alias
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
    {
        return Err(BindError::InvalidAlias);
    }
    Ok(())
}

/// Parse an authority-side action token into the closed action enum.
/// Native tokens: `focus_prev`, `focus_next`, `swap_prev`, `swap_next`,
/// `workspace:<0-based N>`, `move_workspace:<0-based N>`.
pub fn parse_action_token(token: &str) -> Result<BindingAction, BindError> {
    let command = match token {
        "focus_prev" => WmCommand::FocusPrev,
        "focus_next" => WmCommand::FocusNext,
        "swap_prev" => WmCommand::SwapPrev,
        "swap_next" => WmCommand::SwapNext,
        other => {
            if let Some(raw) = other.strip_prefix("workspace:") {
                let n = parse_workspace(raw)?;
                WmCommand::SwitchWorkspace(n)
            } else if let Some(raw) = other.strip_prefix("move_workspace:") {
                let n = parse_workspace(raw)?;
                WmCommand::MoveFocusedToWorkspace(n)
            } else {
                return Err(BindError::InvalidAction);
            }
        }
    };
    validate_native_command(command)?;
    Ok(BindingAction::Native(command))
}

fn parse_workspace(raw: &str) -> Result<usize, BindError> {
    if raw.is_empty() || !raw.bytes().all(|b| b.is_ascii_digit()) {
        return Err(BindError::InvalidWorkspace);
    }
    let value: usize = raw.parse().map_err(|_| BindError::InvalidWorkspace)?;
    if value >= WORKSPACE_COUNT {
        return Err(BindError::InvalidWorkspace);
    }
    Ok(value)
}

fn validate_native_command(command: WmCommand) -> Result<(), BindError> {
    match command {
        WmCommand::SwitchWorkspace(n) | WmCommand::MoveFocusedToWorkspace(n) => {
            if n >= WORKSPACE_COUNT {
                return Err(BindError::InvalidWorkspace);
            }
        }
        WmCommand::FocusPrev | WmCommand::FocusNext | WmCommand::SwapPrev | WmCommand::SwapNext => {
        }
    }
    Ok(())
}

/// Authority-owned active configured binding table. Empty until one
/// installation succeeds; the hardcoded default shortcuts remain a separate
/// fallback checked by the session after configured records.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BindingTable {
    records: Vec<BindingRecord>,
    installed: bool,
    generation: u64,
    rejected: u64,
    native: usize,
    aliases: usize,
    last_error: Option<&'static str>,
}

impl Default for BindingTable {
    fn default() -> Self {
        Self::new()
    }
}

impl BindingTable {
    pub fn new() -> Self {
        Self {
            records: Vec::new(),
            installed: false,
            generation: 0,
            rejected: 0,
            native: 0,
            aliases: 0,
            last_error: None,
        }
    }

    /// Validate and atomically install a complete configured record set.
    /// On any validation failure the previous records and counters remain.
    pub fn install(&mut self, records: Vec<BindingRecord>) -> Result<InstallSummary, BindError> {
        match Self::validate_all(&records) {
            Ok(()) => {
                let native = records
                    .iter()
                    .filter(|r| matches!(r.action, BindingAction::Native(_)))
                    .count();
                let aliases = records.len() - native;
                self.records = records;
                self.installed = true;
                self.generation = self.generation.saturating_add(1);
                self.native = native;
                self.aliases = aliases;
                self.last_error = None;
                Ok(InstallSummary {
                    generation: self.generation,
                    records: self.records.len(),
                    native,
                    aliases,
                })
            }
            Err(err) => {
                self.rejected = self.rejected.saturating_add(1);
                self.last_error = Some(err.label());
                Err(err)
            }
        }
    }

    fn validate_all(records: &[BindingRecord]) -> Result<(), BindError> {
        if records.len() > MAX_BINDINGS {
            return Err(BindError::TooManyBindings);
        }
        let mut chords = BTreeSet::new();
        for record in records {
            validate_chord(record.keycode, record.modifiers)?;
            if !chords.insert((record.modifiers, record.keycode)) {
                return Err(BindError::DuplicateChord);
            }
            match &record.action {
                BindingAction::Native(command) => validate_native_command(*command)?,
                BindingAction::DispatchAlias(alias) => validate_alias(alias)?,
            }
        }
        Ok(())
    }

    /// Match an exact configured chord; extra modifier bits outside the
    /// supported mask (e.g. CapsLock/NumLock) are ignored.
    pub fn match_action(&self, keycode: u32, depressed: u32) -> Option<BindingAction> {
        if !self.installed {
            return None;
        }
        let mask = depressed & MOD_ALLOWED_MASK;
        self.records
            .iter()
            .find(|record| record.keycode == keycode && record.modifiers == mask)
            .map(|record| record.action.clone())
    }

    pub fn is_installed(&self) -> bool {
        self.installed
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn records(&self) -> &[BindingRecord] {
        &self.records
    }

    pub fn record_count(&self) -> usize {
        self.records.len()
    }

    pub fn native_count(&self) -> usize {
        self.native
    }

    pub fn alias_count(&self) -> usize {
        self.aliases
    }

    pub fn rejected_count(&self) -> u64 {
        self.rejected
    }

    pub fn last_error(&self) -> Option<&'static str> {
        self.last_error
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn native(keycode: u32, modifiers: u32, command: WmCommand) -> BindingRecord {
        BindingRecord {
            keycode,
            modifiers,
            action: BindingAction::Native(command),
        }
    }

    #[test]
    fn installs_native_and_alias_records_atomically() {
        let mut table = BindingTable::new();
        assert!(!table.is_installed());
        assert_eq!(table.match_action(28, MOD_SUPER), None);
        let summary = table
            .install(vec![
                native(28, MOD_SUPER, WmCommand::FocusNext),
                native(105, MOD_SUPER, WmCommand::FocusPrev),
                native(2, MOD_SUPER | MOD_SHIFT, WmCommand::SwitchWorkspace(0)),
                BindingRecord {
                    keycode: 57,
                    modifiers: MOD_SUPER,
                    action: BindingAction::DispatchAlias("c0".to_string()),
                },
            ])
            .expect("valid install");
        assert_eq!(summary.generation, 1);
        assert_eq!(summary.records, 4);
        assert_eq!(summary.native, 3);
        assert_eq!(summary.aliases, 1);
        assert!(table.is_installed());
        assert_eq!(
            table.match_action(28, MOD_SUPER),
            Some(BindingAction::Native(WmCommand::FocusNext))
        );
        // Extra unsupported bits are masked out; missing/extra supported bits differ.
        assert_eq!(
            table.match_action(28, MOD_SUPER | (1 << 7)),
            Some(BindingAction::Native(WmCommand::FocusNext))
        );
        assert_eq!(table.match_action(28, MOD_SUPER | MOD_SHIFT), None);
        assert_eq!(
            table.match_action(57, MOD_SUPER),
            Some(BindingAction::DispatchAlias("c0".to_string()))
        );
        // Second valid install replaces the first and advances the generation.
        let summary = table
            .install(vec![native(106, MOD_SUPER, WmCommand::SwapNext)])
            .expect("replacement install");
        assert_eq!(summary.generation, 2);
        assert_eq!(table.match_action(28, MOD_SUPER), None);
        assert_eq!(
            table.match_action(106, MOD_SUPER),
            Some(BindingAction::Native(WmCommand::SwapNext))
        );
    }

    #[test]
    fn invalid_install_keeps_last_known_good() {
        let mut table = BindingTable::new();
        table
            .install(vec![native(28, MOD_SUPER, WmCommand::FocusNext)])
            .expect("initial install");
        let before = table.clone();
        // Duplicate chord.
        assert_eq!(
            table.install(vec![
                native(28, MOD_SUPER, WmCommand::FocusNext),
                native(28, MOD_SUPER, WmCommand::FocusPrev),
            ]),
            Err(BindError::DuplicateChord)
        );
        assert_eq!(table.records(), before.records());
        assert_eq!(table.generation(), 1);
        assert_eq!(table.rejected_count(), 1);
        assert_eq!(table.last_error(), Some("duplicate_chord"));
        assert_eq!(
            table.match_action(28, MOD_SUPER),
            Some(BindingAction::Native(WmCommand::FocusNext))
        );
        // Over bounds.
        let too_many: Vec<BindingRecord> = (0..=MAX_BINDINGS as u32)
            .map(|i| {
                let keycode = [30, 31, 32][(i % 3) as usize];
                native(keycode, MOD_SUPER | (1 << 10), WmCommand::FocusNext)
            })
            .collect();
        assert_eq!(table.install(too_many), Err(BindError::TooManyBindings));
        // Bad keycode/modifier/action/alias/workspace all reject atomically.
        assert_eq!(
            table.install(vec![native(9999, MOD_SUPER, WmCommand::FocusNext)]),
            Err(BindError::InvalidKeycode)
        );
        assert_eq!(
            table.install(vec![native(
                28,
                MOD_SUPER | (1 << 20),
                WmCommand::FocusNext
            )]),
            Err(BindError::InvalidModifiers)
        );
        assert_eq!(
            table.install(vec![native(28, 0, WmCommand::FocusNext)]),
            Err(BindError::InvalidModifiers)
        );
        assert_eq!(
            table.install(vec![native(
                28,
                MOD_SUPER,
                WmCommand::SwitchWorkspace(WORKSPACE_COUNT)
            )]),
            Err(BindError::InvalidWorkspace)
        );
        for alias in [
            "",
            "has space",
            "slash/alias",
            &"a".repeat(MAX_ALIAS_BYTES + 1),
        ] {
            assert_eq!(
                table.install(vec![BindingRecord {
                    keycode: 28,
                    modifiers: MOD_SUPER,
                    action: BindingAction::DispatchAlias(alias.to_string()),
                }]),
                Err(BindError::InvalidAlias)
            );
        }
        assert_eq!(table.generation(), 1);
        assert_eq!(
            table.match_action(28, MOD_SUPER),
            Some(before.records()[0].action.clone())
        );
    }

    #[test]
    fn action_tokens_are_closed_and_bounded() {
        assert_eq!(
            parse_action_token("focus_prev"),
            Ok(BindingAction::Native(WmCommand::FocusPrev))
        );
        assert_eq!(
            parse_action_token("focus_next"),
            Ok(BindingAction::Native(WmCommand::FocusNext))
        );
        assert_eq!(
            parse_action_token("swap_prev"),
            Ok(BindingAction::Native(WmCommand::SwapPrev))
        );
        assert_eq!(
            parse_action_token("swap_next"),
            Ok(BindingAction::Native(WmCommand::SwapNext))
        );
        assert_eq!(
            parse_action_token("workspace:0"),
            Ok(BindingAction::Native(WmCommand::SwitchWorkspace(0)))
        );
        assert_eq!(
            parse_action_token("move_workspace:2"),
            Ok(BindingAction::Native(WmCommand::MoveFocusedToWorkspace(2)))
        );
        assert_eq!(
            parse_action_token("workspace:3"),
            Err(BindError::InvalidWorkspace)
        );
        assert_eq!(
            parse_action_token("workspace:-1"),
            Err(BindError::InvalidWorkspace)
        );
        assert_eq!(
            parse_action_token("move_workspace:x"),
            Err(BindError::InvalidWorkspace)
        );
        assert_eq!(parse_action_token("exec:rm"), Err(BindError::InvalidAction));
        assert_eq!(parse_action_token(""), Err(BindError::InvalidAction));
        assert_eq!(
            parse_action_token("workspace:999999999999999999999999"),
            Err(BindError::InvalidWorkspace)
        );
    }

    #[test]
    fn keycode_support_matches_static_keymap_subset() {
        for key in [1, 2, 28, 30, 42, 54, 56, 57, 58, 103, 105, 106, 108] {
            assert!(supported_keycode(key), "keycode {key} should be supported");
        }
        for key in [0, 55, 59, 60, 104, 107, 255, 1000] {
            assert!(!supported_keycode(key), "keycode {key} should be rejected");
        }
    }
}
