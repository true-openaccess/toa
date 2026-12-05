//! What a check finds: a problem with a stable code and the section of the standard it breaks.

use std::borrow::Cow;

use serde::Serialize;

/// A code or a section of a problem: a fixed string of this tool, or one another tool reported
/// (code review A2: nothing is kept for the rest of the run, as a leaked string would be).
pub type Text = Cow<'static, str>;

/// How bad a finding is. An error makes an object, a list or a library invalid; a warning does not.
/// An info is a hint for people, never a reason to judge anything invalid (such as 8.3, "the same
/// files without a declared lineage").
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    Error,
    Warning,
    Info,
}

/// One finding. `code` is stable once released; `section` is the section of the standard.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Problem {
    pub level: Level,
    pub code: Text,
    pub section: Text,
    /// Where: a path relative to the object, list or library root, with `/` between levels.
    pub path: String,
    pub message: String,
    /// A check of what a file says (the "content" checks of the type specifications): an error
    /// that sealing lets pass when the user forces it (3.5, `-f`). Checks of structure, format and
    /// relations are never forceable.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub forceable: bool,
    /// More about where it is, for `--json` (docs/toa-commands.md 2.6): the object, the host not
    /// allowed, the key and line in a file, the rules table and rule, the type tool that found it.
    #[serde(skip)]
    pub more: More,
}

/// The optional fields of a problem in `--json` (docs/toa-commands.md 2.6).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct More {
    pub object: Option<String>,
    pub host: Option<String>,
    pub key: Option<String>,
    pub line: Option<u64>,
    pub rules: Option<String>,
    pub rule: Option<String>,
    pub tool: Option<String>,
    /// The test of a test plan it is about (`toa-tpl assemble`).
    pub test: Option<String>,
    /// The statistics of a metric to be written, as 16.3 computes them from `samples.csv`, each
    /// as the text to write by rule 9 of 3.2.3, in the order `n`, `failed`, `mean`, `sigma`, `min`,
    /// `max`, those not to be written left out (`toa-evd check`).
    pub statistics: Option<Vec<(String, String)>>,
}

impl Problem {
    pub fn error(
        code: impl Into<Text>,
        section: impl Into<Text>,
        path: impl Into<String>,
        message: impl Into<String>,
    ) -> Self {
        Problem {
            level: Level::Error,
            code: code.into(),
            section: section.into(),
            path: path.into(),
            message: message.into(),
            forceable: false,
            more: More::default(),
        }
    }

    /// An error of content, which sealing lets pass with `-f` (see [`Problem::forceable`]).
    pub fn content(
        code: impl Into<Text>,
        section: impl Into<Text>,
        path: impl Into<String>,
        message: impl Into<String>,
    ) -> Self {
        Problem { forceable: true, ..Problem::error(code, section, path, message) }
    }

    pub fn warning(
        code: impl Into<Text>,
        section: impl Into<Text>,
        path: impl Into<String>,
        message: impl Into<String>,
    ) -> Self {
        Problem {
            level: Level::Warning,
            code: code.into(),
            section: section.into(),
            path: path.into(),
            message: message.into(),
            forceable: false,
            more: More::default(),
        }
    }

    pub fn info(
        code: impl Into<Text>,
        section: impl Into<Text>,
        path: impl Into<String>,
        message: impl Into<String>,
    ) -> Self {
        Problem {
            level: Level::Info,
            code: code.into(),
            section: section.into(),
            path: path.into(),
            message: message.into(),
            forceable: false,
            more: More::default(),
        }
    }

    /// The same problem, said of an object.
    pub fn of(mut self, object: impl Into<String>) -> Self {
        self.more.object = Some(object.into());
        self
    }

    pub fn is_error(&self) -> bool {
        self.level == Level::Error
    }

    /// The same finding as a warning: what sealing with `-f` makes of a forceable error.
    pub fn forced(mut self) -> Self {
        if self.forceable && self.level == Level::Error {
            self.level = Level::Warning;
            self.message.push_str(" (let pass: -f)");
        }
        self
    }
}

impl std::fmt::Display for Problem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let level = match self.level {
            Level::Error => "error",
            Level::Warning => "warning",
            Level::Info => "info",
        };
        // the place in the file too, when it is given apart from the path (2.6)
        let mut at = self.path.clone();
        if !at.is_empty() {
            if let Some(k) = &self.more.key {
                at = format!("{at}:{k}");
            }
            if let Some(l) = self.more.line {
                at = format!("{at}:{l}");
            }
        }
        if at.is_empty() {
            write!(f, "{level}[{}]: {} ({})", self.code, self.message, self.section)
        } else {
            write!(f, "{level}[{}] {at}: {} ({})", self.code, self.message, self.section)
        }
    }
}

/// True when any of the problems is an error.
pub fn has_errors(problems: &[Problem]) -> bool {
    problems.iter().any(Problem::is_error)
}
