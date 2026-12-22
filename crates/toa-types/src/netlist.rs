//! Reading netlists and Verilog-A as far as the type checks of `ckt` (13.4) and `tbn` (14.4)
//! need: the language of a file (Annex D.1), the files it includes, the subcircuits and modules it
//! defines, the instances it makes, the statements of its top level, and what it says that must
//! not be in an object. The statements are those [`crate::places`] reads for assembling a run:
//! one reading for both. The netlist is not parsed as a whole (that is for a tool that reads
//! RNL); where this reading cannot tell, the checks warn rather than fail.

use crate::places;
use std::borrow::Cow;

/// The language of a file, by its extension (Annex D.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    Spectre,
    Spice,
    VerilogA,
    /// Verilog or SystemVerilog: not taken in 0.3.
    Verilog,
}

pub fn lang(path: &str) -> Lang {
    let l = path.to_ascii_lowercase();
    if l.ends_with(".scs") {
        Lang::Spectre
    } else if l.ends_with(".va") || l.ends_with(".vams") {
        Lang::VerilogA
    } else if l.ends_with(".v") || l.ends_with(".sv") {
        Lang::Verilog
    } else {
        Lang::Spice
    }
}

/// An RNL package file (`.rnl`): RNL only, no statement of a netlist (13.3).
pub fn is_rnl(path: &str) -> bool {
    path.to_ascii_lowercase().ends_with(".rnl")
}

/// The files RNL refers to by `path="…"` in the arguments of a keyword, such as
/// `@USE-PACKAGE(name="eda-symbol", version="0.2", path="eda-symbol.rnl")` in a header record of
/// a netlist or in a package file: line and the path as written (13.2, 13.3). Only that is read
/// of RNL.
pub fn rnl_paths(text: &str) -> Vec<Include> {
    let b = text.as_bytes();
    let mut out = Vec::new();
    let lines = places::Lines::new(text);
    let mut i = 0;
    while i < b.len() {
        if b[i] != b'@' {
            i += 1;
            continue;
        }
        let kw_start = i + 1;
        let mut j = kw_start;
        while j < b.len() && (b[j].is_ascii_uppercase() || b[j] == b'-' || (j > kw_start && b[j].is_ascii_digit())) {
            j += 1;
        }
        if j == kw_start || j >= b.len() || b[j] != b'(' {
            i += 1;
            continue;
        }
        let keyword = text[i..j].to_string();
        // the arguments, to the closing parenthesis outside quotes
        let mut k = j + 1;
        let mut quote: Option<u8> = None;
        let mut args: Vec<(usize, usize)> = Vec::new();
        let mut from = k;
        while k < b.len() {
            match (quote, b[k]) {
                (Some(q), c) if c == q => quote = None,
                (Some(_), _) => {}
                (None, b'"' | b'\'') => quote = Some(b[k]),
                (None, b',') => {
                    args.push((from, k));
                    from = k + 1;
                }
                (None, b')') => break,
                _ => {}
            }
            k += 1;
        }
        args.push((from, k.min(b.len())));
        for (s, e) in args {
            let a = text[s..e].trim();
            let Some(rest) = a.strip_prefix("path") else { continue };
            let Some(v) = rest.trim_start().strip_prefix('=') else { continue };
            let v = v.trim();
            if v.len() >= 2 && (v.starts_with('"') && v.ends_with('"') || v.starts_with('\'') && v.ends_with('\'')) {
                let line = lines.at(s);
                out.push(Include { line, keyword: keyword.clone(), target: v[1..v.len() - 1].to_string() });
            }
        }
        i = k.max(i + 1);
    }
    out
}

/// What a file includes or refers to: its include statements, and the paths of its RNL.
fn referred(path: &str, text: &str) -> Vec<Include> {
    let mut v = includes(path, text);
    v.extend(rnl_paths(text));
    v
}

/// Headers of Verilog-A that every simulator brings, included by name (13.4 item 3).
pub const SIMULATOR_HEADERS: &[&str] = &["disciplines.vams", "constants.vams", "discipline.h", "constants.h"];

/// One logical statement: its first line (from 1), its text as written (comments and
/// continuation marks left out), and whether it is at the top level (outside every subcircuit or
/// module).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Statement {
    pub line: usize,
    pub text: String,
    pub top: bool,
    /// The language the statement is written in (Spectre files may switch to SPICE).
    pub lang: Lang,
}

/// The logical statements of a file, as [`places::stmts`] reads them.
pub fn statements(path: &str, text: &str) -> Vec<Statement> {
    places::stmts(path, text)
        .into_iter()
        .map(|s| Statement { line: s.line, top: s.depth == 0, lang: s.lang, text: s.raw })
        .collect()
}

fn first_word(s: &str) -> String {
    s.split_whitespace().next().unwrap_or("").to_ascii_lowercase()
}

/// A file a statement includes, as written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Include {
    pub line: usize,
    pub keyword: String,
    pub target: String,
}

/// The files a file includes: `include`, `.include`, `.inc`, `ahdl_include`, `.hdl`, `.lib <file>
/// <section>` and Verilog-A's `` `include ``.
pub fn includes(path: &str, text: &str) -> Vec<Include> {
    let lines = places::Lines::new(text);
    places::places(path, text)
        .into_iter()
        .filter(|p| p.kind == places::Kind::Include)
        .map(|p| Include { line: lines.at(p.start), keyword: p.keyword, target: p.text })
        .collect()
}

/// Where an included path leads in the object: `Ok(path)` relative to the object's top, or why
/// it leaves the object (13.4 item 3).
pub fn resolve(from: &str, target: &str) -> Result<String, String> {
    if target.is_empty() {
        return Err("no file named".into());
    }
    if target.chars().any(|c| c.is_control() || c.is_whitespace() || c == '"' || c == '\'') {
        return Err("a path with white space, quotes or control characters is not one of a file of the object".into());
    }
    if target.contains(['$', '~', '\\', '%']) {
        return Err("environment variables, home directories and '\\' are not used".into());
    }
    if target.starts_with('/') || target.as_bytes().get(1) == Some(&b':') {
        return Err("an absolute path: a file of the object is named by a relative path".into());
    }
    if target.split('/').any(|p| p == "..") {
        return Err("'..' is not used: the file must be in the object".into());
    }
    let dir = from.rsplit_once('/').map(|(d, _)| d).unwrap_or("");
    let joined = if dir.is_empty() { target.to_string() } else { format!("{dir}/{target}") };
    let p = joined.split('/').filter(|p| !p.is_empty() && *p != ".").collect::<Vec<_>>().join("/");
    match toa_core::tree::rel_path_problem(&p) {
        Some(why) => Err(why),
        None => Ok(p),
    }
}

/// The files reached from `roots` by following includes and the paths of RNL (RNL packages, and
/// the packages they use), the roots among them; and whether some file could not be read (not
/// UTF-8), so that what it includes is not known. `read` gives a file's text, borrowed where the
/// caller holds it (code review gemini-18): an include is read only to know it is there.
pub fn reached<'a>(roots: &[String], read: &dyn Fn(&str) -> Option<Cow<'a, str>>) -> (Vec<String>, bool) {
    let mut seen: Vec<String> = Vec::new();
    let mut unknown = false;
    let mut todo: Vec<String> = roots.to_vec();
    while let Some(p) = todo.pop() {
        if seen.contains(&p) {
            continue;
        }
        seen.push(p.clone());
        if lang(&p) == Lang::Verilog {
            continue;
        }
        let Some(text) = read(&p) else {
            unknown = true;
            continue;
        };
        for inc in referred(&p, &text) {
            // a Verilog-A `include of a plain name not in the object is of a header file of the
            // simulator (13.4 item 3): left to it. Any other path not in the object, or one that
            // leaves it, is not known: what the run would read cannot be told (chapter 11)
            if inc.keyword == "`include" {
                match resolve(&p, &inc.target) {
                    Ok(t) if read(&t).is_some() => todo.push(t),
                    Ok(_) if !inc.target.contains(['/', '\\']) => {}
                    _ => unknown = true,
                }
                continue;
            }
            match resolve(&p, &inc.target) {
                Ok(t) => todo.push(t),
                // a path out of the object, or no path a file has: what it brings is not known
                Err(_) => unknown = true,
            }
        }
    }
    (seen, unknown)
}

/// What a file says that an object's netlist does not say (13.4 item 3): line and why. Each is an
/// error of content. `exists` tells whether a path is a file of the object.
pub fn content_problems(path: &str, text: &str, exists: &dyn Fn(&str) -> bool) -> Vec<(usize, String)> {
    let mut out = Vec::new();
    for inc in referred(path, text) {
        // a header file of the simulator: a Verilog-A `include of a file not in the object, by a
        // plain name (13.4 item 3)
        let header = inc.keyword == "`include"
            && (SIMULATOR_HEADERS.contains(&inc.target.as_str())
                || (!inc.target.contains(['/', '\\']) && resolve(path, &inc.target).is_ok_and(|t| !exists(&t))));
        if header {
            continue;
        }
        if inc.keyword == ".lib" {
            out.push((
                inc.line,
                format!(
                    "'.lib {}': a library of a process is provided by the tool from the dependencies, not included",
                    inc.target
                ),
            ));
            continue;
        }
        match resolve(path, &inc.target) {
            Ok(t) if exists(&t) => {}
            Ok(t) => out.push((inc.line, format!("'{} {}': {t} is not a file of the object", inc.keyword, inc.target))),
            Err(why) => out.push((inc.line, format!("'{} {}': {why}", inc.keyword, inc.target))),
        }
    }
    for s in statements(path, text) {
        let kw = first_word(&s.text);
        if model_card(&s) == Some(ModelCard::Process) {
            out.push((
                s.line,
                "a model card of a device of a process: models of a process stay outside the object, and the type \
                 of a device that drawing needs is written in an RNL @DEVICE record (13.4 item 3)"
                    .into(),
            ));
        }
        if matches!(kw.as_str(), "section" | "library") && s.lang == Lang::Spectre {
            out.push((s.line, format!("a '{kw}' of a model library: it stays outside the object")));
        }
    }
    // a local path or a key in any line, a comment's too: the object is published as it is
    for (i, l) in text.lines().enumerate() {
        if let Some(w) = local_word(l) {
            if !out.iter().any(|(n, _)| *n == i + 1) {
                out.push((i + 1, format!("'{w}' looks like a local path, host or key, which an object does not hold")));
            }
        }
    }
    out.sort_by_key(|(n, _)| *n);
    out
}

/// What a `.model`, or a `model` of Spectre, is, as far as the tool can tell (13.4 item 3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelCard {
    /// Of a device of a process (its type is a transistor's, a diode's and so on), with or without
    /// parameters: an error.
    Process,
    /// Of an ideal element inside a subcircuit, without parameters (`model sw0 switch`): kept.
    Ideal,
    /// Neither can be told: the user is told, and no error is given (3.5).
    Unknown,
}

/// The types of devices of a process, as model cards write them: models of a process stay outside
/// an object (13.4 item 3).
fn process_type(t: &str) -> bool {
    let t = t.to_ascii_lowercase();
    const NAMED: &[&str] = &[
        "nmos", "pmos", "npn", "pnp", "lpnp", "d", "diode", "njf", "pjf", "nmf", "pmf", "jfet", "bjt", "vbic", "hbt",
        "hicum", "mextram", "ekv", "juncap", "hvmos", "mos",
    ];
    let numbered = ["bsim", "psp", "hisim", "mos", "bjt", "level"];
    NAMED.contains(&t.as_str())
        || numbered
            .iter()
            .any(|p| t.strip_prefix(p).is_some_and(|r| r.is_empty() || r.chars().all(|c| c.is_ascii_alphanumeric())))
}

/// The types of ideal elements a model card may give inside a subcircuit (13.4 item 4).
fn ideal_type(t: &str) -> bool {
    const IDEAL: &[&str] = &[
        "switch",
        "sw",
        "csw",
        "relay",
        "resistor",
        "res",
        "r",
        "capacitor",
        "cap",
        "c",
        "inductor",
        "ind",
        "l",
        "vcvs",
        "vccs",
        "ccvs",
        "cccs",
    ];
    IDEAL.contains(&t.to_ascii_lowercase().as_str())
}

/// What a statement that is a model card is (13.4 item 3): `None` for any other statement.
pub fn model_card(s: &Statement) -> Option<ModelCard> {
    let kw = first_word(&s.text);
    if !(matches!(s.lang, Lang::Spectre | Lang::Spice) && matches!(kw.as_str(), ".model" | "model")) {
        return None;
    }
    let mut w = s.text.split_whitespace().skip(2);
    let ty = w.next().unwrap_or("").split('(').next().unwrap_or("");
    let has_params = s.text.contains('=');
    Some(if process_type(ty) {
        ModelCard::Process
    } else if ideal_type(ty) && !has_params && !s.top {
        ModelCard::Ideal
    } else {
        ModelCard::Unknown
    })
}

/// The model cards a file holds whose kind the tool cannot tell (13.4 item 3): line and what to
/// tell the user. Not an error (3.5).
pub fn models_to_tell(path: &str, text: &str) -> Vec<(usize, String)> {
    statements(path, text)
        .iter()
        .filter(|s| model_card(s) == Some(ModelCard::Unknown))
        .map(|s| {
            (
                s.line,
                format!(
                    "'{}': whether this model card is a process's cannot be told; models of a process stay outside the object (13.4 item 3)",
                    s.text.chars().take(60).collect::<String>()
                ),
            )
        })
        .collect()
}

/// A word that looks like a local path, a home directory or a key (13.4 item 3), heuristically.
fn local_word(text: &str) -> Option<String> {
    for w in text.split(|c: char| c.is_whitespace() || c == '"' || c == '\'' || c == '(' || c == ')') {
        let l = w.to_ascii_lowercase();
        let path = l.starts_with("/home/")
            || l.starts_with("/users/")
            || l.starts_with("/tmp/")
            || l.starts_with("/opt/")
            || l.starts_with("/usr/")
            || l.starts_with("/pdk/")
            || (w.len() > 3 && w.as_bytes()[1] == b':' && matches!(w.as_bytes()[2], b'\\' | b'/'));
        let key = w.starts_with("-----BEGIN") || w.starts_with("ghp_") || w.starts_with("AKIA");
        if path || key {
            return Some(w.to_string());
        }
    }
    None
}

/// The statements of the top level that are not definitions (13.4 item 4): a warning each.
pub fn top_level_others(path: &str, text: &str) -> Vec<(usize, String)> {
    let mut out = Vec::new();
    let mut in_module = 0usize;
    for s in statements(path, text) {
        if !s.top {
            continue;
        }
        let kw = first_word(&s.text);
        let ok = match s.lang {
            Lang::Spectre => {
                matches!(kw.as_str(), "subckt" | "inline" | "ends" | "include" | "ahdl_include" | "simulator")
            }
            Lang::Spice => matches!(kw.as_str(), ".subckt" | ".ends" | ".include" | ".inc" | ".hdl" | "simulator"),
            Lang::VerilogA | Lang::Verilog => {
                if kw == "module" {
                    in_module += 1;
                }
                if kw == "endmodule" {
                    in_module = in_module.saturating_sub(1);
                }
                matches!(kw.as_str(), "module" | "endmodule" | "nature" | "endnature" | "discipline" | "enddiscipline")
                    || kw.starts_with('`')
            }
        };
        if !ok {
            out.push((s.line, s.text.chars().take(60).collect()));
        }
    }
    out
}

/// A subcircuit or Verilog-A module a file defines.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Defined {
    pub name: String,
    /// The number of its ports, when it can be told.
    pub ports: Option<usize>,
    pub line: usize,
}

/// The subcircuits and modules a file defines, at any level.
pub fn defined(path: &str, text: &str) -> Vec<Defined> {
    let mut out = Vec::new();
    let statements = places::stmts(path, text);
    for (index, s) in statements.iter().enumerate() {
        let Some((i, ports)) = places::opened(s) else { continue };
        let ports = ports.and_then(|p| {
            if matches!(s.lang, Lang::VerilogA | Lang::Verilog) {
                places::verilog_port_count(s, &statements[index + 1..], &p)
            } else {
                Some(p.len())
            }
        });
        let name = s.word(i).split(['(', '#']).next().unwrap_or("");
        if !name.is_empty() {
            out.push(Defined { name: name.to_string(), ports, line: s.line });
        }
    }
    out
}

/// An instance a file makes: its name, the subcircuit or model it instantiates, and its number of
/// terminals when it can be told.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Instance {
    pub name: String,
    pub master: String,
    pub terminals: Option<usize>,
    pub line: usize,
    /// The language of its statement, which says how its master is matched (7.6).
    pub lang: Lang,
}

impl Instance {
    /// A component that needs no local definition in this statement's language (13.4).
    pub fn is_primitive(&self) -> bool {
        match self.lang {
            Lang::Spice => false,
            Lang::Spectre => crate::ckt::SPECTRE_PRIMITIVES.contains(&self.master.as_str()),
            Lang::VerilogA | Lang::Verilog => {
                crate::ckt::VERILOG_A_PRIMITIVES.iter().any(|s| self.master.eq_ignore_ascii_case(s))
            }
        }
    }

    /// Whether it refers to `name` as its language matches names (7.6, 13.4): as written in
    /// Spectre and Verilog-A, without regard to case in SPICE.
    pub fn refers_to(&self, name: &str) -> bool {
        if self.lang == Lang::Spice {
            self.master.eq_ignore_ascii_case(name)
        } else {
            self.master == name
        }
    }
}

/// The instances of SPICE `X` lines, of Spectre statements written `name (nodes) master ...` or
/// `name node... master ...`, and of modules in Verilog-A modules.
pub fn instances(path: &str, text: &str) -> Vec<Instance> {
    let mut out = Vec::new();
    for s in places::stmts(path, text) {
        let Some((n, m, nodes)) = places::instance(&s) else { continue };
        let verilog = matches!(s.lang, Lang::VerilogA | Lang::Verilog);
        out.push(Instance {
            name: s.word(n).to_string(),
            master: places::master_name(&s, m).to_string(),
            // connections by name in Verilog-A are not counted
            terminals: (!verilog).then_some(nodes.len()),
            line: s.line,
            lang: s.lang,
        });
    }
    out
}

/// The parameters a statement `parameters …` or `.param …` declares, after its keyword: each
/// name, and whether it has a default value. `a=1`, `a = 1`, `a =(vdd/2)` and a value in
/// parentheses with spaces in it are all read as one parameter with a default; `a` alone has none.
pub fn param_decls(rest: &str) -> Vec<(String, bool)> {
    let b = rest.as_bytes();
    let mut i = 0;
    let mut out = Vec::new();
    let space = |c: u8| c.is_ascii_whitespace() || c == b'\\';
    while i < b.len() {
        while i < b.len() && space(b[i]) {
            i += 1;
        }
        if i == b.len() {
            break;
        }
        let start = i;
        // a name starts with a letter or `_`: a word that starts otherwise is skipped whole
        if !(b[i].is_ascii_alphabetic() || b[i] == b'_') {
            while i < b.len() && !space(b[i]) {
                i += 1;
            }
            continue;
        }
        while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
            i += 1;
        }
        let name = rest[start..i].to_string();
        let mut j = i;
        while j < b.len() && space(b[j]) {
            j += 1;
        }
        if j < b.len() && b[j] == b'=' {
            j += 1;
            while j < b.len() && space(b[j]) {
                j += 1;
            }
            // the value: an expression, `1 + 2` and `sin(x + 1)` alike (Gemini R8-44)
            j = value_end(b, j, space);
            out.push((name, true));
            i = j;
        } else {
            out.push((name, false));
        }
    }
    out
}

/// Where the value of a parameter that starts at `j` ends: operands to white space outside
/// parentheses and quotes, joined by operators, as `1 + 2`, `vdd / 2` and `sin(x + 1)`.
fn value_end(b: &[u8], mut j: usize, space: impl Fn(u8) -> bool) -> usize {
    let op = |c: u8| b"+-*/^%<>!&|?:".contains(&c);
    loop {
        let (mut depth, mut quote) = (0usize, None::<u8>);
        while j < b.len() {
            let c = b[j];
            match quote {
                Some(q) if c == q => quote = None,
                Some(_) => {}
                None => match c {
                    b'"' | b'\'' => quote = Some(c),
                    b'(' => depth += 1,
                    b')' => depth = depth.saturating_sub(1),
                    _ if depth == 0 && space(c) => break,
                    _ => {}
                },
            }
            j += 1;
        }
        // an operator before or after the white space goes on with the next operand
        let mut k = j;
        while k < b.len() && space(b[k]) {
            k += 1;
        }
        let before = j > 0 && op(b[j - 1]);
        if k < b.len() && (op(b[k]) || before) {
            j = if op(b[k]) { k + 1 } else { k };
            while j < b.len() && space(b[j]) {
                j += 1;
            }
            continue;
        }
        return j;
    }
}

/// The parameters a netlist declares at its top level: Spectre's `parameters a=1 b=2` and SPICE's
/// `.param a=1` (14.4 item 7), spaces around `=` too: line, name, and whether it is compared
/// without regard to case (written in SPICE).
pub fn declared_parameters(path: &str, text: &str) -> Vec<(usize, String, bool)> {
    let mut out = Vec::new();
    for s in statements(path, text) {
        let kw = first_word(&s.text);
        if !s.top || !matches!(kw.as_str(), "parameters" | ".param" | ".params") {
            continue;
        }
        let rest = s.text.trim_start().get(kw.len()..).unwrap_or("");
        for (k, _) in param_decls(rest) {
            out.push((s.line, k, s.lang == Lang::Spice));
        }
    }
    out
}

/// The options a netlist sets: the keys of Spectre's `<name> options k=v` statements, of SPICE's
/// `.options k=v`, and `temp` of `.temp` (14.4 item 7).
pub fn set_options(path: &str, text: &str) -> Vec<(usize, String)> {
    let mut out = Vec::new();
    // the words as the one reading splits them: `temp = 99` is one word `temp=99`
    for s in places::stmts(path, text) {
        let w: Vec<&str> = s.words.iter().map(|w| w.text.as_str()).collect();
        let opts = match s.lang {
            Lang::Spectre if w.get(1).is_some_and(|x| x.eq_ignore_ascii_case("options")) => &w[2..],
            Lang::Spice
                if w.first()
                    .is_some_and(|x| x.eq_ignore_ascii_case(".options") || x.eq_ignore_ascii_case(".option")) =>
            {
                &w[1..]
            }
            Lang::Spice if w.first().is_some_and(|x| x.eq_ignore_ascii_case(".temp")) => {
                out.push((s.line, "temp".to_string()));
                continue;
            }
            _ => continue,
        };
        for o in opts {
            if let Some((k, _)) = o.split_once('=') {
                out.push((s.line, k.to_ascii_lowercase()));
            }
        }
    }
    out
}

/// The SPDX license identifier a file writes in its first line, if any (13.3).
pub fn license_header(text: &str) -> Option<String> {
    // the first line, or the second after a #! line of a script
    let mut lines = text.lines();
    let mut first = lines.next()?;
    if first.starts_with("#!") {
        first = lines.next()?;
    }
    let i = first.find("SPDX-License-Identifier:")?;
    Some(first[i + "SPDX-License-Identifier:".len()..].trim().trim_end_matches("*/").trim().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn definitions_instances_and_includes() {
        let spectre = "// a comparator\nsimulator lang=spectre\ninclude \"sub/latch.scs\"\nsubckt comp (inp inm clk \\\n  outp outm vdd vss)\nparameters w=1u\nlatch (x y q) latch_core\nends comp\n";
        let d = defined("comp.scs", spectre);
        assert_eq!(d, [Defined { name: "comp".into(), ports: Some(7), line: 4 }]);
        let i = instances("comp.scs", spectre);
        assert_eq!(i[0].master, "latch_core");
        assert_eq!(i[0].terminals, Some(3));
        assert_eq!(includes("comp.scs", spectre)[0].target, "sub/latch.scs");
        assert!(top_level_others("comp.scs", spectre).is_empty());
        let spice = "* dac\n.SUBCKT dac d0 d1 d2\n+ d3 out vdd params: w=1\nX1 a b mid inv\nR1 out vdd 1k\n.ENDS\n";
        assert_eq!(defined("dac.sp", spice)[0].ports, Some(6));
        assert_eq!(instances("dac.sp", spice)[0].master, "inv");
        let va = "`include \"disciplines.vams\"\nmodule vco(in, out);\nendmodule\n";
        assert_eq!(defined("vco.va", va)[0].ports, Some(2));
    }

    #[test]
    fn what_an_object_does_not_say() {
        let exists = |p: &str| p == "sub/b.scs";
        let text = "include \"sub/b.scs\"\ninclude \"/pdk/models.scs\" section=tt\n.lib '../lib.spice' tt\nmodel nch nmos\nsubckt a x\nmodel r resistor r=1\nends a\ninclude \"c.scs\"\n";
        let p = content_problems("top.scs", text, &exists);
        let lines: Vec<usize> = p.iter().map(|x| x.0).collect();
        assert_eq!(lines, [2, 3, 4, 8], "{p:?}");
        // review 8, M22: `.lib` in a Spectre file and with two words is an include too
        assert_eq!(content_problems("m.sp", ".lib \"../../secret.lib\"\n", &exists).len(), 1);
        // a Verilog-A `include that is no plain name, and not in the object: not known, so the
        // run stops; inside the object, it is a file the object lacks
        for t in ["/etc/passwd", "../../outside.va", "sub/missing.va"] {
            let text = format!("`include \"{t}\"\n");
            let (_, unknown) =
                reached(&["m.va".to_string()], &|p: &str| (p == "m.va").then(|| Cow::from(text.as_str())));
            assert!(unknown, "{t}");
            assert_eq!(content_problems("m.va", &text, &exists).len(), 1, "{t}");
        }
        assert!(content_problems("m.va", "`include \"disciplines.vams\"\n", &exists).is_empty());
        // a vendor's header, of any name: the simulator's, not the object's
        assert!(content_problems("m.va", "`include \"vendor_macros.vams\"\n", &exists).is_empty());
        let (seen, unknown) =
            reached(&["m.va".to_string()], &|p: &str| (p == "m.va").then(|| Cow::from("`include \"vendor.h\"\n")));
        assert!(seen == ["m.va"] && !unknown, "{seen:?} {unknown}");
        assert_eq!(top_level_others("t.scs", "parameters a=1\nI0 (a b) x\n").len(), 2);
    }

    #[test]
    fn packages_of_rnl() {
        let net = "// @RNL(type=\"header\") { @VERSION(\"0.4\");\n//   @USE-PACKAGE(name=\"eda-symbol\", version=\"0.2\", path=\"eda-symbol.rnl\");\n//   @USE-PACKAGE(name=\"eda-style\", path='rnl/eda-style.rnl') }\nsubckt a x\nends a\n";
        let p: Vec<String> = rnl_paths(net).into_iter().map(|i| i.target).collect();
        assert_eq!(p, ["eda-symbol.rnl", "rnl/eda-style.rnl"]);
        let files: std::collections::BTreeMap<&str, &str> = [
            ("a.scs", net),
            ("eda-symbol.rnl", "@VERSION(\"0.4\"); @PACKAGE(name=\"eda-symbol\", version=\"0.2\");\n@USE-PACKAGE(name=\"base\", path=\"base.rnl\");\n"),
            ("rnl/eda-style.rnl", "/* style */\n"),
            ("base.rnl", "/* subckt x a */\n"),
        ]
        .into_iter()
        .collect();
        let read = |p: &str| files.get(p).map(|t| Cow::Borrowed(*t));
        let (mut got, unknown) = reached(&["a.scs".to_string()], &read);
        got.sort();
        assert!(!unknown);
        assert_eq!(got, ["a.scs", "base.rnl", "eda-symbol.rnl", "rnl/eda-style.rnl"]);
        // a package file holds no statement of a netlist
        assert!(defined("base.rnl", files["base.rnl"]).is_empty());
        // the paths stay inside the object (13.4 item 3)
        let bad = "// @RNL { @USE-PACKAGE(name=\"x\", path=\"../x.rnl\") }\n";
        assert_eq!(content_problems("a.scs", bad, &|_| true).len(), 1);
        assert_eq!(content_problems("a.scs", net, &|p| files.contains_key(p)).len(), 0);
        assert_eq!(content_problems("a.scs", net, &|p| p == "eda-symbol.rnl").len(), 1, "a package not in the object");
        // Verilog-A events are no keywords of RNL
        assert!(rnl_paths("@(cross(V(a), +1)) x = 1;\n").is_empty());
    }

    #[test]
    fn testbench_reading() {
        let tb = "simulator lang=spectre\nparameters vdd=1\nI0 (inp inn clk) strongarm\nsave I0.latch_p I0.vx\nopts options temp=27 reltol=1e-4\n";
        assert_eq!(declared_parameters("tb.scs", tb), [(2, "vdd".to_string(), false)]);
        assert_eq!(set_options("tb.scs", tb).len(), 2);
        let p = places::probes_written("tb.scs", tb, &["I0".to_string()]);
        assert_eq!(p.iter().map(|x| x.probe.as_str()).collect::<Vec<_>>(), ["latch_p", "vx"]);
        assert_eq!(license_header("// SPDX-License-Identifier: MIT\nx\n").as_deref(), Some("MIT"));
    }

    #[test]
    fn parameters_however_written() {
        let d = |s: &str| param_decls(s);
        assert_eq!(d(" w l=1u"), [("w".to_string(), false), ("l".to_string(), true)]);
        assert_eq!(d(" vth = (vdd / 2) w"), [("vth".to_string(), true), ("w".to_string(), false)]);
        assert_eq!(d(" a =1 b= 'x y' c"), [("a".to_string(), true), ("b".to_string(), true), ("c".to_string(), false)]);
        assert_eq!(
            declared_parameters(
                "tb.scs",
                "simulator lang=spectre
parameters vdd = 1.8
"
            ),
            [(2, "vdd".to_string(), false)]
        );
        assert_eq!(
            declared_parameters(
                "tb.sp",
                ".param VDD=1.8
"
            ),
            [(1, "VDD".to_string(), true)]
        );
    }

    /// One reading for checking and assembling (review 7, S1): the ways of writing that the two
    /// readings once read apart.
    #[test]
    fn written_every_way() {
        // a Spectre subcircuit's header continued by `+`; an instance without parentheses; a
        // block comment; `=` with spaces; an analysis with nodes is no instance
        let t = "subckt comp (inp inm clk
+ outp outm vdd vss)
/* I9 (a b) ghost
   still a comment */
I0 x y q latch_core m = 2
I1 (a b) inv w = 1u
ends comp
pn (out 0) pnoise start=1
";
        assert_eq!(defined("c.scs", t)[0].ports, Some(7));
        let i: Vec<(String, Option<usize>)> =
            instances("c.scs", t).into_iter().map(|x| (x.master, x.terminals)).collect();
        assert_eq!(i, [("latch_core".to_string(), Some(3)), ("inv".to_string(), Some(2))]);
        // SPICE: `$` and `;` comments, `+` lines
        let sp = ".subckt dac d0 d1 $ the bits
+ out ; the output
X1 d0 out inv $ X9 a b ghost
.ends
";
        assert_eq!(defined("d.sp", sp)[0].ports, Some(3));
        assert_eq!(instances("d.sp", sp).len(), 1);
        // Verilog-A: a header over lines, inout, a port whose name holds `input`; an instance
        let va = "module vco(input electrical in,
  inout electrical input_b,
  output electrical out);
  latch #(.w(1)) I0 (.a(in), .b(out));
endmodule
";
        assert_eq!(defined("v.va", va)[0].ports, Some(3));
        let b = places::bodies("v.va", va);
        assert_eq!(b[0].ports, ["in", "input_b", "out"]);
        let iv = instances("v.va", va);
        assert_eq!((iv[0].name.as_str(), iv[0].master.as_str()), ("I0", "latch"));
        // probes in comments are none; `simulator lang=` switches how case is read
        let tb = "I0 (a b) cmp
// save I0.ghost
save I0.lp
simulator lang=spice
.save v(i0.LP) $ i0.ghost2
";
        let w: Vec<(String, bool)> =
            places::probes_written("tb.scs", tb, &["I0".to_string()]).into_iter().map(|x| (x.probe, x.fold)).collect();
        assert_eq!(w, [("lp".to_string(), false), ("LP".to_string(), true)]);
        // a probe into an instance inside: the whole of it, which is no probe of a definition's
        let deep = places::probes_written(
            "tb.scs",
            "save I0.lp.inner
",
            &["I0".to_string()],
        );
        assert_eq!(deep[0].probe, "lp.inner");
        // a local path in a comment is still in the object
        assert_eq!(
            content_problems(
                "a.scs",
                "// built in /home/someone/x
subckt a x
ends a
",
                &|_| true
            )
            .len(),
            1
        );
    }

    /// The misreadings of review 8, M29, each with the example the reviews gave.
    #[test]
    fn read_as_written() {
        // a block comment, then a line comment after it on its line: no crash (Gemini R8-3)
        for t in ["/*\n*/ // comment\n", "  /* x */ // c\n", "/* a */ /* b */ // c\nsubckt a x\nends a\n"] {
            let _ = places::stmts("c.scs", t);
            let _ = defined("c.scs", t);
        }
        // an instance whose first node is named as an analysis: an instance, by its master
        // (Fable R8-8)
        let t = "subckt s a z vdd vss\nx1 a m vdd vss stage\nx2 noise z vdd vss stage\nends s\n";
        let i: Vec<String> = instances("c.scs", t).into_iter().map(|x| x.master).collect();
        assert_eq!(i, ["stage", "stage"]);
        // options with spaces around `=` (Fable r7-21)
        assert_eq!(set_options("t.scs", "myopts options temp = 99\n"), [(1, "temp".to_string())]);
        // a model card: of a process, an error; an ideal one in a subcircuit, kept; else told
        let m = |t: &str| statements("m.scs", t).iter().filter_map(model_card).collect::<Vec<_>>();
        assert_eq!(m("model nch bsim4 type=n\n"), [ModelCard::Process]);
        assert_eq!(m("model nch nmos\n"), [ModelCard::Process], "not for drawing either");
        assert_eq!(m("subckt a x\nmodel sw0 switch\nends a\n"), [ModelCard::Ideal]);
        assert_eq!(m("subckt a x\nmodel r1 resistor r=1\nends a\n"), [ModelCard::Unknown]);
        assert!(content_problems("m.scs", "subckt a x\nmodel sw0 switch\nends a\n", &|_| true).is_empty());
        assert_eq!(models_to_tell("m.scs", "subckt a x\nmodel q mystery\nends a\n").len(), 1);
        // a reference as the language of the file matches it (13.4, 7.6; Fable R8-11)
        let i = instances("c.scs", "subckt s a\nx2 (m z) Stage\nends s\n");
        assert!(!i[0].refers_to("stage") && i[0].refers_to("Stage"));
        let i = instances("c.sp", ".subckt s a\nX2 m z Stage\n.ends\n");
        assert!(i[0].refers_to("stage"));
    }

    /// Any text, in any language, is read without a crash (review 8, M29): many pieces of the
    /// characters that open and close things, put together by a fixed generator.
    #[test]
    fn verilog_a_counts_bus_bits() {
        for source in [
            "module dut(input [3:0] d, output out);\nendmodule\n",
            "module dut(d, out);\ninput [3:0] d;\noutput out;\nendmodule\n",
        ] {
            assert_eq!(defined("dut.va", source)[0].ports, Some(5));
        }
        let unknown = "module dut(input [width - 1:0] d, output out);\nendmodule\n";
        assert_eq!(defined("dut.va", unknown)[0].ports, None);
    }

    #[test]
    fn no_text_crashes_the_reading() {
        const PIECES: &[&str] = &[
            "/*",
            "*/",
            "//",
            "*",
            "\n",
            " ",
            "+",
            "\\",
            "\"",
            "'",
            "(",
            ")",
            "{",
            "}",
            "=",
            ";",
            "$",
            "#",
            "@PIN(",
            "subckt ",
            "ends ",
            "include ",
            ".lib ",
            "`include ",
            "module ",
            "endmodule",
            ".param ",
            ".params ",
            "parameters ",
            "simulator lang=spice",
            "simulator lang=spectre",
            "x1 ",
            "I0.",
            "tran ",
            "noise ",
            "sweep ",
            "é",
            "\u{2028}",
            "a",
            "0",
        ];
        let mut seed: u64 = 0x9e37_79b9_7f4a_7c15;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for _ in 0..3000 {
            let n = (next() % 24) as usize;
            let text: String = (0..n).map(|_| PIECES[usize::try_from(next() % PIECES.len() as u64).unwrap()]).collect();
            for path in ["t.scs", "t.sp", "t.va", "t.v"] {
                let _ = places::stmts(path, &text);
                let _ = places::places(path, &text);
                let _ = places::bodies(path, &text);
                let _ = places::analyses_span(path, &text);
                let _ = places::probes_written(path, &text, &["I0".to_string()]);
                let _ = defined(path, &text);
                let _ = instances(path, &text);
                let _ = includes(path, &text);
                let _ = content_problems(path, &text, &|_| true);
                let _ = top_level_others(path, &text);
                let _ = set_options(path, &text);
                let _ = declared_parameters(path, &text);
                let _ = models_to_tell(path, &text);
            }
        }
    }

    /// Parameters declared with expressions (review 8, S19; Gemini R8-44): read whole, and a word
    /// that does not start a name is no parameter.
    #[test]
    fn parameters_as_expressions() {
        let d = param_decls("a=1 + 2 b = sin(x + 1) c d=vdd / 2 e='w * 2' 2x=1 f");
        let names: Vec<(&str, bool)> = d.iter().map(|(n, v)| (n.as_str(), *v)).collect();
        assert_eq!(names, [("a", true), ("b", true), ("c", false), ("d", true), ("e", true), ("f", false)]);
    }
}
