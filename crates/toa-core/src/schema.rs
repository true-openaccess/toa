//! Field definitions (chapter 9): the JSON Schema of a type file, and the marks in it that give the
//! places naming objects and the values to list before publishing.
//!
//! This is a small evaluator of JSON Schema 2020-12, enough for the field definitions of the
//! standard types and for those of other types that keep to the same keywords. A field definition
//! with a keyword it does not know is refused as a whole ([`Schema::parse`]): checking by part of a
//! definition would look like checking by all of it. Validators that do not know the marks
//! (`toaName`, `toaDependency`, `toaPrefix`, `toaSealedManifest`, `toaDisclose`) ignore them; here
//! they are read.
//!
//! **Which values are places (chapter 9).** The type file is evaluated against the definition. A
//! string value is a place that names an object when a schema with `toaName` applies to it in this
//! evaluation and the value passes that schema; when that schema is in `propertyNames`, the key
//! is the place. Every branch of `anyOf`, `oneOf` and `allOf` applies; of `if`, `then` applies when
//! `if` passes and `else` when it does not; nothing under `not` applies. Whether the whole file
//! passes does not matter. When more than one marked schema applies to one value and it passes them
//! all, their marks must agree; when they do not, the value is a conflict, and the definition is at
//! fault.

mod number;
mod pattern;

use number::Number;
pub(crate) use pattern::{field_pattern, FieldPattern};
use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value as J;

use crate::manifest::{same_json, Key, Node, Span, Style, Value};

/// How deep schemas may nest, and how deep `$ref` may lead, before the definition is refused.
const MAX_DEPTH: usize = 64;

/// `"toaName"`: what is named at a place.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum NameMark {
    /// `"object"`: a draft name may be written here, and sealing replaces it.
    Object,
    /// `"sealed"`: an object must be named here when sealing; a draft name stops it.
    Sealed,
}

impl NameMark {
    pub fn as_str(self) -> &'static str {
        match self {
            NameMark::Object => "object",
            NameMark::Sealed => "sealed",
        }
    }
}

/// The marks of one schema that has `toaName`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Mark {
    pub name: NameMark,
    /// `"toaDependency": true`: the object must also be in `dependencies.toa`.
    pub dependency: bool,
    /// `"toaPrefix"`: the prefixes allowed; `None` for any.
    pub prefix: Option<BTreeSet<String>>,
}

/// Whether a place is a value or the key of a mapping entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum At {
    Value,
    Key,
}

impl At {
    pub fn as_str(self) -> &'static str {
        match self {
            At::Value => "value",
            At::Key => "key",
        }
    }
}

/// A place of a type file that names an object.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    /// JSON Pointer to the value, or to the entry whose key is the place.
    pub pointer: String,
    pub at: At,
    pub mark: Mark,
    /// The name written there.
    pub text: String,
    /// Where it is written: the scalar or the key as written, quotes included.
    pub span: Span,
}

/// What the marks of a definition find in a type file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Marks {
    /// In the order of `pointer`.
    pub places: Vec<Place>,
    /// Values and keys on which marks conflict: no places, and the definition is at fault.
    pub conflicts: Vec<(String, At)>,
    /// JSON Pointers to the values marked `toaDisclose`, in order.
    pub disclose: Vec<String>,
}

/// One problem with a type file against its definition.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Invalid {
    pub pointer: String,
    pub message: String,
    /// A field the definition does not know (`additionalProperties: false`): one a later version
    /// may add. A reader lets it pass (3.2.4, 6.4 item 4); sealing does not.
    pub unknown: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ty {
    Null,
    Boolean,
    Integer,
    Number,
    String,
    Array,
    Object,
}

impl Ty {
    fn parse(s: &str) -> Option<Ty> {
        Some(match s {
            "null" => Ty::Null,
            "boolean" => Ty::Boolean,
            "integer" => Ty::Integer,
            "number" => Ty::Number,
            "string" => Ty::String,
            "array" => Ty::Array,
            "object" => Ty::Object,
            _ => return None,
        })
    }

    fn name(self) -> &'static str {
        match self {
            Ty::Null => "null",
            Ty::Boolean => "a boolean",
            Ty::Integer => "an integer",
            Ty::Number => "a number",
            Ty::String => "a string",
            Ty::Array => "a list",
            Ty::Object => "a mapping",
        }
    }

    fn accepts(self, v: &Value) -> bool {
        match (self, v) {
            (Ty::Null, Value::Null) | (Ty::Boolean, Value::Bool(_)) | (Ty::String, Value::Str(_)) => true,
            (Ty::Array, Value::Seq(_)) | (Ty::Object, Value::Map(_)) => true,
            (Ty::Number, Value::Int(_)) | (Ty::Integer, Value::Int(_)) => true,
            // chapter 9: a number is finite only; an integer is one 3.2.3 reads as an integer, so
            // `1.0` is not one, though JSON Schema counts it as one
            (Ty::Number, Value::Float(f)) => f.is_finite(),
            _ => false,
        }
    }
}

#[derive(Debug, Default)]
struct Obj {
    types: Option<Vec<Ty>>,
    enumeration: Option<Vec<J>>,
    constant: Option<J>,
    properties: Vec<(String, S)>,
    pattern_properties: Vec<(FieldPattern, S)>,
    additional: Option<S>,
    required: Vec<String>,
    property_names: Option<S>,
    min_properties: Option<u64>,
    max_properties: Option<u64>,
    dependent_required: Vec<(String, Vec<String>)>,
    prefix_items: Vec<S>,
    items: Option<S>,
    contains: Option<S>,
    min_items: Option<u64>,
    max_items: Option<u64>,
    unique_items: bool,
    min_length: Option<u64>,
    max_length: Option<u64>,
    pattern: Option<(String, FieldPattern)>,
    minimum: Option<Number>,
    maximum: Option<Number>,
    exclusive_minimum: Option<Number>,
    exclusive_maximum: Option<Number>,
    multiple_of: Option<Number>,
    all_of: Vec<S>,
    any_of: Vec<S>,
    one_of: Vec<S>,
    not: Option<S>,
    if_then_else: Option<(S, Option<S>, Option<S>)>,
    reference: Option<String>,
    mark: Option<Mark>,
    disclose: bool,
}

#[derive(Debug)]
enum S {
    Bool(bool),
    Obj(Box<Obj>),
}

/// A field definition, read.
#[derive(Debug)]
pub struct Schema {
    root: S,
    defs: BTreeMap<String, S>,
    /// `"toaSealedManifest": true` at the root.
    pub sealed_manifest: bool,
}

/// Keywords that only describe, and change nothing in evaluating.
const IGNORED: &[&str] = &[
    "$schema",
    "$id",
    "$comment",
    "title",
    "description",
    "default",
    "examples",
    "deprecated",
    "readOnly",
    "writeOnly",
    "format",
    "contentMediaType",
    "contentEncoding",
];

/// A bound on a length or a number of items or entries, kept as written: never narrowed to
/// `usize`, so that a target of 32 bits judges as one of 64 does (code review E5).
fn count(v: &J, k: &str) -> Result<u64, String> {
    v.as_u64().ok_or_else(|| format!("{k} is not a count"))
}

/// A length or a number of items, to compare with a bound: `usize` is never wider than 64 bits.
fn size(n: usize) -> u64 {
    u64::try_from(n).unwrap_or(u64::MAX)
}

fn num(v: &J, k: &str) -> Result<Number, String> {
    Number::from_json(v).ok_or_else(|| format!("{k} is not a number"))
}

fn regex(v: &J, k: &str) -> Result<(String, FieldPattern), String> {
    let s = v.as_str().ok_or_else(|| format!("{k} is not a string"))?;
    field_pattern(s).map(|r| (s.to_owned(), r)).map_err(|e| format!("{k} {s:?} cannot be read: {e}"))
}

fn list(v: &J, k: &str, depth: usize, at: &str) -> Result<Vec<S>, String> {
    let a = v.as_array().filter(|a| !a.is_empty()).ok_or_else(|| format!("{k} is not a list of schemas"))?;
    a.iter().enumerate().map(|(i, s)| compile(s, depth + 1, &format!("{at}/{k}/{i}"))).collect()
}

fn compile(v: &J, depth: usize, at: &str) -> Result<S, String> {
    if depth > MAX_DEPTH {
        return Err(format!("{at}: nested too deep"));
    }
    let m = match v {
        J::Bool(b) => return Ok(S::Bool(*b)),
        J::Object(m) => m,
        _ => return Err(format!("{at}: a schema is a mapping or a boolean")),
    };
    let mut o = Obj::default();
    let sub = |k: &str, s: &J| compile(s, depth + 1, &format!("{at}/{k}"));
    let mut toa_name = None;
    let mut toa_dependency = None;
    let mut toa_prefix = None;
    let mut if_ = None;
    let mut then_ = None;
    let mut else_ = None;
    for (k, val) in m {
        let e = |m: String| format!("{at}: {m}");
        match k.as_str() {
            k if IGNORED.contains(&k) => {}
            "$defs" if depth == 0 => {} // compiled at the root in Schema::parse
            "$defs" => {
                let defs = val.as_object().ok_or_else(|| e("$defs is not a mapping".into()))?;
                for (n, s) in defs {
                    compile(s, depth + 1, &format!("{at}/$defs/{}", token(n)))?;
                }
            }
            "type" => {
                let names: Vec<&J> = match val {
                    J::Array(a) => a.iter().collect(),
                    one => vec![one],
                };
                let mut t = Vec::new();
                for n in names {
                    t.push(n.as_str().and_then(Ty::parse).ok_or_else(|| e(format!("unknown type {n}")))?);
                }
                o.types = Some(t);
            }
            "enum" => o.enumeration = Some(val.as_array().ok_or_else(|| e("enum is not a list".into()))?.clone()),
            "const" => o.constant = Some(val.clone()),
            "properties" => {
                let ps = val.as_object().ok_or_else(|| e("properties is not a mapping".into()))?;
                for (n, s) in ps {
                    o.properties.push((n.clone(), sub(&format!("properties/{n}"), s)?));
                }
            }
            "patternProperties" => {
                let ps = val.as_object().ok_or_else(|| e("patternProperties is not a mapping".into()))?;
                for (n, s) in ps {
                    let r = field_pattern(n).map_err(|x| e(format!("patternProperties {n:?}: {x}")))?;
                    o.pattern_properties.push((r, sub(&format!("patternProperties/{n}"), s)?));
                }
            }
            "additionalProperties" => o.additional = Some(sub(k, val)?),
            "required" => {
                let a = val.as_array().ok_or_else(|| e("required is not a list".into()))?;
                for n in a {
                    o.required.push(n.as_str().ok_or_else(|| e("required holds a non-string".into()))?.to_string());
                }
            }
            "propertyNames" => o.property_names = Some(sub(k, val)?),
            "minProperties" => o.min_properties = Some(count(val, k).map_err(e)?),
            "maxProperties" => o.max_properties = Some(count(val, k).map_err(e)?),
            "dependentRequired" => {
                let ps = val.as_object().ok_or_else(|| e("dependentRequired is not a mapping".into()))?;
                for (n, a) in ps {
                    let names = a
                        .as_array()
                        .and_then(|a| a.iter().map(|x| x.as_str().map(String::from)).collect::<Option<Vec<_>>>())
                        .ok_or_else(|| e(format!("dependentRequired {n} is not a list of names")))?;
                    o.dependent_required.push((n.clone(), names));
                }
            }
            "prefixItems" => o.prefix_items = list(val, k, depth, at)?,
            "items" => o.items = Some(sub(k, val)?),
            "contains" => o.contains = Some(sub(k, val)?),
            "minItems" => o.min_items = Some(count(val, k).map_err(e)?),
            "maxItems" => o.max_items = Some(count(val, k).map_err(e)?),
            "uniqueItems" => o.unique_items = val.as_bool().ok_or_else(|| e("uniqueItems is not a boolean".into()))?,
            "minLength" => o.min_length = Some(count(val, k).map_err(e)?),
            "maxLength" => o.max_length = Some(count(val, k).map_err(e)?),
            "pattern" => o.pattern = Some(regex(val, k).map_err(e)?),
            "minimum" => o.minimum = Some(num(val, k).map_err(e)?),
            "maximum" => o.maximum = Some(num(val, k).map_err(e)?),
            "exclusiveMinimum" => o.exclusive_minimum = Some(num(val, k).map_err(e)?),
            "exclusiveMaximum" => o.exclusive_maximum = Some(num(val, k).map_err(e)?),
            "multipleOf" => o.multiple_of = Some(num(val, k).map_err(e)?).filter(Number::positive),
            "allOf" => o.all_of = list(val, k, depth, at)?,
            "anyOf" => o.any_of = list(val, k, depth, at)?,
            "oneOf" => o.one_of = list(val, k, depth, at)?,
            "not" => o.not = Some(sub(k, val)?),
            "if" => if_ = Some(sub(k, val)?),
            "then" => then_ = Some(sub(k, val)?),
            "else" => else_ = Some(sub(k, val)?),
            "$ref" => {
                let r = val.as_str().ok_or_else(|| e("$ref is not a string".into()))?;
                if r != "#" && !r.starts_with("#/$defs/") {
                    return Err(e(format!("$ref {r:?}: only \"#\" and \"#/$defs/…\" are read")));
                }
                o.reference = Some(r.to_string());
            }
            "toaName" => {
                toa_name = Some(match val.as_str() {
                    Some("object") => NameMark::Object,
                    Some("sealed") => NameMark::Sealed,
                    _ => return Err(e(format!("toaName is \"object\" or \"sealed\", not {val}"))),
                })
            }
            "toaDependency" => {
                toa_dependency = Some(val.as_bool().ok_or_else(|| e("toaDependency is not a boolean".into()))?)
            }
            "toaPrefix" => {
                let ps: Option<BTreeSet<String>> = match val {
                    J::String(s) => Some([s.clone()].into()),
                    J::Array(a) if !a.is_empty() => a.iter().map(|x| x.as_str().map(String::from)).collect(),
                    _ => None,
                };
                let ps = ps.ok_or_else(|| e("toaPrefix is a prefix or a list of prefixes".into()))?;
                if let Some(bad) = ps.iter().find(|p| !crate::name::is_prefix(p)) {
                    return Err(e(format!("toaPrefix {bad:?} is not a prefix (2.1)")));
                }
                toa_prefix = Some(ps);
            }
            "toaDisclose" => o.disclose = val.as_bool().ok_or_else(|| e("toaDisclose is not a boolean".into()))?,
            "toaSealedManifest" => {
                if depth != 0 {
                    return Err(e("toaSealedManifest is only written at the root".into()));
                }
                val.as_bool().ok_or_else(|| e("toaSealedManifest is not a boolean".into()))?;
            }
            other => return Err(e(format!("the keyword {other:?} is not one this tool reads"))),
        }
    }
    if let Some(i) = if_ {
        o.if_then_else = Some((i, then_, else_));
    }
    match toa_name {
        Some(name) => o.mark = Some(Mark { name, dependency: toa_dependency.unwrap_or(false), prefix: toa_prefix }),
        None if toa_dependency.is_some() || toa_prefix.is_some() => {
            return Err(format!("{at}: toaDependency and toaPrefix are written with toaName"));
        }
        None => {}
    }
    Ok(S::Obj(Box::new(o)))
}

/// A JSON Pointer token (RFC 6901).
fn token(s: &str) -> String {
    s.replace('~', "~0").replace('/', "~1")
}

fn key_node(k: &Key) -> Node {
    Node { value: Value::Str(k.text.clone()), span: k.span, style: Style::Plain }
}

struct Eval<'a> {
    /// Reading a sealed object: fields the definition does not know pass (3.2.4).
    reading: bool,
    schema: &'a Schema,
}

impl Eval<'_> {
    fn resolve(&self, r: &str) -> Option<&S> {
        if r == "#" {
            Some(&self.schema.root)
        } else {
            self.schema.defs.get(r)
        }
    }

    fn valid(&self, s: &S, n: &Node, depth: usize) -> bool {
        let mut out = Vec::new();
        self.check(s, n, "", depth, &mut out, true);
        out.is_empty()
    }

    /// Validate `n` against `s`, adding what fails to `out`. With `first`, stop at the first
    /// failure (only whether it passes is wanted).
    fn check(&self, s: &S, n: &Node, ptr: &str, depth: usize, out: &mut Vec<Invalid>, first: bool) {
        let bad = |out: &mut Vec<Invalid>, m: String| {
            out.push(Invalid { pointer: ptr.to_string(), message: m, unknown: false })
        };
        let o = match s {
            S::Bool(true) => return,
            S::Bool(false) => return bad(out, "is not allowed here".into()),
            S::Obj(o) => o,
        };
        if depth > MAX_DEPTH {
            return bad(out, "the field definition leads too deep".into());
        }
        macro_rules! stop {
            () => {
                if first && !out.is_empty() {
                    return;
                }
            };
        }
        if let Some(r) = &o.reference {
            match self.resolve(r) {
                Some(t) => self.check(t, n, ptr, depth + 1, out, first),
                None => bad(out, format!("the field definition has no {r}")),
            }
            stop!();
        }
        if let Some(ts) = &o.types {
            if !ts.iter().any(|t| t.accepts(&n.value)) {
                let names: Vec<&str> = ts.iter().map(|t| t.name()).collect();
                return bad(out, format!("must be {}", names.join(" or ")));
            }
        }
        if let Some(c) = &o.constant {
            if !number::equals(c, n) {
                bad(out, format!("must be {c}"));
            }
        }
        if let Some(e) = &o.enumeration {
            if !e.iter().any(|x| number::equals(x, n)) {
                let all: Vec<String> = e.iter().map(J::to_string).collect();
                bad(out, format!("must be one of {}", all.join(", ")));
            }
        }
        stop!();
        match &n.value {
            Value::Str(st) => {
                let len = st.chars().count();
                if o.min_length.is_some_and(|m| size(len) < m) {
                    bad(out, if o.min_length == Some(1) { "must not be empty".into() } else { "is too short".into() });
                }
                if o.max_length.is_some_and(|m| size(len) > m) {
                    bad(out, "is too long".into());
                }
                if let Some((source, pattern)) = &o.pattern {
                    if !pattern.is_match(st) {
                        bad(out, format!("'{st}' does not have the form {source}"));
                    }
                }
            }
            Value::Int(_) | Value::Float(_) => {
                let number = Number::from_yaml(&n.value);
                for (bound, op, explanation) in [
                    (&o.minimum, std::cmp::Ordering::is_ge as fn(_) -> _, "at least"),
                    (&o.maximum, std::cmp::Ordering::is_le, "at most"),
                    (&o.exclusive_minimum, std::cmp::Ordering::is_gt, "more than"),
                    (&o.exclusive_maximum, std::cmp::Ordering::is_lt, "less than"),
                ] {
                    if let Some(bound) = bound {
                        if !number.as_ref().is_some_and(|x| op(x.compare(bound))) {
                            bad(out, format!("must be {explanation} {bound}"));
                        }
                    }
                }
                if let Some(m) = &o.multiple_of {
                    if !number.is_some_and(|x| x.is_multiple_of(m)) {
                        bad(out, format!("must be a multiple of {m}"));
                    }
                }
            }
            Value::Map(entries) => {
                for r in &o.required {
                    if !entries.iter().any(|(k, _)| &k.text == r) {
                        bad(out, format!("must have '{r}'"));
                    }
                }
                if o.min_properties.is_some_and(|m| size(entries.len()) < m) {
                    bad(out, "has too few entries".into());
                }
                if o.max_properties.is_some_and(|m| size(entries.len()) > m) {
                    bad(out, "has too many entries".into());
                }
                for (k, names) in &o.dependent_required {
                    if entries.iter().any(|(e, _)| &e.text == k) {
                        for r in names {
                            if !entries.iter().any(|(e, _)| &e.text == r) {
                                bad(out, format!("with '{k}', must have '{r}'"));
                            }
                        }
                    }
                }
                stop!();
                for (k, v) in entries {
                    let p = format!("{ptr}/{}", token(&k.text));
                    if let Some(pn) = &o.property_names {
                        let mut sub = Vec::new();
                        self.check(pn, &key_node(k), &p, depth + 1, &mut sub, first);
                        for i in sub {
                            out.push(Invalid {
                                pointer: p.clone(),
                                message: format!("the key {}", i.message),
                                unknown: false,
                            });
                        }
                    }
                    let mut matched = false;
                    if let Some((_, s)) = o.properties.iter().find(|(name, _)| name == &k.text) {
                        matched = true;
                        self.check(s, v, &p, depth + 1, out, first);
                    }
                    for (r, s) in &o.pattern_properties {
                        if r.is_match(&k.text) {
                            matched = true;
                            self.check(s, v, &p, depth + 1, out, first);
                        }
                    }
                    if !matched {
                        match &o.additional {
                            // when reading, a field it does not know passes, in a branch too
                            Some(S::Bool(false)) if self.reading => {}
                            Some(S::Bool(false)) => out.push(Invalid {
                                pointer: p.clone(),
                                message: format!("'{}' is not a field here", k.text),
                                unknown: true,
                            }),
                            Some(s) => self.check(s, v, &p, depth + 1, out, first),
                            None => {}
                        }
                    }
                    stop!();
                }
            }
            Value::Seq(items) => {
                if o.min_items.is_some_and(|m| size(items.len()) < m) {
                    bad(
                        out,
                        if o.min_items == Some(1) { "must not be empty".into() } else { "has too few items".into() },
                    );
                }
                if o.max_items.is_some_and(|m| size(items.len()) > m) {
                    bad(out, "has too many items".into());
                }
                if o.unique_items {
                    let js: Vec<J> = items.iter().map(crate::manifest::to_json).collect();
                    if (0..js.len()).any(|i| (0..i).any(|j| same_json(&js[i], &js[j]))) {
                        bad(out, "has an item twice".into());
                    }
                }
                stop!();
                for (i, it) in items.iter().enumerate() {
                    let p = format!("{ptr}/{i}");
                    match o.prefix_items.get(i) {
                        Some(s) => self.check(s, it, &p, depth + 1, out, first),
                        None => {
                            if let Some(s) = &o.items {
                                self.check(s, it, &p, depth + 1, out, first)
                            }
                        }
                    }
                    stop!();
                }
                if let Some(c) = &o.contains {
                    if !items.iter().any(|it| self.valid(c, it, depth + 1)) {
                        bad(out, "has no item of the form wanted".into());
                    }
                }
            }
            _ => {}
        }
        stop!();
        for s in &o.all_of {
            self.check(s, n, ptr, depth + 1, out, first);
            stop!();
        }
        if !o.any_of.is_empty() && !o.any_of.iter().any(|s| self.valid(s, n, depth + 1)) {
            self.none_of(&o.any_of, n, ptr, depth, out, first);
        }
        // Predicates distinguish the written forms. For oneOf, allow future fields only
        // when no branch accepts the whole value as written.
        let strict = Eval { schema: self.schema, reading: false };
        if !o.one_of.is_empty() {
            let mut passing = o.one_of.iter().filter(|s| strict.valid(s, n, depth + 1)).count();
            if passing == 0 && self.reading {
                passing = o.one_of.iter().filter(|s| self.valid(s, n, depth + 1)).count();
            }
            if passing == 0 {
                self.none_of(&o.one_of, n, ptr, depth, out, first);
            } else if passing > 1 {
                bad(out, "has more than one of the allowed forms".into());
            }
        }
        if let Some(s) = &o.not {
            if strict.valid(s, n, depth + 1) {
                bad(out, "has a form that is not allowed".into());
            }
        }
        if let Some((i, t, e)) = &o.if_then_else {
            let branch = if strict.valid(i, n, depth + 1) { t } else { e };
            if let Some(b) = branch {
                self.check(b, n, ptr, depth + 1, out, first);
            }
        }
    }

    /// A value that passes none of the branches: when only one branch takes values of its kind,
    /// say what is wrong by that branch.
    fn none_of(&self, branches: &[S], n: &Node, ptr: &str, depth: usize, out: &mut Vec<Invalid>, first: bool) {
        let fits: Vec<&S> = branches
            .iter()
            .filter(|s| match s {
                S::Obj(o) => o.types.as_ref().is_none_or(|ts| ts.iter().any(|t| t.accepts(&n.value))),
                S::Bool(b) => *b,
            })
            .collect();
        if fits.len() == 1 {
            self.check(fits[0], n, ptr, depth + 1, out, first);
        } else {
            out.push(Invalid {
                pointer: ptr.to_string(),
                message: "has none of the allowed forms".into(),
                unknown: false,
            });
        }
    }

    /// Collect the marks that apply to `n`.
    fn collect(&self, s: &S, n: &Node, ptr: &str, at: At, depth: usize, found: &mut Found) {
        let S::Obj(o) = s else { return };
        if depth > MAX_DEPTH {
            return;
        }
        if let Some(m) = &o.mark {
            if let Value::Str(text) = &n.value {
                if self.valid(s, n, depth) {
                    found.marks.entry((ptr.to_string(), at)).or_default().push((m.clone(), text.clone(), n.span));
                }
            }
        }
        if o.disclose && at == At::Value && self.valid(s, n, depth) {
            found.disclose.insert(ptr.to_string());
        }
        if let Some(r) = &o.reference {
            if let Some(t) = self.resolve(r) {
                self.collect(t, n, ptr, at, depth + 1, found);
            }
        }
        for b in o.all_of.iter().chain(&o.any_of).chain(&o.one_of) {
            self.collect(b, n, ptr, at, depth + 1, found);
        }
        if let Some((i, t, e)) = &o.if_then_else {
            if self.valid(i, n, depth + 1) {
                self.collect(i, n, ptr, at, depth + 1, found);
                if let Some(t) = t {
                    self.collect(t, n, ptr, at, depth + 1, found);
                }
            } else if let Some(e) = e {
                self.collect(e, n, ptr, at, depth + 1, found);
            }
        }
        if at == At::Key {
            return;
        }
        match &n.value {
            Value::Map(entries) => {
                for (k, v) in entries {
                    let p = format!("{ptr}/{}", token(&k.text));
                    if let Some(pn) = &o.property_names {
                        self.collect(pn, &key_node(k), &p, At::Key, depth + 1, found);
                    }
                    let mut matched = false;
                    if let Some((_, s)) = o.properties.iter().find(|(name, _)| name == &k.text) {
                        matched = true;
                        self.collect(s, v, &p, At::Value, depth + 1, found);
                    }
                    for (r, s) in &o.pattern_properties {
                        if r.is_match(&k.text) {
                            matched = true;
                            self.collect(s, v, &p, At::Value, depth + 1, found);
                        }
                    }
                    if !matched {
                        if let Some(s) = &o.additional {
                            self.collect(s, v, &p, At::Value, depth + 1, found);
                        }
                    }
                }
            }
            Value::Seq(items) => {
                for (i, it) in items.iter().enumerate() {
                    let p = format!("{ptr}/{i}");
                    match o.prefix_items.get(i) {
                        Some(s) => self.collect(s, it, &p, At::Value, depth + 1, found),
                        None => {
                            if let Some(s) = &o.items {
                                self.collect(s, it, &p, At::Value, depth + 1, found)
                            }
                        }
                    }
                    if let Some(c) = &o.contains {
                        self.collect(c, it, &p, At::Value, depth + 1, found);
                    }
                }
            }
            _ => {}
        }
    }
}

type Seen = Vec<(Mark, String, Span)>;

#[derive(Default)]
struct Found {
    marks: BTreeMap<(String, At), Seen>,
    disclose: BTreeSet<String>,
}

impl Schema {
    /// Read a field definition. It is refused when it uses a keyword this evaluator does not know,
    /// a pattern that cannot be read, or marks written wrong.
    pub fn parse(json: &J) -> Result<Schema, String> {
        let root = compile(json, 0, "#")?;
        let mut defs = BTreeMap::new();
        if let Some(d) = json.get("$defs") {
            let d = d.as_object().ok_or("#: $defs is not a mapping")?;
            for (k, v) in d {
                let at = format!("#/$defs/{}", token(k));
                defs.insert(at.clone(), compile(v, 1, &at)?);
            }
        }
        let sealed_manifest = json.get("toaSealedManifest").and_then(J::as_bool).unwrap_or(false);
        Ok(Schema { root, defs, sealed_manifest })
    }

    /// Read a field definition from its text.
    pub fn parse_text(text: &str) -> Result<Schema, String> {
        let j = crate::json::read(text.as_bytes(), false).map_err(|e| format!("not JSON: {e}"))?;
        Schema::parse(&j)
    }

    /// What in the type file `root` fails the definition, each with a JSON Pointer.
    pub fn validate(&self, root: &Node) -> Vec<Invalid> {
        let mut out = Vec::new();
        Eval { schema: self, reading: false }.check(&self.root, root, "", 0, &mut out, false);
        out
    }

    /// As [`Schema::validate`], for a type file of a sealed object read: the fields the
    /// definition does not know pass, wherever they are, as a reader lets them (3.2.4, 6.4 item 4).
    pub fn validate_reading(&self, root: &Node) -> Vec<Invalid> {
        let mut out = Vec::new();
        Eval { schema: self, reading: true }.check(&self.root, root, "", 0, &mut out, false);
        out
    }

    /// The fields that `toa new TYPE TARGET...` fills in (docs/toa-commands.md 3.1): found by the
    /// static structure only, along `properties` from the root, a field whose own schema has
    /// `toaName` and `toaPrefix`; not the keys of a mapping, not the items of a list, not inside
    /// `anyOf` and other branches. Each with its path of keys and the prefixes allowed.
    pub fn single_places(&self) -> Vec<(Vec<String>, BTreeSet<String>)> {
        fn walk(s: &S, path: &mut Vec<String>, out: &mut Vec<(Vec<String>, BTreeSet<String>)>) {
            let S::Obj(o) = s else { return };
            for (k, sub) in &o.properties {
                path.push(k.clone());
                if let S::Obj(so) = sub {
                    if let Some(Mark { prefix: Some(p), .. }) = &so.mark {
                        out.push((path.clone(), p.clone()));
                    }
                }
                walk(sub, path, out);
                path.pop();
            }
        }
        let mut out = Vec::new();
        walk(&self.root, &mut Vec::new(), &mut out);
        out
    }

    /// The places that name objects, the conflicts and the values to disclose (chapter 9).
    pub fn marks(&self, root: &Node) -> Marks {
        let mut found = Found::default();
        Eval { schema: self, reading: false }.collect(&self.root, root, "", At::Value, 0, &mut found);
        let mut out = Marks { disclose: found.disclose.into_iter().collect(), ..Marks::default() };
        for ((pointer, at), seen) in found.marks {
            let first = &seen[0].0;
            if seen.iter().all(|(m, _, _)| m == first) {
                let (mark, text, span) = seen.into_iter().next().expect("one at least");
                out.places.push(Place { pointer, at, mark, text, span });
            } else {
                out.conflicts.push((pointer, at));
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn schema(j: J) -> Schema {
        Schema::parse(&j).unwrap()
    }

    /// Bounds beyond 32 bits are kept as written (code review E5, codex-5): on a target of 32 bits
    /// `as usize` made `maxLength: 4294967297` a bound of 1 and `minItems: 4294967296` one of 0.
    /// The same judgement on every target; a run on 64 bits checks the values kept.
    #[test]
    fn bounds_wider_than_32_bits() {
        let big = (1u64 << 32) + 1;
        let s = schema(serde_json::json!({"type": "object", "properties": {
            "s": {"type": "string", "maxLength": big},
            "t": {"type": "string", "minLength": big},
            "a": {"type": "array", "minItems": 1u64 << 32},
            "m": {"type": "object", "maxProperties": big, "minProperties": u64::MAX}
        }}));
        let codes = |y: &str| -> Vec<String> {
            let n = crate::manifest::parse(y.as_bytes()).unwrap();
            s.validate(&n).iter().map(|p| format!("{}:{}", p.pointer, p.message)).collect()
        };
        let p = codes(
            "s: ab
t: ab
a: [1]
m: {k: 1}
",
        );
        assert!(!p.iter().any(|x| x.starts_with("/s:")), "{p:?}");
        assert!(p.iter().any(|x| x.starts_with("/t:") && x.contains("too short")), "{p:?}");
        assert!(p.iter().any(|x| x.starts_with("/a:") && x.contains("too few")), "{p:?}");
        assert!(p.iter().any(|x| x.starts_with("/m:") && x.contains("too few")), "{p:?}");
        assert_eq!(size(usize::MAX), usize::MAX as u64);
    }

    #[test]
    fn unknown_keywords_are_refused() {
        assert!(Schema::parse(&serde_json::json!({"type": "object", "unevaluatedProperties": false})).is_err());
        assert!(Schema::parse(&serde_json::json!({"toaPrefix": "ckt"})).is_err());
        assert!(Schema::parse(&serde_json::json!({"properties": {"a": {"toaSealedManifest": true}}})).is_err());
        let s = schema(
            serde_json::json!({"$defs": {"n": {"type": "integer"}}, "properties": {"a": {"$ref": "#/$defs/n"}}}),
        );
        let n = crate::manifest::parse(b"a: x\n").unwrap();
        assert_eq!(s.validate(&n)[0].pointer, "/a");
    }

    #[test]
    fn keys_and_values() {
        let s = schema(serde_json::json!({
            "type": "object",
            "properties": {"m": {"type": "object", "propertyNames": {"pattern": r"^ckt_[a-z0-9\-]+$", "toaName": "object"}}},
            "toaSealedManifest": true
        }));
        let n = crate::manifest::parse(b"m:\n  ckt_draft-a: 1\n  x: 2\n").unwrap();
        let m = s.marks(&n);
        assert!(s.sealed_manifest);
        assert_eq!(m.places.len(), 1);
        assert_eq!((m.places[0].pointer.as_str(), m.places[0].at), ("/m/ckt_draft-a", At::Key));
        assert_eq!(m.places[0].text, "ckt_draft-a");
    }

    #[test]
    fn schema_equality_keeps_large_integers_distinct() {
        let s = schema(serde_json::json!({"properties": {
            "constant": {"const": 9007199254740992i64},
            "choice": {"enum": [9007199254740992i64]},
            "distinct": {"uniqueItems": true}
        }}));
        let n = crate::manifest::parse(
            b"constant: 9007199254740993\nchoice: 9007199254740993\ndistinct: [9007199254740992, 9007199254740993]\n",
        )
        .unwrap();
        let invalid = s.validate(&n);
        assert_eq!(invalid.iter().map(|i| i.pointer.as_str()).collect::<Vec<_>>(), ["/constant", "/choice"]);
        let n = crate::manifest::parse(b"distinct: [1, 1.0]\n").unwrap();
        assert_eq!(s.validate(&n)[0].pointer, "/distinct");
    }

    /// Chapter 9 (review 8, M19): a pattern matches the whole string, `$` only at the very end;
    /// shorthand classes are refused; a number is finite; an integer is what 3.2.3 reads as one.
    #[test]
    fn what_a_field_definition_says() {
        for short in "sSdDwWbBpP".chars() {
            let bad = if matches!(short, 'p' | 'P') { format!("^\\{short}{{L}}$") } else { format!("^\\{short}$") };
            assert!(field_pattern(&bad).is_err(), "{bad}");
        }
        for bad in ["[a-z]+$", "^[a-z]+", "^(?=a)a$", "^a\\$", "^a|b$"] {
            assert!(field_pattern(bad).is_err(), "{bad}");
        }
        for good in ["^[a-z]+$", "^\\\\d$", "^[0-9]{2}$", "^(a|b)$"] {
            assert!(field_pattern(good).is_ok(), "{good}");
        }
        let p = field_pattern("^[a-z]+$").unwrap();
        assert!(p.is_match("abc"));
        assert!(!p.is_match("abc\n"), "$ before a final line feed");
        assert!(!p.is_match("abc\ndef"));
        let p = field_pattern("^(a|b)$").unwrap();
        assert!(p.is_match("a") && p.is_match("b") && !p.is_match("ab") && !p.is_match("xb"));
        // a definition with such a pattern is refused as a whole
        assert!(Schema::parse(&serde_json::json!({"properties": {"a": {"pattern": "^\\d+$"}}})).is_err());
        assert!(Schema::parse(&serde_json::json!({"patternProperties": {"^x": {}}})).is_err());

        let s = schema(serde_json::json!({"properties": {"x": {"type": "number"}, "i": {"type": "integer"}}}));
        for (text, bad) in [
            ("x: 1.5\n", false),
            ("x: 2\n", false),
            ("x: .inf\n", true),
            ("x: -.inf\n", true),
            ("x: .nan\n", true),
            ("i: 3\n", false),
            ("i: 1.0\n", true),
        ] {
            let n = crate::manifest::parse(text.as_bytes()).unwrap();
            assert_eq!(!s.validate(&n).is_empty(), bad, "{text}");
        }
    }

    #[test]
    fn nested_subschema_patterns_and_large_counts() {
        // R13-1: every sub-schema keyword, including nested $defs, checks portable patterns.
        let bad = serde_json::json!({"pattern": "^.$"});
        let good = serde_json::json!({"pattern": "^[a-z]+$"});
        for (label, schema_bad, schema_good) in [
            (
                "nested $defs",
                serde_json::json!({"properties": {"x": {"$defs": {"bad": bad}}}}),
                serde_json::json!({"properties": {"x": {"$defs": {"ok": good}}}}),
            ),
            (
                "$defs inside root $defs",
                serde_json::json!({"$defs": {"outer": {"$defs": {"bad": bad}}}}),
                serde_json::json!({"$defs": {"outer": {"$defs": {"ok": good}}}}),
            ),
            (
                "nested $defs patternProperties",
                serde_json::json!({"properties": {"x": {"$defs": {"bad": {"patternProperties": {"^.$": {}}}}}}}),
                serde_json::json!({"properties": {"x": {"$defs": {"ok": {"patternProperties": {"^[a-z]+$": {}}}}}}}),
            ),
            (
                "additionalProperties",
                serde_json::json!({"additionalProperties": bad}),
                serde_json::json!({"additionalProperties": good}),
            ),
            ("propertyNames", serde_json::json!({"propertyNames": bad}), serde_json::json!({"propertyNames": good})),
            ("prefixItems", serde_json::json!({"prefixItems": [bad]}), serde_json::json!({"prefixItems": [good]})),
            ("items", serde_json::json!({"items": bad}), serde_json::json!({"items": good})),
            ("contains", serde_json::json!({"contains": bad}), serde_json::json!({"contains": good})),
            ("allOf", serde_json::json!({"allOf": [bad]}), serde_json::json!({"allOf": [good]})),
            ("anyOf", serde_json::json!({"anyOf": [bad]}), serde_json::json!({"anyOf": [good]})),
            ("oneOf", serde_json::json!({"oneOf": [bad]}), serde_json::json!({"oneOf": [good]})),
            ("not", serde_json::json!({"not": bad}), serde_json::json!({"not": good})),
            ("if", serde_json::json!({"if": bad}), serde_json::json!({"if": good})),
            ("then", serde_json::json!({"then": bad}), serde_json::json!({"then": good})),
            ("else", serde_json::json!({"else": bad}), serde_json::json!({"else": good})),
        ] {
            assert!(Schema::parse(&schema_bad).is_err(), "{label}: non-portable pattern must be rejected");
            assert!(Schema::parse(&schema_good).is_ok(), "{label}: portable pattern must be accepted");
        }
        // Unsupported JSON Schema sub-schema keywords are also refused as a whole.
        for kw in ["dependentSchemas", "unevaluatedItems", "unevaluatedProperties", "contentSchema"] {
            let v = if kw == "dependentSchemas" {
                serde_json::json!({kw: {"x": bad}})
            } else {
                serde_json::json!({kw: bad})
            };
            assert!(Schema::parse(&v).is_err(), "{kw} must be refused");
        }
        assert!(Schema::parse(&serde_json::json!({"properties": {"x": {"$defs": 1}}})).is_err());

        // R13-2: legal portable pattern with a large bounded count works instead of failing to compile.
        let s = schema(serde_json::json!({"properties": {"x": {"pattern": "^(a{500000}|b)$"}}}));
        assert!(s.validate(&crate::manifest::parse(b"x: b\n").unwrap()).is_empty());
        assert!(!s.validate(&crate::manifest::parse(b"x: c\n").unwrap()).is_empty());
    }
}
