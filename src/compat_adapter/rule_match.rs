//! Bounded std-only full-match pattern matcher for adapter window rules.
//!
//! Supports the closed PCRE subset observed in pinned Omarchy window rules:
//! literals, `.`, `*`, `+`, `?`, `|`, `(...)`, `(?:...)`, `[...]` (ranges and
//! leading `^` negation), `^`, `$`, `\d` and escaped literals. Matching is
//! always whole-string and bounded by an operation budget; unsupported syntax
//! is rejected at compile time rather than approximated.

#![allow(dead_code)]

pub const MAX_PATTERN_BYTES: usize = 1024;
pub const MAX_NODES: usize = 512;
pub const MAX_STEP_BUDGET: usize = 8192;

#[derive(Clone, Debug, PartialEq, Eq)]
enum Node {
    Empty,
    Literal(char),
    Any,
    Class {
        negated: bool,
        ranges: Vec<(char, char)>,
    },
    Start,
    End,
    Seq(Vec<Node>),
    Alt(Vec<Node>),
    Repeat {
        node: Box<Node>,
        min: usize,
        max: Option<usize>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Matcher {
    root: Node,
}

struct Parser {
    chars: Vec<char>,
    pos: usize,
    nodes: usize,
}

impl Parser {
    fn new(pattern: &str) -> Result<Self, &'static str> {
        if pattern.len() > MAX_PATTERN_BYTES {
            return Err("pattern_too_long");
        }
        if pattern.chars().any(char::is_control) {
            return Err("pattern_control");
        }
        Ok(Self {
            chars: pattern.chars().collect(),
            pos: 0,
            nodes: 0,
        })
    }

    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn bump_node(&mut self) -> Result<(), &'static str> {
        self.nodes += 1;
        if self.nodes > MAX_NODES {
            return Err("pattern_too_complex");
        }
        Ok(())
    }

    fn parse_alt(&mut self) -> Result<Node, &'static str> {
        let mut branches = vec![self.parse_seq()?];
        while self.peek() == Some('|') {
            self.pos += 1;
            branches.push(self.parse_seq()?);
        }
        if branches.len() == 1 {
            Ok(branches.remove(0))
        } else {
            self.bump_node()?;
            Ok(Node::Alt(branches))
        }
    }

    fn parse_seq(&mut self) -> Result<Node, &'static str> {
        let mut items = Vec::new();
        while let Some(ch) = self.peek() {
            if ch == '|' || ch == ')' {
                break;
            }
            items.push(self.parse_repeat()?);
        }
        match items.len() {
            0 => {
                self.bump_node()?;
                Ok(Node::Empty)
            }
            1 => Ok(items.remove(0)),
            _ => {
                self.bump_node()?;
                Ok(Node::Seq(items))
            }
        }
    }

    fn parse_repeat(&mut self) -> Result<Node, &'static str> {
        let atom = self.parse_atom()?;
        match self.peek() {
            Some('*') => {
                self.pos += 1;
                self.bump_node()?;
                Ok(Node::Repeat {
                    node: Box::new(atom),
                    min: 0,
                    max: None,
                })
            }
            Some('+') => {
                self.pos += 1;
                self.bump_node()?;
                Ok(Node::Repeat {
                    node: Box::new(atom),
                    min: 1,
                    max: None,
                })
            }
            Some('?') => {
                self.pos += 1;
                self.bump_node()?;
                Ok(Node::Repeat {
                    node: Box::new(atom),
                    min: 0,
                    max: Some(1),
                })
            }
            Some('{' | '}') => Err("unsupported_repeat"),
            _ => Ok(atom),
        }
    }

    fn parse_atom(&mut self) -> Result<Node, &'static str> {
        let ch = self.peek().ok_or("unexpected_end")?;
        self.pos += 1;
        match ch {
            '(' => {
                if self.peek() == Some('?') {
                    self.pos += 1;
                    if self.peek() != Some(':') {
                        return Err("unsupported_group");
                    }
                    self.pos += 1;
                }
                let inner = self.parse_alt()?;
                if self.peek() != Some(')') {
                    return Err("unclosed_group");
                }
                self.pos += 1;
                Ok(inner)
            }
            ')' => Err("unexpected_group_end"),
            '[' => self.parse_class(),
            '.' => {
                self.bump_node()?;
                Ok(Node::Any)
            }
            '^' => {
                self.bump_node()?;
                Ok(Node::Start)
            }
            '$' => {
                self.bump_node()?;
                Ok(Node::End)
            }
            '\\' => self.parse_escape(),
            '*' | '+' | '?' | '{' | '}' => Err("unsupported_repeat"),
            '|' => Err("unexpected_alt"),
            _ => {
                self.bump_node()?;
                Ok(Node::Literal(ch))
            }
        }
    }

    fn parse_escape(&mut self) -> Result<Node, &'static str> {
        let ch = self.peek().ok_or("trailing_escape")?;
        self.pos += 1;
        if ch == 'd' {
            self.bump_node()?;
            return Ok(Node::Class {
                negated: false,
                ranges: vec![('0', '9')],
            });
        }
        if !matches!(
            ch,
            '.' | '^' | '$' | '*' | '+' | '?' | '(' | ')' | '[' | ']' | '|' | '\\' | '-' | '/'
        ) {
            return Err("unsupported_escape");
        }
        self.bump_node()?;
        Ok(Node::Literal(ch))
    }

    fn parse_class(&mut self) -> Result<Node, &'static str> {
        let mut negated = false;
        if self.peek() == Some('^') {
            negated = true;
            self.pos += 1;
        }
        let mut ranges = Vec::new();
        let mut first = true;
        loop {
            let ch = self.peek().ok_or("unclosed_class")?;
            if ch == ']' && !first {
                self.pos += 1;
                break;
            }
            first = false;
            self.pos += 1;
            let start = if ch == '\\' {
                let escaped = self.peek().ok_or("unclosed_class")?;
                self.pos += 1;
                if escaped == 'd' {
                    ranges.push(('0', '9'));
                    continue;
                }
                if !matches!(escaped, '\\' | ']' | '-' | '^' | '.') {
                    return Err("unsupported_escape");
                }
                escaped
            } else {
                ch
            };
            if self.peek() == Some('-') && self.chars.get(self.pos + 1) != Some(&']') {
                self.pos += 1;
                let end = self.peek().ok_or("unclosed_class")?;
                self.pos += 1;
                if end < start {
                    return Err("invalid_range");
                }
                ranges.push((start, end));
            } else {
                ranges.push((start, start));
            }
            if ranges.len() > 32 {
                return Err("class_too_complex");
            }
        }
        if ranges.is_empty() {
            return Err("empty_class");
        }
        self.bump_node()?;
        Ok(Node::Class { negated, ranges })
    }
}

impl Matcher {
    pub fn compile(pattern: &str) -> Result<Self, &'static str> {
        let mut parser = Parser::new(pattern)?;
        let root = parser.parse_alt()?;
        if parser.pos != parser.chars.len() {
            return Err("trailing_pattern");
        }
        Ok(Self { root })
    }

    /// Whole-string match. `Err` means the bounded step budget was exhausted.
    pub fn is_full_match(&self, text: &str) -> Result<bool, &'static str> {
        let input: Vec<char> = text.chars().collect();
        let mut budget = MAX_STEP_BUDGET;
        let mut ends = Vec::new();
        self.match_node(&self.root, &input, 0, &mut budget, &mut ends)?;
        Ok(ends.contains(&input.len()))
    }

    fn match_node(
        &self,
        node: &Node,
        input: &[char],
        pos: usize,
        budget: &mut usize,
        out: &mut Vec<usize>,
    ) -> Result<(), &'static str> {
        if *budget == 0 {
            return Err("step_budget");
        }
        *budget -= 1;
        if out.len() > 64 {
            return Err("match_limit");
        }
        match node {
            Node::Empty => {
                out.push(pos);
            }
            Node::Literal(ch) => {
                if input.get(pos) == Some(ch) {
                    out.push(pos + 1);
                }
            }
            Node::Any => {
                if pos < input.len() {
                    out.push(pos + 1);
                }
            }
            Node::Class { negated, ranges } => {
                if let Some(&ch) = input.get(pos) {
                    let hit = ranges.iter().any(|&(a, b)| ch >= a && ch <= b);
                    if hit != *negated {
                        out.push(pos + 1);
                    }
                }
            }
            Node::Start => {
                if pos == 0 {
                    out.push(pos);
                }
            }
            Node::End => {
                if pos == input.len() {
                    out.push(pos);
                }
            }
            Node::Seq(items) => {
                let mut frontier = vec![pos];
                for item in items {
                    let mut next = Vec::new();
                    for &at in &frontier {
                        self.match_node(item, input, at, budget, &mut next)?;
                    }
                    frontier = next;
                    if frontier.is_empty() {
                        break;
                    }
                }
                out.extend(frontier);
            }
            Node::Alt(branches) => {
                for branch in branches {
                    self.match_node(branch, input, pos, budget, out)?;
                }
            }
            Node::Repeat { node, min, max } => {
                let max = max.unwrap_or(input.len().saturating_add(1));
                let mut stack = vec![(0usize, pos)];
                let mut seen = Vec::new();
                while let Some((count, at)) = stack.pop() {
                    if *budget == 0 {
                        return Err("step_budget");
                    }
                    *budget -= 1;
                    if count >= *min {
                        out.push(at);
                    }
                    if count >= max {
                        continue;
                    }
                    let mut nexts = Vec::new();
                    self.match_node(node, input, at, budget, &mut nexts)?;
                    for next in nexts {
                        if next == at && count > 0 {
                            continue;
                        }
                        if seen.len() >= 128 {
                            return Err("match_limit");
                        }
                        if !seen.contains(&(count + 1, next)) {
                            seen.push((count + 1, next));
                            stack.push((count + 1, next));
                        }
                    }
                }
            }
        }
        Ok(())
    }
}

/// Convenience helper for one bounded whole-string match.
pub fn full_match(pattern: &str, text: &str) -> Result<bool, &'static str> {
    Matcher::compile(pattern)?.is_full_match(text)
}
