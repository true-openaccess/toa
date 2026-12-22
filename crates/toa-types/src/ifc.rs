//! `ifc`, the module definition (chapter 12): `ifc.yaml` with the module's name and pins.

use toa_core::manifest::Node;
use toa_core::Problem;

use crate::v::{self, V};
use crate::{files_beyond, Object, IFC};

/// `[a-z][a-z0-9]*(-[a-z0-9]+)*` (12.2).
pub(crate) fn is_module(s: &str) -> bool {
    !s.is_empty()
        && s.as_bytes()[0].is_ascii_lowercase()
        && !s.ends_with('-')
        && !s.contains("--")
        && s.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
}

/// `[a-zA-Z][a-zA-Z0-9_]*`.
pub(crate) fn is_pin(s: &str) -> bool {
    v::word(s, v::letter, v::alnum_us, 0, usize::MAX)
}

pub(crate) const KINDS: &[&str] = &["analog", "digital", "supply", "ground"];
pub(crate) const DIRECTIONS: &[&str] = &["in", "out", "inout"];

pub(crate) fn check(o: &Object, out: &mut Vec<Problem>) {
    if let Some(t) = o.type_file {
        check_type_file(t, out);
    }
    // 12.4 item 3: the terminals of symbol.rnl are the pins
    if let (Some(t), Some(b)) = (o.type_file, o.bytes("symbol.rnl")) {
        check_symbol(t, &String::from_utf8_lossy(b), out);
    }
    // 12.4 item 4: only the files of 12.3
    files_beyond(IFC, o, &|p| p == "symbol.rnl", &|_| false, "12.4", out);
}

/// A terminal a pin of RNL binds: a name (of a port of the subcircuit), or a number (the port
/// at that place, from 1) (RNL 0.4, 9.2.4 and 11.3). A number too large to be read is kept as
/// written: it falls outside the pins, whatever they are.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Terminal {
    Name(String),
    Number(u128),
    Beyond(String),
}

/// The text without the comments of RNL (`/* … */` and `// …`), quoted text kept.
fn without_comments(text: &str) -> String {
    let b = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'"' => {
                let end = after_quoted(b, i);
                out.push_str(&text[i..end]);
                i = end;
                continue;
            }
            b'/' if text[i..].starts_with("/*") => {
                i = text[i + 2..].find("*/").map(|e| i + 2 + e + 2).unwrap_or(b.len());
                out.push(' ');
                continue;
            }
            b'/' if text[i..].starts_with("//") => {
                i = text[i..].find('\n').map(|e| i + e).unwrap_or(b.len());
                continue;
            }
            _ => {}
        }
        let ch = text[i..].chars().next().unwrap_or(' ');
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

/// The end of an RNL 0.4 string. A backslash is literal and a pair of quotes is one quote.
fn after_quoted(b: &[u8], i: usize) -> usize {
    quoted_end(b, i).unwrap_or_else(|| (i + 1..b.len()).find(|&j| matches!(b[j], b'\n' | b'\r')).unwrap_or(b.len()))
}

fn quoted_end(b: &[u8], i: usize) -> Option<usize> {
    let mut j = i + 1;
    while let Some(&c) = b.get(j) {
        match c {
            b'\n' | b'\r' => return None,
            b'"' if b.get(j + 1) == Some(&b'"') => j += 2,
            b'"' => return Some(j + 1),
            _ => j += 1,
        }
    }
    None
}

/// One value of `terminal=` at `i`: a quoted name or a number; and where it ends.
fn terminal_value(s: &str, i: usize) -> Option<(Terminal, usize)> {
    let b = s.as_bytes();
    let i = skip_spaces(b, i);
    match b.get(i)? {
        b'"' => {
            let e = quoted_end(b, i)?;
            Some((Terminal::Name(s[i + 1..e - 1].replace(r#""""#, r#"""#)), e))
        }
        c if c.is_ascii_digit() => {
            let e = (i..b.len()).find(|&k| !b[k].is_ascii_digit()).unwrap_or(b.len());
            let digits = &s[i..e];
            let t = digits.parse::<u128>().map_or_else(|_| Terminal::Beyond(digits.to_string()), Terminal::Number);
            Some((t, e))
        }
        _ => None,
    }
}

/// Recognize a symbol declaration in a package, ignoring comments and quoted text.
/// The RNL reader remains responsible for checking the symbol's drawing.
pub fn defines_symbol(text: &str) -> bool {
    !declarations(text, false).is_empty()
}

/// Names on actual symbol declarations, without the binding prefix.
pub fn symbol_names(text: &str) -> Vec<String> {
    declarations(text, true)
}

fn declarations(text: &str, package_only: bool) -> Vec<String> {
    let mut names = Vec::new();
    let mut code = without_comments(text).into_bytes();
    let mut i = 0;
    while i < code.len() {
        if code[i] == b'"' {
            let end = after_quoted(&code, i);
            code[i..end].fill(b' ');
            i = end;
        } else {
            i += 1;
        }
    }
    let Ok(code) = std::str::from_utf8(&code) else { return names };
    const KEY: &str = "@DEFINE-SYMBOL";
    for (at, _) in code.match_indices(KEY) {
        let Some(lhs) = code[..at].trim_end().strip_suffix('=') else { continue };
        let name = lhs.trim_end().rsplit([';', '{', '}', ' ', '\t', '\n', '\r']).next().unwrap_or("");
        if !(name.starts_with('$') || !package_only && name.starts_with('%')) || name.len() == 1 {
            continue;
        }
        let mut rest = code[at + KEY.len()..].trim_start();
        if rest.starts_with('(') {
            let mut depth = 0;
            for (i, c) in rest.char_indices() {
                if c == '(' {
                    depth += 1;
                }
                if c == ')' {
                    depth -= 1;
                    if depth == 0 {
                        rest = rest[i + 1..].trim_start();
                        break;
                    }
                }
            }
        }
        if rest.strip_prefix('{').is_some_and(|body| body.contains('}')) {
            names.push(name[1..].to_owned());
        }
    }
    names
}

fn skip_spaces(b: &[u8], mut i: usize) -> usize {
    while i < b.len() && b[i].is_ascii_whitespace() {
        i += 1;
    }
    i
}

/// The value of `terminal=` at `i`: one terminal, or an array of them.
fn terminals_at(s: &str, i: usize) -> Vec<Terminal> {
    let b = s.as_bytes();
    let i = skip_spaces(b, i);
    if b.get(i) != Some(&b'[') {
        return terminal_value(s, i).map(|(t, _)| vec![t]).unwrap_or_default();
    }
    let mut out = Vec::new();
    let mut at = i + 1;
    while let Some((t, e)) = terminal_value(s, at) {
        out.push(t);
        at = skip_spaces(b, e);
        if b.get(at) == Some(&b',') {
            at += 1;
        } else {
            break;
        }
    }
    out
}

/// The terminals of one `@PIN(…)`, its arguments starting at `start`, and where the record
/// ends: `terminal` as a whole word of its own arguments, outside quotes and nested brackets.
fn pin_at(s: &str, start: usize) -> (Vec<Terminal>, usize) {
    let b = s.as_bytes();
    let word = |c: u8| c.is_ascii_alphanumeric() || c == b'_' || c == b'-';
    let mut depth = 0usize;
    let mut found: Option<Vec<Terminal>> = None;
    let mut i = start;
    while i < b.len() {
        match b[i] {
            b'"' => {
                i = after_quoted(b, i);
                continue;
            }
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' if depth > 0 => depth -= 1,
            b')' => return (found.unwrap_or_default(), i + 1),
            c if word(c) => {
                let e = (i..b.len()).find(|&k| !word(b[k])).unwrap_or(b.len());
                let after = skip_spaces(b, e);
                if depth == 0 && found.is_none() && &s[i..e] == "terminal" && b.get(after) == Some(&b'=') {
                    found = Some(terminals_at(s, after + 1));
                }
                i = e;
                continue;
            }
            _ => {}
        }
        i += 1;
    }
    (found.unwrap_or_default(), b.len())
}

/// The terminals of each pin of an RNL text, in the order written: `terminal="…"`, a number, or
/// an array of them (`terminal=["D<3>", …, "D<0>"]`, one pin for several terminals) in each
/// `@PIN(…)`; comments left out. This reads no more of RNL than that.
pub(crate) fn rnl_terminals(text: &str) -> Vec<Vec<Terminal>> {
    // the records as written, or carried in comment lines (`// @RNL { … }`) as a netlist
    // carries them
    let found = terminals_in(text);
    if found.is_empty() {
        terminals_in(&uncarried(text))
    } else {
        found
    }
}

fn terminals_in(text: &str) -> Vec<Vec<Terminal>> {
    let clean = without_comments(text);
    let b = clean.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    // `@PIN` followed by its bracket, as RNL writes it: `@PIN (` is no pin (12.4); never in quotes
    while i < b.len() {
        match b[i] {
            b'"' => i = after_quoted(b, i),
            b'@' if clean[i..].starts_with("@PIN(") => {
                let (terms, end) = pin_at(&clean, i + 5);
                if !terms.is_empty() {
                    out.push(terms);
                }
                i = end;
            }
            _ => i += 1,
        }
    }
    out
}

/// The text of RNL records carried in comment lines: each line's `//` or `*` taken off.
fn uncarried(text: &str) -> String {
    text.lines()
        .map(|l| {
            let t = l.trim_start();
            t.strip_prefix("//").or_else(|| t.strip_prefix('*')).unwrap_or(l)
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// 12.4 item 3, as far as the symbol tells. RNL matches a terminal name to the port of that name
/// and a number to the port at that position (RNL 0.4, 11.3); the names of the bits of a bus are
/// the circuit netlist's, which the module definition does not know (12.2: by place, never by
/// name). The terminals of all the `@PIN`s, those in arrays too, are first made one set: those
/// that reach the same port, by a name (case ignored) or by its position, are one terminal drawn
/// in several places (B53); so are bit names written again. Then each pin of width 1 needs its
/// terminal in the set, and the buses together need as many of the other names as they have
/// bits not drawn by position, given out in the order of `pins`; nothing is left: no name that is
/// no pin, no position outside the pins. Positions are counted as `u128`, so that no width of
/// `u64` makes them overflow (chapter 11). A check of content.
fn check_symbol(t: &Node, text: &str, out: &mut Vec<Problem>) {
    use std::collections::BTreeSet;
    let groups = rnl_terminals(text);
    let pins = crate::pins(t);
    let say = |out: &mut Vec<Problem>, m: String| out.push(Problem::content("E_SYMBOL_PINS", "12.4", "symbol.rnl", m));
    // a symbol with no terminal at all draws no pin: said, not passed over
    if groups.is_empty() {
        if !pins.is_empty() {
            say(out, "the symbol has no @PIN with a terminal: it draws none of the pins of ifc.yaml".into());
        }
        return;
    }
    // the first position (from 1) of each pin, by the widths added up
    let mut first: Vec<u128> = Vec::with_capacity(pins.len());
    let mut at: u128 = 1;
    for p in &pins {
        first.push(at);
        at += u128::from(p.width);
    }
    let ports = at - 1;
    let pin_of = |k: u128| (0..pins.len()).find(|&i| k >= first[i] && k - first[i] < u128::from(pins[i].width));
    let by_name = |n: &str| pins.iter().position(|p| p.width == 1 && p.name.eq_ignore_ascii_case(n));

    // The ports reached by position or by a scalar pin's name, and the other names, each once
    // (case ignored). A name equal to a bus's name can still be one of its bits.
    let mut reached: BTreeSet<u128> = BTreeSet::new();
    let mut outside: Vec<String> = Vec::new();
    let mut others: Vec<String> = Vec::new();
    let mut seen: BTreeSet<String> = BTreeSet::new();
    for term in groups.iter().flatten() {
        match term {
            Terminal::Number(k) => match pin_of(*k) {
                Some(_) => {
                    reached.insert(*k);
                }
                None if !outside.contains(&k.to_string()) => outside.push(k.to_string()),
                None => {}
            },
            Terminal::Beyond(d) => {
                if !outside.contains(d) {
                    outside.push(d.clone());
                }
            }
            Terminal::Name(n) => match by_name(n) {
                Some(i) => {
                    reached.insert(first[i]);
                }
                None if seen.insert(n.to_ascii_lowercase()) => others.push(n.clone()),
                None => {}
            },
        }
    }

    let mut missing: Vec<String> = Vec::new();
    let mut buses: Vec<String> = Vec::new();
    // the bits each bus still needs after its positions, given the other names in the order of
    // pins
    let mut left = others.len() as u128;
    for (i, p) in pins.iter().enumerate() {
        let w = u128::from(p.width);
        let by_place = reached.range(first[i]..first[i] + w).count() as u128;
        if p.width == 1 {
            if by_place == 0 {
                missing.push(p.name.clone());
            }
            continue;
        }
        let need = w - by_place;
        let given = need.min(left);
        left -= given;
        if given < need {
            buses.push(format!("the bus {} (width {}) has {} different terminals", p.name, p.width, by_place + given));
        }
    }
    if !missing.is_empty() {
        say(out, format!("the symbol does not draw the pins {}", missing.join(", ")));
    }
    if left > 0 {
        let extra = &others[others.len() - left as usize..];
        say(out, format!("the symbol has terminals that no pin of ifc.yaml is named: {}", extra.join(", ")));
    }
    if !outside.is_empty() {
        say(out, format!("the terminals {} fall outside the {ports} ports of the pins", outside.join(", ")));
    }
    for b in buses {
        say(out, b);
    }
}

fn check_type_file(t: &Node, out: &mut Vec<Problem>) {
    let mut v = V { out, section: "12.2", file: "ifc.yaml".into() };
    if !v.fields(t, "", &["module", "pins"], &["module", "pins"]) {
        return;
    }
    if let Some(m) = t.get("module") {
        v.shaped(m, "module", is_module, "a module name: [a-z][a-z0-9]*(-[a-z0-9]+)*");
    }
    let Some(pins) = t.get("pins").and_then(|p| v.list(p, "pins", 1)) else { return };
    let mut seen: Vec<String> = Vec::new();
    for (i, p) in pins.iter().enumerate() {
        let at = format!("pins/{i}");
        if !v.fields(p, &at, &["name", "kind", "direction", "width", "description"], &["name"]) {
            continue;
        }
        if let Some(n) =
            p.get("name").and_then(|n| v.shaped(n, &format!("{at}/name"), is_pin, "a port name: [a-zA-Z][a-zA-Z0-9_]*"))
        {
            // 12.4 item 2: compared without regard to case
            let l = n.to_ascii_lowercase();
            if seen.contains(&l) {
                // said under the section that makes the rule, as the table of codes has it
                // (gemini-s3), not the section of the fields
                let fields = std::mem::replace(&mut v.section, "12.4");
                v.err(
                    "E_PIN_TWICE",
                    &format!("{at}/name"),
                    format!("the pin {n} is there twice (compared without regard to case)"),
                );
                v.section = fields;
            }
            seen.push(l);
        }
        if let Some(k) = p.get("kind") {
            v.one_of(k, &format!("{at}/kind"), KINDS);
        }
        if let Some(d) = p.get("direction") {
            v.one_of(d, &format!("{at}/direction"), DIRECTIONS);
        }
        if let Some(w) = p.get("width") {
            v.int(w, &format!("{at}/width"), 1, i64::MAX);
        }
        if let Some(d) = p.get("description") {
            v.string(d, &format!("{at}/description"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{check_type as type_check, Nothing, Object};
    use std::fmt::Write as _;
    use toa_core::manifest::parse;

    fn codes(tf: &str, files: &[&str]) -> Vec<String> {
        let m = parse(b"toa: 1\ntype: ifc\ntitle: x\n").unwrap();
        let t = parse(tf.as_bytes()).unwrap();
        let files: Vec<(String, Vec<u8>)> = files.iter().map(|f| (f.to_string(), Vec::new())).collect();
        let o = Object { manifest: &m, type_file: Some(&t), files: &files };
        type_check(IFC, &o, &Nothing).into_iter().filter(|p| p.is_error()).map(|p| p.code.to_string()).collect()
    }

    #[test]
    fn a_module_definition() {
        let ok = "module: strongarm-comp\npins:\n- {name: inp, kind: analog, direction: in}\n- {name: d, width: 8}\n";
        assert!(codes(ok, &["toa.yaml", "ifc.yaml", "README.md", "LICENSE"]).is_empty());
        // a symbol with no terminal joins no pin (12.4 item 3)
        assert_eq!(codes(ok, &["toa.yaml", "ifc.yaml", "symbol.rnl"]), ["E_SYMBOL_PINS"]);
        assert_eq!(codes(ok, &["toa.yaml", "ifc.yaml", "block.png"]), ["E_FILES_EXTRA"], "no pictures in 0.3");
        // the terminals of the symbol are the pins, by count: a bus by one pin of as many
        // terminals, or by terminals that do not name a scalar pin (12.2)
        let m = parse(b"toa: 1\ntype: ifc\ntitle: x\n").unwrap();
        let sym = |ifc: &str, body: &str| {
            let t = parse(ifc.as_bytes()).unwrap();
            let files = vec![("symbol.rnl".to_string(), body.as_bytes().to_vec())];
            let o = Object { manifest: &m, type_file: Some(&t), files: &files };
            type_check(IFC, &o, &Nothing)
                .into_iter()
                .filter(|p| p.code == "E_SYMBOL_PINS")
                .map(|p| p.message)
                .collect::<Vec<_>>()
        };
        let bits = |n: &str, w: u32| (0..w).rev().map(|k| format!("\"{n}_{k}\"")).collect::<Vec<_>>().join(", ");
        let ifc = "module: cap-array\npins:\n- {name: VDAC, width: 128}\n- {name: VFIR, width: 128}\n- {name: en}\n- {name: VSS}\n";
        let good = format!(
            "@VERSION(\"0.4\"); @PACKAGE(name=\"cap-array-sym\", version=\"1\");\n$S = @DEFINE-SYMBOL {{\n %a = (-4, 0) @PIN(terminal=[{}], label=\"VDAC<127:0>\", direction=\"left\");\n %b = (4, 0) @PIN(label=\"VFIR\", terminal=[{}]);\n %c = (0, 4) @PIN(terminal=\"EN\"); /* case ignored */\n %d = (0, -4) @PIN(terminal=258); // the port at that place\n /* %e = (0, 0) @PIN(terminal=\"x\"); */\n}};\n",
            bits("VDAC", 128),
            bits("VFIR", 128)
        );
        assert!(sym(ifc, &good).is_empty(), "{:?}", sym(ifc, &good));
        // a bus drawn as one pin per bit, bits named <k>
        let each: String = (0..4).map(|k| format!("%p{k} = ({k}, 0) @PIN(terminal=\"D<{k}>\");\n")).collect();
        let small = "module: x\npins:\n- {name: D, width: 4}\n- {name: q}\n";
        assert!(sym(small, &format!("{each}%q = (9, 0) @PIN(terminal=\"q\");\n")).is_empty());
        // one bit too few and a pin not drawn: each said as it is
        let p = sym(small, &each.replace("%p3 = (3, 0) @PIN(terminal=\"D<3>\");\n", ""));
        assert_eq!(p, ["the symbol does not draw the pins q", "the bus D (width 4) has 3 different terminals"]);
        // an array of 3 for a bus of 4: three of its terminals, one too few
        let p = sym(small, "@PIN(terminal=[\"a\", \"b\", \"c\"]); @PIN(terminal=\"q\");\n");
        assert_eq!(p, ["the bus D (width 4) has 3 different terminals"]);
        // B53: one pin drawn in several places, by its name in any case, by its position, or
        // both; a bit of a bus drawn again: one terminal each
        let p = sym(small, &format!("{each}@PIN(terminal=\"q\");\n@PIN(terminal=\"Q\");\n@PIN(terminal=\"q\");\n"));
        assert!(p.is_empty(), "q drawn three times: {p:?}");
        let p = sym(small, &format!("{each}@PIN(terminal=\"q\");\n@PIN(terminal=5);\n@PIN(terminal=5);\n"));
        assert!(p.is_empty(), "q by its name and by its position: {p:?}");
        let p = sym(small, &format!("{each}@PIN(terminal=\"D<0>\");\n@PIN(terminal=\"q\");\n"));
        assert!(p.is_empty(), "a bit drawn twice: {p:?}");
        let supply = "module: x\npins:\n- {name: VDD, kind: power}\n- {name: out}\n- {name: GND5, kind: ground}\n";
        let three = "@PIN(terminal=\"GND5\"); @PIN(terminal=\"gnd5\"); @PIN(terminal=\"GND5\");\n\
                     @PIN(terminal=\"VDD\"); @PIN(terminal=1); @PIN(terminal=\"out\");\n";
        assert!(sym(supply, three).is_empty(), "{:?}", sym(supply, three));
        // still wrong: a pin drawn nowhere; a name that is no pin; a position outside the pins
        let p = sym(supply, &three.replace("@PIN(terminal=\"out\");", ""));
        assert_eq!(p, ["the symbol does not draw the pins out"]);
        let p = sym(supply, &format!("{three}@PIN(terminal=\"VCC\");\n"));
        assert_eq!(p, ["the symbol has terminals that no pin of ifc.yaml is named: VCC"]);
        let p = sym(supply, &format!("{three}@PIN(terminal=4);\n"));
        assert_eq!(p, ["the terminals 4 fall outside the 3 ports of the pins"]);
        // a name that is no pin, beside the bus bits
        let p = sym(small, &format!("{each}@PIN(terminal=\"q\"); @PIN(terminal=\"z\");\n"));
        assert_eq!(p, ["the symbol has terminals that no pin of ifc.yaml is named: z"]);
        // a symbol with no terminal at all is said, not passed over
        assert_eq!(sym(small, "no pins here").len(), 1);
        // signals bundled in one pin of the symbol: each terminal is its pin's (ZIC_ADC)
        let fir = "module: fir
pins:
- {name: FIR_SHIFT}
- {name: FIR_RST}
- {name: FIR_DIN}
";
        let bundle = "@PIN(terminal=[\"FIR_SHIFT\", \"fir_rst\", \"FIR_DIN\"], label=\"FIR\");
";
        assert!(sym(fir, bundle).is_empty(), "{:?}", sym(fir, bundle));
        // bundled with a bus in one array: q is its pin's, the other four are the bus D
        let mixed = "@PIN(terminal=[\"q\", \"D_3\", \"D_2\", \"D_1\", \"D_0\"]);
";
        assert!(sym(small, mixed).is_empty(), "{:?}", sym(small, mixed));
        // a name of the bundle that is no pin: it is left over, and its pin has no terminal
        let p = sym(fir, &bundle.replace("FIR_DIN", "FIR_DINX"));
        assert_eq!(p.len(), 2, "{p:?}");
        assert_eq!(
            p,
            [
                "the symbol does not draw the pins FIR_DIN",
                "the symbol has terminals that no pin of ifc.yaml is named: FIR_DINX"
            ]
        );
        // review 8, M30: the terminals of the whole symbol are one set (12.4)
        let two = "module: x\npins:\n- {name: A, width: 2}\n- {name: B, width: 2}\n";
        // two arrays that share a terminal have three, not four (Codex R8-8)
        let p = sym(two, "@PIN(terminal=[\"x\", \"y\"]); @PIN(terminal=[\"Y\", \"z\"]);\n");
        assert_eq!(p, ["the bus B (width 2) has 1 different terminals"]);
        // one array holds two buses; the bits of one bus are in two arrays; positions beside
        // names, in one array or apart
        for body in [
            "@PIN(terminal=[\"a0\", \"a1\", \"b0\", \"b1\"]);\n",
            "@PIN(terminal=[\"a0\", \"b0\"]); @PIN(terminal=[\"a1\", \"b1\"]);\n",
            "@PIN(terminal=[1, 2]); @PIN(terminal=[\"b0\", \"b1\"]);\n",
            "@PIN(terminal=[1, \"b0\", 2, \"b1\"]);\n",
            "@PIN(terminal=[\"a0\"]); @PIN(terminal=2); @PIN(terminal=[3, 4]);\n",
        ] {
            assert!(sym(two, body).is_empty(), "{body}: {:?}", sym(two, body));
        }
        // RNL 0.4 doubles double quotes, and treats a backslash as an ordinary character.
        for body in [
            r#"@PIN(label="terminal=9", terminal="q");"#,
            r#"@PIN(label="a, terminal=[""z""]", terminal="q");"#,
            r#"@PIN(label="say ""hi)"" terminal=8", terminal="q");"#,
            r#"@PIN(terminal="q", label="@PIN(terminal=""zz"")");"#,
            r#"@PIN(label="ends with a backslash\", terminal="q");"#,
        ] {
            assert!(sym(small, &format!("{each}{body}\n")).is_empty(), "{body}");
        }
        assert_eq!(sym(small, &format!("{each}@PIN(terminal='q');\n")), ["the symbol does not draw the pins q"],);
        let p = sym(small, &format!(r#"{each}@PIN(terminal="q"); @PIN(terminal="a""b");"#));
        assert_eq!(p, ["the symbol has terminals that no pin of ifc.yaml is named: a\"b"]);
        // `@PIN (` is no pin: q is not drawn
        let p = sym(small, &format!("{each}@PIN (terminal=\"q\");\n"));
        assert_eq!(p, ["the symbol does not draw the pins q"]);
        // the bounds of the positions: q at u64::MAX, r beyond it; a number past what can be
        // read falls outside the pins (Gemini R8-43)
        // 18 buses of 999999999999999999 bits and one of 446744073709551632 put q at u64::MAX
        let mut wide = String::from("module: x\npins:\n");
        for k in 0..18 {
            let _ = writeln!(wide, "- {{name: A{k}, width: 999999999999999999}}");
        }
        wide.push_str("- {name: B, width: 446744073709551632}\n- {name: q}\n- {name: r}\n");
        let drawn =
            |p: &[String], pin: &str| !p.iter().any(|m| m == &format!("the symbol does not draw the pins {pin}"));
        let p = sym(&wide, "@PIN(terminal=18446744073709551615); @PIN(terminal=\"r\");\n");
        assert!(drawn(&p, "q") && drawn(&p, "r"), "q by its position u64::MAX: {p:?}");
        let p = sym(&wide, "@PIN(terminal=18446744073709551615);\n");
        assert!(drawn(&p, "q") && !drawn(&p, "r"), "r, past u64::MAX, not drawn is said: {p:?}");
        let p = sym(&wide, "@PIN(terminal=18446744073709551616); @PIN(terminal=\"q\");\n");
        assert!(drawn(&p, "r") && !p.iter().any(|m| m.contains("fall outside")), "u64::MAX + 1 is r's: {p:?}");
        let p = sym(
            small,
            &format!("{each}@PIN(terminal=\"q\"); @PIN(terminal=999999999999999999999999999999999999999999);\n"),
        );
        assert_eq!(
            p,
            ["the terminals 999999999999999999999999999999999999999999 fall outside the 5 ports of the pins"]
        );

        let bad = "module: Strong\npins:\n- {name: a}\n- {name: A, kind: power, width: 0}\nname: x\n";
        assert_eq!(
            codes(bad, &["toa.yaml", "ifc.yaml"]),
            ["E_FIELD_UNKNOWN", "E_FIELD", "E_PIN_TWICE", "E_FIELD", "E_FIELD"]
        );
    }
}
