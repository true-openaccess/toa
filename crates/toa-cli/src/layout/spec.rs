//! Parse and merge the two input forms of §5.3. Object and file resolution happens after parsing.

use std::collections::HashSet;
use std::fs;
use std::path::Path;

use base64::{engine::general_purpose::STANDARD, Engine as _};
use num_bigint::BigInt;
use num_integer::Integer;
use num_traits::{One, Signed, Zero};
use serde_json::{json, Map, Value};
use toa_core::{name, source};

use crate::args::{flag, value, Opt, Parsed};

pub(super) const OPTIONS: &[Opt] = &[
    value(Some('o'), "out"),
    flag(Some('n'), "dry-run"),
    flag(None, "copy-netlists"),
    flag(None, "require-locked-inputs"),
    value(None, "spec"),
    value(None, "entry"),
    value(None, "cell"),
    value(None, "tech"),
    value(None, "dbu"),
    value(None, "grid"),
    value(None, "name"),
    value(None, "args"),
    value(None, "kwargs"),
    value(None, "bind-netlist"),
    value(None, "mount"),
    value(None, "override"),
    value(None, "raw-override"),
    value(None, "netlist"),
    value(None, "gds-name"),
    value(None, "gds-file"),
];

type Object = Map<String, Value>;

const TOP_FIELDS: &[&str] =
    &["entry", "single_cell", "mounts", "overrides", "raw_overrides", "netlists", "gds_names", "gds_files"];
const CELL_REQUIRED: &[&str] = &["file", "cell", "tech", "dbu", "grid"];
const CELL_OPTIONAL: &[&str] = &["name", "pos_args", "args", "netlist_binding"];

pub(super) fn parse(p: &Parsed) -> Result<Value, String> {
    let spec = once(p, "spec")?
        .map(|file| {
            let bytes = fs::read(&file).map_err(|e| format!("--spec {file:?}: {e}"))?;
            source::read_json(&bytes).map_err(|e| format!("--spec {file:?}: {e}"))
        })
        .transpose()?
        .unwrap_or_else(|| json!({}));
    merge(p, spec)
}

fn merge(p: &Parsed, mut input: Value) -> Result<Value, String> {
    let spec = input.as_object_mut().ok_or("--spec must contain a JSON object")?;
    fields(spec, "--spec", &[], TOP_FIELDS)?;
    if let Some(cell) = spec.get("single_cell") {
        record(cell, "single_cell", CELL_REQUIRED, CELL_OPTIONAL)?;
    }

    if let Some(entry) = once(p, "entry")? {
        insert(spec, "entry", json!(entry), "--spec and CLI")?;
    }
    if let Some(cell) = once(p, "cell")? {
        let (file, cell) = split(&cell, ':', "--cell", "FILE:CELL")?;
        insert(spec, "single_cell", json!({"file": file, "cell": cell}), "--spec and CLI")?;
    }
    if let Some(entry) = spec.get("entry") {
        let entry = string(entry, "entry")?;
        let (file, symbol) = split(entry, ':', "entry", "FILE:FUNC")?;
        nonempty(file, "entry file")?;
        identifier(symbol, "entry function")?;
        if spec.contains_key("single_cell") {
            return Err("entry (--entry) and single_cell (--cell) are mutually exclusive".into());
        }
    }

    for (option, key) in [
        ("tech", "tech"),
        ("dbu", "dbu"),
        ("grid", "grid"),
        ("name", "name"),
        ("args", "pos_args"),
        ("kwargs", "args"),
        ("bind-netlist", "netlist_binding"),
    ] {
        if let Some(raw) = once(p, option)? {
            let cell = spec
                .get_mut("single_cell")
                .and_then(Value::as_object_mut)
                .ok_or_else(|| format!("--{option} requires --cell or single_cell in --spec"))?;
            let v = match option {
                "tech" if raw.contains(':') => {
                    let (root, file, class) = target(&raw, "--tech")?;
                    json!({"root": root, "file": file, "class": class})
                }
                "args" | "kwargs" => source::read_json(raw.as_bytes()).map_err(|e| format!("--{option}: {e}"))?,
                "bind-netlist" => {
                    let (netlist, subckt) = split(&raw, ':', "--bind-netlist", "LOGICAL:SUBCKT")?;
                    json!({"netlist": netlist, "subckt": subckt})
                }
                _ => json!(raw),
            };
            insert(cell, key, v, "single_cell")?;
        }
    }

    merge_rules(spec, p)?;
    check_rules(spec)?;
    if let Some(cell) = spec.get_mut("single_cell") {
        let binding = normalize_cell(cell)?;
        if let Some(logical) = binding {
            if spec.get("netlists").and_then(|m| m.get(&logical)).is_none() {
                return Err(format!("netlist_binding refers to undeclared logical netlist {logical:?}"));
            }
        }
    }
    Ok(input)
}

pub(super) fn once(p: &Parsed, option: &str) -> Result<Option<String>, String> {
    let mut values = p.values(option);
    if values.len() > 1 {
        return Err(format!("--{option} may only be given once"));
    }
    Ok(values.pop())
}

fn fields(map: &Object, where_: &str, required: &[&str], optional: &[&str]) -> Result<(), String> {
    for key in map.keys() {
        if !required.contains(&key.as_str()) && !optional.contains(&key.as_str()) {
            return Err(format!("{where_}: unknown field {key:?}"));
        }
    }
    for key in required {
        if !map.contains_key(*key) {
            return Err(format!("{where_}: missing field {key:?}"));
        }
    }
    Ok(())
}

fn object<'a>(v: &'a Value, where_: &str) -> Result<&'a Object, String> {
    v.as_object().ok_or_else(|| format!("{where_}: expected an object"))
}

fn record<'a>(v: &'a Value, where_: &str, required: &[&str], optional: &[&str]) -> Result<&'a Object, String> {
    let map = object(v, where_)?;
    fields(map, where_, required, optional)?;
    Ok(map)
}

fn array<'a>(v: &'a Value, where_: &str) -> Result<&'a [Value], String> {
    v.as_array().map(Vec::as_slice).ok_or_else(|| format!("{where_}: expected an array"))
}

fn string<'a>(v: &'a Value, where_: &str) -> Result<&'a str, String> {
    v.as_str().ok_or_else(|| format!("{where_}: expected a string"))
}

fn nonempty(s: &str, where_: &str) -> Result<(), String> {
    if s.is_empty() {
        return Err(format!("{where_}: expected a nonempty string"));
    }
    Ok(())
}

fn text<'a>(v: &'a Value, where_: &str) -> Result<&'a str, String> {
    let s = string(v, where_)?;
    nonempty(s, where_)?;
    Ok(s)
}

fn insert(map: &mut Object, key: &str, value: Value, where_: &str) -> Result<(), String> {
    if map.contains_key(key) {
        return Err(format!("{where_}: duplicate setting for {key:?}"));
    }
    map.insert(key.to_owned(), value);
    Ok(())
}

fn identifier(s: &str, where_: &str) -> Result<(), String> {
    // Laylark 0.2 §1.2.3, including reserved keywords and the literal names.
    const RESERVED: &[&str] = &[
        "False", "None", "True", "and", "as", "assert", "async", "await", "break", "class", "continue", "def", "del",
        "elif", "else", "except", "finally", "for", "from", "global", "if", "import", "in", "is", "lambda", "load",
        "nonlocal", "not", "or", "pass", "raise", "return", "try", "while", "with", "yield",
    ];
    let mut bytes = s.bytes();
    if !bytes.next().is_some_and(|b| b == b'_' || b.is_ascii_alphabetic())
        || !bytes.all(|b| b == b'_' || b.is_ascii_alphanumeric())
        || RESERVED.contains(&s)
    {
        return Err(format!("{where_}: {s:?} is not a Laylark identifier"));
    }
    Ok(())
}

fn split<'a>(s: &'a str, sep: char, option: &str, form: &str) -> Result<(&'a str, &'a str), String> {
    if let Some((left, right)) = s.split_once(sep) {
        if !right.contains(sep) {
            return Ok((left, right));
        }
    }
    Err(format!("{option}: expected {form} with exactly one {sep:?}; use --spec FILE.json for structured input"))
}

fn caller_key<'a>(left: &'a str, option: &str) -> Result<(Option<&'a str>, &'a str), String> {
    if !left.contains(':') {
        return Ok((None, left));
    }
    let (caller, key) = split(left, ':', option, "CALLER_ROOT:KEY")?;
    Ok((Some(caller), key))
}

fn target<'a>(s: &'a str, option: &str) -> Result<(&'a str, &'a str, &'a str), String> {
    let mut parts = s.rsplitn(3, ':');
    match (parts.next(), parts.next(), parts.next()) {
        (Some(symbol), Some(file), Some(target)) if !file.is_empty() && !target.is_empty() => {
            identifier(symbol, option)?;
            Ok((target, file, symbol))
        }
        _ => Err(format!("{option}: expected TARGET:FILE:SYMBOL; use --spec FILE.json for structured input")),
    }
}

fn merge_rules(spec: &mut Object, p: &Parsed) -> Result<(), String> {
    for (option, field) in [("mount", "mounts"), ("override", "overrides"), ("raw-override", "raw_overrides")] {
        let values = p.values(option);
        if values.is_empty() {
            continue;
        }
        let rules = spec
            .entry(field)
            .or_insert_with(|| json!([]))
            .as_array_mut()
            .ok_or_else(|| format!("{field}: expected an array"))?;
        for raw in values {
            let label = format!("--{option}");
            let (left, right) = split(&raw, '=', &label, "KEY=TARGET")?;
            let (caller, mut rule) = match option {
                "mount" => {
                    let (caller, slot) = caller_key(left, &label)?;
                    (caller, json!({"slot": slot, "target": right}))
                }
                "override" => {
                    let (caller, tech_key) = caller_key(left, &label)?;
                    let (target, file, class) = target(right, &label)?;
                    (caller, json!({"tech_key": tech_key, "target": target, "file": file, "class": class}))
                }
                _ => {
                    let parts: Vec<_> = left.split(':').collect();
                    let (caller, caller_file, from_path, from_symbol) = match parts.as_slice() {
                        [root, path, symbol] => (*root, None, *path, *symbol),
                        [root, file, path, symbol] => (*root, Some(*file), *path, *symbol),
                        _ => return Err("--raw-override: expected two or three ':' on the left; use --spec FILE.json for structured input".into()),
                    };
                    let (to_root, to_path, to_symbol) = target(right, &label)?;
                    let mut rule = json!({
                        "from_path": from_path, "from_symbol": from_symbol, "to_root": to_root,
                        "to_path": to_path, "to_symbol": to_symbol,
                    });
                    if let Some(file) = caller_file {
                        rule["caller_file"] = json!(file);
                    }
                    (Some(caller), rule)
                }
            };
            if let Some(caller) = caller {
                rule["caller_root"] = json!(caller);
            }
            rules.push(rule);
        }
    }

    for (option, field) in [("netlist", "netlists"), ("gds-file", "gds_files"), ("gds-name", "gds_names")] {
        let values = p.values(option);
        if values.is_empty() {
            continue;
        }
        let map = spec
            .entry(field)
            .or_insert_with(|| json!({}))
            .as_object_mut()
            .ok_or_else(|| format!("{field}: expected an object"))?;
        for raw in values {
            let label = format!("--{option}");
            let (left, right) = split(&raw, '=', &label, "KEY=TARGET")?;
            if option == "gds-name" {
                let (pattern, template) = split(right, ':', &label, "PATTERN:TEMPLATE")?;
                let patterns = map
                    .entry(left)
                    .or_insert_with(|| json!([]))
                    .as_array_mut()
                    .ok_or_else(|| format!("gds_names[{left:?}]: expected an array"))?;
                patterns.push(json!({"pattern": pattern, "template": template}));
            } else {
                let v =
                    if option == "netlist" && !circuit_target(right) { json!({"file": right}) } else { json!(right) };
                insert(map, left, v, field)?;
            }
        }
    }
    Ok(())
}

fn circuit_target(s: &str) -> bool {
    // Classify object targets by their TOA leaf. Resolution retains the full path as entered.
    Path::new(s)
        .file_name()
        .and_then(|leaf| leaf.to_str())
        .is_some_and(|leaf| name::prefix_of(leaf) == Some("ckt") && !name::is_reserved(leaf))
}

fn check_rules(spec: &Object) -> Result<(), String> {
    for (group, key, required) in [
        ("mounts", "slot", &["slot", "target"][..]),
        ("overrides", "tech_key", &["tech_key", "target", "file", "class"][..]),
    ] {
        let mut seen = HashSet::new();
        if let Some(rows) = spec.get(group) {
            for row in array(rows, group)? {
                let row = record(row, group, required, &["caller_root"])?;
                let caller = row.get("caller_root").map(|v| text(v, "caller_root")).transpose()?;
                let id = text(&row[key], key)?;
                text(&row["target"], "target")?;
                if key == "slot" {
                    if !id.bytes().next().is_some_and(|b| b == b'_' || b.is_ascii_alphanumeric())
                        || !id.bytes().all(|b| b == b'_' || b == b'-' || b.is_ascii_alphanumeric())
                    {
                        return Err(format!("mounts: invalid slot {id:?}"));
                    }
                } else {
                    identifier(id, key)?;
                    text(&row["file"], "file")?;
                    identifier(text(&row["class"], "class")?, "class")?;
                }
                if !seen.insert((caller, id)) {
                    return Err(format!("{group}: duplicate binding for ({caller:?}, {id:?})"));
                }
            }
        }
    }

    if let Some(rows) = spec.get("raw_overrides") {
        let mut seen = HashSet::new();
        for row in array(rows, "raw_overrides")? {
            let row = record(
                row,
                "raw_overrides",
                &["caller_root", "from_path", "from_symbol", "to_root", "to_path", "to_symbol"],
                &["caller_file"],
            )?;
            let caller = text(&row["caller_root"], "caller_root")?;
            let file = row.get("caller_file").filter(|v| !v.is_null()).map(|v| text(v, "caller_file")).transpose()?;
            let from = text(&row["from_path"], "from_path")?;
            let symbol = text(&row["from_symbol"], "from_symbol")?;
            let to = text(&row["to_symbol"], "to_symbol")?;
            for (symbol, key) in [(symbol, "from_symbol"), (to, "to_symbol")] {
                identifier(symbol, key)?;
                if symbol.starts_with('_') {
                    return Err(format!("{key}: {symbol:?} must be public"));
                }
            }
            text(&row["to_root"], "to_root")?;
            text(&row["to_path"], "to_path")?;
            let (slot, path) = if let Some(mounted) = from.strip_prefix('@') {
                let (slot, path) = mounted.split_once('/').ok_or("from_path: expected @SLOT/PATH")?;
                (Some(slot), path)
            } else {
                (None, from)
            };
            // LL 4.2.2 folds "." segments before comparing the caller file and source path.
            let canonical_file = file.map(without_dot_segments);
            let canonical_from = without_dot_segments(path);
            if !seen.insert((caller, canonical_file, slot, canonical_from, symbol)) {
                return Err(format!(
                    "raw_overrides: duplicate binding for ({caller:?}, {file:?}, {from:?}, {symbol:?})"
                ));
            }
        }
    }

    if let Some(netlists) = spec.get("netlists") {
        for (logical, entry) in object(netlists, "netlists")? {
            nonempty(logical, "logical netlist name")?;
            let key = format!("netlists[{logical:?}]");
            if let Some(target) = entry.as_str() {
                check_circuit_target(target, &key)?;
                continue;
            }
            let map = object(entry, &key)?;
            if map.contains_key("ckt") {
                fields(map, &key, &["ckt"], &["format"])?;
                check_circuit_target(text(&map["ckt"], "ckt")?, &key)?;
            } else {
                fields(map, &key, &["file"], &["format", "section"])?;
                text(&map["file"], "file")?;
                if let Some(section) = map.get("section") {
                    let s = text(section, "section")?;
                    if s.chars().any(|c| c.is_control() || c.is_whitespace() || matches!(c, '\u{feff}' | '"'))
                        || s.contains("//")
                        || s.contains("/*")
                        || s.ends_with('\\')
                    {
                        return Err(format!("{key}: invalid section"));
                    }
                }
            }
            if let Some(format) = map.get("format") {
                if !matches!(format.as_str(), Some("spice" | "cdl" | "spectre")) {
                    return Err(format!("{key}: format must be spice, cdl, or spectre"));
                }
            }
        }
    }

    if let Some(names) = spec.get("gds_names") {
        for (root, rules) in object(names, "gds_names")? {
            nonempty(root, "gds_names root")?;
            let mut seen = HashSet::new();
            let key = format!("gds_names[{root:?}]");
            for rule in array(rules, &key)? {
                let rule = record(rule, &key, &["pattern", "template"], &[])?;
                let pattern = text(&rule["pattern"], "pattern")?;
                string(&rule["template"], "template")?;
                if !seen.insert(pattern) {
                    return Err(format!("{key}: duplicate pattern {pattern:?}"));
                }
            }
        }
    }

    if let Some(files) = spec.get("gds_files") {
        let mut keys = HashSet::new();
        for (path, target) in object(files, "gds_files")? {
            if !keys.insert(path.trim_start_matches("./")) {
                return Err(format!("duplicate gds_files path {path}"));
            }
            nonempty(path, "gds_files path")?;
            text(target, "gds_files target")?;
        }
    }
    Ok(())
}

fn without_dot_segments(path: &str) -> Vec<&str> {
    path.split('/').filter(|part| *part != ".").collect()
}

fn check_circuit_target(s: &str, where_: &str) -> Result<(), String> {
    if !circuit_target(s) {
        return Err(format!("{where_}: expected a ckt object name or path, or an object with a file field"));
    }
    Ok(())
}

fn normalize_cell(v: &mut Value) -> Result<Option<String>, String> {
    let where_ = "single_cell";
    let cell = v.as_object_mut().ok_or("single_cell: expected an object")?;
    fields(cell, where_, CELL_REQUIRED, CELL_OPTIONAL)?;
    text(&cell["file"], "single_cell.file")?;
    identifier(text(&cell["cell"], "single_cell.cell")?, "single_cell.cell")?;
    if let Some(tech) = cell["tech"].as_str() {
        identifier(tech, "single_cell.tech")?;
    } else {
        let tech = record(&cell["tech"], "single_cell.tech", &["root", "file", "class"], &[])?;
        text(&tech["root"], "single_cell.tech.root")?;
        text(&tech["file"], "single_cell.tech.file")?;
        identifier(text(&tech["class"], "single_cell.tech.class")?, "single_cell.tech.class")?;
    }
    if let Some(name) = cell.get("name") {
        text(name, "single_cell.name")?;
    }
    if let Some(values) = cell.get("pos_args") {
        for (i, v) in array(values, "single_cell.pos_args")?.iter().enumerate() {
            argument(v, &format!("single_cell.pos_args[{i}]"))?;
        }
    }
    if let Some(values) = cell.get("args") {
        for (key, v) in object(values, "single_cell.args")? {
            let path = format!("single_cell.args[{key:?}]");
            identifier(key, &path)?;
            argument(v, &path)?;
        }
    }

    let (dbu, dbu_text) = positive_decimal(&cell["dbu"], "single_cell.dbu")?;
    let (grid, grid_text) = positive_decimal(&cell["grid"], "single_cell.grid")?;
    if !(&grid.num * &dbu.den).is_multiple_of(&(&grid.den * &dbu.num)) {
        return Err("single_cell.grid / single_cell.dbu must be a positive integer".into());
    }
    cell.insert("dbu".into(), dbu.delivery(dbu_text));
    cell.insert("grid".into(), grid.delivery(grid_text));

    let Some(binding) = cell.get("netlist_binding").filter(|b| !b.is_null()) else {
        return Ok(None);
    };
    let binding = record(binding, "netlist_binding", &["netlist", "subckt"], &["netmap", "devmap"])?;
    let logical = text(&binding["netlist"], "netlist_binding.netlist")?;
    text(&binding["subckt"], "netlist_binding.subckt")?;
    for key in ["netmap", "devmap"] {
        if let Some(v) = binding.get(key).filter(|v| !v.is_null()) {
            for value in object(v, key)?.values() {
                string(value, key)?;
            }
        }
    }
    Ok(Some(logical.to_owned()))
}

#[derive(Eq, PartialEq, Hash)]
struct Ratio {
    num: BigInt,
    den: BigInt,
}

impl Ratio {
    fn reduced(num: BigInt, den: BigInt) -> Self {
        let divisor = num.gcd(&den);
        Self { num: num / &divisor, den: den / divisor }
    }

    fn delivery(self, text: String) -> Value {
        json!({"num": self.num.to_string(), "den": self.den.to_string(), "text": text})
    }
}

fn positive_decimal(v: &Value, where_: &str) -> Result<(Ratio, String), String> {
    let raw = v
        .as_str()
        .or_else(|| v.as_number().map(serde_json::Number::as_str))
        .ok_or_else(|| format!("{where_}: expected a positive decimal"))?;
    let (ratio, text) = decimal(raw).map_err(|e| format!("{where_}: {e}"))?;
    if !ratio.num.is_positive() {
        return Err(format!("{where_}: expected a positive decimal"));
    }
    Ok((ratio, text))
}

fn signed_digits(s: &str) -> (&str, bool) {
    if let Some(s) = s.strip_prefix('-') {
        (s, true)
    } else {
        (s.strip_prefix('+').unwrap_or(s), false)
    }
}

fn digits(s: &str) -> bool {
    s.bytes().all(|b| b.is_ascii_digit())
}

// The language has a numeric resource limit of its own. Bound expansion from a short exponent
// here as well, before constructing powers or padding the E.1 display string.
const MAX_DECIMAL_EXPANSION: usize = 100_000;

fn decimal(raw: &str) -> Result<(Ratio, String), &'static str> {
    let (unsigned, negative) = signed_digits(raw.trim_ascii());
    let (mantissa, exponent) = match unsigned.split_once(['e', 'E']) {
        Some((m, e)) => {
            let (d, _) = signed_digits(e);
            if d.is_empty() || !digits(d) {
                return Err("invalid decimal exponent");
            }
            (m, e.parse::<i64>().map_err(|_| "decimal exponent is too large")?)
        }
        None => (unsigned, 0),
    };
    let (whole, fractional) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    if (whole.is_empty() && fractional.is_empty()) || !digits(whole) || !digits(fractional) {
        return Err("expected a decimal number");
    }
    let raw_digits = format!("{whole}{fractional}");
    let significant = raw_digits.trim_start_matches('0');
    if significant.is_empty() {
        return Ok((Ratio { num: BigInt::zero(), den: BigInt::one() }, "0".into()));
    }

    let mantissa = significant.trim_end_matches('0');
    let trailing = i64::try_from(significant.len() - mantissa.len()).map_err(|_| "decimal mantissa is too long")?;
    let fractional_len = i64::try_from(fractional.len()).map_err(|_| "decimal mantissa is too long")?;
    let scale = exponent
        .checked_sub(fractional_len)
        .and_then(|scale| scale.checked_add(trailing))
        .ok_or("decimal exponent is too large")?;
    let places = usize::try_from(scale.unsigned_abs()).map_err(|_| "decimal exponent is too large")?;
    if places > raw_digits.len().saturating_add(MAX_DECIMAL_EXPANSION) {
        return Err("decimal exponent is too large");
    }
    let power_exponent = u32::try_from(places).map_err(|_| "decimal exponent is too large")?;

    let mut text = String::new();
    if negative {
        text.push('-');
    }
    if scale >= 0 {
        text.push_str(mantissa);
        text.extend(std::iter::repeat_n('0', places));
    } else if let Some(split) = mantissa.len().checked_sub(places).filter(|n| *n > 0) {
        text.push_str(&mantissa[..split]);
        text.push('.');
        text.push_str(&mantissa[split..]);
    } else {
        text.push_str("0.");
        text.extend(std::iter::repeat_n('0', places - mantissa.len()));
        text.push_str(mantissa);
    }

    let num: BigInt = mantissa.parse().map_err(|_| "expected a decimal number")?;
    let num = if negative { -num } else { num };
    let power = BigInt::from(10).pow(power_exponent);
    let ratio = if scale >= 0 { Ratio { num: num * power, den: BigInt::one() } } else { Ratio::reduced(num, power) };
    Ok((ratio, text))
}

pub(super) fn preview_num(raw: &str) -> bool {
    !raw.starts_with(['-', '+'])
        && raw.trim() == raw
        && serde_json::from_str::<serde_json::Number>(raw).is_ok()
        && decimal(raw).is_ok_and(|(n, _)| n.num.bits().max(n.den.bits()) <= 333)
}

fn arg_num(raw: &str) -> Result<Ratio, &'static str> {
    let raw = raw.trim_ascii();
    if let Some((numerator, denominator)) = raw.split_once('/') {
        let (num, _) = signed_digits(numerator);
        if num.is_empty() || denominator.is_empty() || !digits(num) || !digits(denominator) {
            return Err("expected a decimal number or fraction with a positive denominator");
        }
        let num: BigInt = numerator.parse().map_err(|_| "invalid numerator")?;
        let den: BigInt = denominator.parse().map_err(|_| "invalid denominator")?;
        if den.is_zero() {
            return Err("fraction denominator must be positive");
        }
        Ok(Ratio::reduced(num, den))
    } else {
        decimal(raw).map(|(ratio, _)| ratio)
    }
}

#[derive(Eq, PartialEq, Hash)]
enum ArgKey {
    None,
    Bool(bool),
    String(String),
    Number(Ratio),
    Bytes(Vec<u8>),
    Tuple(Vec<ArgKey>),
}

fn argument(v: &Value, at: &str) -> Result<Option<ArgKey>, String> {
    let tagged = match v {
        Value::Null => return Ok(Some(ArgKey::None)),
        Value::Bool(v) => return Ok(Some(ArgKey::Bool(*v))),
        Value::String(v) => return Ok(Some(ArgKey::String(v.clone()))),
        Value::Number(_) => return Err(format!("{at}: bare JSON numbers are ambiguous; use a tagged int or num")),
        Value::Array(items) => {
            arg_items(items, at)?;
            return Ok(None);
        }
        Value::Object(obj) => match obj.get("kind") {
            Some(kind) => (string(kind, at)?, obj),
            None => {
                for (key, v) in obj {
                    argument(v, &format!("{at}[{key:?}]"))?;
                }
                return Ok(None);
            }
        },
    };
    let (kind, obj) = tagged;
    match kind {
        "int" => {
            fields(obj, at, &["kind", "value"], &[])?;
            let v = obj["value"]
                .as_number()
                .map(serde_json::Number::as_str)
                .filter(|n| digits(n.strip_prefix('-').unwrap_or(n)))
                .ok_or_else(|| format!("{at}: int.value must be a JSON integer"))?;
            let num = v.parse().map_err(|_| format!("{at}: invalid integer"))?;
            Ok(Some(ArgKey::Number(Ratio { num, den: BigInt::one() })))
        }
        "num" => {
            fields(obj, at, &["kind", "value"], &[])?;
            let raw = string(&obj["value"], at)?;
            let ratio = arg_num(raw).map_err(|e| format!("{at}: {e}"))?;
            Ok(Some(ArgKey::Number(ratio)))
        }
        "bytes" => {
            fields(obj, at, &["kind", "base64"], &[])?;
            let raw = string(&obj["base64"], at)?;
            let decoded = STANDARD.decode(raw).map_err(|e| format!("{at}: invalid base64: {e}"))?;
            Ok(Some(ArgKey::Bytes(decoded)))
        }
        "tuple" | "set" => {
            fields(obj, at, &["kind", "items"], &[])?;
            let items = arg_items(array(&obj["items"], at)?, &format!("{at}.items"))?;
            if kind == "tuple" {
                Ok(items.into_iter().collect::<Option<_>>().map(ArgKey::Tuple))
            } else {
                let mut seen = HashSet::new();
                for (i, key) in items.into_iter().enumerate() {
                    let key = key.ok_or_else(|| format!("{at}.items[{i}]: set element is not hashable"))?;
                    if !seen.insert(key) {
                        return Err(format!("{at}.items[{i}]: duplicate set element"));
                    }
                }
                Ok(None)
            }
        }
        "dict" => {
            fields(obj, at, &["kind", "entries"], &[])?;
            let mut seen = HashSet::new();
            for (i, entry) in array(&obj["entries"], at)?.iter().enumerate() {
                let path = format!("{at}.entries[{i}]");
                let [key, val] = array(entry, &path)? else {
                    return Err(format!("{path}: expected a [key, value] pair"));
                };
                let key =
                    argument(key, &format!("{path}[0]"))?.ok_or_else(|| format!("{path}: dict key is not hashable"))?;
                if !seen.insert(key) {
                    return Err(format!("{path}: duplicate dict key"));
                }
                argument(val, &format!("{path}[1]"))?;
            }
            Ok(None)
        }
        "function" | "builtin_function_or_method" => {
            Err(format!("{at}: Laylark forbids function values in @cell arguments (E5-1)"))
        }
        "class" | "type" | "layer" | "netlist_view" => {
            Err(format!("{at}: TOA 0.3 does not yet encode {kind} arguments"))
        }
        _ => Err(format!("{at}: unknown argument kind {kind:?}")),
    }
}

fn arg_items(items: &[Value], at: &str) -> Result<Vec<Option<ArgKey>>, String> {
    items.iter().enumerate().map(|(i, v)| argument(v, &format!("{at}[{i}]"))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const CKT: &str = "ckt_bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

    fn cli(args: &[&str]) -> Parsed {
        crate::args::parse("toa lay assemble", &args.iter().map(ToString::to_string).collect::<Vec<_>>(), OPTIONS)
            .unwrap()
    }

    fn cli_only(args: &[&str]) -> Result<Value, String> {
        parse(&cli(args))
    }

    #[test]
    fn cli_delimiters_and_windows_targets() {
        let result = cli_only(&[
            "--entry",
            "main.lyk:main",
            "--mount",
            r"util=C:\local\util",
            "--override",
            r"dep:Tech=C:\pdk\process:tech.lyk:Process",
            "--raw-override",
            r"dep:./iface.lyk:Std=C:\pdk\process:tech.lyk:Process",
            "--raw-override",
            "dep:keep.lyk:./iface.lyk:Std=dep:iface.lyk:Std",
            "--netlist",
            "sch=external/top.sp",
            "--netlist",
            "draft=./objects/ckt_draft-test",
            "--gds-file",
            r"macro.gds=C:\gds\macro.gds",
            "--gds-name",
            "dep=A*:Imported*",
        ])
        .unwrap();

        assert_eq!(
            result,
            json!({
                "entry": "main.lyk:main",
                "mounts": [{"slot": "util", "target": r"C:\local\util"}],
                "overrides": [{"caller_root": "dep", "tech_key": "Tech", "target": r"C:\pdk\process",
                    "file": "tech.lyk", "class": "Process"}],
                "raw_overrides": [
                    {"caller_root": "dep", "from_path": "./iface.lyk", "from_symbol": "Std",
                     "to_root": r"C:\pdk\process", "to_path": "tech.lyk", "to_symbol": "Process"},
                    {"caller_root": "dep", "caller_file": "keep.lyk", "from_path": "./iface.lyk", "from_symbol": "Std",
                     "to_root": "dep", "to_path": "iface.lyk", "to_symbol": "Std"}
                ],
                "netlists": {"sch": {"file": "external/top.sp"}, "draft": "./objects/ckt_draft-test"},
                "gds_files": {"macro.gds": r"C:\gds\macro.gds"},
                "gds_names": {"dep": [{"pattern": "A*", "template": "Imported*"}]},
            })
        );
    }

    #[test]
    fn ambiguous_shorthand_points_to_spec() {
        for (option, raw) in [
            ("--mount", "util"),
            ("--mount", "util=dir=2"),
            ("--override", "Tech=root:tech.lyk:Tech=A"),
            ("--override", "Tech=tech.lyk:Tech"),
            ("--raw-override", "r:Std=t:tech.lyk:Impl"),
            ("--raw-override", "r:dir:keep.lyk:./iface.lyk:Std=t:tech.lyk:Impl"),
            ("--netlist", "sch=v2=top.sp"),
            ("--gds-file", "a.gds=/dir=a/top.gds"),
            ("--gds-name", "r=A:B:Name"),
            ("--gds-name", "r=A"),
            ("--bind-netlist", "sch:top:variant"),
            ("--entry", "main.lyk:main:extra"),
            ("--cell", "main.lyk:Cell:extra"),
        ] {
            let p = if option == "--bind-netlist" {
                cli(&["--cell", "main.lyk:Cell", option, raw])
            } else {
                cli(&[option, raw])
            };
            assert!(parse(&p).unwrap_err().contains("--spec FILE.json"), "{option} {raw}");
        }
    }

    #[test]
    fn structured_delimiters_branches_and_pattern_order_survive_merge() {
        let base = json!({
            "entry": "main.lyk:main",
            "raw_overrides": [
                {"caller_root":"r", "caller_file":"keep:orig.lyk", "from_path":"./if:ace.lyk", "from_symbol":"I",
                 "to_root":"r", "to_path":"if:ace.lyk", "to_symbol":"I"}
            ],
            "netlists": {
                "sch=v2": {"ckt": CKT, "format": "spectre"},
                "plain": CKT,
                "external": {"file": "local=a.sp", "format": "spice", "section": "tt"}
            },
            "gds_names": {"r": [{"pattern":"A:B", "template":"A_B"}, {"pattern":"A*", "template":"First*"}]},
            "gds_files": {"layout/m.gds":"C:/path=a/m.gds"},
        });
        let result = merge(
            &cli(&["--mount", "ext=dir", "--netlist", "other=top.sp", "--gds-name", "r=*B:Later*"]),
            base.clone(),
        )
        .unwrap();
        for key in ["entry", "raw_overrides", "gds_files"] {
            assert_eq!(result[key], base[key]);
        }
        for key in ["sch=v2", "plain", "external"] {
            assert_eq!(result["netlists"][key], base["netlists"][key]);
        }
        assert_eq!(result["netlists"]["other"], json!({"file": "top.sp"}));
        assert_eq!(result["gds_names"]["r"].as_array().unwrap()[..2], *base["gds_names"]["r"].as_array().unwrap());
        assert_eq!(result["gds_names"]["r"][2], json!({"pattern": "*B", "template": "Later*"}));
    }

    #[test]
    fn duplicate_and_conflicting_bindings_are_rejected() {
        let cases: &[(&[&str], Value)] = &[
            (&["--entry", "new.lyk:run"], json!({"entry":"main.lyk:run"})),
            (&["--cell", "a.lyk:C"], json!({"entry":"main.lyk:run"})),
            (&["--netlist", "v=two.sp"], json!({"netlists":{"v":{"file":"one.sp"}}})),
            (&["--gds-file", "a.gds=again.gds"], json!({"gds_files":{"a.gds":"first.gds"}})),
            (&["--gds-name", "r=A*:Again*"], json!({"gds_names":{"r":[{"pattern":"A*","template":"First*"}]}})),
            (&["--mount", "util=dir"], json!({"mounts":[{"slot":"util","target":"dir"}]})),
            (
                &["--override", "r:Tech=p:new.lyk:New"],
                json!({"overrides":[
                    {"caller_root":"r","tech_key":"Tech","target":"q","file":"q.lyk","class":"Q"}
                ]}),
            ),
            (
                &["--raw-override", "r:a.lyk:./dir/i.lyk:I=t:impl.lyk:Impl"],
                json!({"raw_overrides":[
                    {"caller_root":"r", "caller_file":"./a.lyk", "from_path":"dir/./i.lyk", "from_symbol":"I",
                     "to_root":"r", "to_path":"dir/i.lyk", "to_symbol":"I"}
                ]}),
            ),
            (&["--mount", "r:s=first", "--mount", "r:s=second"], json!({})),
            (&["--netlist", "s=first.sp", "--netlist", "s=second.sp"], json!({})),
        ];
        for (args, base) in cases {
            let err = merge(&cli(args), base.clone()).unwrap_err();
            assert!(err.contains("duplicate") || err.contains("mutually exclusive"), "{err}");
        }
    }

    #[test]
    fn strict_shapes_and_members() {
        let duplicated = br#"{"netlists":{"sch":{"file":"a.sp","\u0066ile":"b.sp"}}}"#;
        assert!(source::read_json(duplicated).unwrap_err().to_string().contains("duplicate JSON member"));
        for input in [
            json!([{"entry":"main.lyk:run"}]),
            json!({"out":"path"}),
            json!({"entry":null}),
            json!({"single_cell":{"file":"a.lyk","cell":"C"}}),
            json!({"mounts":[{"slot":"s","target":"d","extra":0}]}),
            json!({"overrides":[{"tech_key":"I","target":"r","file":"i.lyk","class":"class"}]}),
            json!({"netlists":{"sch":"raw.sp"}}),
            json!({"netlists":{"sch":{"ckt":CKT,"file":"raw.sp"}}}),
            json!({"netlists":{"sch":{"ckt":CKT,"section":"tt"}}}),
            json!({"netlists":{"sch":{"file":"raw.sp","format":"unknown"}}}),
            json!({"netlists":{"sch":{"file":"raw.sp","section":null}}}),
            json!({"gds_names":{"r":[{"pattern":"","template":"X"}]}}),
            json!({"gds_names":{"r":[{"pattern":"A","template":true}]}}),
        ] {
            assert!(merge(&cli(&[]), input.clone()).is_err(), "{input}");
        }
    }

    #[test]
    fn single_cell_exact_units_and_typed_arguments() {
        let result = cli_only(&[
            "--cell",
            "_check.lyk:Test",
            "--tech",
            r"C:\pdk\kit:tech.lyk:_Impl",
            "--dbu",
            "+.0010",
            "--grid",
            "50e-4",
            "--args",
            r#"[null,true,"text",{"kind":"int","value":9007199254740993123456789}]"#,
            "--kwargs",
            r#"{"kind":{"kind":"num","value":"-1/3"},"items":{"kind":"tuple","items":[
                {"kind":"set","items":[{"kind":"bytes","base64":"AP8="},null]},
                {"kind":"dict","entries":[[{"kind":"tuple","items":["a",false]}, {"plain":[]}]]}
            ]}}"#,
            "--netlist",
            "sch=external.cdl",
            "--bind-netlist",
            "sch:multiple",
        ])
        .unwrap();
        let cell = &result["single_cell"];
        assert_eq!(cell["tech"], json!({"root":r"C:\pdk\kit","file":"tech.lyk","class":"_Impl"}));
        assert_eq!(cell["dbu"], json!({"num":"1","den":"1000","text":"0.001"}));
        assert_eq!(cell["grid"], json!({"num":"1","den":"200","text":"0.005"}));
        assert_eq!(cell["pos_args"][3]["value"].as_number().unwrap().as_str(), "9007199254740993123456789");
        assert_eq!(cell["args"]["kind"], json!({"kind":"num","value":"-1/3"}));
        assert_eq!(cell["args"]["items"]["items"][0]["items"][0]["base64"], "AP8=");
        assert_eq!(cell["netlist_binding"], json!({"netlist":"sch","subckt":"multiple"}));
        assert!(cell.get("name").is_none());
        assert!(result.get("entry").is_none());
    }

    #[test]
    fn single_cell_spec_units_and_binding_are_validated_after_merge() {
        let base = source::read_json(
            br#"{
            "single_cell": {
                "file":"a.lyk","cell":"C","tech":"Tech",
                "dbu":0.10000000000000001,"grid":0.20000000000000002,
                "netlist_binding":{"netlist":"sch","subckt":"top","netmap":{"a":"b"}}
            }
        }"#,
        )
        .unwrap();
        let err = merge(&cli(&[]), base.clone()).unwrap_err();
        assert!(err.contains("undeclared logical netlist"));
        let v = merge(&cli(&["--netlist", "sch=top.sp", "--name", "Macro"]), base.clone()).unwrap();
        assert_eq!(
            v["single_cell"]["dbu"],
            json!({"num":"10000000000000001","den":"100000000000000000","text":"0.10000000000000001"})
        );
        assert_eq!(v["single_cell"]["name"], "Macro");
        assert_eq!(v["single_cell"]["netlist_binding"]["netmap"]["a"], "b");

        let mut bad = base;
        bad["single_cell"]["grid"] = json!("0.2");
        assert!(merge(&cli(&["--netlist", "sch=top.sp"]), bad).unwrap_err().contains("positive integer"));
        assert!(cli_only(&["--tech", "Tech"]).unwrap_err().contains("requires --cell"));
        assert!(cli_only(&["--cell", "a.lyk:C", "--tech", "T", "--dbu", "0", "--grid", "1"])
            .unwrap_err()
            .contains("positive decimal"));
    }

    #[test]
    fn invalid_external_arguments_have_specific_diagnostics() {
        for (args, reason) in [
            ("[1]", "bare JSON numbers"),
            (r#"[{"kind":"int","value":1e0}]"#, "JSON integer"),
            (r#"[{"kind":"num","value":"1/0"}]"#, "denominator"),
            (r#"[{"kind":"bytes","base64":"?"}]"#, "base64"),
            (r#"[{"kind":"function"}]"#, "Laylark forbids"),
            (r#"[{"kind":"class"}]"#, "TOA 0.3 does not yet encode"),
            (r#"[{"kind":"layer"}]"#, "TOA 0.3 does not yet encode"),
            (r#"[{"kind":"netlist_view"}]"#, "TOA 0.3 does not yet encode"),
            (r#"[{"kind":"set","items":[{"kind":"tuple","items":[[]]}]}]"#, "not hashable"),
            (r#"[{"kind":"dict","entries":[[{},null]]}]"#, "not hashable"),
            (r#"[{"kind":"dict","entries":[["x",null],["x",true]]}]"#, "duplicate dict key"),
            (
                r#"[{"kind":"set","items":[{"kind":"int","value":1},{"kind":"num","value":"9/9"}]}]"#,
                "duplicate set element",
            ),
            (r#"[{"kind":"num","value":"1","value":"2"}]"#, "duplicate JSON member"),
        ] {
            let err =
                cli_only(&["--cell", "a.lyk:C", "--tech", "T", "--dbu", "0.001", "--grid", "0.005", "--args", args])
                    .unwrap_err();
            assert!(err.contains(reason), "{err}");
        }
    }
}
