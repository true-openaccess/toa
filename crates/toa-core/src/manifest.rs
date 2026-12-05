//! Reading a manifest, `toa.yaml` (3.2), and a type file `<prefix>.yaml` (3.5), which is written
//! the same way.
//!
//! The files are written in a subset of YAML (3.2.3) that this module reads by itself, without a
//! YAML library, so that what a value means depends only on the standard:
//!
//! - UTF-8 without a byte order mark, LF line ends only, a final LF, no CR, NUL, U+0085, U+2028 or
//!   U+2029 (rule 1);
//! - one document whose top is a mapping, nested at most 16 deep; no directives, no `---`, no `...`
//!   (rule 2);
//! - no anchors, aliases, tags or complex keys; no duplicate keys; keys are strings (rule 3);
//! - quoted and plain scalars, and flow collections, on a single line; block scalars `|` and `|-`
//!   only; no tab outside quoted strings and block scalar bodies (rules 4 to 8);
//! - plain scalars read by the fixed table of rule 9, and strings that must be quoted (rule 10).
//!
//! Every scalar keeps the bytes it was read from, so sealing can replace a draft name by changing
//! only those characters (7.1).

use crate::problem::Problem;

/// What a tool must at least read of a manifest, a type file, `history.json`, a note, a source
/// list beside an object or a removal record (Annex A.1); sealing warns above it (7.1).
pub const READ_AT_LEAST: usize = 1024 * 1024;
/// The largest manifest or type file this tool reads; larger ones it refuses (3.2.3 rule 1).
pub const MAX_BYTES: usize = 16 * READ_AT_LEAST;
/// Deepest nesting; the top mapping is level 1 (rule 2).
pub(crate) const MAX_DEPTH: usize = 16;
/// The longest key, in characters as written, quotes included (rule 3): YAML's limit for an
/// implicit key.
pub(crate) const MAX_KEY: usize = 1024;

/// A byte range in the manifest.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    pub start: usize,
    pub end: usize,
}

/// How a scalar was written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Style {
    Plain,
    SingleQuoted,
    DoubleQuoted,
    /// A block scalar `|` (folded scalars `>` are not in the subset, 3.2.3).
    Literal,
}

/// A value read from a manifest.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(String),
    Seq(Vec<Node>),
    Map(Vec<(Key, Node)>),
}

/// A value and where it was written. `span` and `style` are those of a scalar; a collection has
/// the span of its first line and the style `Plain`.
#[derive(Debug, Clone, PartialEq)]
pub struct Node {
    pub value: Value,
    pub span: Span,
    pub style: Style,
}

/// A mapping key: always a string (rule 3).
#[derive(Debug, Clone, PartialEq)]
pub struct Key {
    pub text: String,
    pub span: Span,
}

impl Node {
    pub fn as_str(&self) -> Option<&str> {
        match &self.value {
            Value::Str(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_seq(&self) -> Option<&[Node]> {
        match &self.value {
            Value::Seq(v) => Some(v),
            _ => None,
        }
    }

    pub fn as_map(&self) -> Option<&[(Key, Node)]> {
        match &self.value {
            Value::Map(v) => Some(v),
            _ => None,
        }
    }

    /// The value of a key of a mapping.
    pub fn get(&self, key: &str) -> Option<&Node> {
        self.as_map()?.iter().find(|(k, _)| k.text == key).map(|(_, v)| v)
    }

    /// Visit every node, depth first, with the path of keys and indexes that leads to it.
    /// Every key of every mapping, with the path to it (the key last).
    pub fn keys<'a>(&'a self, f: &mut dyn FnMut(&[String], &'a Key)) {
        // in the order of `walk`: a mapping's keys, then what is under each. One path for all, a
        // key put on and taken off (code review gemini-18), not a copy of the path for each key
        fn keys_in<'a>(n: &'a Node, path: &mut Vec<String>, f: &mut dyn FnMut(&[String], &'a Key)) {
            match &n.value {
                Value::Map(entries) => {
                    for (k, _) in entries {
                        path.push(k.text.clone());
                        f(path, k);
                        path.pop();
                    }
                    for (k, v) in entries {
                        path.push(k.text.clone());
                        keys_in(v, path, f);
                        path.pop();
                    }
                }
                Value::Seq(items) => {
                    for (i, v) in items.iter().enumerate() {
                        path.push(i.to_string());
                        keys_in(v, path, f);
                        path.pop();
                    }
                }
                _ => {}
            }
        }
        keys_in(self, &mut Vec::new(), f);
    }

    pub fn walk<'a>(&'a self, path: &mut Vec<String>, f: &mut dyn FnMut(&[String], &'a Node)) {
        f(path, self);
        match &self.value {
            Value::Seq(items) => {
                for (i, n) in items.iter().enumerate() {
                    path.push(i.to_string());
                    n.walk(path, f);
                    path.pop();
                }
            }
            Value::Map(entries) => {
                for (k, n) in entries {
                    path.push(k.text.clone());
                    n.walk(path, f);
                    path.pop();
                }
            }
            _ => {}
        }
    }
}

/// Read a manifest. On failure the problems say what breaks which rule; reading stops at the first
/// error of structure.
pub fn parse(bytes: &[u8]) -> Result<Node, Vec<Problem>> {
    let text = check_bytes(bytes)?;
    let lines = split_lines(text);
    let mut p = Parser { text, lines, depth: 0, in_block: Vec::new() };
    p.document().map_err(|e| vec![e.into_problem()])
}

/// [`parse`] a file of another name, such as a type file `ckt.yaml` (3.5): the problems name it.
pub fn parse_as(bytes: &[u8], file: &str) -> Result<Node, Vec<Problem>> {
    parse(bytes).map_err(|ps| {
        ps.into_iter()
            .map(|mut p| {
                if let Some(rest) = p.path.strip_prefix("toa.yaml") {
                    p.path = format!("{file}{rest}");
                }
                p.message = p.message.replace("the manifest", file).replace("a manifest", file);
                p
            })
            .collect()
    })
}

struct Error {
    line: usize,
    message: String,
}

impl Error {
    fn into_problem(self) -> Problem {
        Problem::error("E_MANIFEST_SYNTAX", "3.2", format!("toa.yaml:{}", self.line), self.message)
    }
}

type R<T> = Result<T, Error>;

fn problem(message: &str) -> Vec<Problem> {
    vec![Problem::error("E_MANIFEST_BYTES", "3.2", "toa.yaml", message)]
}

/// Rule 1: the bytes of the whole file.
fn check_bytes(bytes: &[u8]) -> Result<&str, Vec<Problem>> {
    if bytes.len() > MAX_BYTES {
        return Err(problem(&format!("larger than {} MiB, more than this tool reads", MAX_BYTES >> 20)));
    }
    if bytes.starts_with(b"\xef\xbb\xbf") {
        return Err(problem("the manifest starts with a byte order mark, which a manifest does not have"));
    }
    let text = std::str::from_utf8(bytes).map_err(|_| problem("a manifest is UTF-8"))?;
    if text.contains('\r') {
        return Err(problem("the manifest has a CR: its lines end in LF only"));
    }
    if let Some(c) = text.chars().find(|&c| !printable(c)) {
        return Err(problem(&format!(
            "the manifest holds {:?}, which a manifest does not; write it escaped in a double-quoted string",
            c
        )));
    }
    if !text.ends_with('\n') {
        return Err(problem("a manifest ends with a line end"));
    }
    Ok(text)
}

/// Rule 1: a character a manifest may hold: tab, LF, U+0020 to U+007E, U+00A0 to U+D7FF, U+E000
/// to U+FFFD and U+10000 to U+10FFFF, but not U+2028, U+2029 or U+FEFF.
fn printable(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\u{20}'..='\u{7e}' | '\u{a0}'..='\u{d7ff}' | '\u{e000}'..='\u{fffd}' | '\u{10000}'..)
        && !matches!(c, '\u{2028}' | '\u{2029}' | '\u{feff}')
}

#[derive(Debug, Clone, Copy)]
struct Line {
    /// Byte offset of the line in the text.
    offset: usize,
    /// Length without the line end.
    len: usize,
    /// Column where the content starts: the indentation, or more inside a compact sequence entry.
    start: usize,
}

fn split_lines(text: &str) -> Vec<Line> {
    let mut out = Vec::new();
    let mut offset = 0;
    for l in text.split_inclusive('\n') {
        let len = l.len() - 1;
        let start = l.bytes().take_while(|&c| c == b' ').count();
        out.push(Line { offset, len, start });
        offset += l.len();
    }
    out
}

struct Parser<'a> {
    text: &'a str,
    lines: Vec<Line>,
    depth: usize,
    /// The lines that are content of a block scalar (rules 4 and 13 do not look into them).
    in_block: Vec<bool>,
}

const WORDS_TO_QUOTE: [&str; 9] = ["y", "n", "yes", "no", "on", "off", "true", "false", "null"];

/// What an unquoted scalar means by the table of rule 4; `Err` when it is a string that rule 5
/// says must be quoted.
pub fn plain_value(s: &str) -> Result<Value, String> {
    match s {
        "" | "~" | "null" => return Ok(Value::Null),
        "true" => return Ok(Value::Bool(true)),
        "false" => return Ok(Value::Bool(false)),
        ".inf" => return Ok(Value::Float(f64::INFINITY)),
        "-.inf" => return Ok(Value::Float(f64::NEG_INFINITY)),
        ".nan" => return Ok(Value::Float(f64::NAN)),
        _ => {}
    }
    if is_int(s) {
        return s.parse::<i64>().map(Value::Int).map_err(|_| "integer out of range".into());
    }
    if is_float(s) {
        if let Ok(f) = s.parse::<f64>() {
            if f.is_finite() {
                return Ok(Value::Float(f));
            }
        }
    }
    let first = s.as_bytes()[0];
    if first.is_ascii_digit() || matches!(first, b'+' | b'-' | b'.') {
        return Err(format!("'{s}' starts with a digit, '+', '-' or '.': quote it"));
    }
    if WORDS_TO_QUOTE.contains(&s.to_ascii_lowercase().as_str()) || s == "=" || s == "<<" {
        return Err(format!("'{s}' must be quoted"));
    }
    // rule 11: how a plain scalar read as a string starts, holds and ends
    if s.starts_with([' ', '?', ':', ',', '[', ']', '{', '}', '#', '&', '*', '!', '|', '>', '\'', '"', '%', '@', '`']) {
        return Err(format!("'{s}' starts with a character a plain string does not: quote it"));
    }
    if s.contains(": ") || s.contains(" #") {
        return Err(format!("'{s}' holds ': ' or ' #': quote it"));
    }
    if s.ends_with(':') || s.ends_with(' ') {
        return Err(format!("'{s}' ends with ':' or a space: quote it"));
    }
    Ok(Value::Str(s.to_string()))
}

fn is_int(s: &str) -> bool {
    let d = s.strip_prefix(['-', '+']).unwrap_or(s);
    d == "0" || (!d.is_empty() && d.len() <= 18 && d.as_bytes()[0] != b'0' && d.bytes().all(|c| c.is_ascii_digit()))
}

fn is_float(s: &str) -> bool {
    let d = s.strip_prefix(['-', '+']).unwrap_or(s);
    let (mantissa, exponent) = match d.find(['e', 'E']) {
        Some(i) => (&d[..i], Some(&d[i + 1..])),
        None => (d, None),
    };
    let Some((int, frac)) = mantissa.split_once('.') else {
        return false;
    };
    let int_ok =
        int == "0" || (!int.is_empty() && int.as_bytes()[0] != b'0' && int.bytes().all(|c| c.is_ascii_digit()));
    let frac_ok = !frac.is_empty() && frac.bytes().all(|c| c.is_ascii_digit());
    let exp_ok = match exponent {
        None => true,
        Some(e) => {
            let Some(digits) = e.strip_prefix(['-', '+']) else {
                return false;
            };
            !digits.is_empty() && digits.bytes().all(|c| c.is_ascii_digit())
        }
    };
    int_ok && frac_ok && exp_ok
}

impl<'a> Parser<'a> {
    fn err<T>(&self, line: usize, message: impl Into<String>) -> R<T> {
        Err(Error { line: line + 1, message: message.into() })
    }

    /// The content of a line from its start column.
    fn content(&self, i: usize) -> &'a str {
        let l = self.lines[i];
        &self.text[l.offset + l.start..l.offset + l.len]
    }

    fn raw(&self, i: usize) -> &'a str {
        let l = self.lines[i];
        &self.text[l.offset..l.offset + l.len]
    }

    /// Whether a line is blank or holds only a comment.
    fn is_blank(&self, i: usize) -> bool {
        let c = self.raw(i).trim_start_matches(' ');
        c.is_empty() || c.starts_with('#')
    }

    /// The next line at or after `i` that is not blank.
    fn next_content(&self, mut i: usize) -> Option<usize> {
        while i < self.lines.len() {
            if !self.is_blank(i) {
                return Some(i);
            }
            i += 1;
        }
        None
    }

    fn enter(&mut self, line: usize) -> R<()> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return self.err(line, format!("nested deeper than {MAX_DEPTH} levels"));
        }
        Ok(())
    }

    fn document(&mut self) -> R<Node> {
        self.in_block = vec![false; self.lines.len()];
        // lines outside block scalars: tabs, document markers and directives are checked as
        // they are reached; check the markers up front so that the message is clear
        for i in 0..self.lines.len() {
            let raw = self.raw(i);
            if raw.ends_with([' ', '\t']) {
                return self
                    .err(i, "a line ends with a space or a tab, which no line does (an empty line holds nothing)");
            }
            if raw == "---" || raw.starts_with("--- ") || raw == "..." || raw.starts_with("... ") {
                return self.err(i, "a document marker '---' or '...', which a manifest does not have");
            }
            if raw.starts_with('%') {
                return self.err(i, "a directive, which a manifest does not have");
            }
        }
        let Some(first) = self.next_content(0) else {
            return self.err(0, "the top of a manifest is a mapping");
        };
        if self.lines[first].start != 0 {
            return self.err(first, "the top mapping starts in the first column");
        }
        if !self.is_key_line(first)? {
            return self.err(first, "the top of a manifest is a mapping");
        }
        let (node, next) = self.mapping(first, 0)?;
        if let Some(i) = self.next_content(next) {
            return self.err(i, "this line belongs to no mapping or sequence");
        }
        // a comment line outside block scalars holds no tab (rule 4)
        for i in 0..self.lines.len() {
            if !self.in_block[i] && self.is_blank(i) && self.raw(i).contains('\t') {
                return self.err(i, "no tab outside quoted strings and block scalars, a comment included");
            }
        }
        Ok(node)
    }

    fn check_no_tab(&self, i: usize, s: &str) -> R<()> {
        if s.contains('\t') {
            return self.err(i, "no tab outside quoted strings and block scalars");
        }
        Ok(())
    }

    /// Whether the content of line `i` is `key:` followed by a space or the end.
    fn is_key_line(&self, i: usize) -> R<bool> {
        let c = self.content(i);
        if c.starts_with("- ") || c == "-" {
            return Ok(false);
        }
        Ok(self.split_key(i)?.is_some())
    }

    /// Split a key line into the key and the offset (in the content) after the colon.
    fn split_key(&self, i: usize) -> R<Option<(Key, usize)>> {
        let c = self.content(i);
        let base = self.lines[i].offset + self.lines[i].start;
        if c.starts_with('?') && (c.len() == 1 || c.as_bytes()[1] == b' ') {
            return self.err(i, "no complex keys ('?')");
        }
        if c.starts_with('"') || c.starts_with('\'') {
            let (text, end) = self.quoted(i, c, 0)?;
            let rest = &c[end..];
            if let Some(r) = rest.strip_prefix(':') {
                if r.is_empty() || r.starts_with(' ') {
                    self.check_key_length(i, &c[..end])?;
                    return Ok(Some((Key { text, span: Span { start: base, end: base + end } }, end + 1)));
                }
            }
            if rest.trim_start_matches(' ').starts_with(':') {
                return self.err(i, "a key is followed by ':' right away");
            }
            return Ok(None);
        }
        // a plain key ends at the first ': ' or a final ':'
        let bytes = c.as_bytes();
        let mut j = 0;
        while j < bytes.len() {
            if bytes[j] == b'#' && j > 0 && bytes[j - 1] == b' ' {
                return Ok(None);
            }
            if bytes[j] == b':' && (j + 1 == bytes.len() || bytes[j + 1] == b' ') {
                let raw = &c[..j];
                if raw.is_empty() {
                    return self.err(i, "a key is not empty");
                }
                if raw.ends_with(' ') {
                    return self.err(i, "a key ends with a space: the ':' follows it right away");
                }
                self.check_key_length(i, raw)?;
                self.check_no_tab(i, raw)?;
                self.check_plain_start(i, raw)?;
                let text = match plain_value(raw) {
                    Ok(Value::Str(s)) => s,
                    Ok(_) => return self.err(i, format!("the key '{raw}' is not a string: quote it")),
                    Err(m) => return self.err(i, m),
                };
                return Ok(Some((Key { text, span: Span { start: base, end: base + raw.len() } }, j + 1)));
            }
            j += 1;
        }
        Ok(None)
    }

    /// Rule 3: a key, as written with its quotes, is at most 1024 characters long, as YAML
    /// allows for an implicit key.
    fn check_key_length(&self, i: usize, written: &str) -> R<()> {
        if written.chars().count() > MAX_KEY {
            return self.err(i, format!("a key is at most {MAX_KEY} characters long, as written"));
        }
        Ok(())
    }

    fn check_plain_start(&self, i: usize, s: &str) -> R<()> {
        let b = s.as_bytes();
        let c = b[0];
        if matches!(c, b'&' | b'*' | b'!') {
            return self.err(i, "no anchors, aliases or tags");
        }
        if matches!(c, b',' | b'[' | b']' | b'{' | b'}' | b'#' | b'|' | b'>' | b'\'' | b'"' | b'%' | b'@' | b'`') {
            return self.err(i, format!("a plain scalar cannot start with {:?}", c as char));
        }
        if matches!(c, b'-' | b'?' | b':') && (b.len() == 1 || b[1] == b' ') {
            return self.err(i, format!("a plain scalar cannot start with {:?} and a space", c as char));
        }
        Ok(())
    }

    /// A block mapping whose keys are at column `indent`, starting at line `i`.
    /// Returns the node and the first line after it.
    fn mapping(&mut self, i: usize, indent: usize) -> R<(Node, usize)> {
        self.enter(i)?;
        let span = Span { start: self.lines[i].offset, end: self.lines[i].offset + self.lines[i].len };
        let mut entries: Vec<(Key, Node)> = Vec::new();
        // the keys so far, to find one written twice without a look at each (codex-11)
        let mut keys: std::collections::HashSet<String> = std::collections::HashSet::new();
        let mut cur = i;
        loop {
            let Some(k) = self.next_content(cur) else {
                cur = self.lines.len();
                break;
            };
            let start = self.lines[k].start;
            if start < indent {
                cur = k;
                break;
            }
            if start > indent {
                return self.err(k, "this line is indented more than the keys of its mapping");
            }
            let Some((key, after)) = self.split_key(k)? else {
                if self.content(k).starts_with('-') {
                    // an indentless sequence entry ends the mapping; the caller decides
                    cur = k;
                    break;
                }
                return self.err(k, "expected 'key: value'");
            };
            if !keys.insert(key.text.clone()) {
                return self.err(k, format!("the key '{}' appears twice", key.text));
            }
            let (value, next) = self.value_after(k, after, indent, true)?;
            entries.push((key, value));
            cur = next;
        }
        self.depth -= 1;
        Ok((Node { value: Value::Map(entries), span, style: Style::Plain }, cur))
    }

    /// The value that follows a key or a sequence dash on line `k` at content offset `after`.
    /// `indent` is the column of the key or the dash; `in_map` allows an indentless sequence.
    fn value_after(&mut self, k: usize, after: usize, indent: usize, in_map: bool) -> R<(Node, usize)> {
        let content = self.content(k);
        let rest_full = &content[after..];
        let rest = rest_full.trim_start_matches(' ');
        let col = self.lines[k].start + after + (rest_full.len() - rest.len());
        let abs = self.lines[k].offset + col;
        if rest.starts_with('#') {
            return self.err(k, "a comment follows only a value: not a key or a '-' with nothing after it");
        }
        if !rest.is_empty() && rest_full.starts_with("  ") {
            return self.err(k, "one space, exactly, before a value on its line");
        }
        if rest.is_empty() {
            // the value is the block collection on the following lines (rule 6): never a scalar
            // or a flow collection there; with no such lines, null after a key, an error after '-'
            return match self.next_content(k + 1) {
                Some(n) if self.lines[n].start > indent => {
                    let c = self.content(n);
                    if !(c.starts_with("- ") || c == "-") && !self.is_key_line(n)? {
                        return self.err(
                            n,
                            "a scalar or a flow collection is written on the line of its key or its '-', not below it",
                        );
                    }
                    self.block_node(n, self.lines[n].start)
                }
                Some(n)
                    if in_map
                        && self.lines[n].start == indent
                        && (self.content(n).starts_with("- ") || self.content(n) == "-") =>
                {
                    self.sequence(n, indent)
                }
                _ if !in_map => self.err(k, "a '-' with nothing after it and nothing below it"),
                _ => Ok((Node { value: Value::Null, span: Span { start: abs, end: abs }, style: Style::Plain }, k + 1)),
            };
        }
        if rest.starts_with('|') || rest.starts_with('>') {
            return self.block_scalar(k, rest, abs, indent);
        }
        let node = self.inline(k, rest, abs)?;
        if let Some(n) = self.next_content(k + 1) {
            if self.lines[n].start > indent {
                return self.err(n, "a value continues on the next line: scalars are written on one line");
            }
        }
        Ok((node, k + 1))
    }

    /// A block collection or a lone scalar starting at line `n`, column `indent`.
    fn block_node(&mut self, n: usize, indent: usize) -> R<(Node, usize)> {
        let c = self.content(n);
        if c.starts_with("- ") || c == "-" {
            return self.sequence(n, indent);
        }
        if self.is_key_line(n)? {
            return self.mapping(n, indent);
        }
        let abs = self.lines[n].offset + self.lines[n].start;
        let node = self.inline(n, c, abs)?;
        if let Some(m) = self.next_content(n + 1) {
            if self.lines[m].start >= indent {
                return self.err(m, "a value continues on the next line: scalars are written on one line");
            }
        }
        Ok((node, n + 1))
    }

    /// A block sequence whose dashes are at column `indent`.
    fn sequence(&mut self, i: usize, indent: usize) -> R<(Node, usize)> {
        self.enter(i)?;
        let span = Span { start: self.lines[i].offset, end: self.lines[i].offset + self.lines[i].len };
        let mut items = Vec::new();
        let mut cur = i;
        loop {
            let Some(k) = self.next_content(cur) else {
                cur = self.lines.len();
                break;
            };
            let start = self.lines[k].start;
            if start < indent {
                cur = k;
                break;
            }
            if start > indent {
                return self.err(k, "this line is indented more than the entries of its sequence");
            }
            let c = self.content(k);
            if !(c.starts_with("- ") || c == "-") {
                cur = k;
                break;
            }
            let rest = &c[1..];
            let trimmed = rest.trim_start_matches(' ');
            if !trimmed.is_empty() && rest.starts_with("  ") {
                return self.err(k, "one space, exactly, after '-'");
            }
            if trimmed.starts_with("- ") || trimmed == "-" {
                return self.err(k, "a block sequence never starts on the line of a '-': '- - a' is not used");
            }
            let inner_col = start + 1 + (rest.len() - trimmed.len());
            let compact = {
                // a compact mapping: '- key: value'
                let saved = self.lines[k].start;
                self.lines[k].start = inner_col;
                // a flow collection is never a key: '- {name: a, kind: b}' is one flow mapping
                let is_key = !trimmed.is_empty() && !trimmed.starts_with(['#', '[', '{']) && self.is_key_line(k)?;
                self.lines[k].start = saved;
                is_key
            };
            if compact {
                self.lines[k].start = inner_col;
                let (node, next) = self.block_node(k, inner_col)?;
                items.push(node);
                cur = next;
            } else {
                let (node, next) = self.value_after(k, 1, indent, false)?;
                items.push(node);
                cur = next;
            }
        }
        self.depth -= 1;
        Ok((Node { value: Value::Seq(items), span, style: Style::Plain }, cur))
    }

    /// A block scalar whose header `rest` is on line `k`; its parent is at column `indent`.
    fn block_scalar(&mut self, k: usize, rest: &str, abs: usize, indent: usize) -> R<(Node, usize)> {
        let header_end = rest.find(' ').unwrap_or(rest.len());
        let header = &rest[..header_end];
        if header_end < rest.len() {
            return self.err(k, "nothing follows a block scalar header on its line, not a comment either");
        }
        // folded scalars (> and >-) are not in the subset (rule 7)
        let strip = match header {
            "|" => false,
            "|-" => true,
            _ => return self.err(k, format!("the block scalar header '{header}' is not | or |- (no folded scalars)")),
        };
        match self.lines.get(k + 1).map(|_| self.raw(k + 1)) {
            Some("") => {
                return self.err(k + 1, "the first line of a block scalar is not empty: it sets the indentation")
            }
            Some(first) if first.bytes().take_while(|&c| c == b' ').count() > indent => {}
            _ => return self.err(k, "a block scalar has at least one line of content, indented more than its key"),
        }
        // the body: following lines that are empty or indented more than the parent
        let mut body: Vec<&str> = Vec::new();
        let mut content_indent: Option<usize> = None;
        let mut j = k + 1;
        while j < self.lines.len() {
            let raw = self.raw(j);
            let spaces = raw.bytes().take_while(|&c| c == b' ').count();
            if raw.trim_start_matches(' ').is_empty() {
                body.push("");
                j += 1;
                continue;
            }
            if spaces <= indent {
                break;
            }
            let ci = *content_indent.get_or_insert(spaces);
            // the content ends before the first line, not empty, that is indented less (rule 7):
            // what follows is read as any line is, a comment for instance
            if spaces < ci {
                break;
            }
            body.push(&raw[ci..]);
            j += 1;
        }
        for b in self.in_block.iter_mut().take(j).skip(k + 1) {
            *b = true;
        }
        // trailing empty lines only matter to chomping, which clips or strips them
        while body.last() == Some(&"") {
            body.pop();
        }
        let mut text = body.join("\n");
        if !strip && !body.is_empty() {
            text.push('\n');
        }
        let style = Style::Literal;
        let span = Span { start: abs, end: abs + header.len() };
        Ok((Node { value: Value::Str(text), span, style }, j))
    }

    /// A value written on one line: a quoted scalar, a flow collection or a plain scalar, then
    /// optionally a comment.
    fn inline(&mut self, i: usize, s: &str, abs: usize) -> R<Node> {
        let (node, used) = match s.as_bytes()[0] {
            b'"' | b'\'' => {
                let (text, end) = self.quoted(i, s, 0)?;
                let style = if s.starts_with('"') { Style::DoubleQuoted } else { Style::SingleQuoted };
                (Node { value: Value::Str(text), span: Span { start: abs, end: abs + end }, style }, end)
            }
            b'[' | b'{' => {
                let (node, end) = self.flow(i, s, 0, abs)?;
                (node, end)
            }
            _ => {
                let end = plain_end(s, false);
                let raw = s[..end].trim_end_matches(' ');
                self.check_no_tab(i, raw)?;
                self.check_plain_start(i, raw)?;
                if raw.contains(": ") {
                    return self.err(i, "a value holds ': ': quote it, or put the mapping on its own lines");
                }
                if raw.ends_with(':') {
                    return self.err(i, "a value ends with ':': quote it");
                }
                let value = plain_value(raw).or_else(|m| self.err(i, m))?;
                // what follows starts after the value, so that `value   # comment` keeps its space
                (Node { value, span: Span { start: abs, end: abs + raw.len() }, style: Style::Plain }, raw.len())
            }
        };
        self.after_value(i, &s[used..])?;
        Ok(node)
    }

    /// What may follow a value on its line: spaces, then nothing or a comment.
    fn after_value(&self, i: usize, rest: &str) -> R<()> {
        let t = rest.trim_start_matches(' ');
        if t.is_empty() {
            return Ok(());
        }
        if t.starts_with('#') && t.len() < rest.len() {
            if t.contains('\t') {
                return self.err(i, "no tab outside quoted strings and block scalars, a comment included");
            }
            return Ok(());
        }
        if t.starts_with('\t') {
            return self.err(i, "no tab outside quoted strings and block scalars");
        }
        self.err(i, format!("unexpected '{}' after the value", t.chars().next().unwrap_or(' ')))
    }

    /// A quoted scalar starting at byte `at` of `s`: the string and the offset after the quote.
    fn quoted(&self, i: usize, s: &str, at: usize) -> R<(String, usize)> {
        let q = s.as_bytes()[at];
        let body = &s[at + 1..];
        let mut out = String::new();
        let mut chars = body.char_indices();
        while let Some((j, c)) = chars.next() {
            if q == b'\'' {
                if c == '\'' {
                    if body[j + 1..].starts_with('\'') {
                        out.push('\'');
                        chars.next();
                        continue;
                    }
                    return Ok((out, at + 1 + j + 1));
                }
                out.push(c);
            } else {
                match c {
                    '"' => return Ok((out, at + 1 + j + 1)),
                    '\\' => {
                        let Some((_, e)) = chars.next() else {
                            return self.err(i, "a quoted string ends on its own line");
                        };
                        let simple = match e {
                            '0' => Some('\0'),
                            'a' => Some('\x07'),
                            'b' => Some('\x08'),
                            't' => Some('\t'),
                            'n' => Some('\n'),
                            'v' => Some('\x0b'),
                            'f' => Some('\x0c'),
                            'r' => Some('\r'),
                            'e' => Some('\x1b'),
                            '"' => Some('"'),
                            '\\' => Some('\\'),
                            'N' => Some('\u{85}'),
                            '_' => Some('\u{a0}'),
                            'L' => Some('\u{2028}'),
                            'P' => Some('\u{2029}'),
                            _ => None,
                        };
                        if let Some(ch) = simple {
                            out.push(ch);
                            continue;
                        }
                        let n = match e {
                            'x' => 2,
                            'u' => 4,
                            'U' => 8,
                            _ => return self.err(i, format!("unknown escape '\\{e}'")),
                        };
                        let mut code = String::new();
                        for _ in 0..n {
                            match chars.next() {
                                Some((_, h)) if h.is_ascii_hexdigit() => code.push(h),
                                _ => return self.err(i, "a broken escape"),
                            }
                        }
                        match u32::from_str_radix(&code, 16).ok().and_then(char::from_u32) {
                            Some(ch) => out.push(ch),
                            None => return self.err(i, "an escape that is no character"),
                        }
                    }
                    _ => out.push(c),
                }
            }
        }
        self.err(i, "a quoted string ends on its own line")
    }

    /// A flow collection starting at byte `at` of `s` (one line); `abs` is the offset of `s`.
    fn flow(&mut self, i: usize, s: &str, at: usize, abs: usize) -> R<(Node, usize)> {
        self.enter(i)?;
        let open = s.as_bytes()[at];
        let close = if open == b'[' { b']' } else { b'}' };
        let mut j = at + 1;
        let mut items = Vec::new();
        let mut entries: Vec<(Key, Node)> = Vec::new();
        // the keys so far, to find one written twice without a look at each (codex-11)
        let mut keys: std::collections::HashSet<String> = std::collections::HashSet::new();
        if s.as_bytes().get(j) == Some(&b' ') {
            return self.err(i, "no space right after '[' or '{'");
        }
        loop {
            j = skip_spaces(s, j);
            if j >= s.len() {
                return self.err(i, "a flow collection is closed on its own line");
            }
            if s.as_bytes()[j] == close {
                if !items.is_empty() || !entries.is_empty() {
                    return self.err(i, "no trailing comma in a flow collection");
                }
                j += 1;
                break;
            }
            // one entry: for a mapping 'key: value', for a sequence a node
            let start = j;
            let (first, after) = self.flow_node(i, s, j, abs)?;
            // where the entry ends: a space between it and the closing bracket is not used (rule 8)
            let mut entry_end = after;
            j = if open == b'{' { after } else { skip_spaces(s, after) };
            if open == b'{' {
                if s.as_bytes().get(j) != Some(&b':') {
                    return self.err(i, "an entry of a flow mapping is 'key: value'");
                }
                let key = match (&first.value, first.style) {
                    (Value::Str(t), _) => {
                        self.check_key_length(i, &s[start..after])?;
                        Key { text: t.clone(), span: first.span }
                    }
                    (Value::Seq(_) | Value::Map(_), _) => return self.err(i, "a key is a string"),
                    _ => return self.err(i, "a key is a string: quote it"),
                };
                if !keys.insert(key.text.clone()) {
                    return self.err(i, format!("the key '{}' appears twice", key.text));
                }
                j += 1;
                // ':', one space and a value that is not empty (rules 8, 14)
                if s.as_bytes().get(j) != Some(&b' ') {
                    return self.err(i, "a space follows the ':' of a flow mapping");
                }
                let next = j + 1;
                if matches!(s.as_bytes().get(next), None | Some(b' ') | Some(b',') | Some(b'}')) {
                    return self.err(i, "a value follows the ':' and its one space: null is written null or ~");
                }
                let (v, after) = self.flow_node(i, s, next, abs)?;
                j = after;
                entry_end = after;
                entries.push((key, v));
            } else {
                if s.as_bytes().get(j) == Some(&b':') {
                    return self.err(i, "no mappings inside a flow sequence without braces");
                }
                items.push(first);
            }
            let before = entry_end;
            j = skip_spaces(s, j);
            match s.as_bytes().get(j) {
                Some(b',') => {
                    j += 1;
                    let k = skip_spaces(s, j);
                    if s.as_bytes().get(k) == Some(&b',') {
                        return self.err(i, "an empty entry in a flow collection");
                    }
                }
                Some(&c) if c == close => {
                    if j > before {
                        return self.err(i, "no space right before ']' or '}'");
                    }
                    j += 1;
                    break;
                }
                _ => return self.err(i, "expected ',' or the end of the flow collection"),
            }
        }
        self.depth -= 1;
        let span = Span { start: abs + at, end: abs + j };
        let value = if open == b'[' { Value::Seq(items) } else { Value::Map(entries) };
        Ok((Node { value, span, style: Style::Plain }, j))
    }

    /// One node inside a flow collection.
    fn flow_node(&mut self, i: usize, s: &str, j: usize, abs: usize) -> R<(Node, usize)> {
        match s.as_bytes()[j] {
            b'"' | b'\'' => {
                let (text, end) = self.quoted(i, s, j)?;
                let style = if s.as_bytes()[j] == b'"' { Style::DoubleQuoted } else { Style::SingleQuoted };
                Ok((Node { value: Value::Str(text), span: Span { start: abs + j, end: abs + end }, style }, end))
            }
            b'[' | b'{' => self.flow(i, s, j, abs),
            _ => {
                let end = j + plain_end(&s[j..], true);
                let raw = s[j..end].trim_end_matches(' ');
                if raw.is_empty() {
                    return self.err(i, "an empty entry in a flow collection");
                }
                self.check_no_tab(i, raw)?;
                self.check_plain_start(i, raw)?;
                let value = plain_value(raw).or_else(|m| self.err(i, m))?;
                Ok((
                    Node { value, span: Span { start: abs + j, end: abs + j + raw.len() }, style: Style::Plain },
                    j + raw.len(),
                ))
            }
        }
    }
}

fn skip_spaces(s: &str, mut j: usize) -> usize {
    while s.as_bytes().get(j) == Some(&b' ') {
        j += 1;
    }
    j
}

/// Where a plain scalar ends: at a comment (' #'), and in flow context also at ',', '[', ']',
/// '{', '}' or ': '.
fn plain_end(s: &str, flow: bool) -> usize {
    let b = s.as_bytes();
    let mut j = 0;
    while j < b.len() {
        let c = b[j];
        if c == b'#' && j > 0 && b[j - 1] == b' ' {
            return j;
        }
        if flow {
            // `a#b` is one scalar: `#` starts a comment only after a space (rules 8, 11)
            if matches!(c, b',' | b'[' | b']' | b'{' | b'}') {
                return j;
            }
            if c == b':' && (j + 1 == b.len() || matches!(b[j + 1], b' ' | b',' | b']' | b'}')) {
                return j;
            }
        }
        j += 1;
    }
    b.len()
}

/// Whether two values read are the same (16.4, 16.6 item 5): numbers by their exact values,
/// whole and floating alike, so `125` is `125.0` and `9007199254740993` is not
/// `9007199254740992.0`; strings, booleans and null as they are; lists item by item in order;
/// mappings key by key, the order not counted.
pub fn same_json(a: &serde_json::Value, b: &serde_json::Value) -> bool {
    use serde_json::Value as J;
    match (a, b) {
        (J::Number(x), J::Number(y)) => same_number(x, y),
        (J::Array(x), J::Array(y)) => x.len() == y.len() && x.iter().zip(y).all(|(p, q)| same_json(p, q)),
        (J::Object(x), J::Object(y)) => {
            x.len() == y.len() && x.iter().all(|(k, v)| y.get(k).is_some_and(|w| same_json(v, w)))
        }
        _ => a == b,
    }
}

fn same_number(x: &serde_json::Number, y: &serde_json::Number) -> bool {
    // a whole number as i128, when it is one exactly
    let whole = |n: &serde_json::Number| -> Option<i128> {
        if let Some(i) = n.as_i64() {
            return Some(i128::from(i));
        }
        if let Some(u) = n.as_u64() {
            return Some(i128::from(u));
        }
        let f = n.as_f64()?;
        if !(f.is_finite() && f.fract() == 0.0 && f.abs() < 1.7e38) {
            return None;
        }
        #[expect(clippy::cast_possible_truncation, reason = "within ±2^127 a float that is whole converts exactly")]
        let i = f as i128;
        Some(i)
    };
    match (whole(x), whole(y)) {
        (Some(a), Some(b)) => a == b,
        (None, None) => x.as_f64() == y.as_f64(),
        _ => false,
    }
}

/// A binary64 number as rule 9 writes a floating-point number: the shortest decimal that reads
/// back as the same number, with a decimal point, and an exponent with a sign where there is one,
/// as `2.0`, `-0.5` or `1.0e-9`; never `1e-9`, which the table reads as no number. `.inf`,
/// `-.inf` and `.nan` for what is not finite.
pub fn float_text(f: f64) -> String {
    if f.is_nan() {
        return ".nan".into();
    }
    if f.is_infinite() {
        return if f > 0.0 { ".inf" } else { "-.inf" }.into();
    }
    // Rust's Debug form is the shortest that reads back: `2.0`, `0.001`, `1e-9`, `1.5e300`
    let s = format!("{f:?}");
    match s.split_once('e') {
        Some((m, e)) => {
            let m = if m.contains('.') { m.to_string() } else { format!("{m}.0") };
            let e = if e.starts_with('-') { e.to_string() } else { format!("+{e}") };
            format!("{m}e{e}")
        }
        None => s,
    }
}

/// A manifest as JSON, by the table of 3.2.3 rule 9: integers and finite floats as numbers,
/// `.inf`, `-.inf` and `.nan` as `{"float": …}`, mappings in the order written. The style a value
/// was written in is not kept.
pub fn to_json(node: &Node) -> serde_json::Value {
    use serde_json::Value as J;
    match &node.value {
        Value::Null => J::Null,
        Value::Bool(b) => J::Bool(*b),
        Value::Int(i) => J::from(*i),
        Value::Float(f) => match serde_json::Number::from_f64(*f) {
            Some(n) => J::Number(n),
            None => {
                let w = if f.is_nan() {
                    ".nan"
                } else if *f > 0.0 {
                    ".inf"
                } else {
                    "-.inf"
                };
                serde_json::json!({ "float": w })
            }
        },
        Value::Str(s) => J::String(s.clone()),
        Value::Seq(v) => J::Array(v.iter().map(to_json).collect()),
        Value::Map(m) => J::Object(m.iter().map(|(k, v)| (k.text.clone(), to_json(v))).collect()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Numbers by their exact values (16.4; review 8, M27).
    #[test]
    fn the_same_value() {
        use serde_json::json;
        assert!(same_json(&json!(125), &json!(125.0)));
        assert!(!same_json(&json!(9007199254740993i64), &json!(9007199254740992.0)));
        assert!(same_json(&json!(9007199254740992i64), &json!(9007199254740992.0)));
        assert!(!same_json(&json!(5.0e-324), &json!(0)));
        assert!(same_json(&json!({"a": [1, 2.0], "b": "x"}), &json!({"b": "x", "a": [1.0, 2]})));
        assert!(!same_json(&json!([1, 2]), &json!([2, 1])));
        assert!(!same_json(&json!("1"), &json!(1)));
    }

    fn ok(s: &str) -> Node {
        match parse(s.as_bytes()) {
            Ok(n) => n,
            Err(p) => panic!("{s:?}: {}", p[0]),
        }
    }

    fn bad(s: &str) -> String {
        match parse(s.as_bytes()) {
            Ok(n) => panic!("{s:?} read as {n:?}"),
            Err(p) => p[0].to_string(),
        }
    }

    #[test]
    fn as_json() {
        let n = ok("a: 1
b: 2.5
c: .inf
d: [x, 'y']
e: {f: null}
");
        assert_eq!(to_json(&n).to_string(), r#"{"a":1,"b":2.5,"c":{"float":".inf"},"d":["x","y"],"e":{"f":null}}"#);
    }

    #[test]
    fn flow_mappings_as_entries_of_a_sequence() {
        let n = ok("pins:
- {name: inp, kind: analog}
- [a, b]
- {}
");
        let pins = n.get("pins").unwrap().as_seq().unwrap();
        assert_eq!(pins.len(), 3);
        assert_eq!(pins[0].get("kind").unwrap().as_str(), Some("analog"));
    }

    #[test]
    fn a_comment_after_a_plain_value() {
        let n = ok("type: ver   # a comment
k: a#b
");
        assert_eq!(n.get("type").and_then(Node::as_str), Some("ver"));
        assert_eq!(n.get("k").and_then(Node::as_str), Some("a#b"));
        assert!(bad("k: [a] b
")
        .contains("after the value"));
    }

    #[test]
    fn the_table_of_rule_4() {
        assert_eq!(plain_value("").unwrap(), Value::Null);
        assert_eq!(plain_value("~").unwrap(), Value::Null);
        assert_eq!(plain_value("true").unwrap(), Value::Bool(true));
        assert_eq!(plain_value("-12").unwrap(), Value::Int(-12));
        assert_eq!(plain_value("1.5e-9").unwrap(), Value::Float(1.5e-9));
        assert_eq!(plain_value("abc").unwrap(), Value::Str("abc".into()));
        for s in ["1e-9", "23.1.0", "2026-10-30", "007", "0x1F", "../lib", "on", "True", "NULL", "=", "<<", ".5"] {
            assert!(plain_value(s).is_err(), "{s}");
        }
        assert!(plain_value("1234567890123456789").is_err());
        assert_eq!(plain_value("123456789012345678").unwrap(), Value::Int(123456789012345678));
        // finite as binary64, rounded to the nearest (review 8, M19): the greatest finite number,
        // what rounds down to it, and what rounds up to infinity
        assert_eq!(plain_value("1.7976931348623157e+308").unwrap(), Value::Float(f64::MAX));
        assert_eq!(plain_value("1.7976931348623158e+308").unwrap(), Value::Float(f64::MAX));
        assert!(plain_value("1.7976931348623159e+308").is_err());
        assert!(plain_value("1.0e+309").is_err());
        assert!(plain_value("-1.0e+309").is_err());
        assert_eq!(plain_value("1.0e-400").unwrap(), Value::Float(0.0));
        // a digit is 0 to 9: other digits start a plain string
        assert_eq!(plain_value("\u{0663}\u{0663}").unwrap(), Value::Str("\u{0663}\u{0663}".into()));
        assert_eq!(plain_value("\u{FF11}x").unwrap(), Value::Str("\u{FF11}x".into()));
    }

    #[test]
    fn a_manifest() {
        let n = ok("type: imp\nlicense: MIT\n# a comment\nip: ip_ea44863a8d2f242bc651caf709d45a27e7531d9d\n\
                    uses:\n  dp:\n    ip: x\n    impl: z\nsupply: [1.62, 1.8, 1.98]\nmetric: {abs: 0.05, unit: LSB}\n\
                    list:\n- a\n- 'b # not a comment'\n- k: 1\n  j: 2\n-\n  - deep\nempty:\ntext: |\n  one\n  two\n\nnext: \"x\\ty\"\n");
        assert_eq!(n.get("type").unwrap().as_str(), Some("imp"));
        assert_eq!(n.get("uses").unwrap().get("dp").unwrap().get("impl").unwrap().as_str(), Some("z"));
        assert_eq!(n.get("supply").unwrap().as_seq().unwrap().len(), 3);
        assert_eq!(n.get("metric").unwrap().get("unit").unwrap().as_str(), Some("LSB"));
        let list = n.get("list").unwrap().as_seq().unwrap();
        assert_eq!(list[1].as_str(), Some("b # not a comment"));
        assert_eq!(list[2].get("j").unwrap().value, Value::Int(2));
        assert_eq!(list[3].as_seq().unwrap()[0].as_str(), Some("deep"));
        assert_eq!(n.get("empty").unwrap().value, Value::Null);
        assert_eq!(n.get("text").unwrap().as_str(), Some("one\ntwo\n"));
        assert_eq!(n.get("next").unwrap().as_str(), Some("x\ty"));
    }

    #[test]
    fn spans_point_at_the_written_characters() {
        let s = "type: imp\nip: 'imp_draft-a'\n";
        let n = ok(s);
        let ip = n.get("ip").unwrap();
        assert_eq!(&s[ip.span.start..ip.span.end], "'imp_draft-a'");
        assert_eq!(ip.style, Style::SingleQuoted);
    }

    #[test]
    fn folded() {
        assert!(bad("a: >-\n  one\n  two\n").contains("folded"));
        assert!(bad("a: >\n  one\n").contains("folded"));
        assert_eq!(ok("a: |-\n  one\n  two\n").get("a").unwrap().as_str(), Some("one\ntwo"));
    }

    #[test]
    fn rejected() {
        for s in [
            "a: 1",
            "\u{feff}a: 1\n",
            "a: 1\r\n",
            "---\na: 1\n",
            "a: 1\n...\n",
            "%YAML 1.2\na: 1\n",
            "- a\n",
            "a: &x 1\n",
            "a: *x\n",
            "a: !!str 1\n",
            "a: 1\na: 2\n",
            "1: a\n",
            "on: a\n",
            "a: on\n",
            "a: 23.1.0\n",
            "a: long\n  continued\n",
            "a: 'open\n  close'\n",
            "a: [1,\n  2]\n",
            "a:\tb\n",
            "a: b # ok\n\tc: 1\n",
            "? a\n: b\n",
            "a: |2\n   x\n",
            "a: b: c\n",
            "a: [x, , y]\n",
            "a: {b}\n",
        ] {
            bad(s);
        }
        assert!(bad("a: on\n").contains("toa.yaml:1"));
    }

    #[test]
    fn depth() {
        let mut s = String::new();
        for d in 0..16 {
            s.push_str(&" ".repeat(d * 2));
            s.push_str("k:\n");
        }
        s.push_str(&" ".repeat(32));
        s.push_str("v: 1\n");
        bad(&s);
        let mut s = String::new();
        for d in 0..15 {
            s.push_str(&" ".repeat(d * 2));
            s.push_str("k:\n");
        }
        s.push_str(&" ".repeat(30));
        s.push_str("v: 1\n");
        ok(&s);
    }

    /// Every key once, with its path, in the order `walk` visits the mappings: the keys of a
    /// mapping, then what is under each (code review gemini-18 changed how the paths are made).
    #[test]
    fn keys_in_the_order_of_walk() {
        let n = parse(b"a: 1\nb:\n  c: [{d: 1, e: {f: 2}}, 3]\n  g: x\nh: {i: 1}\n").unwrap();
        let mut got: Vec<Vec<String>> = Vec::new();
        n.keys(&mut |p, k| {
            assert_eq!(p.last(), Some(&k.text));
            got.push(p.to_vec());
        });
        let mut want: Vec<Vec<String>> = Vec::new();
        n.walk(&mut Vec::new(), &mut |path, x| {
            if let Value::Map(entries) = &x.value {
                for (k, _) in entries {
                    let mut p = path.to_vec();
                    p.push(k.text.clone());
                    want.push(p);
                }
            }
        });
        assert_eq!(got, want);
        assert_eq!(got.len(), 9, "{got:?}");
    }
}
