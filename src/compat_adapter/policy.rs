//! Bounded adapter-side evaluation of ordered pre-map window-rule policies.
//! Uses the closed whole-string matcher in `rule_match.rs` and emits only the
//! closed typed fields of `protocol::PolicyResult`; unsupported properties are
//! counted per rule and per match instead of approximated.

#![allow(dead_code)]

use crate::protocol::{
    valid_rule_tag, PolicyMode, PolicyResult, RuleProps, WindowRule, MAX_OPACITY_MILLI,
    MAX_RULE_TAGS, MAX_RULE_TAG_TOTAL_BYTES,
};
use crate::rule_match;

pub struct CompiledRule {
    class: Option<rule_match::Matcher>,
    title: Option<rule_match::Matcher>,
    initial_title: Option<rule_match::Matcher>,
    match_tag: String,
    tag: String,
    props: RuleProps,
}

pub fn compile_rules(rules: &[WindowRule]) -> (Vec<CompiledRule>, usize) {
    let mut out = Vec::with_capacity(rules.len());
    let mut rejected = 0usize;
    for rule in rules {
        let compile = |text: &str| -> Result<Option<rule_match::Matcher>, &'static str> {
            if text.is_empty() {
                Ok(None)
            } else {
                rule_match::Matcher::compile(text).map(Some)
            }
        };
        let Ok(class) = compile(&rule.match_class) else {
            rejected += 1;
            continue;
        };
        let Ok(title) = compile(&rule.match_title) else {
            rejected += 1;
            continue;
        };
        let Ok(initial_title) = compile(&rule.match_initial_title) else {
            rejected += 1;
            continue;
        };
        if !rule.tag.is_empty() {
            let name = rule.tag.get(1..).unwrap_or("");
            if !(rule.tag.starts_with('+') || rule.tag.starts_with('-'))
                || !valid_rule_tag(name)
                || name.ends_with('*')
            {
                rejected += 1;
                continue;
            }
        }
        out.push(CompiledRule {
            class,
            title,
            initial_title,
            match_tag: rule.match_tag.clone(),
            tag: rule.tag.clone(),
            props: rule.props.clone(),
        });
    }
    (out, rejected)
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
pub fn evaluate(rules: &[CompiledRule], class: &str, title: &str) -> PolicyResult {
    evaluate_with_tags(rules, class, title, &[])
}

/// Evaluate ordered rules seeded with existing dynamic authority tags
/// (post-map rule re-evaluation after tag changes). Seed tags participate in
/// `match.tag` and are retained; rule-applied tags accumulate as usual.
pub fn evaluate_with_tags(
    rules: &[CompiledRule],
    class: &str,
    title: &str,
    initial_tags: &[String],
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
    for rule in rules {
        if let Some(matcher) = &rule.class {
            if !matcher.is_full_match(class).unwrap_or(false) {
                continue;
            }
        }
        if let Some(matcher) = &rule.title {
            if !matcher.is_full_match(title).unwrap_or(false) {
                continue;
            }
        }
        if let Some(matcher) = &rule.initial_title {
            if !matcher.is_full_match(title).unwrap_or(false) {
                continue;
            }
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
        if let Some(size) = props.size {
            result.size = Some(size);
        }
        if let Some(move_to) = props.move_to {
            result.move_to = Some(move_to);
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
