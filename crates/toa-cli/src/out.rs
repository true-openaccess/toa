//! Output (docs/toa-commands.md 2.6, 2.7), the same for `toa` and the type tools.
//!
//! - For people (the default): results on standard output; problems one per line on standard
//!   error, then a summary line such as `2 errors, 1 warning`.
//! - For machines (`--json`): standard output holds only JSON Lines, each with `kind`; standard
//!   error only progress. Problems are `diag` records; the last line is always the `result`, with
//!   `status` (`done`, `problems`, `incomplete`) and what was not checked (`unchecked`).
//! - Exit codes: 0 done without errors (warnings allowed); 1 problems found or not finished; 2 a
//!   usage error; 130 interrupted; 141 when the reader closed standard output (`| head`). Whatever the exit code, `--json` ends with the `result` line,
//!   with why when it was not done (`why`).

use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};

/// Whether this run writes for machines: known from the arguments before they are parsed, so that
/// a usage error found while parsing ends with its `result` line too.
static JSON: AtomicBool = AtomicBool::new(false);

/// The exit code when the reader closed standard output: 128 + SIGPIPE, as other command-line
/// tools end then (docs/toa-commands.md 2.7).
pub const CLOSED_PIPE: u8 = 141;

/// Whether a panic is writing to standard output after its reader went: `println!` panics so.
fn closed_pipe(info: &std::panic::PanicHookInfo<'_>) -> bool {
    let p = info.payload();
    let m = p.downcast_ref::<String>().map(String::as_str).or_else(|| p.downcast_ref::<&str>().copied()).unwrap_or("");
    m.starts_with("failed printing to stdout")
        && ["Broken pipe", "(os error 32)", "(os error 232)", "(os error 109)"].iter().any(|x| m.contains(x))
}

/// Whether the reader of standard output has gone: nothing more is written to it.
static PIPE_CLOSED: AtomicBool = AtomicBool::new(false);
/// Whether standard output failed otherwise, as a full disk makes it: said at the end, exit 1.
static OUTPUT_FAILED: AtomicBool = AtomicBool::new(false);

/// Write a line to standard output: every line a command writes goes through here.
pub fn emit(text: &str) {
    emit_raw(&format!("{text}\n"));
}

/// Write text to standard output as it is. When its reader has gone (`| head`), nothing more is
/// written, and the command goes on to its end, so that what it changes is finished or undone as
/// it would be and its temporary directories are cleaned; then it ends with [`CLOSED_PIPE`]
/// (docs/toa-commands.md 2.7). Another failure to write is said at the end, exit 1.
pub fn emit_raw(text: &str) {
    use std::io::Write;
    if PIPE_CLOSED.load(Ordering::SeqCst) || OUTPUT_FAILED.load(Ordering::SeqCst) {
        return;
    }
    let mut o = std::io::stdout().lock();
    if let Err(e) = o.write_all(text.as_bytes()).and_then(|()| o.flush()) {
        // ERROR_BROKEN_PIPE and ERROR_NO_DATA are what Windows gives for a closed pipe
        if e.kind() == std::io::ErrorKind::BrokenPipe || matches!(e.raw_os_error(), Some(109 | 232)) {
            PIPE_CLOSED.store(true, Ordering::SeqCst);
        } else {
            OUTPUT_FAILED.store(true, Ordering::SeqCst);
            eprintln!("toa: standard output cannot be written: {e}");
        }
    }
}

/// Run a command; when its reader closed standard output, it ends with [`CLOSED_PIPE`] after it
/// has done its work (2.7), and when standard output failed otherwise, with 1. A `println!` left
/// anywhere still ends at once with [`CLOSED_PIPE`], no panic said. Any other panic is as it was.
pub fn guarded(run: impl FnOnce() -> ExitCode) -> ExitCode {
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if closed_pipe(info) {
            std::process::exit(i32::from(CLOSED_PIPE));
        }
        before(info);
    }));
    let code = run();
    if PIPE_CLOSED.load(Ordering::SeqCst) {
        ExitCode::from(CLOSED_PIPE)
    } else if OUTPUT_FAILED.load(Ordering::SeqCst) {
        ExitCode::from(1)
    } else {
        code
    }
}

/// `println!` through [`emit`].
#[macro_export]
macro_rules! outln {
    ($($t:tt)*) => {
        $crate::out::emit(&format!($($t)*))
    };
}

/// `print!` through [`emit_raw`].
#[macro_export]
macro_rules! out_raw {
    ($($t:tt)*) => {
        $crate::out::emit_raw(&format!($($t)*))
    };
}

/// Whether two problems say the same thing at the same place: the same code, file and key or
/// line. The core and a type tool check by the same field definition: what both find is said once,
/// however each words it.
pub fn same_problem(a: &toa_core::problem::Problem, b: &toa_core::problem::Problem) -> bool {
    let place = |p: &toa_core::problem::Problem| {
        let mut s = p.path.replace('\\', "/");
        if let Some(k) = &p.more.key {
            s = format!("{s}:{k}");
        }
        if let Some(l) = p.more.line {
            s = format!("{s}:{l}");
        }
        s
    };
    a.code == b.code && place(a) == place(b)
}

/// Note that this run writes for machines.
pub fn set_json(json: bool) {
    JSON.store(json, Ordering::SeqCst);
}

/// Text for people with every control character written as an escape: a name or a value read from
/// a file never moves the cursor, clears the screen or writes a line of its own (chapter 11).
pub fn shown_safely(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if c.is_control() || c == '\u{2028}' || c == '\u{2029}' {
            out.extend(c.escape_default());
        } else {
            out.push(c);
        }
    }
    out
}

/// One report for a metric of a Monte Carlo record whose statistics `toa-evd check` gives whole
/// (`E_MC_SAMPLES` with `statistics`): what else is said of that metric's place, that it is no
/// mapping, its fields, its `n` and `failed`, is left out; the values to write say it all
/// (Virtuoso line 20).
pub fn one_for_statistics(ps: &mut Vec<Problem>) {
    let place = |p: &Problem| -> Option<String> {
        p.more.key.clone().or_else(|| p.path.replace('\\', "/").rsplit_once("evd.yaml:").map(|(_, k)| k.to_string()))
    };
    let given: Vec<(Option<String>, String)> = ps
        .iter()
        .filter(|p| p.code == "E_MC_SAMPLES" && p.more.statistics.is_some())
        .filter_map(|p| Some((p.more.object.clone(), place(p)?)))
        .collect();
    ps.retain(|p| {
        !(matches!(p.code, "E_FIELD" | "E_TYPE_FIELD" | "E_MC_METRIC")
            && place(p).is_some_and(|k| {
                given.iter().any(|(o, g)| *o == p.more.object && (k == *g || k.starts_with(&format!("{g}/"))))
            }))
    });
}

/// Lines for people: each as [`shown_safely`], the line breaks between them kept.
pub fn shown_lines(s: &str) -> String {
    s.split('\n').map(shown_safely).collect::<Vec<_>>().join("\n")
}

/// A problem's path split into the file and the place in it (2.6): `toa.yaml:dependencies/toa/0`
/// gives the key, `tb.scs:5` the line. A path is cut only after a file name with an extension,
/// so a drive letter is never taken for one.
fn split_place(path: &str) -> (String, Option<String>, Option<u64>) {
    // the first `:` after a file name: a key may hold `:` itself, and a file may have no
    // extension (`LICENSE:3`); a drive letter (`C:/`) is no file name
    let b = path.as_bytes();
    let mut at = None;
    for (i, c) in path.char_indices() {
        if c != ':' {
            continue;
        }
        let drive = i == 1 && b[0].is_ascii_alphabetic() && matches!(b.get(2), None | Some(b'/' | b'\\'));
        let file = path[..i].rsplit('/').next().unwrap_or("");
        if !drive && !file.is_empty() {
            at = Some(i);
            break;
        }
    }
    let Some(i) = at else { return (path.to_string(), None, None) };
    let (head, tail) = (&path[..i], &path[i + 1..]);
    if tail.is_empty() || tail.starts_with('/') {
        return (path.to_string(), None, None);
    }
    // `file:line` or `file:key`; a line and a key both (`file:key:line`) are not written
    match tail.parse::<u64>() {
        Ok(n) => (head.to_string(), None, Some(n)),
        Err(_) => (head.to_string(), Some(tail.to_string()), None),
    }
}

/// The last line for machines: the status, the counts, what was not checked and why it was not
/// done.
fn result_line(status: &str, errors: usize, warnings: usize, unchecked: &[(String, String)], why: &[String]) -> Value {
    let mut v = json!({
        "kind": "result",
        "status": status,
        "ok": status == "done",
        "errors": errors,
        "warnings": warnings,
        "unchecked": unchecked.iter().map(|(w, y)| json!({"what": w, "why": y})).collect::<Vec<_>>(),
    });
    if !why.is_empty() {
        v["why"] = json!(why);
    }
    v
}

/// The last line of a command that only writes records (`-V`, `schema`, `template`).
pub fn done_line() {
    if JSON.load(Ordering::SeqCst) {
        crate::outln!("{}", result_line("done", 0, 0, &[], &[]));
    }
}

use serde_json::{json, Map, Value};
use toa_core::problem::{Level, Problem};

/// Paths as `/` between levels.
pub fn slashed(s: &str) -> String {
    s.replace('\\', "/")
}

/// Where the output of one command goes, and what it found.
#[derive(Debug)]
pub struct Out {
    pub json: bool,
    errors: usize,
    warnings: usize,
    unchecked: Vec<(String, String)>,
    incomplete: Vec<String>,
    extra: Map<String, Value>,
    /// The type tool writing, for `tool` in its problems.
    pub tool: Option<String>,
    /// For people: the problems, said at the end, the same one for several tests or objects
    /// once (docs/toa-commands.md 2.6).
    held: Vec<Problem>,
    /// Notes said once for all the tests they are about: the text, and the tests.
    held_notes: Vec<(String, Vec<String>)>,
    /// Problems found where only `&Out` is at hand, such as what reading a list leaves out: said
    /// as problems before the last line.
    later: std::cell::RefCell<Vec<Problem>>,
    /// The problems said, each once: the same one found twice, as when a list is read twice, is
    /// said once (2.6, Fable R7-25).
    said: std::collections::BTreeSet<String>,
}

impl Out {
    pub fn new(json: bool) -> Out {
        set_json(json);
        Out {
            json,
            errors: 0,
            warnings: 0,
            unchecked: Vec::new(),
            incomplete: Vec::new(),
            extra: Map::new(),
            tool: None,
            held: Vec::new(),
            held_notes: Vec::new(),
            later: std::cell::RefCell::default(),
            said: std::collections::BTreeSet::new(),
        }
    }

    /// A record for machines; nothing for people.
    pub fn record(&self, kind: &str, v: Value) {
        if self.json {
            let mut m = Map::new();
            m.insert("kind".into(), kind.into());
            if let Value::Object(o) = v {
                for (k, x) in o {
                    m.insert(k, x);
                }
            }
            crate::outln!("{}", Value::Object(m));
        }
    }

    /// A line for people; nothing for machines. A control character, read from a file, is
    /// escaped, never sent to the terminal as it is (2.6); a line break between lines stays.
    pub fn say(&self, text: impl AsRef<str>) {
        if !self.json {
            crate::outln!("{}", shown_lines(text.as_ref()));
        }
    }

    /// A record for machines, or a line for people.
    pub fn line(&self, kind: &str, v: Value, text: impl AsRef<str>) {
        if self.json {
            self.record(kind, v);
        } else {
            crate::outln!("{}", shown_lines(text.as_ref()));
        }
    }

    /// A note for people on standard error; progress for machines too.
    pub fn note(&self, text: impl AsRef<str>) {
        eprintln!("toa: {}", shown_safely(text.as_ref()));
    }

    /// A note about one test, said once at the end for every test it is about.
    pub fn note_of(&mut self, test: &str, text: impl Into<String>) {
        let text = text.into();
        match self.held_notes.iter_mut().find(|(t, _)| *t == text) {
            Some((_, w)) => w.push(test.to_string()),
            None => self.held_notes.push((text, vec![test.to_string()])),
        }
    }

    fn say_notes(&mut self) {
        for (text, whom) in std::mem::take(&mut self.held_notes) {
            let names: Vec<&str> = whom.iter().map(String::as_str).take(3).collect();
            let more = if whom.len() > 3 { ", …" } else { "" };
            let of = if whom.len() == 1 {
                format!("{}: ", whom[0])
            } else {
                format!("[{} tests: {}{more}] ", whom.len(), names.join(", "))
            };
            eprintln!("toa: {}{}", shown_safely(&of), shown_safely(&text));
        }
    }

    /// One problem.
    /// A problem said before the last line, where only `&Out` is at hand.
    pub fn problem_later(&self, p: Problem) {
        let mut l = self.later.borrow_mut();
        if !l.contains(&p) {
            l.push(p);
        }
    }

    pub fn problem(&mut self, p: &Problem) {
        if !self.said.insert(format!("{p:?}")) {
            return;
        }
        match p.level {
            Level::Error => self.errors += 1,
            Level::Warning => self.warnings += 1,
            Level::Info => {}
        }
        if self.json {
            let level = match p.level {
                Level::Error => "error",
                Level::Warning => "warning",
                Level::Info => "info",
            };
            let mut v = json!({
                "kind": "diag",
                "level": level,
                "code": p.code,
                "spec": p.section,
            });
            let m = &p.more;
            if let Some(o) = &m.object {
                v["object"] = o.as_str().into();
            }
            // the place in a file goes into key and line, not into path (2.6)
            let (path, key, line) = if m.key.is_none() && m.line.is_none() {
                split_place(&slashed(&p.path))
            } else {
                (slashed(&p.path), None, None)
            };
            v["path"] = path.into();
            v["message"] = p.message.as_str().into();
            v["forceable"] = p.forceable.into();
            for (k, x) in [("host", &m.host), ("key", &m.key), ("rules", &m.rules), ("rule", &m.rule)] {
                if let Some(x) = x {
                    v[k] = x.as_str().into();
                }
            }
            if let Some(k) = key {
                v["key"] = k.into();
            }
            if let Some(l) = m.line.or(line) {
                v["line"] = l.into();
            }
            if let Some(t) = m.tool.as_ref().or(self.tool.as_ref()) {
                v["tool"] = t.as_str().into();
            }
            if let Some(t) = &m.test {
                v["test"] = t.as_str().into();
            }
            if let Some(st) = &m.statistics {
                v["statistics"] =
                    serde_json::Value::Object(st.iter().map(|(k, x)| (k.clone(), x.as_str().into())).collect());
            }
            crate::outln!("{v}");
        } else {
            let mut p = p.clone();
            p.path = slashed(&p.path);
            self.held.push(p);
        }
    }

    /// The problems held for people, each said once: those that differ only in the test or the
    /// object they are about are one line, with how many and which.
    fn say_problems(&mut self) -> (usize, usize) {
        let held = std::mem::take(&mut self.held);
        let mut groups: Vec<(Problem, Vec<String>)> = Vec::new();
        for p in held {
            let whom = p.more.test.clone().map(|t| format!("test {t}")).or_else(|| p.more.object.clone());
            let same = |q: &Problem| {
                q.level == p.level
                    && q.code == p.code
                    && q.path == p.path
                    && q.more.key == p.more.key
                    && q.more.line == p.more.line
                    && q.message == p.message
            };
            match groups.iter_mut().find(|(q, _)| same(q)) {
                // each object or test once (Gemini R8-47)
                Some((_, w)) => w.extend(whom.filter(|x| !w.contains(x))),
                None => groups.push((p, whom.into_iter().collect())),
            }
        }
        let lines = |l: Level| groups.iter().filter(|(p, _)| p.level == l).count();
        let counts = (lines(Level::Error), lines(Level::Warning));
        for (p, whom) in groups {
            if whom.len() < 2 {
                eprintln!("{}", shown_safely(&p.to_string()));
                continue;
            }
            let tests = whom.iter().all(|w| w.starts_with("test "));
            let names: Vec<String> =
                whom.iter().map(|w| w.strip_prefix("test ").unwrap_or(w).to_string()).take(3).collect();
            let more = if whom.len() > 3 { ", …" } else { "" };
            eprintln!(
                "{} [{} {}: {}{more}]",
                shown_safely(&p.to_string()),
                whom.len(),
                if tests { "tests" } else { "objects" },
                shown_safely(&names.join(", "))
            );
        }
        counts
    }

    pub fn problems<'a>(&mut self, ps: impl IntoIterator<Item = &'a Problem>) {
        for p in ps {
            self.problem(p);
        }
    }

    /// Something not checked this time, and why.
    pub fn unchecked(&mut self, what: impl Into<String>, why: impl Into<String>) {
        let (what, why) = (what.into(), why.into());
        if !self.unchecked.iter().any(|(a, b)| *a == what && *b == why) {
            self.unchecked.push((what, why));
        }
    }

    /// The command could not be done: missing objects, a host not allowed, a type tool failing.
    pub fn incomplete(&mut self, why: impl Into<String>) {
        let why = why.into();
        if !self.json {
            eprintln!("toa: {}", shown_safely(&why));
        }
        self.incomplete.push(why);
    }

    /// A field added to the last line (`rules` of `check`, for example).
    pub fn extra(&mut self, key: &str, v: Value) {
        self.extra.insert(key.into(), v);
    }

    pub fn errors(&self) -> usize {
        self.errors
    }

    /// The last line, as [`Out::finish`]; for the commands of the second draft that gave an exit
    /// code of their own when something was missing: now `incomplete`.
    pub fn finish_as(&mut self, _code: u8) -> ExitCode {
        self.incomplete.push("not everything could be done".into());
        self.finish()
    }

    /// The last line, and the exit code.
    pub fn finish(&mut self) -> ExitCode {
        let later = std::mem::take(&mut *self.later.borrow_mut());
        for p in &later {
            self.problem(p);
        }
        let status = if !self.incomplete.is_empty() {
            "incomplete"
        } else if self.errors > 0 {
            "problems"
        } else {
            "done"
        };
        if self.json {
            let mut v = result_line(status, self.errors, self.warnings, &self.unchecked, &self.incomplete);
            for (k, x) in std::mem::take(&mut self.extra) {
                v[k] = x;
            }
            crate::outln!("{v}");
        } else {
            self.say_notes();
            let (error_lines, warning_lines) = self.say_problems();
            // the same thing not checked of several objects, once
            let mut groups: Vec<(String, String, usize)> = Vec::new();
            for (w, y) in &self.unchecked {
                let bare = match w.split_once(": ") {
                    Some((o, rest)) if toa_core::name::is_object_name(o) || toa_core::name::is_draft_name(o) => rest,
                    _ => w.as_str(),
                };
                match groups.iter_mut().find(|(a, b, _)| a == bare && b == y) {
                    Some(g) => g.2 += 1,
                    None => groups.push((bare.to_string(), y.clone(), 1)),
                }
            }
            for (w, y, n) in groups {
                let of = if n > 1 { format!(" ({n} objects)") } else { String::new() };
                eprintln!("not checked: {}: {}{of}", shown_safely(&w), shown_safely(&y));
            }
            if self.errors + self.warnings > 0 {
                // counted as said: the same one of several tests is one line, and the count says so
                let plural = |n: usize, lines: usize, w: &str| {
                    let s = format!("{n} {w}{}", if n == 1 { "" } else { "s" });
                    if lines < n {
                        format!("{s} ({lines} different)")
                    } else {
                        s
                    }
                };
                eprintln!(
                    "{}, {}",
                    plural(self.errors, error_lines, "error"),
                    plural(self.warnings, warning_lines, "warning")
                );
            }
        }
        if toa_repo::interrupted() {
            return ExitCode::from(130);
        }
        ExitCode::from(if status == "done" { 0 } else { 1 })
    }
}

impl Drop for Out {
    /// Problems held for people are said even when the command ends without its last line.
    fn drop(&mut self) {
        self.say_notes();
        if !self.held.is_empty() {
            self.say_problems();
        }
    }
}

/// A usage error: said on standard error, exit code 2 (2.7); for machines, the last line too, with
/// the status `usage` and why.
pub fn usage_error(tool: &str, msg: &str) -> ExitCode {
    eprintln!("{tool}: {}\n({tool} --help lists the commands and their options)", shown_safely(msg));
    if JSON.load(Ordering::SeqCst) {
        crate::outln!("{}", result_line("usage", 0, 0, &[], &[msg.to_string()]));
    }
    ExitCode::from(2)
}

#[cfg(test)]
#[test]
fn places_and_escapes() {
    assert_eq!(
        split_place("ckt_x/toa.yaml:dependencies/toa/0"),
        ("ckt_x/toa.yaml".into(), Some("dependencies/toa/0".into()), None)
    );
    assert_eq!(split_place("C:/lib/tb.scs:5"), ("C:/lib/tb.scs".into(), None, Some(5)));
    assert_eq!(split_place("C:/lib/ckt_x"), ("C:/lib/ckt_x".into(), None, None));
    assert_eq!(split_place("C:"), ("C:".into(), None, None));
    // review 8, S18 (Gemini R8-47): a file without an extension, a key with `:` in it
    assert_eq!(split_place("ckt_x/LICENSE:3"), ("ckt_x/LICENSE".into(), None, Some(3)));
    assert_eq!(split_place("toa.yaml:a:b"), ("toa.yaml".into(), Some("a:b".into()), None));
    assert_eq!(split_place("D:/x/evd.yaml:metrics/m:1"), ("D:/x/evd.yaml".into(), Some("metrics/m:1".into()), None));
    assert_eq!(shown_safely("a\u{1b}[2Jb\r"), "a\\u{1b}[2Jb\\r");
}
