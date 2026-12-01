//! The syntax of an SPDX license expression (SPDX 2.3, annex D), as the field `license` takes it
//! (3.2, with the spec line's answer 6): identifiers, `LicenseRef-`, `AND`, `OR`, `WITH`,
//! parentheses and `+`. `DocumentRef-` is not allowed, nor `NONE` and `NOASSERTION`.

/// What an expression holds, once its syntax is right.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Expression {
    /// License identifiers, without `+` (for example `MIT`, `GPL-2.0-only`).
    pub licenses: Vec<String>,
    /// `LicenseRef-` references, written in full.
    pub refs: Vec<String>,
    /// Exception identifiers after `WITH`.
    pub exceptions: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Token {
    Id(String),
    And,
    Or,
    With,
    Open,
    Close,
}

fn is_id_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '-' || c == '.'
}

fn tokens(s: &str) -> Result<Vec<Token>, String> {
    let mut out = Vec::new();
    let mut chars = s.char_indices().peekable();
    while let Some(&(i, c)) = chars.peek() {
        if c == ' ' {
            chars.next();
        } else if c == '(' {
            out.push(Token::Open);
            chars.next();
        } else if c == ')' {
            out.push(Token::Close);
            chars.next();
        } else if is_id_char(c) {
            let mut end = i;
            while let Some(&(j, d)) = chars.peek() {
                if is_id_char(d) || d == ':' || d == '+' {
                    end = j + d.len_utf8();
                    chars.next();
                } else {
                    break;
                }
            }
            let word = &s[i..end];
            // the operators in capitals only: `and`, `or` and `with` are no operators (3.2.2)
            out.push(match word {
                "AND" => Token::And,
                "OR" => Token::Or,
                "WITH" => Token::With,
                _ => Token::Id(word.to_string()),
            });
        } else {
            return Err(format!("the character {c:?} has no place in a license expression"));
        }
    }
    Ok(out)
}

struct P {
    t: Vec<Token>,
    i: usize,
    out: Expression,
}

impl P {
    fn peek(&self) -> Option<&Token> {
        self.t.get(self.i)
    }

    /// The whole expression, in one pass without recursion, so that no nesting of parentheses
    /// can exhaust the stack (chapter 11): an operand (`(`… or an identifier, with `WITH` and an
    /// exception) is due after `(`, `AND` and `OR`; after an operand, `AND`, `OR` or `)`.
    fn expr(&mut self) -> Result<(), String> {
        let mut depth: usize = 0;
        let mut operand_due = true;
        while let Some(t) = self.t.get(self.i).cloned() {
            if operand_due {
                match t {
                    Token::Open => {
                        depth += 1;
                        self.i += 1;
                    }
                    Token::Id(id) => {
                        self.i += 1;
                        self.simple(&id)?;
                        if self.peek() == Some(&Token::With) {
                            self.i += 1;
                            // an identifier of an exception, as an id-string of SPDX is written:
                            // not NONE, NOASSERTION, a DocumentRef or a lone dot (Gemini R7-14)
                            match self.t.get(self.i).cloned() {
                                Some(Token::Id(e))
                                    if is_idstring(&e) && !special(&e) && !e.starts_with("LicenseRef-") =>
                                {
                                    self.i += 1;
                                    self.out.exceptions.push(e);
                                }
                                _ => return Err("an exception identifier follows WITH".into()),
                            }
                        }
                        operand_due = false;
                    }
                    _ => return Err("a license identifier or '(' is expected".into()),
                }
            } else {
                match t {
                    Token::And | Token::Or => {
                        operand_due = true;
                        self.i += 1;
                    }
                    Token::Close if depth > 0 => {
                        depth -= 1;
                        self.i += 1;
                    }
                    _ => return Err("the expression goes on after its end".into()),
                }
            }
        }
        if operand_due {
            return Err("a license identifier or '(' is expected".into());
        }
        if depth > 0 {
            return Err("a '(' is not closed".into());
        }
        Ok(())
    }

    fn simple(&mut self, id: &str) -> Result<(), String> {
        if !is_idstring(id.strip_suffix('+').unwrap_or(id)) && !id.contains(':') {
            return Err(format!("'{id}' is not a license identifier"));
        }
        if id.starts_with("DocumentRef-") {
            return Err("DocumentRef- points outside the object and is not allowed".into());
        }
        if id == "NONE" || id == "NOASSERTION" {
            return Err(format!("{id} is not a license expression"));
        }
        if id.contains(':') {
            return Err(format!("'{id}' is not a license identifier"));
        }
        if let Some(rest) = id.strip_prefix("LicenseRef-") {
            if rest.is_empty() || rest.contains('+') {
                return Err(format!("'{id}' is not a LicenseRef"));
            }
            self.out.refs.push(id.to_string());
            return Ok(());
        }
        let base = id.strip_suffix('+').unwrap_or(id);
        if base.is_empty() || base.contains('+') {
            return Err(format!("'{id}' is not a license identifier"));
        }
        self.out.licenses.push(base.to_string());
        Ok(())
    }
}

/// Parse an expression; `Err` says what is wrong with its syntax.
pub fn parse(s: &str) -> Result<Expression, String> {
    if s.trim().is_empty() {
        return Err("a license expression is not empty".into());
    }
    let mut p = P { t: tokens(s)?, i: 0, out: Expression::default() };
    p.expr()?;
    if p.i != p.t.len() {
        return Err("the expression goes on after its end".into());
    }
    Ok(p.out)
}

/// An id-string of SPDX: letters, digits, `-` and `.`, with at least one letter or digit.
fn is_idstring(s: &str) -> bool {
    !s.is_empty()
        && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.')
        && s.chars().any(|c| c.is_ascii_alphanumeric())
}

/// The words of SPDX that are no identifiers of a license or an exception.
fn special(s: &str) -> bool {
    s == "NONE" || s == "NOASSERTION" || s.starts_with("DocumentRef-")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expressions() {
        for s in [
            "MIT",
            "Apache-2.0 OR MIT",
            "(MIT AND BSD-3-Clause) OR GPL-2.0+",
            "GPL-2.0-only WITH Classpath-exception-2.0",
        ] {
            assert!(parse(s).is_ok(), "{s}");
        }
        assert_eq!(parse("LicenseRef-acme AND CC0-1.0").unwrap().refs, ["LicenseRef-acme"]);
        for s in [
            "",
            "MIT AND",
            "(MIT",
            "MIT Apache-2.0",
            "NONE",
            "DocumentRef-x:LicenseRef-y",
            "MIT/Apache",
            "MIT WITH",
            // review 8, S20 (Gemini R7-14): no exception of these, and no lone dot
            "MIT WITH NONE",
            "MIT WITH NOASSERTION",
            "MIT WITH DocumentRef-x",
            ".",
            "MIT WITH .",
            "MIT AND .",
        ] {
            assert!(parse(s).is_err(), "{s}");
        }
        // the operators in capitals only (3.2.2)
        assert!(parse("MIT and Apache-2.0").is_err() && parse("MIT or Apache-2.0").is_err());
        assert!(parse("(MIT))").is_err() && parse("()").is_err() && parse("MIT ()").is_err());
        // nesting as deep as a manifest can hold, without recursion
        let deep = format!("{}MIT{}", "(".repeat(200_000), ")".repeat(200_000));
        assert!(parse(&deep).is_ok());
        assert!(parse(&"(".repeat(200_000)).is_err());
    }
}
