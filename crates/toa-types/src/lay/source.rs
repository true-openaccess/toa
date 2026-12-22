//! Static facts from Laylark modules. This scanner recognizes literal paths, declarations and
//! simple bindings. It leaves expressions that need evaluation unresolved.

use std::collections::BTreeMap;
use std::sync::Arc;

#[derive(Debug, Clone)]
pub(super) enum Expr {
    Base,
    Class(String),
    Import { path: String, symbol: String },
    Gds,
    Waiver,
    Tuple(Arc<[Expr]>),
    Text(Arc<str>),
    Other,
    Unknown,
}

#[derive(Debug)]
pub(super) struct Class {
    pub line: usize,
    pub abstract_: bool,
    pub bases: Vec<Expr>,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum FunctionKind {
    Cell,
    Entry,
}

#[derive(Debug)]
pub(super) struct Function {
    pub kind: FunctionKind,
    pub tech: Option<Expr>,
    pub netlists: Option<Vec<String>>,
}

#[derive(Debug)]
pub(super) enum PathUse {
    Load(String),
    Waiver(Option<String>),
    ImportedCall(Expr, Option<String>),
    Gds(Option<String>),
}

#[derive(Debug, Default)]
pub(super) struct Module {
    pub classes: BTreeMap<String, Class>,
    pub functions: BTreeMap<String, Function>,
    pub exports: BTreeMap<String, Expr>,
    pub paths: Vec<(usize, PathUse)>,
}

#[derive(Debug, PartialEq, Eq)]
enum Token {
    Word(String),
    Text(String),
    Punct(char),
    Opaque,
}

impl Token {
    fn word(&self) -> Option<&str> {
        match self {
            Self::Word(w) => Some(w),
            _ => None,
        }
    }

    fn is(&self, ch: char) -> bool {
        *self == Self::Punct(ch)
    }
}

pub(super) fn reserved(symbol: &str) -> bool {
    matches!(
        symbol,
        "and"
            | "break"
            | "class"
            | "continue"
            | "def"
            | "elif"
            | "else"
            | "for"
            | "from"
            | "if"
            | "import"
            | "in"
            | "is"
            | "lambda"
            | "load"
            | "not"
            | "or"
            | "pass"
            | "return"
            | "while"
            | "as"
            | "assert"
            | "async"
            | "await"
            | "del"
            | "except"
            | "finally"
            | "global"
            | "nonlocal"
            | "raise"
            | "try"
            | "with"
            | "yield"
            | "True"
            | "False"
            | "None"
    )
}

pub(super) fn parse(bytes: &[u8]) -> Result<Module, (usize, String)> {
    let text = std::str::from_utf8(bytes).map_err(|_| (1, "Laylark source must be UTF-8".into()))?;
    let normalized = super::normalize_lines(text);
    let statements = Lexer::new(&normalized).statements()?;
    let mut statements = statements.iter().peekable();
    if statements.peek().is_some_and(|s| s.indent == 0 && matches!(s.tokens.as_slice(), [Token::Text(_)])) {
        statements.next();
    }
    let Some(marker) = statements.next() else { return Err((1, marker_required())) };
    if marker.indent != 0 || !is_marker(&marker.tokens) {
        return Err((marker.line, marker_required()));
    }
    let mut module = Module::default();
    let mut bindings = BTreeMap::new();
    let mut decorator: &[Token] = &[];
    let mut scopes: Vec<(usize, BTreeMap<String, Expr>)> = Vec::new();
    let remaining: Vec<_> = statements.collect();
    for (index, stmt) in remaining.iter().enumerate() {
        let ts = stmt.tokens.as_slice();
        if ts.first().and_then(Token::word) == Some("from") {
            return Err((stmt.line, "only the first Laylark file marker may use 'from'".into()));
        }
        while scopes.last().is_some_and(|(indent, _)| *indent >= stmt.indent) {
            scopes.pop();
        }
        let visible = scopes.last().map_or(&bindings, |(_, names)| names);
        if ts.first().and_then(Token::word) == Some("def") && ts.len() >= 2 {
            let mut local = visible.clone();
            if let Some((args, tail)) = group(&ts[2..], '(') {
                // Default expressions use the enclosing scope.
                scan_calls(args, stmt.line, visible, &mut module.paths);
                for arg in parts(args) {
                    if let Some(name) = arg.iter().find(|t| !t.is('*')).and_then(Token::word) {
                        local.insert(name.to_owned(), Expr::Unknown);
                    }
                }
                // A binding anywhere in this function shadows the outer name even
                // before the first assignment. Nested functions have their own block.
                let mut nested = None;
                for child in &remaining[index + 1..] {
                    if child.indent <= stmt.indent {
                        break;
                    }
                    if nested.is_some_and(|indent| child.indent > indent) {
                        continue;
                    }
                    nested = None;
                    if child.tokens.first().and_then(Token::word) == Some("def") {
                        nested = Some(child.indent);
                    }
                    shadow_targets(&child.tokens, &mut local);
                }
                if let [Token::Punct(':'), body @ ..] = tail {
                    shadow_targets(body, &mut local);
                }
                scan_calls(tail, stmt.line, &local, &mut module.paths);
            }
            scopes.push((stmt.indent, local));
        } else {
            scan_calls(ts, stmt.line, visible, &mut module.paths);
        }
        if stmt.indent != 0 {
            if let (Some((_, local)), Some(name), Some(value)) =
                (scopes.last_mut(), ts.first().and_then(Token::word), assignment(ts))
            {
                local.insert(name.to_owned(), expr(value, local));
            }
            continue;
        }
        if ts.first().is_some_and(|t| t.is('@')) {
            decorator = &ts[1..];
            continue;
        }
        let head = ts.first().and_then(Token::word);
        let second = ts.get(1).and_then(Token::word);
        match (head, second) {
            (Some("class"), Some(name)) => {
                let args = group(&ts[2..], '(').map_or(&[][..], |(args, _)| args);
                let bases = parts(args).map(|arg| expr(arg, &bindings)).collect();
                let abstract_ = decorator.first().and_then(Token::word) == Some("abstract");
                module.classes.insert(name.to_owned(), Class { line: stmt.line, abstract_, bases });
                bind(&mut bindings, &mut module, name, Expr::Class(name.into()));
            }
            (Some("def"), Some(name)) => {
                let kind = match decorator.first().and_then(Token::word) {
                    Some("cell") => Some(FunctionKind::Cell),
                    Some("entry") => Some(FunctionKind::Entry),
                    _ => None,
                };
                if let Some(kind) = kind {
                    let args = group(&decorator[1..], '(').map_or(&[][..], |(args, _)| args);
                    let tech = keyword(args, "tech").map(|v| expr(v, &bindings));
                    let netlists = match keyword(args, "netlists") {
                        Some(value) => dictionary_keys(value),
                        None => Some(Vec::new()),
                    };
                    module.functions.insert(name.to_owned(), Function { kind, tech, netlists });
                }
                bind(&mut bindings, &mut module, name, Expr::Other);
            }
            (Some("load"), _) => {
                if let Some((args, _)) = group(&ts[1..], '(') {
                    read_load(args, &mut bindings, &mut module.exports);
                }
            }
            (Some(name), _) => {
                if let Some(value) = assignment(ts) {
                    let value = expr(value, &bindings);
                    bind(&mut bindings, &mut module, name, value);
                }
            }
            _ => {}
        }
        decorator = &[];
    }
    Ok(module)
}

fn bind(bindings: &mut BTreeMap<String, Expr>, module: &mut Module, name: &str, val: Expr) {
    if !name.starts_with('_') {
        module.exports.insert(name.into(), val.clone());
    }
    bindings.insert(name.into(), val);
}

fn marker_required() -> String {
    "the first non-docstring statement must be 'from __future__ import laylark_0_2'".into()
}

fn is_marker(ts: &[Token]) -> bool {
    ts.len() == 4 && ts.iter().map(Token::word).eq(["from", "__future__", "import", "laylark_0_2"].map(Some))
}

fn lookup(name: &str, bindings: &BTreeMap<String, Expr>) -> Expr {
    if let Some(b) = bindings.get(name) {
        return b.clone();
    }
    match name {
        "BaseTech" => Expr::Base,
        "gds_file" => Expr::Gds,
        "waiver" => Expr::Waiver,
        "True" | "False" | "None" => Expr::Other,
        _ => Expr::Unknown,
    }
}

fn expr(mut ts: &[Token], bindings: &BTreeMap<String, Expr>) -> Expr {
    while let Some((inner, [])) = group(ts, '(') {
        if inner.is_empty() || delimited(inner, ',').any(|(_, delimiter)| delimiter) {
            return Expr::Tuple(parts(inner).map(|part| atom(part, bindings)).collect());
        }
        ts = inner;
    }
    atom(ts, bindings)
}

fn atom(mut ts: &[Token], bindings: &BTreeMap<String, Expr>) -> Expr {
    while let Some((inner, [])) = group(ts, '(') {
        ts = inner;
    }
    match ts {
        [Token::Word(name)] => lookup(name, bindings),
        [Token::Text(text)] => Expr::Text(text.as_str().into()),
        _ => Expr::Unknown,
    }
}

fn dictionary_keys(ts: &[Token]) -> Option<Vec<String>> {
    let (inner, []) = group(ts, '{')? else { return None };
    parts(inner)
        .map(|item| match item {
            [Token::Text(key), Token::Punct(':'), ..] => Some(key.to_owned()),
            _ => None,
        })
        .collect()
}

fn shadow_targets(ts: &[Token], bindings: &mut BTreeMap<String, Expr>) {
    let targets = match ts {
        [Token::Word(kw), Token::Word(name), ..] if kw == "def" => {
            bindings.insert(name.clone(), Expr::Unknown);
            return;
        }
        [Token::Word(kw), ..] if matches!(kw.as_str(), "if" | "elif" | "else" | "while") => {
            if let Some((head, true)) = delimited(ts, ':').next() {
                let suite = &ts[head.len() + 1..];
                if !suite.is_empty() {
                    shadow_targets(suite, bindings);
                }
            }
            return;
        }
        [Token::Word(kw), rest @ ..] if kw == "for" => {
            if let Some((head, true)) = delimited(rest, ':').next() {
                let suite = &rest[head.len() + 1..];
                if !suite.is_empty() {
                    shadow_targets(suite, bindings);
                }
            }
            let Some(end) = rest.iter().position(|t| t.word() == Some("in")) else { return };
            &rest[..end]
        }
        _ => {
            let Some((lhs, true)) = delimited(ts, '=').next() else { return };
            if ts.get(lhs.len() + 1).is_some_and(|t| t.is('=')) {
                return;
            }
            match lhs {
                [Token::Word(_), Token::Punct(':'), ..] => &lhs[..1],
                [Token::Word(_), Token::Punct('+' | '-' | '*' | '/' | '%' | '&' | '|' | '^')] => &lhs[..1],
                _ => lhs,
            }
        }
    };
    let mut pending: Vec<_> = parts(targets).collect();
    while let Some(target) = pending.pop() {
        match target {
            [Token::Word(name)] => {
                bindings.insert(name.clone(), Expr::Unknown);
            }
            [Token::Punct(open @ ('(' | '[')), ..] => {
                if let Some((inner, [])) = group(target, *open) {
                    pending.extend(parts(inner));
                }
            }
            _ => (), // Attribute and subscript stores do not bind their base name.
        }
    }
}

fn assignment(ts: &[Token]) -> Option<&[Token]> {
    let (value, _) = delimited(ts, '=').find(|(_, delimiter)| *delimiter)?;
    let rest = ts.get(value.len() + 1..)?;
    if !matches!(value, [Token::Word(_)] | [Token::Word(_), Token::Punct(':'), ..])
        || rest.first().is_some_and(|t| t.is('='))
    {
        return None;
    }
    Some(rest)
}

fn read_load(args: &[Token], bindings: &mut BTreeMap<String, Expr>, exports: &mut BTreeMap<String, Expr>) {
    let mut args = parts(args);
    let Some([Token::Text(path)]) = args.next() else { return };
    for arg in args {
        let (alias, symbol) = match arg {
            [Token::Text(symbol)] => (symbol, symbol),
            [Token::Word(alias), Token::Punct('='), Token::Text(symbol)] => (alias, symbol),
            _ => continue,
        };
        bindings.insert(alias.to_owned(), Expr::Import { path: path.to_owned(), symbol: symbol.to_owned() });
        exports.remove(alias);
    }
}

fn scan_calls(ts: &[Token], line: usize, bindings: &BTreeMap<String, Expr>, paths: &mut Vec<(usize, PathUse)>) {
    for (i, t) in ts.iter().enumerate() {
        let Some(name) = t.word() else { continue };
        if i != 0 && ts[i - 1].is('.') {
            continue;
        }
        let path_use = match (name, lookup(name, bindings)) {
            ("load", _) => PathUse::Load,
            (_, callee @ (Expr::Waiver | Expr::Import { .. })) => {
                let call = |target| match callee {
                    Expr::Waiver => PathUse::Waiver(target),
                    _ => PathUse::ImportedCall(callee.clone(), target),
                };
                if let Some((args, _)) = group(&ts[i + 1..], '(') {
                    if parts(args).any(|a| a.first().is_some_and(|t| t.is('*'))) {
                        paths.push((line, call(None)));
                        continue;
                    }
                    if let Some(target) = keyword(args, "target")
                        .or_else(|| {
                            parts(args).nth(1).filter(|arg| !matches!(arg, [Token::Word(_), Token::Punct('='), ..]))
                        })
                        .filter(|ts| !matches!(ts, [Token::Word(value)] if value == "None"))
                    {
                        paths.push((line, call(static_text(target, bindings))));
                    }
                }
                continue;
            }
            (_, Expr::Gds) => {
                if let Some((args, _)) = group(&ts[i + 1..], '(') {
                    paths.push((line, PathUse::Gds(path_arg(args, bindings))));
                }
                continue;
            }
            _ => continue,
        };
        if let Some((args, _)) = group(&ts[i + 1..], '(') {
            if let Some(value) = path_arg(args, bindings) {
                paths.push((line, path_use(value)));
            }
        }
    }
}

fn path_arg(args: &[Token], bindings: &BTreeMap<String, Expr>) -> Option<String> {
    let arg = keyword(args, "path").or_else(|| parts(args).next())?;
    static_text(arg, bindings)
}

fn static_text(arg: &[Token], bindings: &BTreeMap<String, Expr>) -> Option<String> {
    match atom(arg, bindings) {
        Expr::Text(s) => Some(s.to_string()),
        _ => None,
    }
}

fn keyword<'a>(tokens: &'a [Token], which: &str) -> Option<&'a [Token]> {
    parts(tokens).find_map(|part| match part {
        [Token::Word(k), Token::Punct('='), val @ ..] if k == which => Some(val),
        _ => None,
    })
}

fn parts(tokens: &[Token]) -> impl Iterator<Item = &[Token]> {
    delimited(tokens, ',').map(|(part, _)| part).filter(|p| !p.is_empty())
}

/// Top-level separators in an already balanced logical line.
fn delimited(mut tokens: &[Token], separator: char) -> impl Iterator<Item = (&[Token], bool)> {
    std::iter::from_fn(move || {
        if tokens.is_empty() {
            return None;
        }
        let mut depth = 0;
        for (i, token) in tokens.iter().enumerate() {
            match token {
                Token::Punct('(' | '[' | '{') => depth += 1,
                Token::Punct(')' | ']' | '}') => depth -= 1,
                Token::Punct(c) if *c == separator && depth == 0 => {
                    let part = &tokens[..i];
                    tokens = &tokens[i + 1..];
                    return Some((part, true));
                }
                _ => {}
            }
        }
        Some((std::mem::take(&mut tokens), false))
    })
}

fn group(tokens: &[Token], open: char) -> Option<(&[Token], &[Token])> {
    if !tokens.first()?.is(open) {
        return None;
    }
    let mut depth = 1;
    for (i, token) in tokens.iter().enumerate().skip(1) {
        match token {
            Token::Punct('(' | '[' | '{') => depth += 1,
            Token::Punct(')' | ']' | '}') => {
                depth -= 1;
                if depth == 0 {
                    return Some((&tokens[1..i], &tokens[i + 1..]));
                }
            }
            _ => {}
        }
    }
    None
}

struct Statement {
    indent: usize,
    line: usize,
    tokens: Vec<Token>,
}

struct Lexer<'a> {
    rest: &'a str,
    line: usize,
    column: usize,
}

impl<'a> Lexer<'a> {
    fn new(text: &'a str) -> Self {
        Self { rest: text, line: 1, column: 0 }
    }

    fn err(&self, why: &str) -> (usize, String) {
        (self.line, why.into())
    }

    fn pop(&mut self) -> Option<char> {
        let c = self.rest.chars().next()?;
        self.rest = &self.rest[c.len_utf8()..];
        if c == '\n' {
            self.line += 1;
            self.column = 0;
        } else {
            self.column += 1;
        }
        Some(c)
    }

    fn statements(mut self) -> Result<Vec<Statement>, (usize, String)> {
        let mut statements = Vec::new();
        let mut stack = Vec::new();
        let mut tokens = Vec::new();
        let (mut line, mut indent) = (1, 0);
        let mut same_line = false;
        while let Some(c) = self.rest.chars().next() {
            let (current_line, column) = (self.line, self.column);
            self.pop();
            match c {
                ' ' | '\t' | '\x0c' => continue,
                '#' => {
                    self.rest = self.rest.find('\n').map_or("", |i| &self.rest[i..]);
                    continue;
                }
                '\\' if self.rest.starts_with('\n') => {
                    self.pop();
                    continue;
                }
                '\n' if !stack.is_empty() => continue,
                '\n' | ';' if stack.is_empty() => {
                    same_line = c == ';';
                    if !tokens.is_empty() {
                        statements.push(Statement { line, indent, tokens: std::mem::take(&mut tokens) });
                    }
                    continue;
                }
                _ => {}
            }
            if tokens.is_empty() {
                line = current_line;
                if !same_line {
                    indent = column;
                }
            }
            let token = match c {
                '\'' | '"' => self.string(c, "", current_line)?,
                c if c == '_' || c.is_alphabetic() => {
                    let len = self.rest.find(|ch: char| ch != '_' && !ch.is_alphanumeric()).unwrap_or(self.rest.len());
                    let word = format!("{c}{}", &self.rest[..len]);
                    self.column += self.rest[..len].chars().count();
                    self.rest = &self.rest[len..];
                    if matches!(word.to_ascii_lowercase().as_str(), "r" | "b" | "rb" | "br" | "f")
                        && self.rest.starts_with(['\'', '"'])
                    {
                        let quote = self.pop().expect("checked for quote");
                        self.string(quote, &word.to_ascii_lowercase(), current_line)?
                    } else {
                        Token::Word(word)
                    }
                }
                c => {
                    match c {
                        '(' => stack.push(')'),
                        '[' => stack.push(']'),
                        '{' => stack.push('}'),
                        ')' | ']' | '}' if stack.pop() != Some(c) => {
                            return Err(self.err("unmatched delimiter in Laylark source"));
                        }
                        _ => {}
                    }
                    Token::Punct(c)
                }
            };
            tokens.push(token);
        }
        if !stack.is_empty() {
            return Err(self.err("unterminated delimiter in Laylark source"));
        }
        if !tokens.is_empty() {
            statements.push(Statement { line, indent, tokens });
        }
        Ok(statements)
    }

    fn string(&mut self, quote: char, prefix: &str, line: usize) -> Result<Token, (usize, String)> {
        let triple = self.rest.starts_with(if quote == '\'' { "''" } else { "\"\"" });
        if triple {
            self.pop();
            self.pop();
        }
        let raw = prefix.contains('r');
        let mut text = String::new();
        while let Some(c) = self.pop() {
            match c {
                c if c == quote && !triple => return Ok(text_token(text, prefix)),
                c if c == quote && self.rest.starts_with(if quote == '\'' { "''" } else { "\"\"" }) => {
                    self.pop();
                    self.pop();
                    return Ok(text_token(text, prefix));
                }
                '\n' if !triple => break,
                '\\' => {
                    let Some(escaped) = self.pop() else { break };
                    if raw {
                        text.push('\\');
                        text.push(escaped);
                    } else if escaped != '\n' {
                        text.push(self.escape(escaped)?);
                    }
                }
                _ => text.push(c),
            }
        }
        Err((line, "unterminated Laylark string literal".into()))
    }

    fn escape(&mut self, c: char) -> Result<char, (usize, String)> {
        match c {
            '\\' | '"' | '\'' => Ok(c),
            'a' => Ok('\x07'),
            'b' => Ok('\x08'),
            'f' => Ok('\x0c'),
            'n' => Ok('\n'),
            'r' => Ok('\r'),
            't' => Ok('\t'),
            'v' => Ok('\x0b'),
            'x' => self.hex_escape(2),
            'u' => self.hex_escape(4),
            'U' => self.hex_escape(8),
            '0'..='7' => {
                let mut n = c.to_digit(8).expect("matched octal digit");
                for _ in 0..2 {
                    let Some(d) = self.rest.chars().next().and_then(|c| c.to_digit(8)) else { break };
                    self.pop();
                    n = n * 8 + d;
                }
                char::from_u32(n).filter(|_| n <= 255).ok_or_else(|| self.err("invalid octal escape"))
            }
            _ => Err(self.err("invalid escape in Laylark string literal")),
        }
    }

    fn hex_escape(&mut self, digits: usize) -> Result<char, (usize, String)> {
        let mut number = 0;
        for _ in 0..digits {
            let digit =
                self.pop().and_then(|c| c.to_digit(16)).ok_or_else(|| self.err("invalid hexadecimal escape"))?;
            number = number * 16 + digit;
        }
        char::from_u32(number).ok_or_else(|| self.err("invalid Unicode escape"))
    }
}

fn text_token(text: String, prefix: &str) -> Token {
    if prefix.is_empty() || prefix == "r" {
        Token::Text(text)
    } else {
        Token::Opaque
    }
}

/// Normalize a module path under its root. A relative import starts at the caller's directory.
pub(super) fn normalize(path: &str, caller: &str, cross_root: bool) -> Option<String> {
    if !path.ends_with(".lyk") {
        return None;
    }
    normalize_relative(path, caller, cross_root)
}

pub(super) fn normalize_relative(path: &str, caller: &str, cross_root: bool) -> Option<String> {
    if path.contains(['\\', ':', '\0']) {
        return None;
    }
    let mut parts: Vec<&str> = caller.rsplit_once('/').map_or(Vec::new(), |(base, _)| base.split('/').collect());
    for p in path.split('/') {
        match p {
            "" => return None,
            "." => {}
            ".." if !cross_root => {
                parts.pop()?;
            }
            ".." => return None,
            p if p.eq_ignore_ascii_case(".git") => return None,
            _ => parts.push(p),
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}
