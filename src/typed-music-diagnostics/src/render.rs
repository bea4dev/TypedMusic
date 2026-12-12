//! Turns diagnostics into text for a person.
//!
//! ```text
//! error: expected `int`, found `string`
//!   --> main.tm:3:13
//!    |
//!  3 | let x: int = "a"
//!    |              ^^^
//!    = hint: ...
//! ```

use std::fmt::Write;
use std::ops::Range;

use crate::{Catalog, Diagnostic, Severity};

/// Where the reporter gets file names and text from.
pub trait Sources {
    fn name(&self, file: u32) -> &str;
    fn text(&self, file: u32) -> &str;
}

/// The 1-based line and column (in characters) of a byte offset.
pub fn line_column(source: &str, byte: usize) -> (usize, usize) {
    let byte = floor_char_boundary(source, byte.min(source.len()));
    let before = &source[..byte];
    let line = before.matches('\n').count() + 1;
    let line_start = before.rfind('\n').map(|index| index + 1).unwrap_or(0);
    let column = source[line_start..byte].chars().count() + 1;
    (line, column)
}

fn floor_char_boundary(source: &str, mut byte: usize) -> usize {
    while byte > 0 && !source.is_char_boundary(byte) {
        byte -= 1;
    }
    byte
}

pub struct Reporter<'a> {
    sources: &'a dyn Sources,
    catalog: Catalog,
}

impl<'a> Reporter<'a> {
    pub fn new(sources: &'a dyn Sources, language: &str) -> Self {
        Reporter {
            sources,
            catalog: Catalog::for_language(language),
        }
    }

    pub fn catalog(&self) -> &Catalog {
        &self.catalog
    }

    /// Every diagnostic, sorted, followed by a count line.
    pub fn render(&self, diagnostics: &mut [Diagnostic]) -> String {
        crate::sort(diagnostics);
        let mut out = String::new();
        for diagnostic in diagnostics.iter() {
            out.push_str(&self.render_one(diagnostic));
            out.push('\n');
        }
        let errors = diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.severity == Severity::Error)
            .count();
        let warnings = diagnostics.len() - errors;
        if errors > 0 || warnings > 0 {
            let message = crate::Message::key("ui.summary")
                .arg("errors", errors)
                .arg("warnings", warnings);
            out.push_str(&self.catalog.render(&message));
            out.push('\n');
        }
        out
    }

    pub fn render_one(&self, diagnostic: &Diagnostic) -> String {
        let heading = match diagnostic.severity {
            Severity::Error => "ui.error_heading",
            Severity::Warning => "ui.warning_heading",
        };
        let mut out = String::new();
        let _ = writeln!(
            out,
            "{}: {}",
            self.catalog.text(heading).unwrap_or("error"),
            self.catalog.render(&diagnostic.message)
        );
        self.excerpt(&mut out, diagnostic.file, &diagnostic.span, None);
        for label in &diagnostic.labels {
            let text = self.catalog.render(&label.message);
            self.excerpt(&mut out, label.file, &label.span, Some(&text));
        }
        for hint in &diagnostic.hints {
            let _ = writeln!(
                out,
                "   = {}: {}",
                self.catalog.text("ui.hint_heading").unwrap_or("hint"),
                self.catalog.render(hint)
            );
        }
        for fix in &diagnostic.fixes {
            let _ = writeln!(
                out,
                "   = {}: {}",
                self.catalog.text("ui.fix_heading").unwrap_or("fix"),
                self.catalog.render(&fix.message)
            );
        }
        out
    }

    fn excerpt(&self, out: &mut String, file: u32, span: &Range<usize>, note: Option<&str>) {
        let source = self.sources.text(file);
        let (line, column) = line_column(source, span.start);
        let _ = writeln!(out, "  --> {}:{}:{}", self.sources.name(file), line, column);

        let start = floor_char_boundary(source, span.start.min(source.len()));
        let line_start = source[..start].rfind('\n').map(|index| index + 1).unwrap_or(0);
        let line_end = source[start..]
            .find('\n')
            .map(|index| start + index)
            .unwrap_or(source.len());
        let text = &source[line_start..line_end];
        let end = floor_char_boundary(source, span.end.clamp(start, line_end));

        let number = line.to_string();
        let gutter = " ".repeat(number.len());
        let padding = source[line_start..start].chars().count();
        let width = source[start..end].chars().count().max(1);
        let _ = writeln!(out, " {gutter} |");
        let _ = writeln!(out, " {number} | {text}");
        let _ = write!(
            out,
            " {gutter} | {}{}",
            " ".repeat(padding),
            "^".repeat(width)
        );
        match note {
            Some(note) => {
                let _ = writeln!(out, " {note}");
            }
            None => out.push('\n'),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Message, Phase};

    struct One(&'static str);

    impl Sources for One {
        fn name(&self, _: u32) -> &str {
            "main.tm"
        }
        fn text(&self, _: u32) -> &str {
            self.0
        }
    }

    #[test]
    fn lines_and_columns_are_one_based() {
        assert_eq!(line_column("ab\ncd", 0), (1, 1));
        assert_eq!(line_column("ab\ncd", 4), (2, 2));
        assert_eq!(line_column("あい\nう", 3), (1, 2));
    }

    #[test]
    fn renders_an_excerpt() {
        let sources = One("const x = 1\nlet y: int = \"a\"\n");
        let reporter = Reporter::new(&sources, "en");
        let diagnostic = Diagnostic::new(
            Severity::Error,
            Phase::Semantics,
            0,
            25..28,
            Message::key("no.such.key"),
        );
        let text = reporter.render_one(&diagnostic);
        assert!(text.contains("main.tm:2:14"), "{text}");
        assert!(text.contains("             ^^^"), "{text}");
    }
}
