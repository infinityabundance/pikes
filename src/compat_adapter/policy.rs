//! Bounded adapter-side evaluation of ordered pre-map window-rule policies.
//! Uses the closed whole-string matcher in `rule_match.rs` and emits only the
//! closed typed fields of `protocol::PolicyResult`; unsupported properties are
//! counted per rule and per match instead of approximated.

#![allow(dead_code)]

use crate::protocol::{
    valid_rule_name, valid_rule_tag, valid_rule_workspace, PolicyMode, PolicyRequest, PolicyResult,
    RuleProps, WindowRule, MAX_OPACITY_MILLI, MAX_RULE_TAGS, MAX_RULE_TAG_TOTAL_BYTES,
};
use crate::rule_expr::{self, ExprVars};
use crate::rule_match::RuleMatcher;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WorkspaceMatch {
    Exact(u32),
    Range(u32, u32),
}

impl WorkspaceMatch {
    fn matches(self, workspace: u32) -> bool {
        match self {
            Self::Exact(slot) => workspace == slot,
            Self::Range(from, to) => workspace >= from && workspace <= to,
        }
    }
}

pub struct CompiledRule {
    pub name: String,
    class: Option<RuleMatcher>,
    title: Option<RuleMatcher>,
    initial_title: Option<RuleMatcher>,
    workspace: Option<WorkspaceMatch>,
    modal: Option<bool>,
    match_tag: String,
    tag: String,
    props: RuleProps,
}

fn parse_workspace_match(text: &str) -> Result<Option<WorkspaceMatch>, &'static str> {
    if text.is_empty() {
        return Ok(None);
    }
    if !valid_rule_workspace(text) {
        return Err("workspace_unsupported");
    }
    if let Some(rest) = text.strip_prefix("r[") {
        let inner = rest.strip_suffix(']').ok_or("workspace_unsupported")?;
        let (from, to) = inner.split_once('-').ok_or("workspace_unsupported")?;
        let from: u32 = from.parse().map_err(|_| "workspace_unsupported")?;
        let to: u32 = to.parse().map_err(|_| "workspace_unsupported")?;
        return Ok(Some(WorkspaceMatch::Range(from, to)));
    }
    let slot: u32 = text.parse().map_err(|_| "workspace_unsupported")?;
    Ok(Some(WorkspaceMatch::Exact(slot)))
}

fn compile_rule(rule: &WindowRule) -> Result<CompiledRule, &'static str> {
    if !rule.enabled {
        return Err("disabled");
    }
    if !rule.name.is_empty() && !valid_rule_name(&rule.name) {
        return Err("invalid_name");
    }
    let compile = |text: &str| -> Result<Option<RuleMatcher>, &'static str> {
        if text.is_empty() {
            Ok(None)
        } else {
            RuleMatcher::compile(text).map(Some)
        }
    };
    let class = compile(&rule.match_class)?;
    let title = compile(&rule.match_title)?;
    let initial_title = compile(&rule.match_initial_title)?;
    let workspace = parse_workspace_match(&rule.match_workspace)?;
    if !rule.tag.is_empty() {
        let name = rule.tag.get(1..).unwrap_or("");
        if !(rule.tag.starts_with('+') || rule.tag.starts_with('-'))
            || !valid_rule_tag(name)
            || name.ends_with('*')
        {
            return Err("invalid_tag");
        }
    }
    Ok(CompiledRule {
        name: rule.name.clone(),
        class,
        title,
        initial_title,
        workspace,
        modal: rule.match_modal,
        match_tag: rule.match_tag.clone(),
        tag: rule.tag.clone(),
        props: rule.props.clone(),
    })
}

fn push_or_replace(out: &mut Vec<CompiledRule>, compiled: CompiledRule) {
    if !compiled.name.is_empty() {
        if let Some(existing) = out.iter_mut().find(|rule| rule.name == compiled.name) {
            *existing = compiled;
            return;
        }
    }
    out.push(compiled);
}

pub fn compile_rules(rules: &[WindowRule]) -> (Vec<CompiledRule>, usize) {
    let mut out: Vec<CompiledRule> = Vec::with_capacity(rules.len());
    let mut rejected = 0usize;
    for rule in rules {
        if !rule.name.is_empty() && !rule.enabled {
            out.retain(|entry| entry.name != rule.name);
            continue;
        }
        match compile_rule(rule) {
            Ok(compiled) => push_or_replace(&mut out, compiled),
            Err(_) => rejected += 1,
        }
    }
    (out, rejected)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RuleUpdate {
    Added,
    Replaced,
    Disabled,
    Missing,
}

impl RuleUpdate {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Added => "added",
            Self::Replaced => "replaced",
            Self::Disabled => "disabled",
            Self::Missing => "missing",
        }
    }
}

/// Apply one runtime named rule update: replace by name, append within the
/// closed rule bound, or remove an existing named rule when `enabled=false`.
pub fn update_named_rule(
    rules: &mut Vec<CompiledRule>,
    rule: &WindowRule,
    max: usize,
) -> Result<RuleUpdate, &'static str> {
    if !valid_rule_name(&rule.name) {
        return Err("invalid_name");
    }
    if !rule.enabled {
        let before = rules.len();
        rules.retain(|entry| entry.name != rule.name);
        return Ok(if rules.len() == before {
            RuleUpdate::Missing
        } else {
            RuleUpdate::Disabled
        });
    }
    let compiled = compile_rule(rule)?;
    if let Some(existing) = rules.iter_mut().find(|entry| entry.name == rule.name) {
        *existing = compiled;
        return Ok(RuleUpdate::Replaced);
    }
    if rules.len() >= max {
        return Err("limit");
    }
    rules.push(compiled);
    Ok(RuleUpdate::Added)
}

fn resolve_size(
    props: Option<&RuleProps>,
    vars: &ExprVars,
    unsupported: &mut u32,
    deferred: &mut bool,
) -> Option<(u32, u32)> {
    let props = props?;
    if let Some(size) = props.size {
        return Some(size);
    }
    let expr = props.size_expr.as_ref()?;
    match rule_expr::evaluate_size_pair(expr, vars) {
        Ok(size) => Some(size),
        Err(error) if error == rule_expr::WINDOW_SIZE_UNKNOWN => {
            *deferred = true;
            None
        }
        Err(_) => {
            *unsupported = unsupported.saturating_add(1);
            None
        }
    }
}

fn resolve_move(
    props: Option<&RuleProps>,
    vars: &ExprVars,
    unsupported: &mut u32,
    deferred: &mut bool,
) -> Option<(i32, i32)> {
    let props = props?;
    if let Some(move_to) = props.move_to {
        return Some(move_to);
    }
    let expr = props.move_expr.as_ref()?;
    match rule_expr::evaluate_move_pair(expr, vars) {
        Ok(move_to) => Some(move_to),
        Err(error) if error == rule_expr::WINDOW_SIZE_UNKNOWN => {
            *deferred = true;
            None
        }
        Err(_) => {
            *unsupported = unsupported.saturating_add(1);
            None
        }
    }
}

fn tag_present(tags: &[String], wanted: &str) -> bool {
    tags.iter()
        .any(|tag| tag == wanted || tag.trim_end_matches('*') == wanted)
}

fn tag_total_bytes(tags: &[String]) -> usize {
    tags.iter().map(String::len).sum()
}

fn apply_tag(tags: &mut Vec<String>, spec: &str, unsupported: &mut u32) -> bool {
    let Some(name) = spec.get(1..) else {
        *unsupported = unsupported.saturating_add(1);
        return false;
    };
    if spec.starts_with('+') {
        if tag_present(tags, name) {
            return true;
        }
        let stored = format!("{name}*");
        if tags.len() >= MAX_RULE_TAGS
            || tag_total_bytes(tags).saturating_add(stored.len()) > MAX_RULE_TAG_TOTAL_BYTES
        {
            *unsupported = unsupported.saturating_add(1);
            return false;
        }
        tags.push(stored);
        true
    } else if spec.starts_with('-') {
        tags.retain(|tag| tag.trim_end_matches('*') != name);
        true
    } else {
        *unsupported = unsupported.saturating_add(1);
        false
    }
}

/// Evaluate ordered compiled rules against the first-commit labels. Tags
/// accumulate in rule order; placement/mode/border properties follow rule
/// order (last matching rule wins per property). `tile = true` forces tiled.
pub fn evaluate(
    rules: &[CompiledRule],
    class: &str,
    title: &str,
    monitor: (u32, u32),
) -> PolicyResult {
    evaluate_with_tags(rules, class, title, &[], monitor)
}

/// Evaluate a parsed policy request. Legacy requests without monitor logical
/// dimensions fail closed rather than evaluating expressions with invented
/// dimensions.
pub fn evaluate_request(
    rules: &[CompiledRule],
    request: &PolicyRequest,
) -> Result<PolicyResult, &'static str> {
    let Some(monitor) = request.monitor else {
        return Err("missing_monitor");
    };
    Ok(evaluate_inner(
        rules,
        &request.class,
        &request.title,
        &request.tags,
        monitor,
        request.window,
        request.workspace,
    ))
}

/// Evaluate ordered rules seeded with existing dynamic authority tags
/// (post-map rule re-evaluation after tag changes). Seed tags participate in
/// `match.tag` and are retained; rule-applied tags accumulate as usual.
/// Size resolves before move so move expressions see the resolved window size.
/// Expressions that read `window_w`/`window_h` while the window dimensions are
/// unknown never substitute zero: they defer and leave the property unset.
pub fn evaluate_with_tags(
    rules: &[CompiledRule],
    class: &str,
    title: &str,
    initial_tags: &[String],
    monitor: (u32, u32),
) -> PolicyResult {
    evaluate_with_tags_window(rules, class, title, initial_tags, monitor, None)
}

/// Evaluate ordered rules with optional real logical window dimensions.
#[allow(clippy::too_many_arguments)]
pub fn evaluate_with_tags_window(
    rules: &[CompiledRule],
    class: &str,
    title: &str,
    initial_tags: &[String],
    monitor: (u32, u32),
    window: Option<(u32, u32)>,
) -> PolicyResult {
    evaluate_inner(rules, class, title, initial_tags, monitor, window, 0)
}

fn evaluate_inner(
    rules: &[CompiledRule],
    class: &str,
    title: &str,
    initial_tags: &[String],
    monitor: (u32, u32),
    window: Option<(u32, u32)>,
    workspace: u32,
) -> PolicyResult {
    let mut result = PolicyResult::default();
    for tag in initial_tags {
        if !valid_rule_tag(tag)
            || result.tags.iter().any(|existing| existing == tag)
            || result.tags.len() >= MAX_RULE_TAGS
            || tag_total_bytes(&result.tags).saturating_add(tag.len()) > MAX_RULE_TAG_TOTAL_BYTES
        {
            continue;
        }
        result.tags.push(tag.clone());
    }
    let mut base_active: Option<u16> = None;
    let mut base_inactive: Option<u16> = None;
    let mut override_active: Option<u16> = None;
    let mut override_inactive: Option<u16> = None;
    let mut any_opacity = false;
    let mut size_rule: Option<&RuleProps> = None;
    let mut move_rule: Option<&RuleProps> = None;
    for rule in rules {
        if let Some(matcher) = &rule.class {
            if !matcher.full_match(class).unwrap_or(false) {
                continue;
            }
        }
        if let Some(matcher) = &rule.title {
            if !matcher.full_match(title).unwrap_or(false) {
                continue;
            }
        }
        if let Some(matcher) = &rule.initial_title {
            if !matcher.full_match(title).unwrap_or(false) {
                continue;
            }
        }
        if let Some(workspace_match) = rule.workspace {
            if !workspace_match.matches(workspace) {
                continue;
            }
        }
        // Pikes has no modal toplevel state: modal=false matches ordinary
        // toplevels truthfully and modal=true matches nothing.
        if rule.modal == Some(true) {
            continue;
        }
        if !rule.match_tag.is_empty() && !tag_present(&result.tags, &rule.match_tag) {
            continue;
        }
        if !rule.tag.is_empty() {
            apply_tag(&mut result.tags, &rule.tag, &mut result.unsupported);
        }
        let props = &rule.props;
        if props.tile {
            result.floating = false;
        } else if let Some(floating) = props.float {
            result.floating = floating;
        }
        if let Some(center) = props.center {
            result.center = center;
        }
        if props.size.is_some() || props.size_expr.is_some() {
            size_rule = Some(props);
        }
        if props.move_to.is_some() || props.move_expr.is_some() {
            move_rule = Some(props);
        }
        if let Some(pin) = props.pin {
            result.pinned = pin;
        }
        if let Some(fullscreen) = props.fullscreen {
            if fullscreen {
                result.mode = PolicyMode::Fullscreen;
            } else if result.mode == PolicyMode::Fullscreen {
                result.mode = PolicyMode::None;
            }
        }
        if let Some(maximize) = props.maximize {
            if maximize {
                result.mode = PolicyMode::Maximized;
            } else if result.mode == PolicyMode::Maximized {
                result.mode = PolicyMode::None;
            }
        }
        if let Some(border) = props.border_size {
            result.border_size = Some(border);
        }
        if let Some(no_focus) = props.no_initial_focus {
            result.no_initial_focus = no_focus;
        }
        if let Some(value) = props.no_follow_mouse {
            result.no_follow_mouse = Some(value);
        }
        if let Some(value) = props.no_dim {
            result.no_dim = Some(value);
        }
        if let Some(value) = props.idle_inhibit {
            result.idle_inhibit = Some(value);
        }
        if let Some(value) = props.keep_aspect_ratio {
            result.keep_aspect_ratio = Some(value);
        }
        if let Some(value) = props.no_screen_share {
            result.no_screen_share = Some(value);
        }
        if let Some(opacity) = props.opacity {
            any_opacity = true;
            if opacity.active_milli <= MAX_OPACITY_MILLI {
                if opacity.active_override {
                    override_active = Some(opacity.active_milli);
                } else {
                    base_active = Some(opacity.active_milli);
                }
            }
            if opacity.inactive_milli <= MAX_OPACITY_MILLI {
                if opacity.inactive_override {
                    override_inactive = Some(opacity.inactive_milli);
                } else {
                    base_inactive = Some(opacity.inactive_milli);
                }
            }
        }
        result.unsupported = result.unsupported.saturating_add(props.unsupported);
    }
    let (monitor_w, monitor_h) = (f64::from(monitor.0), f64::from(monitor.1));
    let window = window.filter(|(w, h)| *w > 0 && *h > 0);
    let size_vars = ExprVars::with_window(monitor_w, monitor_h, window);
    let mut deferred = false;
    let resolved_size = resolve_size(
        size_rule,
        &size_vars,
        &mut result.unsupported,
        &mut deferred,
    );
    result.size = resolved_size;
    // A resolved size property (literal or expression, including a later
    // deferred resolution) defines `window_w`/`window_h` for move; otherwise
    // use the authoritative real window dimensions when available.
    let move_window = resolved_size.or(window);
    let move_vars = ExprVars::with_window(monitor_w, monitor_h, move_window);
    result.move_to = resolve_move(
        move_rule,
        &move_vars,
        &mut result.unsupported,
        &mut deferred,
    );
    result.deferred = deferred;
    if any_opacity {
        result.opacity = Some((
            override_active.or(base_active).unwrap_or(MAX_OPACITY_MILLI),
            override_inactive
                .or(base_inactive)
                .unwrap_or(MAX_OPACITY_MILLI),
        ));
    }
    result
}
