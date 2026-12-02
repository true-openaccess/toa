//! Portable whole-string regular expressions of chapter 9.
//!
//! Normal patterns compile with `regex::Regex` for fast linear-time matching. Valid chapter 9
//! patterns whose bounded repetition counts exceed `regex`'s default compiled NFA size limit
//! (for example `^(a{500000}|b)$`) fall back to an exact length-clamped AST matcher that needs
//! no arbitrary size limit and never unrolls counts larger than the string being checked.

use std::cmp::Ordering;

use regex::Regex;

const PATTERN_SPECIAL: &str = r"\^$.|?*+()[]{}";

type PatternChars<'a> = std::iter::Peekable<std::str::Chars<'a>>;

/// A compiled portable whole-string pattern (chapter 9).
#[derive(Debug)]
pub struct FieldPattern {
    inner: Compiled,
}

#[derive(Debug)]
enum Compiled {
    Regex(Regex),
    Ast(Expr),
}

impl FieldPattern {
    /// Whether `text` matches the pattern from its actual start to its actual end.
    pub fn is_match(&self, text: &str) -> bool {
        match &self.inner {
            Compiled::Regex(re) => re.is_match(text),
            Compiled::Ast(expr) => ast_is_match(expr, text),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Bound {
    Exact(usize),
    /// Larger than `usize::MAX`: always larger than any string length in memory.
    Overflow,
}

#[derive(Debug, Clone)]
enum Expr {
    Empty,
    Dead,
    Lit(char),
    Class { negated: bool, ranges: Vec<(char, char)> },
    Seq(Vec<Expr>),
    Alt(Vec<Expr>),
    Repeat { body: Box<Expr>, min: Bound, max: Option<Bound> },
}

fn compare_decimal(a: &str, b: &str) -> Ordering {
    let a = a.trim_start_matches('0');
    let b = b.trim_start_matches('0');
    a.len().cmp(&b.len()).then_with(|| a.cmp(b))
}

fn parse_bound(digits: &str) -> Bound {
    let trimmed = digits.trim_start_matches('0');
    if trimmed.is_empty() {
        return Bound::Exact(0);
    }
    trimmed.parse::<usize>().map(Bound::Exact).unwrap_or(Bound::Overflow)
}

fn pattern_escape(chars: &mut PatternChars<'_>, in_class: bool) -> Result<char, String> {
    let escaped = chars.next().ok_or("incomplete escape")?;
    if escaped == 'u' {
        let mut value = 0;
        for _ in 0..4 {
            let digit = chars.next().and_then(|c| c.to_digit(16)).ok_or("use four hexadecimal digits after \\u")?;
            value = 16 * value + digit;
        }
        return char::from_u32(value).ok_or_else(|| "a Unicode escape must name a scalar value".into());
    }
    if PATTERN_SPECIAL.contains(escaped) || escaped == '/' || (in_class && escaped == '-') {
        return Ok(escaped);
    }
    Err(format!("escape \\{escaped} is outside the portable subset"))
}

fn pattern_class_char(chars: &mut PatternChars<'_>) -> Result<char, String> {
    match chars.next() {
        Some('\\') => pattern_escape(chars, true),
        Some(c) if !matches!(c, '[' | ']' | '^' | '$' | '-') => {
            if matches!(c, '&' | '~' | '|') && chars.peek() == Some(&c) {
                return Err(format!("escape one of the two {c} characters in the class"));
            }
            Ok(c)
        }
        _ => Err("a character class item must be a literal, an escape or a range".into()),
    }
}

fn pattern_class(chars: &mut PatternChars<'_>) -> Result<Expr, String> {
    let negated = chars.next_if_eq(&'^').is_some();
    let mut ranges = Vec::new();
    loop {
        let first = pattern_class_char(chars)?;
        let last = if chars.next_if_eq(&'-').is_some() {
            let second = pattern_class_char(chars)?;
            if first > second {
                return Err("a character class range must be in scalar order".into());
            }
            second
        } else {
            first
        };
        ranges.push((first, last));
        if chars.next_if_eq(&']').is_some() {
            return Ok(Expr::Class { negated, ranges });
        }
    }
}

fn take_digits(chars: &mut PatternChars<'_>) -> String {
    let mut digits = String::new();
    while let Some(d) = chars.next_if(char::is_ascii_digit) {
        digits.push(d);
    }
    digits
}

fn pattern_count(chars: &mut PatternChars<'_>) -> Result<(Bound, Option<Bound>), String> {
    let min_digits = take_digits(chars);
    if min_digits.is_empty() {
        return Err("a counted quantifier must begin with decimal digits".into());
    }
    let min = parse_bound(&min_digits);
    let max = if chars.next_if_eq(&',').is_some() {
        let max_digits = take_digits(chars);
        if chars.next_if_eq(&'}').is_none() {
            return Err("invalid counted quantifier".into());
        }
        if max_digits.is_empty() {
            None
        } else {
            if compare_decimal(&min_digits, &max_digits) == Ordering::Greater {
                return Err("counted quantifier minimum exceeds maximum".into());
            }
            Some(parse_bound(&max_digits))
        }
    } else {
        if chars.next_if_eq(&'}').is_none() {
            return Err("invalid counted quantifier".into());
        }
        Some(min)
    };
    Ok((min, max))
}

fn finish_seq(mut seq: Vec<Expr>) -> Expr {
    match seq.len() {
        0 => Expr::Empty,
        1 => seq.pop().expect("one item"),
        _ => Expr::Seq(seq),
    }
}

fn finish_alt(mut alts: Vec<Expr>, seq: Vec<Expr>) -> Expr {
    let last = finish_seq(seq);
    if alts.is_empty() {
        return last;
    }
    alts.push(last);
    Expr::Alt(alts)
}

fn parse_pattern(s: &str) -> Result<Expr, String> {
    let body = s.strip_prefix('^').and_then(|body| body.strip_suffix('$')).ok_or("write a pattern from ^ to $")?;
    let mut chars = body.chars().peekable();
    let mut stack: Vec<(Vec<Expr>, Vec<Expr>)> = vec![(Vec::new(), Vec::new())];
    let mut can_repeat = false;
    while let Some(c) = chars.next() {
        match c {
            '(' => {
                stack.push((Vec::new(), Vec::new()));
                can_repeat = false;
            }
            ')' if stack.len() > 1 => {
                let (alts, seq) = stack.pop().expect("group frame");
                stack.last_mut().expect("parent frame").1.push(finish_alt(alts, seq));
                can_repeat = true;
            }
            '|' if stack.len() > 1 => {
                let frame = stack.last_mut().expect("group frame");
                let seq = std::mem::take(&mut frame.1);
                frame.0.push(finish_seq(seq));
                can_repeat = false;
            }
            '[' => {
                let cls = pattern_class(&mut chars)?;
                stack.last_mut().expect("frame").1.push(cls);
                can_repeat = true;
            }
            '\\' => {
                let ch = pattern_escape(&mut chars, false)?;
                stack.last_mut().expect("frame").1.push(Expr::Lit(ch));
                can_repeat = true;
            }
            '*' | '+' | '?' | '{' if can_repeat => {
                let (min, max) = match c {
                    '*' => (Bound::Exact(0), None),
                    '+' => (Bound::Exact(1), None),
                    '?' => (Bound::Exact(0), Some(Bound::Exact(1))),
                    '{' => pattern_count(&mut chars)?,
                    _ => unreachable!(),
                };
                let seq = &mut stack.last_mut().expect("frame").1;
                let atom = seq.pop().expect("repeatable atom");
                seq.push(Expr::Repeat { body: Box::new(atom), min, max });
                can_repeat = false;
            }
            c if !PATTERN_SPECIAL.contains(c) => {
                stack.last_mut().expect("frame").1.push(Expr::Lit(c));
                can_repeat = true;
            }
            _ => return Err(format!("{c:?} is outside the portable subset in this position")),
        }
    }
    if stack.len() != 1 {
        return Err("unclosed group".into());
    }
    let (_, seq) = stack.pop().expect("root frame");
    Ok(finish_seq(seq))
}

/// A whole-string pattern in the portable subset of chapter 9.
pub fn field_pattern(s: &str) -> Result<FieldPattern, String> {
    let ast = parse_pattern(s)?;
    // Use `regex::Regex` when it compiles within its default limit; otherwise keep the validated
    // AST and evaluate it directly on demand without arbitrary compilation bounds.
    let inner = match Regex::new(s) {
        Ok(re) => Compiled::Regex(re),
        Err(_) => Compiled::Ast(ast),
    };
    Ok(FieldPattern { inner })
}

// --- exact length-clamped AST matcher (fallback for large bounded repetitions) ---

struct Clamped {
    expr: Expr,
    nullable: bool,
    min_len: Option<usize>,
}

impl Clamped {
    fn empty() -> Self {
        Self { expr: Expr::Empty, nullable: true, min_len: Some(0) }
    }

    fn dead() -> Self {
        Self { expr: Expr::Dead, nullable: false, min_len: None }
    }
}

/// Simplify `expr` to an exact equivalent for all substrings of length `<= limit`.
fn clamp(expr: &Expr, limit: usize) -> Clamped {
    match expr {
        Expr::Empty => Clamped::empty(),
        Expr::Dead => Clamped::dead(),
        Expr::Lit(c) => {
            if limit == 0 {
                Clamped::dead()
            } else {
                Clamped { expr: Expr::Lit(*c), nullable: false, min_len: Some(1) }
            }
        }
        Expr::Class { negated, ranges } => {
            if limit == 0 {
                Clamped::dead()
            } else {
                Clamped {
                    expr: Expr::Class { negated: *negated, ranges: ranges.clone() },
                    nullable: false,
                    min_len: Some(1),
                }
            }
        }
        Expr::Seq(items) => {
            let mut out = Vec::with_capacity(items.len());
            let mut total = 0usize;
            let mut nullable = true;
            for item in items {
                let c = clamp(item, limit);
                let Some(m) = c.min_len else { return Clamped::dead() };
                let Some(next) = total.checked_add(m).filter(|&n| n <= limit) else { return Clamped::dead() };
                total = next;
                nullable &= c.nullable;
                if !matches!(c.expr, Expr::Empty) {
                    out.push(c.expr);
                }
            }
            Clamped { expr: finish_seq(out), nullable, min_len: Some(total) }
        }
        Expr::Alt(branches) => {
            let mut out = Vec::with_capacity(branches.len());
            let mut min_len: Option<usize> = None;
            let mut nullable = false;
            for b in branches {
                let c = clamp(b, limit);
                let Some(m) = c.min_len else { continue };
                min_len = Some(min_len.map_or(m, |cur| cur.min(m)));
                nullable |= c.nullable;
                out.push(c.expr);
            }
            match out.len() {
                0 => Clamped::dead(),
                1 => Clamped { expr: out.pop().expect("one"), nullable, min_len },
                _ => Clamped { expr: Expr::Alt(out), nullable, min_len },
            }
        }
        Expr::Repeat { body, min, max } => {
            if *min == Bound::Exact(0) && *max == Some(Bound::Exact(0)) {
                return Clamped::empty();
            }
            let inner = clamp(body, limit);
            if matches!(inner.expr, Expr::Empty) {
                return Clamped::empty();
            }
            let Some(body_min) = inner.min_len else {
                return if *min == Bound::Exact(0) { Clamped::empty() } else { Clamped::dead() };
            };
            if inner.nullable {
                // When ε ∈ L(A), L(A{min,max}) = L(A{0,max}), and for strings of length <= limit,
                // L(A{0,max}) equals L(A*) whenever max >= limit.
                let clamped_max = match max {
                    Some(Bound::Exact(hi)) if *hi < limit => Some(Bound::Exact(*hi)),
                    _ => None,
                };
                return Clamped {
                    expr: Expr::Repeat { body: Box::new(inner.expr), min: Bound::Exact(0), max: clamped_max },
                    nullable: true,
                    min_len: Some(0),
                };
            }
            let Bound::Exact(lo) = *min else {
                return Clamped::dead();
            };
            let Some(total_min) = lo.checked_mul(body_min).filter(|&n| n <= limit) else {
                return Clamped::dead();
            };
            let max_reps = limit / body_min;
            let clamped_max = match max {
                Some(Bound::Exact(hi)) if *hi < max_reps => Some(Bound::Exact(*hi)),
                _ => None,
            };
            if lo == 1 && clamped_max == Some(Bound::Exact(1)) {
                return inner;
            }
            Clamped {
                expr: Expr::Repeat { body: Box::new(inner.expr), min: Bound::Exact(lo), max: clamped_max },
                nullable: lo == 0,
                min_len: Some(total_min),
            }
        }
    }
}

#[derive(Clone)]
struct BitSet {
    words: Vec<u64>,
}

impl BitSet {
    fn empty(max_pos: usize) -> Self {
        Self { words: vec![0; (max_pos + 1).div_ceil(64)] }
    }

    fn insert(&mut self, pos: usize) {
        self.words[pos / 64] |= 1u64 << (pos % 64);
    }

    fn contains(&self, pos: usize) -> bool {
        (self.words[pos / 64] >> (pos % 64)) & 1 != 0
    }

    fn is_empty(&self) -> bool {
        self.words.iter().all(|&w| w == 0)
    }

    fn union_with(&mut self, other: &BitSet) {
        for (a, &b) in self.words.iter_mut().zip(&other.words) {
            *a |= b;
        }
    }

    fn subtract(&mut self, other: &BitSet) {
        for (a, &b) in self.words.iter_mut().zip(&other.words) {
            *a &= !b;
        }
    }

    fn for_each(&self, mut f: impl FnMut(usize)) {
        for (wi, &word) in self.words.iter().enumerate() {
            let mut w = word;
            let base = wi * 64;
            while w != 0 {
                let tz = w.trailing_zeros() as usize;
                f(base + tz);
                w &= w - 1;
            }
        }
    }
}

fn is_single_char(expr: &Expr) -> bool {
    match expr {
        Expr::Lit(_) | Expr::Class { .. } => true,
        Expr::Alt(branches) => !branches.is_empty() && branches.iter().all(is_single_char),
        _ => false,
    }
}

fn matches_single_char(expr: &Expr, c: char) -> bool {
    match expr {
        Expr::Lit(want) => c == *want,
        Expr::Class { negated, ranges } => {
            let hit = ranges.iter().any(|&(lo, hi)| lo <= c && c <= hi);
            if *negated {
                !hit
            } else {
                hit
            }
        }
        Expr::Alt(branches) => branches.iter().any(|b| matches_single_char(b, c)),
        _ => unreachable!("checked by is_single_char"),
    }
}

fn eval(expr: &Expr, chars: &[char], starts: &BitSet) -> BitSet {
    let len = chars.len();
    if starts.is_empty() {
        return BitSet::empty(len);
    }
    match expr {
        Expr::Empty => starts.clone(),
        Expr::Dead => BitSet::empty(len),
        Expr::Lit(_) | Expr::Class { .. } => {
            let mut out = BitSet::empty(len);
            starts.for_each(|i| {
                if i < len && matches_single_char(expr, chars[i]) {
                    out.insert(i + 1);
                }
            });
            out
        }
        Expr::Seq(items) => {
            let mut cur = starts.clone();
            for item in items {
                cur = eval(item, chars, &cur);
                if cur.is_empty() {
                    break;
                }
            }
            cur
        }
        Expr::Alt(branches) => {
            let mut out = BitSet::empty(len);
            for b in branches {
                out.union_with(&eval(b, chars, starts));
            }
            out
        }
        Expr::Repeat { body, min, max } => {
            let Bound::Exact(lo) = *min else {
                return BitSet::empty(len);
            };
            let hi = match max {
                Some(Bound::Exact(m)) => Some(*m),
                Some(Bound::Overflow) | None => None,
            };
            if is_single_char(body) {
                let mut run = vec![0usize; len + 1];
                for i in (0..len).rev() {
                    if matches_single_char(body, chars[i]) {
                        run[i] = run[i + 1] + 1;
                    }
                }
                let mut diff = vec![0i64; len + 2];
                starts.for_each(|i| {
                    let cap = hi.map_or(run[i], |m| m.min(run[i]));
                    if lo <= cap {
                        diff[i + lo] += 1;
                        diff[i + cap + 1] -= 1;
                    }
                });
                let mut out = BitSet::empty(len);
                let mut active = 0i64;
                for (pos, &delta) in diff.iter().take(len + 1).enumerate() {
                    active += delta;
                    if active > 0 {
                        out.insert(pos);
                    }
                }
                return out;
            }
            let mut cur = starts.clone();
            for _ in 0..lo {
                cur = eval(body, chars, &cur);
                if cur.is_empty() {
                    return BitSet::empty(len);
                }
            }
            let mut out = cur.clone();
            let mut frontier = cur;
            let extra = hi.map(|m| m.saturating_sub(lo));
            let mut steps = 0usize;
            while !frontier.is_empty() && extra.is_none_or(|limit| steps < limit) {
                let mut next = eval(body, chars, &frontier);
                next.subtract(&out);
                if next.is_empty() {
                    break;
                }
                out.union_with(&next);
                frontier = next;
                steps += 1;
            }
            out
        }
    }
}

fn ast_is_match(expr: &Expr, text: &str) -> bool {
    let chars: Vec<char> = text.chars().collect();
    let clamped = clamp(expr, chars.len());
    if matches!(clamped.expr, Expr::Dead) {
        return false;
    }
    let mut starts = BitSet::empty(chars.len());
    starts.insert(0);
    eval(&clamped.expr, &chars, &starts).contains(chars.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn large_bounded_counts_compile_and_match() {
        let p = field_pattern("^(a{500000}|b)$").unwrap();
        assert!(p.is_match("b"));
        assert!(!p.is_match("c"));
        assert!(!p.is_match("a"));
        assert!(p.is_match(&"a".repeat(500_000)));
        assert!(!p.is_match(&"a".repeat(499_999)));
        assert!(!p.is_match(&"a".repeat(500_001)));

        // Counts larger than u32::MAX and usize::MAX do not overflow or OOM.
        let huge = field_pattern("^(a{999999999999999999999999}|b)$").unwrap();
        assert!(huge.is_match("b"));
        assert!(!huge.is_match("a"));

        // Reversed bounds remain rejected even for arbitrarily large counts.
        assert!(field_pattern("^a{3,2}$").is_err());
        assert!(field_pattern("^a{999999999999999999999999,999999999999999999999998}$").is_err());
        assert!(field_pattern("^a{000500000}$").is_ok());

        // Nullable bodies with large repetition counts collapse without unrolling.
        let nullable = field_pattern("^((a?){500000}|b)$").unwrap();
        assert!(nullable.is_match(""));
        assert!(nullable.is_match("aaa"));
        assert!(nullable.is_match("b"));
        assert!(!nullable.is_match("c"));
    }

    #[test]
    fn ast_matcher_agrees_with_regex() {
        let patterns = [
            "^$",
            "^()$",
            "^()+$",
            "^(a|b)$",
            "^(|a)$",
            "^(a|aa){2,4}$",
            "^(a?){2,4}$",
            "^[a-z0-9_\\-]+$",
            "^[^a-z]$",
            "^[\u{0000}-\u{10FFFF}]$",
            "^a{0}b{0,0}c{1,3}d{2,}$",
            "^((ab|a){2}|(bc|c)+)$",
            r"^(\u0041|😀|\u000D)$",
        ];
        let inputs = [
            "",
            "a",
            "b",
            "c",
            "aa",
            "aaa",
            "aaaa",
            "aaaaa",
            "ab",
            "aba",
            "abab",
            "abb",
            "bc",
            "bcc",
            "a\n",
            "\n",
            "\r",
            "\0",
            "A",
            "😀",
            "hello-1_2",
            "ccdd",
            "cccddd",
            "ccccdd",
        ];
        for pat in patterns {
            let ast = parse_pattern(pat).unwrap();
            let re = Regex::new(pat).unwrap();
            for input in inputs {
                assert_eq!(ast_is_match(&ast, input), re.is_match(input), "pattern={pat} input={input:?}");
            }
        }
    }
}
