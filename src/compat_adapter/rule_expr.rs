//! Bounded adapter-side evaluation of closed window-rule size/move expressions.
//!
//! The Lua shim never evaluates expressions; it only validates the closed
//! character/length envelope and forwards the two component strings. This pure
//! recursive-descent evaluator parses a small arithmetic grammar over `f64`
//! with monitor/window dimensions and deterministic round-half-away-from-zero
//! integer conversion. No Lua evaluation, shell, identifier lookup or
//! arbitrary function call exists here. Results are validated by the caller
//! against the closed rule size/coordinate bounds.

#![allow(dead_code)]

use crate::protocol::{
    MAX_RULE_COORD, MAX_RULE_EXPR_BYTES, MAX_RULE_EXPR_PAIR_BYTES, MAX_RULE_SIZE,
};

pub const MAX_EXPR_TOKENS: usize = 64;
pub const MAX_EXPR_DEPTH: usize = 16;
pub const MAX_NUMBER_DIGITS: usize = 9;
/// Distinguishable error when an expression reads `window_w`/`window_h` but
/// the window's real dimensions are not known yet. Callers defer or count an
/// explicit unsupported result instead of silently substituting zero.
pub const WINDOW_SIZE_UNKNOWN: &str = "window_size_unknown";

/// Inputs available to a rule size/move expression. Window dimensions are
/// optional: `None` makes any read of `window_w`/`window_h` fail with
/// [`WINDOW_SIZE_UNKNOWN`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ExprVars {
    pub monitor_w: f64,
    pub monitor_h: f64,
    window: Option<(f64, f64)>,
}

impl ExprVars {
    pub fn new(monitor_w: f64, monitor_h: f64, window_w: f64, window_h: f64) -> Self {
        Self {
            monitor_w,
            monitor_h,
            window: Some((window_w, window_h)),
        }
    }

    /// Monitor dimensions with unknown window dimensions.
    pub fn unknown_window(monitor_w: f64, monitor_h: f64) -> Self {
        Self {
            monitor_w,
            monitor_h,
            window: None,
        }
    }

    /// Monitor and optional real window logical dimensions.
    pub fn with_window(monitor_w: f64, monitor_h: f64, window: Option<(u32, u32)>) -> Self {
        match window {
            Some((w, h)) => Self::new(monitor_w, monitor_h, f64::from(w), f64::from(h)),
            None => Self::unknown_window(monitor_w, monitor_h),
        }
    }

    pub fn window_w(&self) -> Option<f64> {
        self.window.map(|(w, _)| w)
    }

    pub fn window_h(&self) -> Option<f64> {
        self.window.map(|(_, h)| h)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Token<'a> {
    Num(f64),
    Ident(&'a str),
    Plus,
    Minus,
    Star,
    Slash,
    LParen,
    RParen,
    Comma,
}

#[derive(Clone, Copy, Debug)]
struct Spanned<'a> {
    token: Token<'a>,
    start: usize,
    end: usize,
}

fn tokenize(text: &str, max_bytes: usize) -> Result<Vec<Spanned<'_>>, String> {
    if text.is_empty() || text.len() > max_bytes {
        return Err("expression length out of range".to_string());
    }
    if text.chars().any(char::is_control) {
        return Err("expression contains control characters".to_string());
    }
    let bytes = text.as_bytes();
    let mut tokens = Vec::new();
    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b' ' {
            i += 1;
            continue;
        }
        let start = i;
        let token = match b {
            b'+' => {
                i += 1;
                Token::Plus
            }
            b'-' => {
                i += 1;
                Token::Minus
            }
            b'*' => {
                i += 1;
                Token::Star
            }
            b'/' => {
                i += 1;
                Token::Slash
            }
            b'(' => {
                i += 1;
                Token::LParen
            }
            b')' => {
                i += 1;
                Token::RParen
            }
            b',' => {
                i += 1;
                Token::Comma
            }
            b'0'..=b'9' => {
                let mut digits = 0usize;
                while i < bytes.len() && bytes[i].is_ascii_digit() {
                    digits += 1;
                    if digits > MAX_NUMBER_DIGITS {
                        return Err("expression number too long".to_string());
                    }
                    i += 1;
                }
                if i < bytes.len() && bytes[i] == b'.' {
                    i += 1;
                    let mut frac = 0usize;
                    while i < bytes.len() && bytes[i].is_ascii_digit() {
                        frac += 1;
                        if frac > MAX_NUMBER_DIGITS {
                            return Err("expression number too long".to_string());
                        }
                        i += 1;
                    }
                    if frac == 0 {
                        return Err("expression number requires fractional digits".to_string());
                    }
                }
                let number: f64 = text[start..i]
                    .parse()
                    .map_err(|_| "invalid expression number".to_string())?;
                if !number.is_finite() {
                    return Err("expression number overflow".to_string());
                }
                Token::Num(number)
            }
            b'a'..=b'z' | b'A'..=b'Z' | b'_' => {
                while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                    i += 1;
                }
                let ident = &text[start..i];
                match ident {
                    "monitor_w" | "monitor_h" | "window_w" | "window_h" | "min" | "max" => {
                        Token::Ident(ident)
                    }
                    _ => return Err("unknown expression identifier".to_string()),
                }
            }
            _ => return Err("invalid expression character".to_string()),
        };
        tokens.push(Spanned {
            token,
            start,
            end: i,
        });
        if tokens.len() > MAX_EXPR_TOKENS {
            return Err("expression has too many tokens".to_string());
        }
    }
    if tokens.is_empty() {
        return Err("empty expression".to_string());
    }
    Ok(tokens)
}

struct Parser<'a> {
    tokens: &'a [Spanned<'a>],
    pos: usize,
    vars: ExprVars,
}

fn finite(value: f64) -> Result<f64, String> {
    if value.is_finite() {
        Ok(value)
    } else {
        Err("expression result is not finite".to_string())
    }
}

impl<'a> Parser<'a> {
    fn peek(&self) -> Option<Token<'a>> {
        self.tokens.get(self.pos).map(|entry| entry.token)
    }

    fn advance(&mut self) -> Option<Token<'a>> {
        let token = self.peek()?;
        self.pos += 1;
        Some(token)
    }

    fn depth_ok(depth: usize) -> Result<(), String> {
        if depth > MAX_EXPR_DEPTH {
            Err("expression nesting too deep".to_string())
        } else {
            Ok(())
        }
    }

    fn parse_expr(&mut self, depth: usize) -> Result<f64, String> {
        Self::depth_ok(depth)?;
        let mut value = self.parse_term(depth)?;
        loop {
            let add = match self.peek() {
                Some(Token::Plus) => true,
                Some(Token::Minus) => false,
                _ => break,
            };
            self.advance();
            let rhs = self.parse_term(depth)?;
            value = finite(if add { value + rhs } else { value - rhs })?;
        }
        Ok(value)
    }

    fn parse_term(&mut self, depth: usize) -> Result<f64, String> {
        Self::depth_ok(depth)?;
        let mut value = self.parse_factor(depth)?;
        loop {
            let op = match self.peek() {
                Some(Token::Star) => Some(false),
                Some(Token::Slash) => Some(true),
                _ => None,
            };
            let Some(divide) = op else { break };
            self.advance();
            let rhs = self.parse_factor(depth)?;
            value = if divide {
                if rhs == 0.0 {
                    return Err("expression division by zero".to_string());
                }
                finite(value / rhs)?
            } else {
                finite(value * rhs)?
            };
        }
        Ok(value)
    }

    fn parse_factor(&mut self, depth: usize) -> Result<f64, String> {
        Self::depth_ok(depth)?;
        self.parse_unary(depth)
    }

    fn parse_unary(&mut self, depth: usize) -> Result<f64, String> {
        Self::depth_ok(depth)?;
        match self.peek() {
            Some(Token::Plus) => {
                self.advance();
                self.parse_unary(depth + 1)
            }
            Some(Token::Minus) => {
                self.advance();
                Ok(-self.parse_unary(depth + 1)?)
            }
            _ => self.parse_primary(depth),
        }
    }

    fn parse_primary(&mut self, depth: usize) -> Result<f64, String> {
        Self::depth_ok(depth)?;
        let Some(token) = self.advance() else {
            return Err("unexpected end of expression".to_string());
        };
        match token {
            Token::Num(number) => Ok(number),
            Token::Ident(name) => match name {
                "monitor_w" => Ok(self.vars.monitor_w),
                "monitor_h" => Ok(self.vars.monitor_h),
                "window_w" => self
                    .vars
                    .window_w()
                    .ok_or_else(|| WINDOW_SIZE_UNKNOWN.to_string()),
                "window_h" => self
                    .vars
                    .window_h()
                    .ok_or_else(|| WINDOW_SIZE_UNKNOWN.to_string()),
                "min" | "max" => {
                    if self.advance() != Some(Token::LParen) {
                        return Err("expression function requires (".to_string());
                    }
                    let left = self.parse_expr(depth + 1)?;
                    if self.advance() != Some(Token::Comma) {
                        return Err("expression function requires two arguments".to_string());
                    }
                    let right = self.parse_expr(depth + 1)?;
                    if self.advance() != Some(Token::RParen) {
                        return Err("expression function requires )".to_string());
                    }
                    Ok(if name == "min" {
                        left.min(right)
                    } else {
                        left.max(right)
                    })
                }
                _ => Err("unknown expression identifier".to_string()),
            },
            Token::LParen => {
                let value = self.parse_expr(depth + 1)?;
                if self.advance() != Some(Token::RParen) {
                    return Err("expression requires )".to_string());
                }
                Ok(value)
            }
            _ => Err("unexpected expression token".to_string()),
        }
    }
}

/// Evaluate one bounded expression over the closed grammar.
pub fn evaluate_expression(text: &str, vars: &ExprVars) -> Result<f64, String> {
    let tokens = tokenize(text, MAX_RULE_EXPR_BYTES)?;
    let mut parser = Parser {
        tokens: &tokens,
        pos: 0,
        vars: *vars,
    };
    let value = parser.parse_expr(0)?;
    if parser.pos != tokens.len() {
        return Err("unexpected trailing expression tokens".to_string());
    }
    finite(value)
}

/// Parse one bounded string containing two whitespace-separated rule
/// expressions (for example the pinned open-rule size/move pair). The parser
/// tokenizes once, parses and consumes the first expression, then parses the
/// second and requires the end of input. Total text is bounded by
/// [`MAX_RULE_EXPR_PAIR_BYTES`] and each consumed expression by
/// [`MAX_RULE_EXPR_BYTES`]; control characters and grammar errors are rejected.
pub fn parse_expression_pair(text: &str) -> Result<(String, String), String> {
    let tokens = tokenize(text, MAX_RULE_EXPR_PAIR_BYTES)?;
    let mut parser = Parser {
        tokens: &tokens,
        pos: 0,
        vars: ExprVars::new(1.0, 1.0, 1.0, 1.0),
    };
    let _ = parser.parse_expr(0)?;
    let first = parser.pos.checked_sub(1).ok_or("empty expression")?;
    if parser.pos >= tokens.len() {
        return Err("expected two expressions".to_string());
    }
    let _ = parser.parse_expr(0)?;
    let last = parser.pos.checked_sub(1).ok_or("empty expression")?;
    if parser.pos != tokens.len() {
        return Err("expected two expressions".to_string());
    }
    let (first_start, first_end) = (tokens[0].start, tokens[first].end);
    let (second_start, second_end) = (tokens[first + 1].start, tokens[last].end);
    if first_end - first_start > MAX_RULE_EXPR_BYTES
        || second_end - second_start > MAX_RULE_EXPR_BYTES
    {
        return Err("expression component too long".to_string());
    }
    Ok((
        text[first_start..first_end].to_string(),
        text[second_start..second_end].to_string(),
    ))
}

/// Deterministic round-half-away-from-zero approximation pending a live
/// differential reference against pinned Hyprland geometry.
pub fn round_half_away(value: f64) -> f64 {
    if value >= 0.0 {
        (value + 0.5).floor()
    } else {
        (value - 0.5).ceil()
    }
}

fn evaluate_component(text: &str, vars: &ExprVars, min: f64, max: f64) -> Result<i64, String> {
    let value = evaluate_expression(text, vars)?;
    let rounded = round_half_away(value);
    if !rounded.is_finite() || rounded < min || rounded > max {
        return Err("expression result out of range".to_string());
    }
    Ok(rounded as i64)
}

/// Evaluate a size expression pair into bounded `1..=MAX_RULE_SIZE` pixels.
pub fn evaluate_size_pair(exprs: &(String, String), vars: &ExprVars) -> Result<(u32, u32), String> {
    let w = evaluate_component(&exprs.0, vars, 1.0, f64::from(MAX_RULE_SIZE))?;
    let h = evaluate_component(&exprs.1, vars, 1.0, f64::from(MAX_RULE_SIZE))?;
    Ok((w as u32, h as u32))
}

/// Evaluate a move expression pair into bounded `±MAX_RULE_COORD` coordinates.
pub fn evaluate_move_pair(exprs: &(String, String), vars: &ExprVars) -> Result<(i32, i32), String> {
    let bound = f64::from(MAX_RULE_COORD);
    let x = evaluate_component(&exprs.0, vars, -bound, bound)?;
    let y = evaluate_component(&exprs.1, vars, -bound, bound)?;
    Ok((x as i32, y as i32))
}
