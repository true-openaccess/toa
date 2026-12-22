//! The one reading of netlists and Verilog-A: statement by statement, with the languages of
//! Annex D.1, comments (line and block), quotes and continuation lines. What checking a `ckt` or
//! `tbn` (13.4, 14.4, through [`crate::netlist`]) and assembling a run (7.6) read is read here:
//! where each word is in the file, the names of subcircuits and modules where they are defined
//! and instantiated, the files included, the probes of a testbench, the analyses and the
//! subcircuits' bodies. Nothing else of a statement is parsed.

use crate::netlist::{lang, Lang};

/// A word of a statement: where it starts in the file, and its text. A parameter written with
/// spaces around `=` (`w = 1u`) is one word `w=1u`, which then is not the text at `at`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Word {
    pub at: usize,
    pub text: String,
}

/// One logical statement: its words (parentheses are words of their own in Spectre and
/// Verilog-A), where it starts and ends in the file, its first line (from 1), the language it is
/// written in, the depth of subcircuits and modules it is at (0 at the top level, the statement
/// that opens or closes one counted outside it), the depth of braces before it, and its text as
/// written: comments and continuation marks taken out, lines joined by a space.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stmt {
    pub words: Vec<Word>,
    pub start: usize,
    pub end: usize,
    pub line: usize,
    pub lang: Lang,
    pub depth: usize,
    pub braces: usize,
    /// The depth of braces after it.
    pub braces_after: usize,
    pub raw: String,
    /// The parts of the file the statement is written in, comments and continuation marks left
    /// out, as byte ranges.
    pub parts: Vec<(usize, usize)>,
}

impl Stmt {
    pub fn word(&self, i: usize) -> &str {
        self.words.get(i).map(|w| w.text.as_str()).unwrap_or("")
    }
    fn kw(&self) -> String {
        self.word(0).to_ascii_lowercase()
    }
    /// The text of the statement as written (lines joined by spaces, comments left out).
    pub fn text(&self) -> String {
        self.raw.clone()
    }
}

/// The parts of a line that are not comments, as byte ranges of the file; whether a block
/// comment is still open after it. Quotes are kept whole: a comment mark inside them is text.
fn code_of(
    text: &str,
    from: usize,
    to: usize,
    lang: Lang,
    in_block: &mut bool,
    portable: bool,
    cdl: bool,
) -> Vec<(usize, usize)> {
    let b = text.as_bytes();
    let mut out = Vec::new();
    let mut i = from;
    // a whole line of comment: by its first character
    if !*in_block {
        let l = text[from..to].trim_start();
        let whole = match lang {
            Lang::Spectre => l.starts_with("//") || l.starts_with('*'),
            Lang::Spice => l.starts_with('*') || l.starts_with(';') || l.starts_with("//") || l.starts_with('$'),
            Lang::VerilogA | Lang::Verilog => l.starts_with("//"),
        };
        if whole {
            return out;
        }
    }
    let blocks = lang != Lang::Spice;
    let quotes: &[u8] = if lang == Lang::Spice { b"\"'" } else { b"\"" };
    let mut start = from;
    let mut quote: Option<u8> = None;
    let mut braces = 0usize;
    while i < to {
        let c = b[i];
        if *in_block {
            if c == b'*' && b.get(i + 1) == Some(&b'/') && i + 1 < to {
                *in_block = false;
                i += 2;
                start = i;
                continue;
            }
            i += 1;
            continue;
        }
        if let Some(q) = quote {
            if c == b'\\' && lang != Lang::Spice {
                i += 2;
                continue;
            }
            if c == q {
                quote = None;
            }
            i += 1;
            continue;
        }
        if quotes.contains(&c) {
            quote = Some(c);
            i += 1;
            continue;
        }
        let next = if i + 1 < to { b[i + 1] } else { 0 };
        if portable && lang == Lang::Spice {
            match c {
                b'{' => braces += 1,
                b'}' => braces = braces.saturating_sub(1),
                _ => {}
            }
        }
        let rest_comment = match lang {
            Lang::Spice if portable => {
                let cdl_parameter = cdl && c == b'$' && {
                    let body = &text[i + 1..to];
                    let after_name = body.trim_start_matches(|x: char| x.is_ascii_alphanumeric() || x == '_');
                    body.len() > after_name.len() && after_name.trim_start().starts_with('=')
                };
                braces == 0
                    && (c == b';' || (c == b'$' && i > from && b[i - 1].is_ascii_whitespace() && !cdl_parameter))
            }
            Lang::Spice => (c == b';' || c == b'$') && (i == from || b[i - 1].is_ascii_whitespace()),
            _ => c == b'/' && next == b'/',
        };
        if rest_comment {
            out.push((start, i));
            // the rest of the line is a comment: nothing more of it is code
            start = to;
            break;
        }
        if blocks && c == b'/' && next == b'*' {
            out.push((start, i));
            *in_block = true;
            i += 2;
            continue;
        }
        i += 1;
    }
    if !*in_block && start < to {
        out.push((start, to));
    }
    out.retain(|(s, e)| s < e && text[*s..*e].trim() != "");
    out
}

/// The words of a part of a line from byte `from` to `to`, separated by white space (and by
/// parentheses, `;` and `,` in Spectre and Verilog-A, which are words of their own except `;` and
/// `,`). Quoted text is one word. Verilog quotes only with `"`, a backslash escaping the character
/// after it; a `'` there is part of a number (`'h1`, `4'b0`), never a quote (codex-t5).
fn words_of(text: &str, from: usize, to: usize, lang: Lang, out: &mut Vec<Word>) {
    let b = text.as_bytes();
    let mut i = from;
    let seps: &[u8] = match lang {
        Lang::Spice => b"",
        _ => b"();,",
    };
    let verilog = matches!(lang, Lang::VerilogA | Lang::Verilog);
    // from the byte after an opening `q` to the byte after its closing one, or `to`
    let past_quote = |mut i: usize, q: u8| {
        while i < to && b[i] != q {
            if verilog && b[i] == b'\\' {
                i += 1;
            }
            i += 1;
        }
        (i + 1).min(to)
    };
    while i < to {
        let c = b[i];
        if c.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if seps.contains(&c) {
            if c == b'(' || c == b')' {
                out.push(Word { at: i, text: (c as char).to_string() });
            }
            i += 1;
            continue;
        }
        let start = i;
        if c == b'"' || (c == b'\'' && !verilog) {
            i = past_quote(i + 1, c);
        } else {
            while i < to && !b[i].is_ascii_whitespace() && !seps.contains(&b[i]) {
                if b[i] == b'"' {
                    // a quoted part inside a word, such as dut="x y"
                    i = past_quote(i + 1, b'"');
                    continue;
                }
                i += 1;
            }
            i = i.min(to);
        }
        out.push(Word { at: start, text: text[start..i].to_string() });
    }
}

/// `w = 1u`, `w= 1u` and `w =1u` as the one word `w=1u`, as a simulator reads them.
fn joined_at_equals(words: Vec<Word>) -> Vec<Word> {
    let mut out: Vec<Word> = Vec::with_capacity(words.len());
    join_onto(&mut out, words);
    out
}

/// [`joined_at_equals`] going on from words already joined: it is a fold, so a continuation line
/// adds to the end and never joins the statement again from its start (Fable R8-20).
fn join_onto(out: &mut Vec<Word>, words: Vec<Word>) {
    let paren = |w: &Word| w.text == "(" || w.text == ")";
    for w in words {
        let join = out.last().is_some_and(|p| {
            !paren(p) && !paren(&w) && (p.text.ends_with('=') || w.text.starts_with('=')) && !p.text.ends_with("==")
        });
        match out.last_mut() {
            Some(p) if join => p.text.push_str(&w.text),
            _ => out.push(w),
        }
    }
}

/// How many parentheses a text of Verilog-A leaves open, outside quotes: a backslash in a
/// string escapes the character after it (codex-t5).
fn open_parens(s: &str) -> i64 {
    let mut n = 0i64;
    let mut quote = false;
    let mut escaped = false;
    for c in s.chars() {
        match c {
            _ if escaped => escaped = false,
            '\\' if quote => escaped = true,
            '"' => quote = !quote,
            '(' if !quote => n += 1,
            ')' if !quote => n -= 1,
            _ => {}
        }
    }
    n
}

/// The logical statements of a file, line by line with the language in force (`simulator
/// lang=` switches it). A statement goes on in the lines that start with `+` (SPICE, and Spectre,
/// which reads it so too), after a line that ends with `\` (Spectre), and in Verilog-A while its
/// parentheses are open or a module's header has not reached its `;`.
pub fn stmts(path: &str, text: &str) -> Vec<Stmt> {
    if crate::netlist::is_rnl(path) {
        return Vec::new();
    }
    statements_in(text, lang(path), false, false)
}

/// Structural statements for portable assembly. An include supplies the initial language;
/// its extension is immaterial. CDL uses SPICE syntax, with its own comment and name rules.
pub fn portable_stmts(text: &str, initial: Lang, cdl: bool) -> Vec<Stmt> {
    statements_in(text, initial, true, cdl)
}

/// The language named by a portable netlist's switch, including languages Laylark skips.
pub fn portable_language_switch(s: &Stmt) -> Option<&str> {
    let kw = s.word(0);
    let is_switch = match s.lang {
        Lang::Spice => kw.eq_ignore_ascii_case("simulator"),
        _ => kw == "simulator",
    };
    if !is_switch {
        return None;
    }
    s.words
        .iter()
        .skip(1)
        .filter_map(|w| w.text.split_once('='))
        .find_map(|(key, value)| {
            (key == "lang" || (s.lang == Lang::Spice && key.eq_ignore_ascii_case("lang"))).then_some(value)
        })
        .map(|value| {
            if s.lang == Lang::Spice && value.eq_ignore_ascii_case("spice") {
                "spice"
            } else if s.lang == Lang::Spice && value.eq_ignore_ascii_case("spectre") {
                "spectre"
            } else {
                value
            }
        })
}

fn statements_in(text: &str, mut lg: Lang, portable: bool, mut cdl: bool) -> Vec<Stmt> {
    let mut out: Vec<Stmt> = Vec::new();
    let mut offset = 0usize;
    let mut open_backslash = false;
    let mut open_va = false;
    let (mut va_parens, mut va_semicolon) = (0i64, false);
    let mut in_block = false;
    let mut skipped_language = false;
    let mut line_number = 0;
    let mut previous_cr = false;
    for line in text.split_inclusive(|ch| ch == '\n' || (portable && ch == '\r')) {
        let start = offset;
        offset += line.len();
        let paired_lf = previous_cr && line == "\n";
        previous_cr = portable && line.ends_with('\r');
        if paired_lf {
            continue;
        }
        line_number += 1;
        let bom = if portable && line_number == 1 && line.starts_with('\u{feff}') { '\u{feff}'.len_utf8() } else { 0 };
        let line_start = start + bom;
        let end_of_line = offset - (line.len() - line.trim_end_matches(['\n', '\r']).len());
        if skipped_language && !text[line_start..end_of_line].trim_start().starts_with("simulator") {
            continue;
        }
        let parts = code_of(text, line_start, end_of_line, lg, &mut in_block, portable, cdl);
        if parts.is_empty() {
            continue;
        }
        // the parts, trimmed: the first's start and the last's end
        let first = parts[0].0 + (text[parts[0].0..parts[0].1].len() - text[parts[0].0..parts[0].1].trim_start().len());
        let (ls, le) = *parts.last().unwrap_or(&(first, first));
        let mut end = ls + text[ls..le].trim_end().len();
        let continues = lg == Lang::Spectre && text[first..end].ends_with('\\');
        if continues {
            end -= 1;
        }
        let plus = matches!(lg, Lang::Spice | Lang::Spectre) && text[first..].starts_with('+');
        let mut ranges: Vec<(usize, usize)> = Vec::new();
        for (s, e) in &parts {
            let s = (*s).max(first + usize::from(plus));
            let e = (*e).min(end);
            if s < e {
                ranges.push((s, e));
            }
        }
        let piece =
            ranges.iter().map(|(s, e)| text[*s..*e].trim()).filter(|x| !x.is_empty()).collect::<Vec<_>>().join(" ");
        let mut words = Vec::new();
        for (s, e) in &ranges {
            words_of(text, *s, *e, lg, &mut words);
        }
        if plus || open_backslash || open_va {
            if let Some(last) = out.last_mut() {
                join_onto(&mut last.words, words);
                last.end = end + usize::from(continues);
                last.parts.extend(ranges);
                if !piece.is_empty() {
                    last.raw.push(' ');
                    last.raw.push_str(&piece);
                }
                open_backslash = continues;
                if open_va {
                    va_parens += open_parens(&piece);
                    va_semicolon |= piece.contains(';');
                    open_va = va_open(last, va_parens, va_semicolon);
                }
                continue;
            }
        }
        open_backslash = continues;
        let s = Stmt {
            words: joined_at_equals(words),
            start: first,
            end: end + usize::from(continues),
            line: line_number,
            lang: lg,
            depth: 0,
            braces: 0,
            braces_after: 0,
            raw: piece,
            parts: ranges,
        };
        if portable {
            let switch = portable_language_switch(&s);
            if skipped_language && !matches!(switch, Some("spice" | "spectre")) {
                continue;
            }
            if let Some(next) = switch {
                match next {
                    "spice" => lg = Lang::Spice,
                    "spectre" => lg = Lang::Spectre,
                    _ => {}
                }
                cdl = false;
                skipped_language = !matches!(next, "spice" | "spectre");
                open_backslash = false;
                in_block = false;
            }
        } else if matches!(lg, Lang::Spectre | Lang::Spice) && s.kw() == "simulator" {
            if let Some(v) = s.words.iter().find_map(|w| w.text.strip_prefix("lang=")) {
                lg = if v.eq_ignore_ascii_case("spice") { Lang::Spice } else { Lang::Spectre };
            }
        }
        va_parens = open_parens(&s.raw);
        va_semicolon = s.raw.contains(';');
        open_va = va_open(&s, va_parens, va_semicolon);
        out.push(s);
    }
    let (mut depth, mut braces) = (0usize, 0usize);
    for s in &mut out {
        let kw = s.kw();
        let second = s.word(1).to_ascii_lowercase();
        s.depth = depth;
        s.braces = braces;
        match (s.lang, kw.as_str()) {
            (Lang::Spectre, "subckt") | (Lang::Spice, ".subckt") => depth += 1,
            (Lang::Spectre, "inline") if second == "subckt" => depth += 1,
            (Lang::Spectre, "ends") | (Lang::Spice, ".ends") => {
                depth = depth.saturating_sub(1);
                s.depth = depth;
            }
            (Lang::VerilogA | Lang::Verilog, "module" | "macromodule") => depth += 1,
            (Lang::VerilogA | Lang::Verilog, "endmodule") => {
                depth = depth.saturating_sub(1);
                s.depth = depth;
            }
            _ => {}
        }
        if s.lang == Lang::Spectre {
            for w in &s.words {
                let mut quoted = false;
                for c in w.text.bytes() {
                    match c {
                        b'"' => quoted = !quoted,
                        b'{' if !quoted => braces += 1,
                        b'}' if !quoted => braces = braces.saturating_sub(1),
                        _ => {}
                    }
                }
            }
        }
        s.braces_after = braces;
    }
    out
}

/// Whether a Verilog-A statement goes on in the next line: its parentheses are open, or it is
/// the header of a module without its `;` yet.
/// Whether a statement of Verilog-A goes on to the next line: a parenthesis left open, or a module
/// header without its `;`. The parentheses and the `;` are counted as the pieces come, not again
/// over the whole text (Fable R8-20).
fn va_open(s: &Stmt, parens: i64, semicolon: bool) -> bool {
    if !matches!(s.lang, Lang::VerilogA | Lang::Verilog) || s.word(0).starts_with('`') {
        return false;
    }
    let header = matches!(s.kw().as_str(), "module" | "macromodule");
    parens > 0 || (header && !semicolon)
}

/// What a name at a place is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// The name of a subcircuit or module where it is defined (or closed by `ends <name>`).
    Definition,
    /// The subcircuit or module an instance instantiates.
    Master,
    /// A file included: the place is the path without its quotes.
    Include,
}

/// A name at a place in a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    pub start: usize,
    pub end: usize,
    pub kind: Kind,
    pub text: String,
    /// For an include: the keyword (`include`, `ahdl_include`, `.include`, `` `include `` …).
    pub keyword: String,
    /// For an include: the whole word, its quotes with it, which a path replacing it replaces.
    pub word: (usize, usize),
    /// The language of its statement: a `simulator lang=` switch changes how names match (7.6).
    pub lang: Lang,
}

/// Spectre words that begin a statement other than an instance written without parentheses.
const SPECTRE_KEYWORDS: &[&str] = &[
    "subckt",
    "ends",
    "inline",
    "parameters",
    "include",
    "ahdl_include",
    "simulator",
    "model",
    "global",
    "save",
    "ic",
    "nodeset",
    "section",
    "endsection",
    "library",
    "endlibrary",
    "statistics",
    "real",
    "if",
    "else",
    "paramset",
    "export",
];

/// The words of Verilog-A that begin a statement other than an instance of a module.
const VERILOG_KEYWORDS: &[&str] = &[
    "module",
    "macromodule",
    "endmodule",
    "input",
    "output",
    "inout",
    "parameter",
    "localparam",
    "real",
    "integer",
    "genvar",
    "string",
    "branch",
    "analog",
    "begin",
    "end",
    "if",
    "else",
    "for",
    "while",
    "repeat",
    "case",
    "endcase",
    "default",
    "function",
    "endfunction",
    "ground",
    "electrical",
    "voltage",
    "current",
    "wreal",
    "wire",
    "reg",
    "logic",
    "nature",
    "endnature",
    "discipline",
    "enddiscipline",
    "initial",
    "always",
    "assign",
    "defparam",
    "aliasparam",
    "supply0",
    "supply1",
    "tri",
    "wand",
    "wor",
    "event",
    "task",
    "endtask",
    "generate",
    "endgenerate",
    "specify",
    "endspecify",
];

fn is_identifier(w: &str) -> bool {
    let mut c = w.chars();
    c.next().is_some_and(|f| f.is_ascii_alphabetic() || f == '_')
        && c.all(|x| x.is_ascii_alphanumeric() || x == '_' || x == '$')
}

/// The index of the word that closes the parenthesis opened at word `open`.
fn closing(s: &Stmt, open: usize) -> Option<usize> {
    let mut depth = 0usize;
    for (i, w) in s.words.iter().enumerate().skip(open) {
        match w.text.as_str() {
            "(" => depth += 1,
            ")" => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
    }
    None
}

/// The analysis types of Spectre (Annex D.2), and `sweep`.
pub const SPECTRE_ANALYSES: &[&str] = &[
    "dc", "ac", "tran", "noise", "xf", "sp", "stb", "pz", "sens", "pss", "pac", "pnoise", "pxf", "psp", "qpss", "hb",
    "envlp", "sweep",
];

fn is_analysis_type(w: &str) -> bool {
    SPECTRE_ANALYSES.contains(&w.to_ascii_lowercase().as_str())
}

/// The master word of a Spectre statement without parentheses: the last word before the first
/// with `=` or `{` (`tr tran stop=1n` gives `tran`; `x2 noise z vdd stage` gives `stage`).
fn plain_master(s: &Stmt) -> Option<usize> {
    let k = s.words.iter().position(|w| w.text.contains('=') || w.text.contains('{')).unwrap_or(s.words.len());
    (k >= 2).then(|| k - 1)
}

/// Whether a Spectre statement is an analysis: its master is an analysis type, written
/// `<name> <type> …` or `<name> (<nodes>) <type> …` (Annex D.2). A node named `noise` or `dc` is
/// a node.
fn analysis_type(s: &Stmt) -> Option<&str> {
    if s.lang != Lang::Spectre || s.words.len() < 2 || s.word(0).contains('=') {
        return None;
    }
    let m = if s.word(1) == "(" { parenthesized_master(s) } else { plain_master(s) };
    m.map(|m| s.word(m)).filter(|word| is_analysis_type(word))
}

fn is_analysis(s: &Stmt) -> bool {
    analysis_type(s).is_some()
}

/// The master word of a Spectre statement written `name (nodes) master …`, whatever the master.
fn parenthesized_master(s: &Stmt) -> Option<usize> {
    if s.lang != Lang::Spectre || s.word(1) != "(" || s.word(0).starts_with(['(', ')', '{', '}']) {
        return None;
    }
    let m = closing(s, 1)? + 1;
    let master = s.words.get(m)?;
    (!master.text.contains('=') && !master.text.starts_with(['{', '}'])).then_some(m)
}

/// The instance a statement makes, if it makes one: the index of its name word, of its master
/// word, and the indices of its node words. An analysis written with nodes (`pn (out 0) pnoise`)
/// is none.
pub fn instance(s: &Stmt) -> Option<(usize, usize, Vec<usize>)> {
    match s.lang {
        Lang::Spectre => {
            let n = s.words.len();
            if n < 2 || s.word(0).starts_with(['(', ')', '{', '}']) {
                return None;
            }
            if s.word(1) == "(" {
                let m = parenthesized_master(s)?;
                if is_analysis_type(s.word(m)) {
                    return None;
                }
                let nodes = (2..m - 1).filter(|i| s.word(*i) != "(" && s.word(*i) != ")").collect();
                return Some((0, m, nodes));
            }
            // without parentheses: name node... master, the words before the first with '='; an
            // analysis by its master, not by its second word
            if SPECTRE_KEYWORDS.contains(&s.kw().as_str()) || s.word(0).contains('=') || is_analysis(s) {
                return None;
            }
            let k = s.words.iter().position(|w| w.text.contains('=') || w.text.contains('{')).unwrap_or(n);
            if k < 3 || s.words[..k].iter().any(|w| w.text == "(" || w.text == ")") {
                return None;
            }
            Some((0, k - 1, (1..k - 1).collect()))
        }
        Lang::Spice => {
            let first = s.word(0);
            if !first.starts_with(['x', 'X']) {
                return None;
            }
            let k = s
                .words
                .iter()
                .position(|w| {
                    w.text.contains('=')
                        || w.text.eq_ignore_ascii_case("params:")
                        || w.text.eq_ignore_ascii_case("param:")
                })
                .unwrap_or(s.words.len());
            if k < 2 {
                return None;
            }
            Some((0, k - 1, (1..k - 1).collect()))
        }
        // inside a module: `[(* attributes *)] master [#(…)] name (connections);`
        Lang::VerilogA | Lang::Verilog => {
            let at = after_attributes(s)?;
            let master = s.word(at).trim_end_matches('#');
            if s.depth == 0
                || !is_identifier(master)
                || VERILOG_KEYWORDS.contains(&master.to_ascii_lowercase().as_str())
            {
                return None;
            }
            // the parameters `#( … )`, the `#` alone or at the end of the master
            let hashed = s.word(at).ends_with('#') || s.word(at + 1) == "#";
            let mut i = if s.word(at + 1) == "#" { at + 2 } else { at + 1 };
            if hashed {
                if s.word(i) != "(" {
                    return None;
                }
                i = closing(s, i)? + 1;
            }
            if !is_identifier(s.word(i)) || s.word(i + 1) != "(" {
                return None;
            }
            let close = closing(s, i + 1)?;
            let inner: Vec<usize> = (i + 2..close).collect();
            // by name (`.a(x)`): the nets inside; by place: the words
            let named = inner.iter().any(|j| s.word(*j).starts_with('.'));
            let mut depth = 0usize;
            let mut nodes = Vec::new();
            for j in inner {
                match s.word(j) {
                    "(" => depth += 1,
                    ")" => depth = depth.saturating_sub(1),
                    _ if (named && depth == 1) || (!named && depth == 0) => nodes.push(j),
                    _ => {}
                }
            }
            Some((i, at, nodes))
        }
    }
}

/// The name of the master of an instance [`instance`] found at word `m`: the word without the
/// `#` that begins its parameters when they are written right after it (`stage#(.k(1))`).
/// Every caller of [`instance`] compares names by this (codex-t1); a place to rename keeps its
/// own bytes ([`places`] ends the name where `(` or `#` begins).
pub fn master_name(s: &Stmt, m: usize) -> &str {
    s.word(m).trim_end_matches('#')
}

/// The first word after the attributes a Verilog statement starts with, `(* … *)` each
/// (Verilog-AMS 2.9; codex-s8): 0 without any. `None` for an attribute never closed.
fn after_attributes(s: &Stmt) -> Option<usize> {
    let mut at = 0;
    while s.word(at) == "(" && s.word(at + 1).starts_with('*') {
        // the word that ends with `*` before a `)`: `(*keep*)`, `(* keep *)`
        let mut k = at + 1;
        while !(s.word(k).ends_with('*') && s.word(k + 1) == ")") {
            if k + 1 >= s.words.len() {
                return None;
            }
            k += 1;
        }
        at = k + 2;
    }
    Some(at)
}

/// The nodes of a SPICE element other than a subcircuit instance, by its letter, when they can
/// be told: `None` when they cannot.
fn spice_element_nodes(s: &Stmt) -> Option<Vec<usize>> {
    let first = s.word(0).to_ascii_lowercase();
    let n = match first.chars().next()? {
        'r' | 'c' | 'l' | 'd' | 'v' | 'i' | 'f' | 'h' | 'b' => 2,
        'q' | 'j' | 'z' => 3,
        'm' | 'e' | 'g' | 't' => 4,
        'k' => 0,
        _ => return None,
    };
    (s.words.len() > n).then(|| (1..=n).collect())
}

fn unquoted(w: &Word) -> (usize, usize, String) {
    let t = &w.text;
    if t.len() >= 2 && (t.starts_with('"') && t.ends_with('"') || t.starts_with('\'') && t.ends_with('\'')) {
        (w.at + 1, w.at + t.len() - 1, t[1..t.len() - 1].to_string())
    } else {
        (w.at, w.at + t.len(), t.clone())
    }
}

/// The word of an include's file: after the keyword, or glued to `` `include `` (`` `include"a.vams" ``).
fn include_word(s: &Stmt) -> Option<Word> {
    let w0 = s.words.first()?;
    if w0.text.len() > 8 && w0.text.is_char_boundary(8) && w0.text[..8].eq_ignore_ascii_case("`include") {
        return Some(Word { at: w0.at + 8, text: w0.text[8..].to_string() });
    }
    s.words.get(1).cloned()
}

/// The keyword of a statement that includes a file, lower case, if it is one: `include`,
/// `ahdl_include`, `.include`, `.inc`, `.hdl`, `.lib <file> <section>`, `` `include ``.
pub fn include_keyword(s: &Stmt) -> Option<String> {
    let kw = s.kw();
    let after = kw.strip_prefix("`include");
    let kw = if after.is_some_and(|r| !r.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_' || c == '$')) {
        "`include".to_string()
    } else {
        kw
    };
    let ok = match (s.lang, kw.as_str()) {
        (Lang::VerilogA | Lang::Verilog, "`include") => true,
        (Lang::Spectre | Lang::Spice, "include" | ".include" | ".inc" | "ahdl_include" | ".hdl") => true,
        // `.lib <file> <section>`, and `.lib <file>`: in Spectre files too, which read it in
        // their SPICE parts (chapter 11: what is read is known)
        (Lang::Spectre | Lang::Spice, ".lib") => s.words.len() >= 2,
        _ => false,
    };
    ok.then_some(kw)
}

/// The included path and its whole token, so callers can rewrite it without touching comments.
pub fn include_place(s: &Stmt) -> Option<Place> {
    let keyword = include_keyword(s)?;
    let w = include_word(s)?;
    let (start, end, text) = unquoted(&w);
    (!text.is_empty()).then(|| Place {
        start,
        end,
        kind: Kind::Include,
        text,
        keyword,
        word: (w.at, w.at + w.text.len()),
        lang: s.lang,
    })
}

/// An identifiable master and whether a visible subcircuit can bind it. SPICE native device
/// lines use models directly, whereas X instances and Spectre instances look for subcircuits.
pub fn portable_master(s: &Stmt) -> Option<(&Word, bool)> {
    if include_keyword(s).is_some() {
        return None;
    }
    if s.lang == Lang::Spectre {
        let kw = s.word(0);
        if SPECTRE_KEYWORDS.contains(&kw) || matches!(kw, "simulatorOptions" | "saveOptions") {
            return None;
        }
        let master = if s.word(1) == "(" { parenthesized_master(s)? } else { plain_master(s)? };
        if SPECTRE_ANALYSES.contains(&s.word(master)) || matches!(s.word(master), "montecarlo" | "options") {
            return None;
        }
        return s.words.get(master).map(|word| (word, true));
    }
    if s.lang != Lang::Spice {
        return None;
    }
    if let Some((_, master, _)) = instance(s) {
        return s.words.get(master).map(|word| (word, true));
    }
    let positional = s.words.iter().position(|w| w.text.contains('=')).unwrap_or(s.words.len());
    let element = s.word(0).as_bytes().first()?.to_ascii_lowercase();
    let master = match (element, positional) {
        (b'm', 6..) => 5,
        (b'd', 4..) => 3,
        (b'q', 5..=6) | (b'r' | b'c', 4..=5) => positional - 1,
        (b'l', 4..) => 3,
        _ => return None,
    };
    let word = &s.words[master];
    if matches!(element, b'r' | b'c' | b'l')
        && word.text.starts_with(|ch: char| ch.is_ascii_digit() || matches!(ch, '.' | '-' | '+' | '{' | '"' | '\''))
    {
        return None;
    }
    Some((word, false))
}

/// The names of a file at their places: definitions, masters of instances, included files.
pub fn places(path: &str, text: &str) -> Vec<Place> {
    let mut out = Vec::new();
    for s in stmts(path, text) {
        let kw = s.kw();
        let at = |i: usize, kind: Kind| -> Option<Place> {
            let w = s.words.get(i)?;
            // a name ends where a parenthesis or `#(` begins (Verilog-A `module m#(...)`)
            let t = w.text.split(['(', '#']).next().unwrap_or("");
            (!t.is_empty()).then(|| Place {
                start: w.at,
                end: w.at + t.len(),
                kind,
                text: t.to_string(),
                keyword: String::new(),
                word: (w.at, w.at + t.len()),
                lang: s.lang,
            })
        };
        if include_keyword(&s).is_some() {
            out.extend(include_place(&s));
            continue;
        }
        match (s.lang, kw.as_str()) {
            (Lang::Spectre, "subckt") | (Lang::Spice, ".subckt") => out.extend(at(1, Kind::Definition)),
            (Lang::Spectre, "inline") if s.word(1).eq_ignore_ascii_case("subckt") => {
                out.extend(at(2, Kind::Definition))
            }
            (Lang::Spectre, "ends") | (Lang::Spice, ".ends") => out.extend(at(1, Kind::Definition)),
            (Lang::VerilogA | Lang::Verilog, "module" | "macromodule") => out.extend(at(1, Kind::Definition)),
            _ => {
                if let Some((_, m, _)) = instance(&s) {
                    out.extend(at(m, Kind::Master));
                }
            }
        }
    }
    out
}

/// The header of a Verilog-A module, from its text: its name and its ports in order, `(a, b)`
/// and `(input electrical a, inout b)` alike. `None` for the ports when they cannot be told.
pub fn module_header(raw: &str) -> (String, Option<Vec<String>>) {
    let (name, inner) = module_port_text(raw);
    let Some(inner) = inner else { return (name, None) };
    let mut ports = Vec::new();
    for item in inner.split(',') {
        // the last word of an item is the port: directions, disciplines and ranges go before it
        let mut plain = String::new();
        let mut depth = 0usize;
        for c in item.chars() {
            match c {
                '[' => depth += 1,
                ']' => depth = depth.saturating_sub(1),
                _ if depth == 0 => plain.push(c),
                _ => plain.push(' '),
            }
        }
        let Some(last) = plain.split_whitespace().last() else { continue };
        if !is_identifier(last) {
            return (name, None);
        }
        ports.push(last.to_string());
    }
    (name, Some(ports))
}

fn module_port_text(raw: &str) -> (String, Option<&str>) {
    let rest = raw.trim_start();
    let rest = rest.split_once(char::is_whitespace).map_or("", |x| x.1).trim_start();
    let name: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '$').collect();
    let mut tail = rest[name.len()..].trim_start();
    // the parameters `#( … )`
    if let Some(t) = tail.strip_prefix('#') {
        let t = t.trim_start();
        let Some(close) = balanced(t) else { return (name, None) };
        tail = t[close..].trim_start();
    }
    if tail.starts_with(';') || tail.is_empty() {
        return (name, Some(""));
    }
    let Some(close) = balanced(tail) else { return (name, None) };
    (name, Some(&tail[1..close - 1]))
}

/// Count packed Verilog-A ports without allocating an entry for every bit. ANSI port lists
/// carry the range on the port or its declaration. Non-ANSI lists give names only and bind
/// the range in a declaration within the module.
pub(crate) fn verilog_port_count(header: &Stmt, body: &[Stmt], ports: &[String]) -> Option<usize> {
    let (_, Some(text)) = module_port_text(&header.raw) else { return None };
    let mut widths = std::collections::BTreeMap::new();
    let mut width = Some(1usize);
    for (item, name) in text.split(',').zip(ports) {
        if matches!(item.split_whitespace().next(), Some("input" | "output" | "inout")) {
            width = Some(1);
        }
        if item.contains(['[', ']']) {
            width = verilog_range(item);
        }
        widths.insert(name.as_str(), width);
    }
    for s in body.iter().take_while(|s| s.kw() != "endmodule") {
        if !matches!(s.word(0), "input" | "output" | "inout" | "electrical" | "wire") {
            continue;
        }
        let mut range = Some(1usize);
        for item in s.raw.trim_end_matches(';').split(',') {
            let mut name_text = item;
            if item.contains(['[', ']']) {
                range = verilog_range(item);
                if let Some((_, rest)) = item.rsplit_once(']') {
                    name_text = rest;
                }
            }
            if let Some(port) = name_text.split_whitespace().last().and_then(|n| widths.get_mut(n)) {
                if item.contains(['[', ']']) || range != Some(1) {
                    *port = range;
                }
            }
        }
    }
    widths.values().try_fold(0usize, |sum, width| sum.checked_add((*width)?))
}

fn verilog_range(item: &str) -> Option<usize> {
    let (before, range) = item.split_once('[')?;
    let (range, after) = range.split_once(']')?;
    if before.contains(']') || after.contains(['[', ']']) {
        return None;
    }
    let (first, last) = range.split_once(':')?;
    let first = first.trim().parse::<i64>().ok()?;
    let last = last.trim().parse::<i64>().ok()?;
    usize::try_from(first.abs_diff(last).checked_add(1)?).ok()
}

/// The end of the parenthesis a text starts with (the index after its `)`).
fn balanced(t: &str) -> Option<usize> {
    if !t.starts_with('(') {
        return None;
    }
    let mut depth = 0usize;
    for (i, c) in t.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i + 1);
                }
            }
            _ => {}
        }
    }
    None
}

/// The ports a statement that opens a subcircuit or module writes, and the index of its name
/// word: `None` when it opens none. Ports `None` when they cannot be told.
pub fn opened(s: &Stmt) -> Option<(usize, Option<Vec<String>>)> {
    let i = match (s.lang, s.kw().as_str()) {
        (Lang::Spectre, "subckt") | (Lang::Spice, ".subckt") => 1,
        (Lang::Spectre, "inline") if s.word(1).eq_ignore_ascii_case("subckt") => 2,
        (Lang::VerilogA | Lang::Verilog, "module" | "macromodule") => return Some((1, module_header(&s.raw).1)),
        _ => return None,
    };
    let ports = s.words[(i + 1).min(s.words.len())..]
        .iter()
        .map(|w| w.text.as_str())
        .filter(|w| *w != "(" && *w != ")")
        .take_while(|w| !w.contains('=') && !w.eq_ignore_ascii_case("params:") && !w.eq_ignore_ascii_case("param:"))
        .map(str::to_string)
        .collect();
    Some((i, Some(ports)))
}

/// An instance in a body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Inst {
    pub name: String,
    pub master: String,
    pub nodes: Vec<String>,
}

/// A subcircuit or module as far as finding a net in it needs: its name, ports, the instances
/// in it, whether some element's nodes could not be told, and the language it is written in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Body {
    pub name: String,
    pub ports: Vec<String>,
    pub instances: Vec<Inst>,
    pub nodes_unknown: bool,
    pub lang: Lang,
    /// Its parameters without a default value (Spectre's `parameters a b=1` gives `a`).
    pub without_default: Vec<String>,
}

/// The subcircuits and modules a file defines, with their bodies.
pub fn bodies(path: &str, text: &str) -> Vec<Body> {
    let mut out: Vec<Body> = Vec::new();
    let mut open: Vec<usize> = Vec::new();
    for s in stmts(path, text) {
        let kw = s.kw();
        if let Some((i, ports)) = opened(&s) {
            let name = s.word(i).split(['(', '#']).next().unwrap_or("").to_string();
            let verilog = matches!(s.lang, Lang::VerilogA | Lang::Verilog);
            out.push(Body {
                name,
                ports: ports.clone().unwrap_or_default(),
                instances: Vec::new(),
                // a module's nets are not read
                nodes_unknown: verilog || ports.is_none(),
                lang: s.lang,
                without_default: Vec::new(),
            });
            open.push(out.len() - 1);
            continue;
        }
        if matches!(kw.as_str(), "ends" | ".ends" | "endmodule") {
            open.pop();
            continue;
        }
        let Some(&b) = open.last() else { continue };
        if s.lang == Lang::Spectre && kw == "parameters" {
            // as written, after the keyword: a value in parentheses is one value (13.2)
            let rest = s.raw.trim_start().get("parameters".len()..).unwrap_or("");
            for (w, default) in crate::netlist::param_decls(rest) {
                if !default {
                    out[b].without_default.push(w);
                }
            }
            continue;
        }
        match instance(&s) {
            Some((n, m, nodes)) => {
                let name = s.word(n).to_string();
                let master = master_name(&s, m).to_string();
                let nodes = nodes.iter().map(|i| s.word(*i).to_string()).collect();
                out[b].instances.push(Inst { name, master, nodes });
            }
            None if s.lang == Lang::Spice && !kw.starts_with('.') => match spice_element_nodes(&s) {
                Some(ix) => {
                    let nodes = ix.iter().map(|i| s.word(*i).to_string()).collect();
                    out[b].instances.push(Inst { name: s.word(0).to_string(), master: String::new(), nodes });
                }
                None => out[b].nodes_unknown = true,
            },
            None => {}
        }
    }
    out
}

/// A probe written `<instance>.<probe>` in a statement.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Written {
    /// Where the whole `<instance>.<probe>` is.
    pub start: usize,
    pub end: usize,
    pub line: usize,
    /// The instance as given.
    pub instance: String,
    /// The probe as written: all after the dot that names and further dots make (`I0.a.b` gives
    /// `a.b`, which is no probe a definition declares).
    pub probe: String,
    /// Whether names are compared without regard to case: written in SPICE.
    pub fold: bool,
}

/// The line of a byte of a text, counted from 1: the number of line ends before it, plus one. The
/// line ends are found once, when a line is first asked for (codex-15, gemini-13).
pub struct Lines<'a> {
    text: &'a str,
    ends: std::cell::OnceCell<Vec<usize>>,
}

impl<'a> Lines<'a> {
    pub fn new(text: &'a str) -> Lines<'a> {
        Lines { text, ends: std::cell::OnceCell::new() }
    }

    /// As `text[..pos].matches('\n').count() + 1`.
    pub fn at(&self, pos: usize) -> usize {
        let ends = self.ends.get_or_init(|| self.text.match_indices('\n').map(|(k, _)| k).collect());
        ends.partition_point(|&k| k < pos) + 1
    }
}

fn probe_name_matches(written: &str, declared: &str, fold: bool) -> bool {
    if fold {
        written.eq_ignore_ascii_case(declared)
    } else {
        written == declared
    }
}

fn matching_probe_names<'a>(names: &'a [String], written: &str, fold: bool) -> Vec<&'a str> {
    let mut matches: Vec<_> =
        names.iter().filter(|n| probe_name_matches(written, n, fold)).map(String::as_str).collect();
    matches.sort_unstable();
    matches
}

/// The probes written `<instance>.<probe>` in a file, for the instances of `instances` (14.2):
/// in its statements only, not in its comments; the characters just before and after are not
/// characters of a name. SPICE compares the instance without regard to case.
pub fn probes_written(path: &str, text: &str, instances: &[String]) -> Vec<Written> {
    let is_name = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    let b = text.as_bytes();
    let mut out = Vec::new();
    // the instances by name, and by name without regard to case: no look at each for every name
    // written before a dot (codex-15, gemini-13); as `probe_name_matches`
    let exact: std::collections::HashSet<&str> = instances.iter().map(String::as_str).collect();
    let folded: std::collections::HashSet<String> = instances.iter().map(|x| x.to_ascii_lowercase()).collect();
    let known = |inst: &str, fold: bool| {
        if fold {
            folded.contains(&inst.to_ascii_lowercase())
        } else {
            exact.contains(inst)
        }
    };
    let lines = Lines::new(text);
    for s in stmts(path, text) {
        if include_keyword(&s).is_some() {
            continue;
        }
        let fold = s.lang == Lang::Spice;
        for &(from, to) in &s.parts {
            let mut i = from;
            while i < to {
                // a string in quotes, as a file name of an include, holds no probe
                if b[i] == b'"' || (fold && b[i] == b'\'') {
                    let quote = b[i];
                    // a backslash escapes the character after it outside SPICE, as comments are
                    // read (codex-t5)
                    let mut k = i + 1;
                    while k < to && b[k] != quote {
                        k += if !fold && b[k] == b'\\' { 2 } else { 1 };
                    }
                    i = (k + 1).min(to);
                    continue;
                }
                if !is_name(b[i]) || (i > from && (is_name(b[i - 1]) || b[i - 1] == b'.')) {
                    i += 1;
                    continue;
                }
                let mut j = i;
                while j < to && is_name(b[j]) {
                    j += 1;
                }
                if j < to && b[j] == b'.' {
                    let mut k = j + 1;
                    while k < to && (is_name(b[k]) || (b[k] == b'.' && k + 1 < to && is_name(b[k + 1]))) {
                        k += 1;
                    }
                    let inst = &text[i..j];
                    let probe = &text[j + 1..k];
                    if !probe.is_empty() && known(inst, fold) {
                        out.push(Written {
                            start: i,
                            end: k,
                            line: lines.at(i),
                            instance: inst.to_string(),
                            probe: probe.to_string(),
                            fold,
                        });
                    }
                    i = k.max(i + 1);
                    continue;
                }
                i = j;
            }
        }
    }
    out
}

/// The byte span of a probe reference, its instance, and the matched declaration.
pub type ProbePlace = (usize, usize, String, String);

/// The probes `<instance>.<probe>` of a testbench's text at their places, for the probes of
/// `probes`: start and end of the whole `<instance>.<probe>` and both matched names as declared
/// (14.2, 7.6).
pub fn probe_places(
    path: &str,
    text: &str,
    instances: &[String],
    probes: &[String],
) -> Result<Vec<ProbePlace>, String> {
    let mut out = Vec::new();
    for w in probes_written(path, text, instances) {
        let ambiguous = |part: &str, candidates: &[&str]| {
            format!(
                "line {}: ambiguous probe reference {} matches multiple {part}: {}",
                w.line,
                &text[w.start..w.end],
                candidates.join(", ")
            )
        };
        let declarations = matching_probe_names(probes, &w.probe, w.fold);
        if declarations.is_empty() {
            continue;
        }
        let instances = matching_probe_names(instances, &w.instance, w.fold);
        let [instance] = instances.as_slice() else {
            return Err(ambiguous("socket instances", &instances));
        };
        let [probe] = declarations.as_slice() else {
            return Err(ambiguous("probe declarations", &declarations));
        };
        out.push((w.start, w.end, instance.to_string(), probe.to_string()));
    }
    Ok(out)
}

fn spice_analysis(s: &Stmt) -> bool {
    s.lang == Lang::Spice && s.word(0).strip_prefix('.').is_some_and(is_analysis_type)
}

/// Whether this file contains any of the analysis types in Annex D.2, including in a SPICE section.
pub fn has_analysis(path: &str, text: &str) -> bool {
    stmts(path, text).iter().any(|s| is_analysis(s) || spice_analysis(s))
}

/// Where the analyses of a Spectre testbench are, for the statement of a Monte Carlo simulation
/// (Annex D.2): from the start of the first analysis statement at the top level to the end of the
/// last, with its `sweep` braces. Analyses inside subcircuits or blocks other than sweeps, or
/// separated by another top-level statement, give no span.
pub fn analyses_span(path: &str, text: &str) -> Option<(usize, usize)> {
    let all = stmts(path, text);
    // the braces of the whole file close: a `sweep {` left open is no span to put in braces
    if all.last().is_some_and(|s| s.braces_after != 0) {
        return None;
    }
    let mut top = Vec::new();
    // The depth before the outermost open block that is not a sweep.
    let mut other_block = None;
    for (i, s) in all.iter().enumerate() {
        if spice_analysis(s) {
            return None;
        }
        let kind = analysis_type(s);
        if kind.is_some() {
            if s.depth > 0 || other_block.is_some() {
                return None;
            }
            if s.braces == 0 {
                top.push(i);
            }
        }
        if other_block.is_some_and(|before| s.braces_after <= before) {
            other_block = None;
        }
        if s.braces_after > s.braces && !kind.is_some_and(|k| k.eq_ignore_ascii_case("sweep")) {
            other_block.get_or_insert(s.braces);
        }
    }
    let (first, last) = (*top.first()?, *top.last()?);
    if all[first..=last].iter().any(|s| s.braces == 0 && !is_analysis(s)) {
        return None;
    }
    let start = all[first].start;
    // to the statement after which the braces the last one opens are closed again, itself or a
    // later one
    let close = all[last..].iter().position(|s| s.braces_after == 0)?;
    let end = all[last + close].end;
    if all.iter().any(|s| is_analysis(s) && (s.start < start || s.end > end)) {
        return None;
    }
    Some((start, end))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The analyses of a testbench as their braces go (review 8, M29; Gemini R8-19): a `sweep`
    /// whose braces close at the end is found; one left open is no span.
    #[test]
    fn sweeps_and_their_braces() {
        let t = "I0 (a b) cmp\nsw sweep param=v values=[1 2] {\ntr tran stop=1n\n}\n";
        let (s, e) = analyses_span("tb.scs", t).unwrap();
        assert_eq!(&t[s..e], "sw sweep param=v values=[1 2] {\ntr tran stop=1n\n}");
        let one = "I0 (a b) cmp\nsw sweep param=v values=[1 2] { tr tran stop=1n }\n";
        assert!(analyses_span("tb.scs", one).is_some());
        assert!(analyses_span("tb.scs", "I0 (a b) cmp\nsw sweep param=v values=[1 2] {\ntr tran stop=1n\n").is_none());
        // a resistor whose first node is named noise is no analysis (Fable R8-8)
        let r = "r9 noise 0 resistor r=1k\ntr tran stop=1n\n";
        let (s, e) = analyses_span("tb.scs", r).unwrap();
        assert_eq!(&r[s..e], "tr tran stop=1n");
        // each place with the language of its statement (Gemini R8-20)
        let p = places("t.scs", "simulator lang=spice\nX1 a b LATCH\n");
        assert_eq!(p[0].lang, Lang::Spice);
    }

    #[test]
    fn places_of_names() {
        let t = "simulator lang=spectre\ninclude \"sub/latch.scs\"\nsubckt comp (inp inm \\\n  outp vdd)\nparameters w l=1u\nlatch (x y q) latch_core w=w\nR1 x y resistor r=1k\nends comp\n";
        let p = places("comp.scs", t);
        let got: Vec<(Kind, &str)> = p.iter().map(|x| (x.kind, x.text.as_str())).collect();
        assert_eq!(
            got,
            [
                (Kind::Include, "sub/latch.scs"),
                (Kind::Definition, "comp"),
                (Kind::Master, "latch_core"),
                (Kind::Master, "resistor"),
                (Kind::Definition, "comp")
            ]
        );
        for x in &p {
            assert_eq!(&t[x.start..x.end], x.text);
        }
        let b = bodies("comp.scs", t);
        assert_eq!(b[0].ports, ["inp", "inm", "outp", "vdd"]);
        assert_eq!(b[0].without_default, ["w"]);
        assert_eq!(b[0].instances[0].nodes, ["x", "y", "q"]);
        assert_eq!(b[0].instances[1].master, "resistor");
        // the master of a Verilog-A instance without the `#` of its parameters (codex-t1); the
        // place to rename it, the name alone
        let va = "module w(a, b);\nelectrical a, b;\n(* keep *) stage#(.k(1)) x0(a, b);\nendmodule\n";
        let b = bodies("w.va", va);
        assert_eq!((b[0].instances[0].name.as_str(), b[0].instances[0].master.as_str()), ("x0", "stage"));
        let p: Vec<&str> =
            places("w.va", va).iter().filter(|x| x.kind == Kind::Master).map(|x| &va[x.start..x.end]).collect();
        assert_eq!(p, ["stage"]);
        let spice ="* x\n.SUBCKT dac d0 d1\n+ out vdd params: w=1\nX1 a b\n+ mid INV\nR1 out vdd 1k\nM1 d g s b nch\n.ENDS dac\n";
        let p = places("dac.sp", spice);
        let got: Vec<&str> = p.iter().map(|x| &spice[x.start..x.end]).collect();
        assert_eq!(got, ["dac", "INV", "dac"]);
        let b = bodies("dac.sp", spice);
        assert_eq!(b[0].ports, ["d0", "d1", "out", "vdd"]);
        assert_eq!(b[0].instances.len(), 3);
        assert!(!b[0].nodes_unknown);
        let va = "`include \"disciplines.vams\"\nmodule vco#(parameter real f=1)(in, out);\nendmodule\n";
        let p = places("vco.va", va);
        assert_eq!(p.iter().map(|x| x.text.as_str()).collect::<Vec<_>>(), ["disciplines.vams", "vco"]);
        // an include's whole word, quotes and all, for a path in quotes to replace
        assert_eq!(&va[p[0].word.0..p[0].word.1], "\"disciplines.vams\"");
        let bare = places(
            "t.scs",
            "include sub/a.scs
",
        );
        assert_eq!((bare[0].text.as_str(), bare[0].word), ("sub/a.scs", (8, 17)));
    }

    #[test]
    fn probes_and_analyses() {
        let tb = "simulator lang=spectre\nI0 (a b) cmp\nsave I0.latch_p I0.latch_px xI0.latch_p\nsweep1 sweep param=v values=[1 2] {\n  tr tran stop=1n\n}\nac1 ac start=1\nsave x\n";
        let p = probe_places("tb.scs", tb, &["I0".into()], &["latch_p".into()]).unwrap();
        assert_eq!(p.len(), 1);
        assert_eq!(&tb[p[0].0..p[0].1], "I0.latch_p");
        let (s, e) = analyses_span("tb.scs", tb).unwrap();
        assert_eq!(&tb[s..e], "sweep1 sweep param=v values=[1 2] {\n  tr tran stop=1n\n}\nac1 ac start=1");
        let one = "x (a) y\ntr tran stop=1n\nsave a\n";
        let (s, e) = analyses_span("t.scs", one).unwrap();
        assert_eq!(&one[s..e], "tr tran stop=1n");
        assert!(analyses_span("t.scs", "x (a) y\n").is_none());
        let sp = "X1 a b CMP\n.save v(X1.LP)\n";
        let p = probe_places("tb.sp", sp, &["x1".into()], &["lp".into()]).unwrap();
        assert_eq!(&sp[p[0].0..p[0].1], "X1.LP");
    }
}

#[cfg(test)]
#[test]
fn an_analysis_with_its_nodes() {
    // noise writes its output nodes before its type (Annex D.2): it is an analysis too
    let t = "simulator lang=spectre\nV0 (a 0) vsource dc=1\nnoise1 (out 0) noise start=1 stop=1G\ntran1 tran stop=1n\n";
    let (s, e) = analyses_span("tb.scs", t).unwrap();
    assert_eq!(&t[s..e], "noise1 (out 0) noise start=1 stop=1G\ntran1 tran stop=1n");
}

#[cfg(test)]
mod the_rest {
    use super::*;
    use std::fmt::Write as _;

    /// Reading netlists, the rest (review 8, S17 and S19): a long continued statement in linear
    /// time; a macro named like `include is no include; a range before a port of a module header
    /// is not its name; a string in quotes holds no probe.
    #[test]
    fn the_rest_of_reading() {
        // 20000 lines of `+`: joined onto the statement, never again from its start (Fable R8-20)
        let mut long = String::from("v1 (a 0) pwl wave=[0 0\n");
        for k in 0..20000 {
            let _ = writeln!(long, "+ {k}n {k}m");
        }
        long.push_str("+ ]\n");
        let start = std::time::Instant::now();
        let s = stmts("t.scs", &long);
        assert_eq!(s.len(), 1);
        assert!(start.elapsed() < std::time::Duration::from_secs(20), "{:?}", start.elapsed());
        // Verilog-A left open for as many lines
        let mut va = String::from("module m(a, b);\nelectrical a, b;\nanalog begin V(a) <+ (1\n");
        for _ in 0..20000 {
            va.push_str("+ 1\n");
        }
        let start = std::time::Instant::now();
        let _ = stmts("m.va", &va);
        assert!(start.elapsed() < std::time::Duration::from_secs(20), "{:?}", start.elapsed());

        let inc = |t: &str| stmts("m.va", t).first().and_then(include_keyword);
        assert_eq!(inc("`include \"d.vams\"\n").as_deref(), Some("`include"));
        assert_eq!(inc("`include_foo(1)\n"), None, "a macro of another name (Gemini R8-51)");

        let (name, ports) = module_header("module m(input electrical [3:0] d, output q);");
        assert_eq!((name.as_str(), ports), ("m", Some(vec!["d".to_string(), "q".to_string()])));

        let w = probes_written("tb.scs", "include \"I0.scs\"\nsave I0.mid\n", &["I0".to_string()]);
        assert_eq!(w.len(), 1, "only the probe outside quotes: {w:?}");
        assert_eq!(w[0].probe, "mid");
        // a quote escaped inside a string does not end it (codex-t5)
        let w = probes_written("tb.scs", "x1 (a b) r title=\"a\\\" I0.no\"\nsave I0.mid\n", &["I0".to_string()]);
        assert_eq!(w.iter().map(|x| x.probe.as_str()).collect::<Vec<_>>(), ["mid"], "{w:?}");
        // the parentheses in a string of Verilog-A, an escaped quote in it, are no parentheses
        assert_eq!(open_parens("(* s = \"a\\\"*)\" *) x"), 0);
        assert_eq!(open_parens("f(\"(\\\")\""), 1);
    }
}
