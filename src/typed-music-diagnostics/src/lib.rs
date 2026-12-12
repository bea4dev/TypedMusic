//! What the compiler has to say, before it is said in any language.
//!
//! A [`Diagnostic`] names *where* (a file and a byte span) and *what* (a [`Message`]: a
//! key into the message catalog plus the values that fill its holes). The text a person
//! reads is produced later by a [`Catalog`] for the language they asked for --
//! `messages/en.toml`, `messages/ja.toml` -- so the phases that find problems know
//! nothing about wording, and a translation is a file, not a code change.
//!
//! [`Reporter`] renders diagnostics for a reader: the message, the file and line, and a
//! source excerpt with the span marked. It reads no environment and does no I/O; which
//! language to use and where the files come from is the caller's business.

use std::borrow::Cow;
use std::ops::Range;

mod catalog;
mod localized;
mod render;

pub use catalog::{Catalog, LANGUAGES, language_from_locale};
pub use localized::{Localized, language_matches};
pub use render::{Reporter, Sources, line_column};

/// A catalog key with the values for its placeholders: `{expected}` in the template is
/// filled from the argument named `expected`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Message {
    pub key: Cow<'static, str>,
    pub args: Vec<(Cow<'static, str>, String)>,
}

impl Message {
    pub fn key(key: impl Into<Cow<'static, str>>) -> Self {
        Message {
            key: key.into(),
            args: Vec::new(),
        }
    }

    pub fn arg(mut self, name: impl Into<Cow<'static, str>>, value: impl ToString) -> Self {
        self.args.push((name.into(), value.to_string()));
        self
    }

    /// An argument a program wrote in several languages: the catalog picks the one it
    /// renders in, or English.
    pub fn localized(mut self, name: impl Into<Cow<'static, str>>, text: &Localized) -> Self {
        self.args.push((name.into(), text.encode()));
        self
    }

    /// A message that is just text a program wrote: `ui.text`.
    pub fn text(text: &Localized) -> Self {
        Message::key("ui.text").localized("text", text)
    }

    /// A list argument, joined the way the catalog's `ui.list_separator` says.
    pub fn list(mut self, name: impl Into<Cow<'static, str>>, values: &[String]) -> Self {
        self.args
            .push((name.into(), values.join(catalog::LIST_SEPARATOR_MARK)));
        self
    }

    /// The value of an argument, for tests and tools that inspect messages.
    pub fn argument(&self, name: &str) -> Option<&str> {
        self.args
            .iter()
            .find(|(candidate, _)| candidate == name)
            .map(|(_, value)| value.as_str())
    }
}

/// The English text: what tests and logs see without choosing a language.
impl std::fmt::Display for Message {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        static ENGLISH: std::sync::OnceLock<Catalog> = std::sync::OnceLock::new();
        let catalog = ENGLISH.get_or_init(|| Catalog::for_language("en"));
        f.write_str(&catalog.render(self))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Severity {
    Error,
    Warning,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Phase {
    Syntax,
    Semantics,
    Evaluation,
}

/// A second place a diagnostic points at (`first declared here`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Label {
    pub file: u32,
    pub span: Range<usize>,
    pub message: Message,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    pub severity: Severity,
    pub phase: Phase,
    /// Index into the compilation's file list.
    pub file: u32,
    pub span: Range<usize>,
    pub message: Message,
    pub labels: Vec<Label>,
    /// Suggestions, shown after the excerpt.
    pub hints: Vec<Message>,
    /// Edits that would resolve the diagnostic, best first: what an editor offers as
    /// quick fixes.
    pub fixes: Vec<Fix>,
}

/// One replacement in one file.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TextEdit {
    pub file: u32,
    pub span: Range<usize>,
    pub text: String,
}

/// A way to resolve a diagnostic: what it does, and the edits that do it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Fix {
    pub message: Message,
    pub edits: Vec<TextEdit>,
    /// For a candidate the theories ranked: its total.
    pub score: Option<Points>,
    /// Why it got its score, as the theories said.
    pub reasons: Vec<Reason>,
}

/// A score, kept in hundredths so that it compares and hashes exactly.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Points(pub i64);

impl Points {
    pub fn from_f64(points: f64) -> Points {
        Points((points * 100.0).round() as i64)
    }

    pub fn to_f64(self) -> f64 {
        self.0 as f64 / 100.0
    }
}

/// `+3`, `-0.5`, `0`: signed, with no more decimals than it needs.
impl std::fmt::Display for Points {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let sign = match self.0.signum() {
            1 => "+",
            -1 => "-",
            _ => "",
        };
        let whole = self.0.abs() / 100;
        let fraction = self.0.abs() % 100;
        match fraction {
            0 => write!(f, "{sign}{whole}"),
            _ if fraction % 10 == 0 => write!(f, "{sign}{whole}.{}", fraction / 10),
            _ => write!(f, "{sign}{whole}.{fraction:02}"),
        }
    }
}

/// One part of a candidate's score: how many points a theory gave, and why.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Reason {
    pub points: Points,
    /// The theory that gave it, as it is written: `InKey`.
    pub theory: String,
    pub message: Message,
}

impl Fix {
    /// A fix that replaces one span.
    pub fn replace(message: Message, file: u32, span: Range<usize>, text: impl Into<String>) -> Self {
        Fix {
            message,
            edits: vec![TextEdit {
                file,
                span,
                text: text.into(),
            }],
            score: None,
            reasons: Vec::new(),
        }
    }

    /// The same fix, with the score the theories gave it and their reasons.
    pub fn scored(mut self, score: Points, reasons: Vec<Reason>) -> Self {
        self.score = Some(score);
        self.reasons = reasons;
        self
    }
}

impl Diagnostic {
    pub fn new(
        severity: Severity,
        phase: Phase,
        file: u32,
        span: Range<usize>,
        message: Message,
    ) -> Self {
        Diagnostic {
            severity,
            phase,
            file,
            span,
            message,
            labels: Vec::new(),
            hints: Vec::new(),
            fixes: Vec::new(),
        }
    }

    pub fn pointing_at(mut self, file: u32, span: Range<usize>, message: Message) -> Self {
        self.labels.push(Label {
            file,
            span,
            message,
        });
        self
    }

    pub fn with_hint(mut self, hint: Message) -> Self {
        self.hints.push(hint);
        self
    }

    pub fn with_fix(mut self, fix: Fix) -> Self {
        self.fixes.push(fix);
        self
    }

    /// The order diagnostics are reported in: by file, then position, then phase, then
    /// wording, so the same sources always print the same list.
    pub fn sort_key(&self) -> (u32, usize, usize, Phase, String) {
        (
            self.file,
            self.span.start,
            self.span.end,
            self.phase,
            self.message.key.to_string(),
        )
    }
}

/// Puts diagnostics into their reporting order.
pub fn sort(diagnostics: &mut [Diagnostic]) {
    diagnostics.sort_by_cached_key(Diagnostic::sort_key);
}
