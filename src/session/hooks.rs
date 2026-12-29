//! Lab-only synthetic input and fault-injection hooks (feature `lab-hooks`).
//!
//! This module is compiled only with the non-default `lab-hooks` Cargo feature.
//! Production/default builds contain no synthetic-input/fault command parser,
//! no fault-name strings and no test-only CLI options. The lab launcher enables
//! the feature for test/court/bench/fault commands; `./lab/run build` and
//! default clippy compile without it.

use super::*;
use crate::backend::worker::FAULT_NAMES;
use crate::core::journal::{FaultKind, InputCommandKind, InputOutcome, JournalEvent};

/// Test-only presenter failure injection kind. Never set unless explicitly
/// requested by the lab court; bounded and deterministic (no shell/path
/// evaluation).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TestPresenterFailKind {
    /// `spawn_worker` refuses before starting a worker process.
    Spawn,
    /// The spawned worker exits before Ready (`exit_start` fault).
    ExitStart,
}

impl TestPresenterFailKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Spawn => "spawn",
            Self::ExitStart => "exit_start",
        }
    }
}

/// Bounded lab-only supervisor court hook: simulate an authority process exit
/// shortly after serving a configured number of `status` responses.
#[derive(Clone, Copy, Debug)]
pub struct TestStatusExit {
    /// Remaining `status` responses to serve before arming the exit deadline.
    pub remaining: u32,
    /// When set, the authority exits with an error on the next loop iteration
    /// after this deadline (allows the response write to complete first).
    pub deadline: Option<Instant>,
}

impl TestStatusExit {
    pub fn new(remaining: u32) -> Self {
        Self {
            remaining,
            deadline: None,
        }
    }

    pub fn served_status(&mut self) {
        if self.deadline.is_some() {
            return;
        }
        if self.remaining > 0 {
            self.remaining -= 1;
            if self.remaining == 0 {
                self.deadline = Some(Instant::now() + Duration::from_millis(120));
            }
        }
    }

    pub fn due(&self, now: Instant) -> bool {
        self.deadline.is_some_and(|deadline| now >= deadline)
    }
}

/// Bounded lab-only supervisor court hook: after serving a configured number
/// of `status` responses, stop answering further `status` probes (the
/// connection closes without a response) while continuing normal authority
/// operation. Used to prove missed probes preserve the session.
#[derive(Clone, Copy, Debug)]
pub struct TestStatusStall {
    remaining: u32,
    stalled: bool,
}

impl TestStatusStall {
    pub fn new(remaining: u32) -> Self {
        Self {
            remaining,
            stalled: false,
        }
    }

    /// Returns true when this status request may be served.
    pub fn allow_status(&mut self) -> bool {
        if self.stalled {
            return false;
        }
        if self.remaining <= 1 {
            self.stalled = true;
        } else {
            self.remaining -= 1;
        }
        true
    }
}

/// Bounded test-only fault injected into spawns of one presenter mode.
/// `remaining` decrements for each matching spawn attempt until exhausted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TestPresenterFail {
    pub mode: PresenterMode,
    pub kind: TestPresenterFailKind,
    pub remaining: u32,
}

impl TestPresenterFail {
    /// Parse `MODE[:KIND][:COUNT]` with MODE software|accelerated|guest|nested,
    /// KIND spawn|exit_start, COUNT a positive bounded counter (default 1).
    pub fn parse(spec: &str) -> Result<Self, String> {
        let mut parts = spec.split(':');
        let mode = match parts.next() {
            Some("software") => PresenterMode::Software,
            Some("accelerated") => PresenterMode::Accelerated,
            Some("guest") => PresenterMode::Guest,
            Some("nested") => PresenterMode::Nested,
            Some(other) => return Err(format!("unknown presenter mode in test fault: {other}")),
            None => return Err("empty test presenter fault spec".to_string()),
        };
        let second = parts.next();
        let third = parts.next();
        if parts.next().is_some() {
            return Err(format!("invalid test presenter fault spec: {spec}"));
        }
        let parse_kind = |value: &str| match value {
            "spawn" => Some(TestPresenterFailKind::Spawn),
            "exit_start" | "exit" => Some(TestPresenterFailKind::ExitStart),
            _ => None,
        };
        let parse_count = |value: &str| {
            value
                .parse::<u32>()
                .ok()
                .filter(|count| *count > 0)
                .ok_or_else(|| format!("invalid test presenter fault count: {value}"))
        };
        let (kind, remaining) = match (second, third) {
            (None, None) => (TestPresenterFailKind::Spawn, 1),
            (Some(value), None) => match parse_kind(value) {
                Some(kind) => (kind, 1),
                None => (TestPresenterFailKind::Spawn, parse_count(value)?),
            },
            (Some(kind), Some(count)) => {
                let kind = parse_kind(kind)
                    .ok_or_else(|| format!("unknown test presenter fault kind: {kind}"))?;
                (kind, parse_count(count)?)
            }
            _ => unreachable!("split parts exhausted"),
        };
        Ok(Self {
            mode,
            kind,
            remaining,
        })
    }

    pub fn label(&self) -> String {
        format!(
            "{}:{}:{}",
            self.mode.label(),
            self.kind.label(),
            self.remaining
        )
    }
}

/// Deterministic output-establishment failure injection for tests.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutputFaultStage {
    /// Fail before creating the new epoch output file.
    Create,
    /// Fail after creating, before initializing (invalidating) its header.
    Invalidate,
    /// Fail after initializing, before publishing the output symlink.
    Publish,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OutputFault {
    pub stage: OutputFaultStage,
    /// Rotation attempts to fail; `0` fails every attempt.
    pub remaining: u32,
}

pub(super) fn parse_output_fault_spec(spec: &str) -> Result<OutputFault, String> {
    let mut parts = spec.splitn(2, ':');
    let stage = match parts.next() {
        Some("create") => OutputFaultStage::Create,
        Some("invalidate") => OutputFaultStage::Invalidate,
        Some("publish") => OutputFaultStage::Publish,
        _ => return Err(format!("unknown output fault stage: {spec}")),
    };
    let remaining = match parts.next() {
        None => 1,
        Some("always") => 0,
        Some(raw) => {
            let count: u32 = raw
                .parse()
                .map_err(|_| format!("invalid output fault count: {raw}"))?;
            if count == 0 {
                return Err("output fault count must be positive (use 'always')".to_string());
            }
            count
        }
    };
    Ok(OutputFault { stage, remaining })
}

pub(super) fn fault_kind(name: &str) -> FaultKind {
    match name {
        "exit_start" => FaultKind::ExitStart,
        "before_ready_pause" => FaultKind::BeforeReadyPause,
        "recv_pause" => FaultKind::RecvPause,
        "after_import_pause" => FaultKind::AfterImportPause,
        "before_completion_pause" => FaultKind::BeforeCompletionPause,
        "restore_pause" => FaultKind::RestorePause,
        "after_completion_pause" => FaultKind::AfterCompletionPause,
        "before_completion_duplicate" => FaultKind::DuplicateCompletion,
        "before_completion_stale_epoch" => FaultKind::StaleEpoch,
        "before_completion_stale_seq" => FaultKind::StaleSeq,
        "before_completion_stale_exit" => FaultKind::StaleExit,
        _ => FaultKind::Unknown,
    }
}

fn input_result_label(result: InputResult) -> &'static str {
    match result {
        InputResult::Applied => "applied",
        InputResult::NoFocus => "no-focus",
        InputResult::Duplicate => "duplicate",
        InputResult::Limit => "limit",
        InputResult::Ignored => "ignored",
        InputResult::Consumed => "consumed",
    }
}

impl SessionState {
    pub(super) fn note_test_status_served(&mut self) {
        if let Some(exit) = self.worker.test_status_exit.as_mut() {
            exit.served_status();
        }
    }

    pub(super) fn note_test_status_request(&mut self) -> bool {
        if let Some(stall) = self.worker.test_status_stall.as_mut() {
            if !stall.allow_status() {
                return false;
            }
        }
        true
    }

    pub(super) fn test_status_exit_due(&self, now: Instant) -> bool {
        self.worker
            .test_status_exit
            .as_ref()
            .is_some_and(|exit| exit.due(now))
    }

    /// Dispatch one lab-only control command. Returns `None` when the command
    /// is not a hook command so production control dispatch handles it.
    pub(super) fn execute_hook_control(
        &mut self,
        command: &str,
        peer: Option<ControlPeer>,
    ) -> Option<String> {
        let mut parts = command.split_whitespace();
        let name = parts.next()?;
        let response = match name {
            "arm-fault" => {
                let fault_name = parts.next().unwrap_or("");
                if fault_name.is_empty() || fault_name == "none" {
                    self.worker.pending_fault = None;
                    "ok cleared\n".to_string()
                } else if !FAULT_NAMES.contains(&fault_name) {
                    "err unknown fault\n".to_string()
                } else {
                    self.worker.pending_fault = Some(fault_name.to_string());
                    format!("ok armed {fault_name}\n")
                }
            }
            "arm-output-fault" => {
                let spec = parts.next().unwrap_or("");
                match parse_output_fault_spec(spec) {
                    Ok(fault) => {
                        self.output_fault = Some(fault);
                        format!("ok armed output fault {spec}\n")
                    }
                    Err(e) => format!("err {e}\n"),
                }
            }
            "synthetic-key" => {
                let key = parts.next().and_then(|value| value.parse::<u32>().ok());
                let direction = parts.next();
                let pressed = match direction {
                    Some("pressed") => Some(true),
                    Some("released") => Some(false),
                    _ => None,
                };
                let (Some(key), Some(pressed), None) = (key, pressed, parts.next()) else {
                    self.note_input_rejected(InputCommandKind::Key);
                    return Some("err usage: synthetic-key KEYCODE pressed|released\n".to_string());
                };
                self.note_idle_activity();
                match self.synthetic_key(key, pressed) {
                    Ok(InputResult::Applied) => {
                        self.synthetic_input_events = self.synthetic_input_events.saturating_add(1);
                        self.note_input_injection(InputCommandKind::Key, InputOutcome::Applied);
                        "ok synthetic-key applied\n".to_string()
                    }
                    Ok(InputResult::Consumed) => {
                        self.synthetic_input_events = self.synthetic_input_events.saturating_add(1);
                        self.note_input_injection(InputCommandKind::Key, InputOutcome::Consumed);
                        "ok synthetic-key consumed\n".to_string()
                    }
                    Ok(result) => {
                        self.synthetic_input_ignored =
                            self.synthetic_input_ignored.saturating_add(1);
                        self.note_input_injection(InputCommandKind::Key, input_outcome(result));
                        format!("ok synthetic-key {}\n", input_result_label(result))
                    }
                    Err(err) => {
                        self.note_input_rejected(InputCommandKind::Key);
                        format!("err {err}\n")
                    }
                }
            }
            "synthetic-modifiers" => {
                let values: Option<Vec<u32>> = (0..4)
                    .map(|_| parts.next().and_then(|value| value.parse::<u32>().ok()))
                    .collect();
                let Some(values) = values else {
                    self.note_input_rejected(InputCommandKind::Modifiers);
                    return Some(
                        "err usage: synthetic-modifiers DEPRESSED LATCHED LOCKED GROUP\n"
                            .to_string(),
                    );
                };
                self.note_idle_activity();
                let result = self.synthetic_modifiers(values[0], values[1], values[2], values[3]);
                if result == InputResult::Applied {
                    self.synthetic_input_events = self.synthetic_input_events.saturating_add(1);
                    self.note_input_injection(InputCommandKind::Modifiers, InputOutcome::Applied);
                    "ok synthetic-modifiers applied\n".to_string()
                } else {
                    self.synthetic_input_ignored = self.synthetic_input_ignored.saturating_add(1);
                    self.note_input_injection(InputCommandKind::Modifiers, input_outcome(result));
                    format!("ok synthetic-modifiers {}\n", input_result_label(result))
                }
            }
            "synthetic-pointer-move" => {
                let x = parts.next().and_then(|value| value.parse::<i32>().ok());
                let y = parts.next().and_then(|value| value.parse::<i32>().ok());
                let (Some(x), Some(y), None) = (x, y, parts.next()) else {
                    self.note_input_rejected(InputCommandKind::PointerMove);
                    return Some("err usage: synthetic-pointer-move X Y\n".to_string());
                };
                self.note_idle_activity();
                match self.synthetic_pointer_move(x, y) {
                    Ok(()) => {
                        self.synthetic_input_events = self.synthetic_input_events.saturating_add(1);
                        self.note_input_injection(
                            InputCommandKind::PointerMove,
                            InputOutcome::Applied,
                        );
                        "ok synthetic-pointer-move applied\n".to_string()
                    }
                    Err(err) => {
                        self.note_input_rejected(InputCommandKind::PointerMove);
                        format!("err {err}\n")
                    }
                }
            }
            "synthetic-pointer-button" => {
                let button = parts.next().and_then(|value| value.parse::<u32>().ok());
                let pressed = match parts.next() {
                    Some("pressed") => Some(true),
                    Some("released") => Some(false),
                    _ => None,
                };
                let (Some(button), Some(pressed), None) = (button, pressed, parts.next()) else {
                    self.note_input_rejected(InputCommandKind::PointerButton);
                    return Some(
                        "err usage: synthetic-pointer-button BUTTON pressed|released\n".to_string(),
                    );
                };
                self.note_idle_activity();
                match self.synthetic_pointer_button(button, pressed) {
                    Ok(InputResult::Applied) => {
                        self.synthetic_input_events = self.synthetic_input_events.saturating_add(1);
                        self.note_input_injection(
                            InputCommandKind::PointerButton,
                            InputOutcome::Applied,
                        );
                        "ok synthetic-pointer-button applied\n".to_string()
                    }
                    Ok(result) => {
                        self.synthetic_input_ignored =
                            self.synthetic_input_ignored.saturating_add(1);
                        self.note_input_injection(
                            InputCommandKind::PointerButton,
                            input_outcome(result),
                        );
                        format!(
                            "ok synthetic-pointer-button {}\n",
                            input_result_label(result)
                        )
                    }
                    Err(err) => {
                        self.note_input_rejected(InputCommandKind::PointerButton);
                        format!("err {err}\n")
                    }
                }
            }
            "synthetic-pointer-axis" => {
                let axis = parts.next().and_then(|value| value.parse::<u32>().ok());
                let value = parts.next().and_then(|value| value.parse::<f64>().ok());
                let (Some(axis), Some(value), None) = (axis, value, parts.next()) else {
                    self.note_input_rejected(InputCommandKind::PointerAxis);
                    return Some("err usage: synthetic-pointer-axis AXIS VALUE\n".to_string());
                };
                self.note_idle_activity();
                match self.synthetic_pointer_axis(axis, value) {
                    Ok(InputResult::Applied) => {
                        self.synthetic_input_events = self.synthetic_input_events.saturating_add(1);
                        self.note_input_injection(
                            InputCommandKind::PointerAxis,
                            InputOutcome::Applied,
                        );
                        "ok synthetic-pointer-axis applied\n".to_string()
                    }
                    Ok(result) => {
                        self.synthetic_input_ignored =
                            self.synthetic_input_ignored.saturating_add(1);
                        self.note_input_injection(
                            InputCommandKind::PointerAxis,
                            input_outcome(result),
                        );
                        format!("ok synthetic-pointer-axis {}\n", input_result_label(result))
                    }
                    Err(err) => {
                        self.note_input_rejected(InputCommandKind::PointerAxis);
                        format!("err {err}\n")
                    }
                }
            }
            "release-fault" => {
                let result = match &self.worker.current_fault_marker {
                    Some(marker) => {
                        let mut release = marker.as_os_str().to_os_string();
                        release.push(".release");
                        Some(fs::write(PathBuf::from(release), b"go\n"))
                    }
                    None => None,
                };
                match result {
                    Some(Ok(())) => {
                        self.record_journal(JournalEvent::FaultReleased { released: true });
                        "ok released\n".to_string()
                    }
                    Some(Err(e)) => {
                        self.record_journal(JournalEvent::FaultReleased { released: false });
                        format!("err {e}\n")
                    }
                    None => {
                        self.record_journal(JournalEvent::FaultReleased { released: false });
                        "err no fault marker\n".to_string()
                    }
                }
            }
            "test-presenter-fail" => {
                let spec = parts.next().unwrap_or("");
                if parts.next().is_some() {
                    return Some(
                        "err usage: test-presenter-fail MODE[:KIND][:COUNT]|none\n".to_string(),
                    );
                }
                if spec.is_empty() || spec == "none" || spec == "off" {
                    self.worker.test_presenter_fail = None;
                    "ok test-presenter-fail cleared\n".to_string()
                } else {
                    match TestPresenterFail::parse(spec) {
                        Ok(fail) => {
                            self.worker.test_presenter_fail = Some(fail);
                            format!("ok test-presenter-fail {spec}\n")
                        }
                        Err(e) => format!("err {e}\n"),
                    }
                }
            }
            _ => return None,
        };
        let _ = peer;
        Some(response)
    }
}
