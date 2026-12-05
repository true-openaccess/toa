//! Portable whole-string regular expressions of chapter 9.
//!
//! Normal patterns compile with `regex::Regex` for fast linear-time matching. Valid chapter 9
//! patterns whose bounded repetition counts exceed `regex`'s default compiled NFA size limit
//! (for example `^(a{500000}|b)$`), or whose groups nest deeper than `regex` takes, fall back to
//! an exact length-clamped AST matcher that needs no arbitrary size limit and never unrolls counts
//! larger than the string being checked. The AST is a flat list of nodes, each after its
//! children, and is read, clamped, evaluated and dropped without a call per level: nesting never
//! exhausts the stack (code review E10).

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
    Ast(Ast),
}

impl FieldPattern {
    /// Whether `text` matches the pattern from its actual start to its actual end.
    pub fn is_match(&self, text: &str) -> bool {
        match &self.inner {
            Compiled::Regex(re) => re.is_match(text),
            Compiled::Ast(ast) => ast_is_match(ast, text),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Bound {
    Exact(usize),
    /// Larger than `usize::MAX`: always larger than any string length in memory.
    Overflow,
}

/// A node of the AST; its children are the indices of nodes before it in [`Ast::nodes`].
#[derive(Debug, Clone)]
enum Expr {
    Empty,
    Dead,
    Lit(char),
    Class { negated: bool, ranges: Vec<(char, char)> },
    Seq(Vec<usize>),
    Alt(Vec<usize>),
    Repeat { body: usize, min: Bound, max: Option<Bound> },
}

/// A pattern as a flat list of nodes, each after its children; `root` is the whole pattern.
#[derive(Debug, Clone, Default)]
struct Ast {
    nodes: Vec<Expr>,
    root: usize,
}

impl Ast {
    fn push(&mut self, e: Expr) -> usize {
        self.nodes.push(e);
        self.nodes.len() - 1
    }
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

fn finish_seq(ast: &mut Ast, mut seq: Vec<usize>) -> usize {
    match seq.len() {
        0 => ast.push(Expr::Empty),
        1 => seq.pop().expect("one item"),
        _ => ast.push(Expr::Seq(seq)),
    }
}

fn finish_alt(ast: &mut Ast, mut alts: Vec<usize>, seq: Vec<usize>) -> usize {
    let last = finish_seq(ast, seq);
    if alts.is_empty() {
        return last;
    }
    alts.push(last);
    ast.push(Expr::Alt(alts))
}

fn parse_pattern(s: &str) -> Result<Ast, String> {
    let body = s.strip_prefix('^').and_then(|body| body.strip_suffix('$')).ok_or("write a pattern from ^ to $")?;
    let mut chars = body.chars().peekable();
    let mut ast = Ast::default();
    let mut stack: Vec<(Vec<usize>, Vec<usize>)> = vec![(Vec::new(), Vec::new())];
    let mut can_repeat = false;
    while let Some(c) = chars.next() {
        match c {
            '(' => {
                stack.push((Vec::new(), Vec::new()));
                can_repeat = false;
            }
            ')' if stack.len() > 1 => {
                let (alts, seq) = stack.pop().expect("group frame");
                let group = finish_alt(&mut ast, alts, seq);
                stack.last_mut().expect("parent frame").1.push(group);
                can_repeat = true;
            }
            '|' if stack.len() > 1 => {
                let frame = stack.last_mut().expect("group frame");
                let seq = std::mem::take(&mut frame.1);
                let one = finish_seq(&mut ast, seq);
                stack.last_mut().expect("group frame").0.push(one);
                can_repeat = false;
            }
            '[' => {
                let cls = pattern_class(&mut chars)?;
                let at = ast.push(cls);
                stack.last_mut().expect("frame").1.push(at);
                can_repeat = true;
            }
            '\\' => {
                let ch = pattern_escape(&mut chars, false)?;
                let at = ast.push(Expr::Lit(ch));
                stack.last_mut().expect("frame").1.push(at);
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
                let atom = stack.last_mut().expect("frame").1.pop().expect("repeatable atom");
                let at = ast.push(Expr::Repeat { body: atom, min, max });
                stack.last_mut().expect("frame").1.push(at);
                can_repeat = false;
            }
            c if !PATTERN_SPECIAL.contains(c) => {
                let at = ast.push(Expr::Lit(c));
                stack.last_mut().expect("frame").1.push(at);
                can_repeat = true;
            }
            _ => return Err(format!("{c:?} is outside the portable subset in this position")),
        }
    }
    if stack.len() != 1 {
        return Err("unclosed group".into());
    }
    let (_, seq) = stack.pop().expect("root frame");
    ast.root = finish_seq(&mut ast, seq);
    Ok(ast)
}

/// A whole-string pattern in the portable subset of chapter 9.
pub(crate) fn field_pattern(s: &str) -> Result<FieldPattern, String> {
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

/// What clamping gives for one node: the node of the clamped AST, whether it matches the empty
/// string, and the shortest length it matches (`None`: nothing).
#[derive(Clone, Copy)]
struct Clamped {
    node: usize,
    nullable: bool,
    min_len: Option<usize>,
}

/// In every clamped AST: the empty pattern, and the one that matches nothing.
const EMPTY: usize = 0;
const DEAD: usize = 1;

const CLAMPED_EMPTY: Clamped = Clamped { node: EMPTY, nullable: true, min_len: Some(0) };
const CLAMPED_DEAD: Clamped = Clamped { node: DEAD, nullable: false, min_len: None };

/// Simplify `ast` to an exact equivalent for all substrings of length `<= limit`. Each node is
/// clamped once, after its children, in the order of the list: no call per level.
fn clamp(ast: &Ast, limit: usize) -> Ast {
    let mut out = Ast { nodes: vec![Expr::Empty, Expr::Dead], root: EMPTY };
    let mut done: Vec<Clamped> = Vec::with_capacity(ast.nodes.len());
    for expr in &ast.nodes {
        let c = match expr {
            Expr::Empty => CLAMPED_EMPTY,
            Expr::Dead => CLAMPED_DEAD,
            Expr::Lit(_) | Expr::Class { .. } => {
                if limit == 0 {
                    CLAMPED_DEAD
                } else {
                    Clamped { node: out.push(expr.clone()), nullable: false, min_len: Some(1) }
                }
            }
            Expr::Seq(items) => 'seq: {
                let mut kept = Vec::with_capacity(items.len());
                let mut total = 0usize;
                let mut nullable = true;
                for &item in items {
                    let c = done[item];
                    let Some(m) = c.min_len else { break 'seq CLAMPED_DEAD };
                    let Some(next) = total.checked_add(m).filter(|&n| n <= limit) else { break 'seq CLAMPED_DEAD };
                    total = next;
                    nullable &= c.nullable;
                    if c.node != EMPTY {
                        kept.push(c.node);
                    }
                }
                let node = match kept.len() {
                    0 => EMPTY,
                    1 => kept[0],
                    _ => out.push(Expr::Seq(kept)),
                };
                Clamped { node, nullable, min_len: Some(total) }
            }
            Expr::Alt(branches) => {
                let mut kept = Vec::with_capacity(branches.len());
                let mut min_len: Option<usize> = None;
                let mut nullable = false;
                for &b in branches {
                    let c = done[b];
                    let Some(m) = c.min_len else { continue };
                    min_len = Some(min_len.map_or(m, |cur| cur.min(m)));
                    nullable |= c.nullable;
                    kept.push(c.node);
                }
                match kept.len() {
                    0 => CLAMPED_DEAD,
                    1 => Clamped { node: kept[0], nullable, min_len },
                    _ => Clamped { node: out.push(Expr::Alt(kept)), nullable, min_len },
                }
            }
            Expr::Repeat { body, min, max } => 'rep: {
                if *min == Bound::Exact(0) && *max == Some(Bound::Exact(0)) {
                    break 'rep CLAMPED_EMPTY;
                }
                let inner = done[*body];
                if inner.node == EMPTY {
                    break 'rep CLAMPED_EMPTY;
                }
                let Some(body_min) = inner.min_len else {
                    break 'rep if *min == Bound::Exact(0) { CLAMPED_EMPTY } else { CLAMPED_DEAD };
                };
                // the repetition the body is, when it is one: (body, min, max)
                let nested = match &out.nodes[inner.node] {
                    Expr::Repeat { body: b, min: Bound::Exact(m), max } => Some((*b, *m, *max)),
                    _ => None,
                };
                if inner.nullable {
                    // When ε ∈ L(A), L(A{min,max}) = L(A{0,max}), and for strings of length <= limit,
                    // L(A{0,max}) equals L(A*) whenever max >= limit.
                    let clamped_max = match max {
                        Some(Bound::Exact(hi)) if *hi < limit => Some(Bound::Exact(*hi)),
                        _ => None,
                    };
                    // a repetition of a repetition, read once (a stars-in-stars pattern no longer
                    // takes time as the square of its depth): with at least one repeat allowed,
                    // (B*){0,max} is B*, and (B?)* is B*
                    if clamped_max.as_ref().is_none_or(|m| *m != Bound::Exact(0)) {
                        match nested {
                            Some((_, 0, None)) => break 'rep inner,
                            Some((b, 0, Some(Bound::Exact(1)))) if clamped_max.is_none() => {
                                let node = out.push(Expr::Repeat { body: b, min: Bound::Exact(0), max: None });
                                break 'rep Clamped { node, nullable: true, min_len: Some(0) };
                            }
                            _ => {}
                        }
                    }
                    let node = out.push(Expr::Repeat { body: inner.node, min: Bound::Exact(0), max: clamped_max });
                    break 'rep Clamped { node, nullable: true, min_len: Some(0) };
                }
                let Bound::Exact(lo) = *min else {
                    break 'rep CLAMPED_DEAD;
                };
                let Some(total_min) = lo.checked_mul(body_min).filter(|&n| n <= limit) else {
                    break 'rep CLAMPED_DEAD;
                };
                let max_reps = limit / body_min;
                let clamped_max = match max {
                    Some(Bound::Exact(hi)) if *hi < max_reps => Some(Bound::Exact(*hi)),
                    _ => None,
                };
                if lo == 1 && clamped_max == Some(Bound::Exact(1)) {
                    break 'rep inner;
                }
                // (B+)* is B*, and (B+)+ is B+: one repetition of B, read once
                if let (Some((b, 1, None)), None) = (&nested, &clamped_max) {
                    match lo {
                        0 => {
                            let node = out.push(Expr::Repeat { body: *b, min: Bound::Exact(0), max: None });
                            break 'rep Clamped { node, nullable: true, min_len: Some(0) };
                        }
                        1 => break 'rep inner,
                        _ => {}
                    }
                }
                let node = out.push(Expr::Repeat { body: inner.node, min: Bound::Exact(lo), max: clamped_max });
                Clamped { node, nullable: lo == 0, min_len: Some(total_min) }
            }
        };
        done.push(c);
    }
    out.root = done.get(ast.root).map_or(EMPTY, |c| c.node);
    out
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

/// For each node, whether it matches exactly one character: a literal, a class, or an
/// alternation of such; found after the children, in the order of the list.
fn single_chars(ast: &Ast) -> Vec<bool> {
    let mut out: Vec<bool> = Vec::with_capacity(ast.nodes.len());
    for e in &ast.nodes {
        let one = match e {
            Expr::Lit(_) | Expr::Class { .. } => true,
            Expr::Alt(branches) => !branches.is_empty() && branches.iter().all(|&b| out[b]),
            _ => false,
        };
        out.push(one);
    }
    out
}

/// Whether the single-character node `n` matches `c`: a literal or a class compared at once, an
/// alternation walked with `todo`, a stack the caller keeps for the whole evaluation (codex-r5).
fn matches_single_char(ast: &Ast, n: usize, c: char, todo: &mut Vec<usize>) -> bool {
    match &ast.nodes[n] {
        Expr::Lit(want) => return c == *want,
        Expr::Class { negated, ranges } => return ranges.iter().any(|&(lo, hi)| lo <= c && c <= hi) != *negated,
        _ => {}
    }
    todo.clear();
    todo.push(n);
    while let Some(i) = todo.pop() {
        match &ast.nodes[i] {
            Expr::Lit(want) => {
                if c == *want {
                    return true;
                }
            }
            Expr::Class { negated, ranges } => {
                if ranges.iter().any(|&(lo, hi)| lo <= c && c <= hi) != *negated {
                    return true;
                }
            }
            Expr::Alt(branches) => todo.extend(branches.iter().copied()),
            _ => unreachable!("checked by single_chars"),
        }
    }
    false
}

/// Where a node waits for what one of its children gave.
enum Frame {
    /// The items of a sequence; `next` is the item to evaluate on what the last one gave.
    Seq { node: usize, next: usize },
    /// The branches of an alternation from the same starts; what they gave so far.
    Alt { node: usize, next: usize, starts: BitSet, out: BitSet },
    /// The repetitions of a body its minimum needs: `done` of them given.
    RepMin { node: usize, done: usize },
    /// The repetitions beyond the minimum: what they gave so far, and how many.
    RepMore { node: usize, out: BitSet, steps: usize },
}

/// What a node does next: evaluate a child from a set of starts, or give its end positions.
enum Step {
    Call(usize, BitSet),
    Give(BitSet),
}

/// The body of a repetition, its minimum (`None`: larger than any string), its maximum.
fn bounds(ast: &Ast, node: usize) -> (usize, Option<usize>, Option<usize>) {
    let Expr::Repeat { body, min, max } = &ast.nodes[node] else { unreachable!("a repetition") };
    let lo = match min {
        Bound::Exact(lo) => Some(*lo),
        Bound::Overflow => None,
    };
    let hi = match max {
        Some(Bound::Exact(m)) => Some(*m),
        Some(Bound::Overflow) | None => None,
    };
    (*body, lo, hi)
}

/// How many repetitions beyond the minimum are allowed (`None`: any).
fn extra(lo: Option<usize>, hi: Option<usize>) -> Option<usize> {
    hi.map(|m| m.saturating_sub(lo.unwrap_or(0)))
}

/// The repetitions beyond the minimum, from `cur`.
fn more(ast: &Ast, stack: &mut Vec<Frame>, node: usize, cur: BitSet) -> Step {
    let (body, lo, hi) = bounds(ast, node);
    if cur.is_empty() || extra(lo, hi) == Some(0) {
        return Step::Give(cur);
    }
    stack.push(Frame::RepMore { node, out: cur.clone(), steps: 0 });
    Step::Call(body, cur)
}

/// A node evaluated from `set`: what it gives at once, or a frame and the call of a child.
fn start(
    ast: &Ast,
    single: &[bool],
    chars: &[char],
    stack: &mut Vec<Frame>,
    todo: &mut Vec<usize>,
    node: usize,
    set: BitSet,
) -> Step {
    let len = chars.len();
    if set.is_empty() {
        return Step::Give(BitSet::empty(len));
    }
    match &ast.nodes[node] {
        Expr::Empty => Step::Give(set),
        Expr::Dead => Step::Give(BitSet::empty(len)),
        Expr::Lit(_) | Expr::Class { .. } => {
            let mut out = BitSet::empty(len);
            set.for_each(|i| {
                if i < len && matches_single_char(ast, node, chars[i], todo) {
                    out.insert(i + 1);
                }
            });
            Step::Give(out)
        }
        Expr::Seq(items) => {
            stack.push(Frame::Seq { node, next: 1 });
            Step::Call(items[0], set)
        }
        Expr::Alt(branches) => {
            stack.push(Frame::Alt { node, next: 1, starts: set.clone(), out: BitSet::empty(len) });
            Step::Call(branches[0], set)
        }
        Expr::Repeat { .. } => {
            let (body, lo, hi) = bounds(ast, node);
            let Some(lo) = lo else { return Step::Give(BitSet::empty(len)) };
            if single[body] {
                let mut run = vec![0usize; len + 1];
                for i in (0..len).rev() {
                    if matches_single_char(ast, body, chars[i], todo) {
                        run[i] = run[i + 1] + 1;
                    }
                }
                let mut diff = vec![0i64; len + 2];
                set.for_each(|i| {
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
                return Step::Give(out);
            }
            if lo == 0 {
                return more(ast, stack, node, set);
            }
            stack.push(Frame::RepMin { node, done: 1 });
            Step::Call(body, set)
        }
    }
}

/// What a child gave, to the node that waits for it.
fn deliver(ast: &Ast, stack: &mut Vec<Frame>, frame: Frame, r: BitSet) -> Step {
    match frame {
        Frame::Seq { node, next } => {
            let Expr::Seq(items) = &ast.nodes[node] else { unreachable!("a sequence") };
            if next < items.len() && !r.is_empty() {
                stack.push(Frame::Seq { node, next: next + 1 });
                Step::Call(items[next], r)
            } else {
                Step::Give(r)
            }
        }
        Frame::Alt { node, next, starts, mut out } => {
            let Expr::Alt(branches) = &ast.nodes[node] else { unreachable!("an alternation") };
            out.union_with(&r);
            if next < branches.len() {
                let again = starts.clone();
                stack.push(Frame::Alt { node, next: next + 1, starts, out });
                Step::Call(branches[next], again)
            } else {
                Step::Give(out)
            }
        }
        Frame::RepMin { node, done } => {
            let (body, lo, _) = bounds(ast, node);
            if r.is_empty() {
                Step::Give(r)
            } else if done < lo.unwrap_or(0) {
                stack.push(Frame::RepMin { node, done: done + 1 });
                Step::Call(body, r)
            } else {
                more(ast, stack, node, r)
            }
        }
        Frame::RepMore { node, mut out, steps } => {
            let (body, lo, hi) = bounds(ast, node);
            let mut next = r;
            next.subtract(&out);
            if next.is_empty() {
                return Step::Give(out);
            }
            out.union_with(&next);
            let steps = steps + 1;
            if extra(lo, hi).is_none_or(|limit| steps < limit) {
                stack.push(Frame::RepMore { node, out, steps });
                Step::Call(body, next)
            } else {
                Step::Give(out)
            }
        }
    }
}

/// The end positions of `root` matched from each of `starts`: a stack of frames in place of a
/// call per level of the pattern.
fn eval(ast: &Ast, single: &[bool], chars: &[char], root: usize, starts: BitSet) -> BitSet {
    let mut stack: Vec<Frame> = Vec::new();
    let mut todo: Vec<usize> = Vec::new();
    let mut step = start(ast, single, chars, &mut stack, &mut todo, root, starts);
    loop {
        step = match step {
            Step::Call(node, set) => start(ast, single, chars, &mut stack, &mut todo, node, set),
            Step::Give(r) => match stack.pop() {
                None => return r,
                Some(frame) => deliver(ast, &mut stack, frame, r),
            },
        };
    }
}

fn ast_is_match(ast: &Ast, text: &str) -> bool {
    let chars: Vec<char> = text.chars().collect();
    let clamped = clamp(ast, chars.len());
    if clamped.root == DEAD {
        return false;
    }
    let single = single_chars(&clamped);
    let mut starts = BitSet::empty(chars.len());
    starts.insert(0);
    eval(&clamped, &single, &chars, clamped.root, starts).contains(chars.len())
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

    /// Groups nested deeper than `regex` takes fall back to the AST matcher; it reads, clamps,
    /// evaluates and drops them without a call per level, so nesting never exhausts the stack
    /// (code review E10, codex-8, gemini-4). Run on a thread with a small stack, as a test thread
    /// of 64 KiB, to fail at once where a call per level is left.
    #[test]
    fn groups_nested_deeply() {
        let deep = 5_000;
        let run = move || {
            let seq = format!("^{}{}$", "(a".repeat(deep), ")".repeat(deep));
            let p = field_pattern(&seq).unwrap();
            assert!(matches!(p.inner, Compiled::Ast(_)), "deeper than regex takes");
            assert!(p.is_match(&"a".repeat(deep)));
            assert!(!p.is_match(&"a".repeat(deep - 1)));
            let alt = format!("^{}a{}$", "(b|".repeat(deep), ")".repeat(deep));
            let p = field_pattern(&alt).unwrap();
            assert!(p.is_match("a") && p.is_match("b") && !p.is_match("c") && !p.is_match("ab"));
            // stars in stars, pluses in stars, optionals in stars: each folds into the one below
            // it, so the whole depth is read once
            for (open, close) in [("(", ")*"), ("(", ")+"), ("((", ")+)*"), ("((", ")?)*")] {
                let rep = format!("^{}a{}$", open.repeat(deep), close.repeat(deep));
                let p = field_pattern(&rep).unwrap();
                assert_eq!(p.is_match(""), close != ")+", "{open}{close}");
                assert!(p.is_match("aaa") && !p.is_match("ab"), "{open}{close}");
            }
            let mixed = format!("^{}{}$", "(a|bc)(".repeat(deep), ")?".repeat(deep));
            let p = field_pattern(&mixed).unwrap();
            assert!(p.is_match("abca") && !p.is_match("abcb"));
        };
        std::thread::Builder::new().stack_size(64 * 1024).spawn(run).unwrap().join().unwrap();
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
            "^(a(b|c)*)+d?$",
            "^((a|b)c?){1,3}$",
            "^(((a)*)*b?)+$",
            "^((a*)*b)*$",
            "^((a+)*)+$",
            "^((a+)+b)+$",
            "^((a?)*)?b$",
            "^((ab)*){0,1}c$",
            "^((a*){2,3})*$",
            "^((a+){0,2})+b$",
            "^(a|(b|(c|(d))))(a?(b(c)?)?)?$",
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
