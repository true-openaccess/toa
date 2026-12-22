//! Static source facts needed by the assembler. Laylark performs full parsing and evaluation.
use std::collections::{BTreeMap, BTreeSet};
use std::iter::Peekable;
use std::str::Chars;

use super::paths;

#[derive(Clone, Debug)]
pub(super) struct Import {
    pub path: String,
    pub symbol: String,
    pub local: String,
}

#[derive(Clone, Debug)]
pub(super) struct Waiver {
    pub path: String,
    pub symbol: String,
}

#[derive(Clone, Debug)]
pub(super) enum Expr {
    Name(String),
    Dict(BTreeSet<String>),
    Unknown,
}

#[derive(Clone, Debug)]
pub(super) enum Binding {
    Import(Import),
    Class { abstract_: bool, bases: Vec<Expr> },
    Assign(Expr),
    Cell,
    Entry { tech: Expr, netlists: Expr },
    Other,
}

#[derive(Default)]
pub(super) struct Module {
    pub imports: Vec<Vec<Import>>,
    pub waivers: Vec<Waiver>,
    pub dynamic_waiver: bool,
    pub escapes_gds: bool,
    pub callbacks: Callbacks,
    pub escapes_waiver: bool,
    pub gds: BTreeSet<String>,
    pub dynamic_gds: bool,
    pub bindings: BTreeMap<String, Vec<(usize, Binding)>>,
}

impl Module {
    pub fn binding(&self, name: &str, before: usize) -> Option<&(usize, Binding)> {
        self.bindings.get(name)?.iter().rev().find(|(position, _)| *position < before)
    }

    pub fn exported(&self, name: &str) -> bool {
        !name.starts_with('_') && self.binding(name, usize::MAX).is_some_and(|(_, b)| !matches!(b, Binding::Import(_)))
    }

    pub fn entries(&self) -> impl Iterator<Item = (&str, usize, &Expr, &Expr)> {
        self.bindings.iter().flat_map(|(name, history)| {
            history.iter().filter_map(move |(pos, binding)| match binding {
                Binding::Entry { tech, netlists } => Some((name.as_str(), *pos, tech, netlists)),
                _ => None,
            })
        })
    }
}

#[derive(Debug, PartialEq)]
enum Token {
    Name(String),
    Text(String),
    Format(Vec<String>),
    Punct(char),
    Other,
    End,
}

impl Token {
    fn name(&self) -> Option<&str> {
        match self {
            Self::Name(name) => Some(name),
            _ => None,
        }
    }
}

fn escape(chars: &mut Peekable<Chars<'_>>) -> Result<Option<char>, String> {
    let next = chars.next().ok_or("unfinished string escape")?;
    let c = match next {
        '\n' => return Ok(None),
        '\\' | '\'' | '"' => next,
        'a' => '\x07',
        'b' => '\x08',
        'f' => '\x0c',
        'n' => '\n',
        'r' => '\r',
        't' => '\t',
        'v' => '\x0b',
        'x' | 'u' | 'U' => {
            let width = match next {
                'x' => 2,
                'u' => 4,
                _ => 8,
            };
            let digits: String = chars.take(width).collect();
            if digits.len() != width {
                return Err("unfinished hexadecimal string escape".into());
            }
            u32::from_str_radix(&digits, 16).ok().and_then(char::from_u32).ok_or("invalid hexadecimal string escape")?
        }
        '0'..='7' => {
            let mut value = next.to_digit(8).expect("octal digit");
            for _ in 0..2 {
                let Some(digit) = chars.peek().and_then(|c| c.to_digit(8)) else { break };
                chars.next();
                value = value * 8 + digit;
            }
            if value > 255 {
                return Err("octal string escape exceeds one byte".into());
            }
            char::from_u32(value).expect("byte fits in a char")
        }
        _ => return Err(format!("invalid string escape \\{next}")),
    };
    Ok(Some(c))
}

fn string(chars: &mut Peekable<Chars<'_>>, quote: char, prefix: &str) -> Result<Token, String> {
    let mut tail = chars.clone();
    let triple = tail.next() == Some(quote) && tail.next() == Some(quote);
    if triple {
        *chars = tail;
    }
    let raw = prefix.contains(['r', 'R']);
    let format = prefix.eq_ignore_ascii_case("f");
    let mut text = String::new();
    let mut expressions = Vec::new();
    let mut closed = false;
    while let Some(c) = chars.next() {
        if c == quote {
            if !triple {
                closed = true;
                break;
            }
            let mut tail = chars.clone();
            if tail.next() == Some(quote) && tail.next() == Some(quote) {
                *chars = tail;
                closed = true;
                break;
            }
        }
        if c == '\\' && raw {
            text.push(c);
            text.push(chars.next().ok_or("unfinished raw string")?);
        } else if c == '\\' {
            text.extend(escape(chars)?);
        } else if c == '{' && format {
            if chars.next_if_eq(&'{').is_none() {
                expressions.push(replacement(chars, quote)?);
            }
        } else if c == '}' && format {
            if chars.next_if_eq(&'}').is_none() {
                return Err("unmatched f-string brace".into());
            }
        } else {
            if c == '\n' && !triple {
                return Err("unterminated string".into());
            }
            text.push(c);
        }
    }
    if !closed {
        return Err("unterminated string".into());
    }
    Ok(if format {
        Token::Format(expressions)
    } else if prefix.contains(['b', 'B']) {
        Token::Other
    } else {
        Token::Text(text)
    })
}

fn replacement(chars: &mut Peekable<Chars<'_>>, outer: char) -> Result<String, String> {
    let mut text = String::new();
    let mut braces = 0;
    let mut quote = None;
    for c in chars.by_ref() {
        if let Some(q) = quote {
            text.push(c);
            if c == q {
                quote = None;
            }
            continue;
        }
        match c {
            c if c == outer || c == '\\' => return Err("invalid f-string replacement field".into()),
            '\'' | '"' => quote = Some(c),
            '{' => braces += 1,
            '}' if braces == 0 => return Ok(text),
            '}' => braces -= 1,
            _ => (),
        }
        text.push(c);
    }
    Err("unterminated f-string replacement field".into())
}

fn lex(source: &str) -> Result<(Vec<Token>, Vec<usize>), String> {
    let mut chars = source.chars().peekable();
    let mut tokens = Vec::new();
    let mut top = Vec::new();
    let mut brackets = 0usize;
    let mut new_line = true;
    let mut indented = false;
    let mut top_line = false;
    while let Some(c) = chars.next() {
        match c {
            ' ' | '\t' => {
                indented |= new_line;
                continue;
            }
            '\r' => continue,
            '\n' if brackets == 0 => {
                new_line = true;
                indented = false;
                top_line = false;
                tokens.push(Token::End);
                continue;
            }
            '\n' => continue,
            '\\' if chars.peek() == Some(&'\n') => {
                chars.next();
                continue;
            }
            '#' => {
                while chars.peek().is_some_and(|c| *c != '\n') {
                    chars.next();
                }
                continue;
            }
            _ => (),
        }
        if new_line && !indented {
            top.push(tokens.len());
            top_line = true;
        }
        new_line = false;
        let token = if c.is_ascii_alphabetic() || c == '_' {
            let mut name = String::from(c);
            while let Some(next) = chars.next_if(|c| c.is_ascii_alphanumeric() || *c == '_') {
                name.push(next);
            }
            if matches!(name.to_ascii_lowercase().as_str(), "r" | "b" | "rb" | "br" | "f")
                && matches!(chars.peek(), Some('\'' | '"'))
            {
                let quote = chars.next().expect("quote");
                string(&mut chars, quote, &name)?
            } else {
                Token::Name(name)
            }
        } else if matches!(c, '\'' | '"') {
            string(&mut chars, c, "")?
        } else {
            match c {
                '(' | '[' | '{' => brackets += 1,
                ')' | ']' | '}' => brackets = brackets.checked_sub(1).ok_or("unbalanced source delimiter")?,
                ';' if brackets == 0 => {
                    tokens.push(Token::End);
                    if top_line {
                        top.push(tokens.len());
                    }
                    continue;
                }
                _ => (),
            }
            Token::Punct(c)
        };
        tokens.push(token);
    }
    if brackets != 0 {
        return Err("unbalanced source delimiter".into());
    }
    Ok((tokens, top))
}

fn group(tokens: &[Token]) -> Option<(&[Token], usize)> {
    let close = match tokens.first()? {
        Token::Punct('(') => ')',
        Token::Punct('[') => ']',
        Token::Punct('{') => '}',
        _ => return None,
    };
    let mut depth = 0;
    for (i, token) in tokens.iter().enumerate() {
        match token {
            Token::Punct('(' | '[' | '{') => depth += 1,
            Token::Punct(')' | ']' | '}') => {
                depth -= 1;
                if depth == 0 {
                    return (*token == Token::Punct(close)).then_some((&tokens[1..i], i + 1));
                }
            }
            _ => (),
        }
    }
    None
}

fn split(tokens: &[Token], on: char) -> Vec<&[Token]> {
    let mut result = Vec::new();
    let mut start = 0;
    let mut depth = 0;
    for (i, token) in tokens.iter().enumerate() {
        match token {
            Token::Punct('(' | '[' | '{') => depth += 1,
            Token::Punct(')' | ']' | '}') => depth -= 1,
            Token::Punct(c) if depth == 0 && *c == on => {
                result.push(&tokens[start..i]);
                start = i + 1;
            }
            _ => (),
        }
    }
    if start < tokens.len() {
        result.push(&tokens[start..]);
    }
    result
}

fn ungroup(mut tokens: &[Token]) -> &[Token] {
    while matches!(tokens.first(), Some(Token::Punct('('))) {
        let Some((inner, used)) = group(tokens) else { break };
        if used != tokens.len() {
            break;
        }
        tokens = inner;
    }
    tokens
}

fn keyword<'a>(args: &[&'a [Token]], key: &str) -> Option<&'a [Token]> {
    args.iter().find_map(|arg| match arg {
        [Token::Name(name), Token::Punct('='), rest @ ..] if name == key => Some(rest),
        _ => None,
    })
}

fn literal(tokens: &[Token]) -> Option<&str> {
    match ungroup(tokens) {
        [Token::Text(path)] => Some(path),
        _ => None,
    }
}

fn expr(tokens: &[Token]) -> Expr {
    let tokens = ungroup(tokens);
    match tokens {
        [Token::Name(name)] => Expr::Name(name.clone()),
        [Token::Punct('{'), ..] => {
            let Some((inside, used)) = group(tokens) else { return Expr::Unknown };
            if used != tokens.len() {
                return Expr::Unknown;
            }
            let keys = split(inside, ',').into_iter().map(|item| {
                let pair = split(item, ':');
                (pair.len() == 2).then(|| literal(pair[0]).map(str::to_owned)).flatten()
            });
            keys.collect::<Option<_>>().map_or(Expr::Unknown, Expr::Dict)
        }
        _ => Expr::Unknown,
    }
}

fn parse_imports(tokens: &[Token]) -> Result<Vec<Import>, String> {
    let (inside, used) = group(tokens).ok_or("E4-1: invalid load statement")?;
    if used != tokens.len() {
        return Err("E4-1: invalid load statement".into());
    }
    let args = split(inside, ',');
    let Some(([Token::Text(path)], items)) = args.split_first() else {
        return Err("E4-1: load requires a literal module path".into());
    };
    if items.is_empty() {
        return Err("E4-1: load requires at least one symbol".into());
    }
    let mut named = false;
    items
        .iter()
        .map(|item| {
            let (local, symbol) = match item {
                [Token::Text(symbol)] if !named && paths::identifier(symbol) => (symbol, symbol),
                [Token::Name(local), Token::Punct('='), Token::Text(symbol)] if paths::identifier(local) => {
                    named = true;
                    (local, symbol)
                }
                _ => return Err("E1-3: invalid load symbol item".into()),
            };
            Ok(Import { path: path.clone(), symbol: symbol.clone(), local: local.clone() })
        })
        .collect()
}

fn top_level(module: &mut Module, tokens: &[Token], starts: Vec<usize>) -> Result<(), String> {
    let mut decorator = None;
    for start in starts {
        let stmt = &tokens[start..];
        let stop = stmt.iter().position(|t| *t == Token::End).unwrap_or(stmt.len());
        let stmt = &stmt[..stop];
        if let [Token::Punct('@'), Token::Name(name), rest @ ..] = stmt {
            decorator = Some((name.as_str(), group(rest).map(|(args, _)| split(args, ',')).unwrap_or_default()));
            continue;
        }
        let decorated = decorator.take();
        let definition = match stmt {
            [Token::Name(kind), rest @ ..] if kind == "load" => {
                let imports = parse_imports(rest)?;
                for import in &imports {
                    module
                        .bindings
                        .entry(import.local.clone())
                        .or_default()
                        .push((start, Binding::Import(import.clone())));
                }
                module.imports.push(imports);
                None
            }
            [Token::Name(kind), Token::Name(name), rest @ ..] if kind == "class" => {
                let bases = group(rest)
                    .map(|(inside, _)| split(inside, ',').into_iter().map(expr).collect())
                    .unwrap_or_default();
                Some((name, Binding::Class { abstract_: matches!(decorated, Some(("abstract", _))), bases }))
            }
            [Token::Name(kind), Token::Name(name), ..] if kind == "def" => {
                let binding = match decorated {
                    Some(("cell", _)) => Binding::Cell,
                    Some(("entry", args)) => Binding::Entry {
                        tech: keyword(&args, "tech").map_or(Expr::Unknown, expr),
                        netlists: keyword(&args, "netlists").map_or_else(|| Expr::Dict(BTreeSet::new()), expr),
                    },
                    _ => Binding::Other,
                };
                Some((name, binding))
            }
            [Token::Name(name), Token::Punct('='), rest @ ..]
                if paths::identifier(name) && !matches!(rest.first(), Some(Token::Punct('='))) =>
            {
                Some((name, Binding::Assign(expr(rest))))
            }
            [Token::Name(name), Token::Punct(':'), rest @ ..] if paths::identifier(name) => {
                let fields = split(rest, '=');
                (fields.len() == 2).then(|| (name, Binding::Assign(expr(fields[1]))))
            }
            _ => None,
        };
        if let Some((name, binding)) = definition {
            module.bindings.entry(name.clone()).or_default().push((start, binding));
        }
    }
    Ok(())
}

fn waiver(target: &str) -> Result<Option<Waiver>, String> {
    if !target.starts_with('@') {
        return Ok(None);
    }
    let invalid = || format!("E16-4: invalid waiver target {target:?}");
    let mut parts = target.split(':');
    let path = paths::request(parts.next().unwrap_or_default(), None).ok_or_else(invalid)?;
    let cell = parts.next().ok_or_else(invalid)?;
    let (symbol, method) = cell.split_once('.').map_or((cell, None), |(class, method)| (class, Some(method)));
    let assert_name = parts.next().ok_or_else(invalid)?;
    if !paths::identifier(symbol)
        || method.is_some_and(|m| !paths::identifier(m))
        || assert_name.is_empty()
        || assert_name.contains(['/', '@'])
        || assert_name.chars().any(char::is_whitespace)
        || parts.next().is_some()
    {
        return Err(invalid());
    }
    // The method suffix stays in the source; the emitted override retargets only the class.
    Ok(Some(Waiver { path, symbol: symbol.to_owned() }))
}

fn has_expansion(args: &[&[Token]]) -> bool {
    args.iter().any(|arg| matches!(arg.first(), Some(Token::Punct('*'))))
}

fn external_calls(module: &mut Module, tokens: &[Token]) -> Result<(), String> {
    for (i, token) in tokens.iter().enumerate() {
        if let Token::Format(expressions) = token {
            for expression in expressions {
                external_calls(module, &lex(expression)?.0)?;
            }
        }
        let Some(name @ ("waiver" | "gds_file")) = token.name() else { continue };
        if i > 0 && tokens[i - 1] == Token::Punct('.') {
            continue;
        }
        let args = if tokens.get(i + 1) == Some(&Token::Punct('(')) {
            group(&tokens[i + 1..]).map(|(inside, _)| split(inside, ','))
        } else {
            None
        };
        match (name, args) {
            ("waiver", Some(args)) => {
                module.dynamic_waiver |= has_expansion(&args);
                if let Some(target) = keyword(&args, "target").or_else(|| {
                    args.get(1).copied().filter(|arg| !matches!(arg, [Token::Name(_), Token::Punct('='), ..]))
                }) {
                    if let Some(target) = literal(target) {
                        module.waivers.extend(waiver(target)?);
                    } else if !matches!(ungroup(target), [Token::Name(n)] if n == "None") {
                        module.dynamic_waiver = true;
                    }
                }
            }
            ("waiver", None) => {
                module.escapes_waiver = true;
                module.dynamic_waiver = true;
            }
            ("gds_file", Some(args)) if !has_expansion(&args) => {
                let argument = keyword(&args, "path").or_else(|| args.first().copied());
                if let Some(path) = argument.and_then(literal) {
                    module.gds.insert(path.to_owned());
                } else {
                    module.dynamic_gds = true;
                }
            }
            ("gds_file", args) => {
                module.escapes_gds |= args.is_none();
                module.dynamic_gds = true;
            }
            _ => unreachable!(),
        }
    }
    Ok(())
}

// Names in a function body are qualified so unrelated functions with the
// same parameter names cannot exchange callbacks.
#[derive(Default)]
pub(super) struct Callbacks {
    pub params: BTreeMap<String, Vec<String>>,
    pub aliases: BTreeMap<String, BTreeSet<String>>,
    pub calls: Vec<Call>,
}

pub(super) struct Call {
    pub callee: Option<String>,
    pub args: Vec<(Option<String>, BTreeSet<String>)>,
}

impl Callbacks {
    fn collect(&mut self, tokens: &[Token], top: &[usize]) {
        let mut scope = None;
        let mut locals = BTreeMap::new();
        let mut offset = 0;
        for stmt in tokens.split(|t| *t == Token::End) {
            if top.binary_search(&offset).is_ok() {
                scope = None;
                locals.clear();
            }
            offset += stmt.len() + 1;
            let mut body = stmt;
            if let [Token::Name(kind), Token::Name(name), rest @ ..] = stmt {
                if kind == "def" {
                    let Some((args, end)) = group(rest) else { continue };
                    scope = Some(name);
                    let params = self.params.entry(name.clone()).or_default();
                    for arg in split(args, ',') {
                        if let Some(param) = arg.iter().find_map(Token::name) {
                            let qualified = format!("{name}:{param}");
                            locals.insert(param.to_owned(), qualified.clone());
                            params.push(qualified);
                        }
                    }
                    let tail = &rest[end..];
                    body = tail.strip_prefix(&[Token::Punct(':')]).unwrap_or(tail);
                }
            }
            let resolve = |name: &str| locals.get(name).cloned().unwrap_or_else(|| name.to_owned());
            let names = |ts: &[Token]| {
                let mut refs = BTreeSet::new();
                let mut i = 0;
                while i < ts.len() {
                    if let Some(name) = ts[i].name() {
                        // A nested call passes its result, not its arguments.
                        if ts.get(i + 1) == Some(&Token::Punct('('))
                            && !matches!(name, "dict" | "list" | "tuple" | "set")
                        {
                            if let Some((_, len)) = group(&ts[i + 1..]) {
                                refs.insert(format!("{}()", resolve(name)));
                                i += len;
                            }
                        } else {
                            refs.insert(resolve(name));
                        }
                    }
                    i += 1;
                }
                refs
            };
            for (i, tok) in body.iter().enumerate() {
                if *tok != Token::Punct('(') || i == 0 {
                    continue;
                }
                let callee = match &body[i - 1] {
                    Token::Name(name) if name == "load" || name == "class" => continue,
                    Token::Name(name) if i < 2 || body[i - 2] != Token::Punct('.') => Some(resolve(name)),
                    Token::Name(_) | Token::Punct(']' | ')') => None,
                    _ => continue,
                };
                let Some((args, _)) = group(&body[i..]) else { continue };
                let args = split(args, ',')
                    .into_iter()
                    .map(|arg| match arg {
                        [Token::Name(key), Token::Punct('='), value @ ..] => (Some(key.clone()), names(value)),
                        _ => (None, names(arg)),
                    })
                    .collect();
                self.calls.push(Call { callee, args });
            }
            match body {
                [Token::Name(name), Token::Punct('='), rhs @ ..] => {
                    let target = scope.map_or_else(|| name.clone(), |f| format!("{f}:{name}"));
                    self.aliases.entry(target.clone()).or_default().extend(names(rhs));
                    locals.insert(name.clone(), target);
                }
                [Token::Name(kw), value @ ..] if kw == "return" => {
                    if let Some(f) = scope {
                        self.aliases.entry(format!("{f}()")).or_default().extend(names(value));
                    }
                }
                _ => (),
            }
        }
    }
}

pub(super) fn scan(source: &str) -> Result<Module, String> {
    let source = toa_types::lay::normalize_lines(source);
    let (tokens, top) = lex(&source)?;
    let mut module = Module::default();
    module.callbacks.collect(&tokens, &top);
    top_level(&mut module, &tokens, top)?;
    external_calls(&mut module, &tokens)?;
    Ok(module)
}
