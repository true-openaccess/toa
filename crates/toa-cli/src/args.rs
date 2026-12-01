//! The options of `toa` and the type tools, as common command-line tools write them
//! (docs/toa-commands.md 2.1, 2.2): short options may be written together (`-drc`), and a letter
//! means the same in every command; each has a long name (`--recursive`); a value follows as the
//! next argument, after `=` (`--out=DIR`), or, for a short option at the end of a group, right
//! after it (`-oDIR`). Global options may come before or after the command. `--` ends the options.

use std::collections::BTreeMap;

/// One option: its letter, its long name, and whether it takes a value.
#[derive(Debug, Clone, Copy)]
pub struct Opt {
    pub short: Option<char>,
    pub long: &'static str,
    pub value: bool,
}

pub const fn flag(short: Option<char>, long: &'static str) -> Opt {
    Opt { short, long, value: false }
}

pub const fn value(short: Option<char>, long: &'static str) -> Opt {
    Opt { short, long, value: true }
}

/// The options every command takes (docs/toa-commands.md 2.1).
pub const GLOBAL: &[Opt] = &[
    value(Some('C'), "C"),
    value(Some('w'), "workspace"),
    flag(None, "no-workspace"),
    flag(None, "json"),
    flag(None, "offline"),
    value(None, "allow-host"),
    flag(Some('y'), "yes"),
    value(None, "git"),
    value(None, "tool-timeout"),
    flag(Some('h'), "help"),
    flag(Some('V'), "version"),
];

/// The arguments as read.
#[derive(Debug, Default)]
pub struct Parsed {
    flags: BTreeMap<&'static str, usize>,
    values: BTreeMap<&'static str, Vec<String>>,
    /// The arguments that are not options, in order.
    pub pos: Vec<String>,
}

impl Parsed {
    pub fn has(&self, long: &str) -> bool {
        self.flags.get(long).is_some_and(|n| *n > 0)
    }

    /// The value given last.
    pub fn value(&self, long: &str) -> Option<&str> {
        self.values.get(long).and_then(|v| v.last()).map(String::as_str)
    }

    pub fn values(&self, long: &str) -> Vec<String> {
        self.values.get(long).cloned().unwrap_or_default()
    }
}

fn shown(o: &Opt) -> String {
    match o.short {
        Some(c) if o.long.len() == 1 => format!("-{c}"),
        Some(c) => format!("-{c}/--{}", o.long),
        None => format!("--{}", o.long),
    }
}

fn unknown(cmd: &str, a: &str) -> String {
    format!("{cmd}: unknown option {a}")
}

/// Read the arguments of a command by its options and the global ones.
pub fn parse(cmd: &str, args: &[String], opts: &[Opt]) -> Result<Parsed, String> {
    let all: Vec<&Opt> = GLOBAL.iter().chain(opts.iter()).collect();
    let mut p = Parsed::default();
    let mut i = 0;
    let mut only_positional = false;
    let put = |p: &mut Parsed, o: &Opt, v: Option<String>| match v {
        Some(v) => p.values.entry(o.long).or_default().push(v),
        None => *p.flags.entry(o.long).or_default() += 1,
    };
    while i < args.len() {
        let a = &args[i];
        i += 1;
        if only_positional || a == "-" || !a.starts_with('-') {
            p.pos.push(a.clone());
            continue;
        }
        if a == "--" {
            only_positional = true;
            continue;
        }
        if let Some(long) = a.strip_prefix("--") {
            let (n, inline) = match long.split_once('=') {
                Some((n, v)) => (n, Some(v.to_string())),
                None => (long, None),
            };
            let Some(o) = all.iter().find(|o| o.long == n && o.long.len() > 1) else { return Err(unknown(cmd, a)) };
            if o.value {
                let v = match inline {
                    Some(v) => v,
                    None if i < args.len() => {
                        i += 1;
                        args[i - 1].clone()
                    }
                    None => return Err(format!("{cmd}: {} takes a value", shown(o))),
                };
                put(&mut p, o, Some(v));
            } else if inline.is_some() {
                return Err(format!("{cmd}: {} takes no value", shown(o)));
            } else {
                put(&mut p, o, None);
            }
            continue;
        }
        let chars: Vec<char> = a[1..].chars().collect();
        let mut k = 0;
        while k < chars.len() {
            let c = chars[k];
            k += 1;
            let Some(o) = all.iter().find(|o| o.short == Some(c)) else {
                let within = if chars.len() > 1 { format!(" (in {a})") } else { String::new() };
                return Err(format!("{cmd}: unknown option -{c}{within}"));
            };
            if o.value {
                let rest: String = chars[k..].iter().collect();
                let v = if !rest.is_empty() {
                    rest
                } else if i < args.len() {
                    i += 1;
                    args[i - 1].clone()
                } else {
                    return Err(format!("{cmd}: {} takes a value", shown(o)));
                };
                put(&mut p, o, Some(v));
                break;
            }
            put(&mut p, o, None);
        }
    }
    Ok(p)
}

/// Where the command is among the arguments: the first that is neither an option nor the value
/// of a global option before it.
pub fn command_at(args: &[String]) -> Option<usize> {
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        if a == "--" {
            return (i + 1 < args.len()).then_some(i + 1);
        }
        if !a.starts_with('-') || a == "-" {
            return Some(i);
        }
        let takes = if let Some(long) = a.strip_prefix("--") {
            !long.contains('=') && GLOBAL.iter().any(|o| o.value && o.long == long && long.len() > 1)
        } else {
            // a group of letters (`-yw ws.jsonl`): the first letter that takes a value takes the
            // rest of the group, or the next argument when it is the last letter
            let letters: Vec<char> = a[1..].chars().collect();
            let mut takes = false;
            for (k, c) in letters.iter().enumerate() {
                match GLOBAL.iter().find(|o| o.short == Some(*c)) {
                    Some(o) if o.value => {
                        takes = k + 1 == letters.len();
                        break;
                    }
                    Some(_) => {}
                    None => break,
                }
            }
            takes
        };
        i += if takes { 2 } else { 1 };
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    const OPTS: &[Opt] =
        &[flag(Some('d'), "deps"), flag(Some('r'), "recursive"), value(Some('o'), "out"), value(Some('t'), "test")];

    fn args(s: &str) -> Vec<String> {
        s.split_whitespace().map(String::from).collect()
    }

    #[test]
    fn letters_together_and_long_names() {
        let p = parse("source", &args("x -dr -o f.jsonl --test a -tb y -- -z"), OPTS).unwrap();
        assert!(p.has("deps") && p.has("recursive"));
        assert_eq!(p.value("out"), Some("f.jsonl"));
        assert_eq!(p.values("test"), ["a", "b"]);
        assert_eq!(p.pos, ["x", "y", "-z"]);
        let p = parse("source", &args("--deps --out=g -drofile -w ws.jsonl"), OPTS).unwrap();
        assert_eq!(p.value("out"), Some("file"));
        assert_eq!(p.value("workspace"), Some("ws.jsonl"));
        assert!(parse("source", &args("-x"), OPTS).unwrap_err().contains("unknown option -x"));
        assert!(parse("source", &args("-o"), OPTS).unwrap_err().contains("takes a value"));
        assert!(parse("source", &args("--deps=1"), OPTS).unwrap_err().contains("takes no value"));
    }

    #[test]
    fn the_command_among_global_options() {
        assert_eq!(command_at(&args("--json -C dir fetch x")), Some(3));
        assert_eq!(command_at(&args("-w ws.jsonl --git=builtin seal")), Some(3));
        assert_eq!(command_at(&args("--allow-host h source")), Some(2));
        assert_eq!(command_at(&args("--version")), None);
        assert_eq!(command_at(&args("-V --json")), None);
        // global letters together, the last taking a value
        assert_eq!(command_at(&args("-yw ws.jsonl fetch x")), Some(2));
        assert_eq!(command_at(&args("-ywws.jsonl fetch x")), Some(1));
    }
}
