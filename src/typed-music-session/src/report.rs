//! What a check or a run found, as plain data: owned, `Send`, and serializable, so it can
//! cross to a UI thread, go out as JSON to an editor or an AI, or be printed.
//!
//! Places are given three ways: by module (what imports name), by byte range (what edits
//! use), and by line and column (what people read; 1-based, columns in characters).

use serde::Serialize;
use typed_music_diagnostics::{Catalog, Diagnostic, Phase, Severity, line_column};
use typed_music_eval::Score;
use typed_music_semantics::Program;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Position {
    pub line: usize,
    pub column: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Location {
    pub module: String,
    /// What the file is called: a path, or `<std/core>`.
    pub file: String,
    pub start: usize,
    pub end: usize,
    pub from: Position,
    pub to: Position,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LabelReport {
    pub location: Location,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct EditReport {
    pub location: Location,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FixReport {
    pub message: String,
    pub edits: Vec<EditReport>,
    /// For a candidate the theories ranked: its points in all.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub score: Option<f64>,
    /// Why it has them, biggest first.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub reasons: Vec<ReasonReport>,
}

/// Points a theory gave a candidate, and why, in the report's language.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ReasonReport {
    pub points: f64,
    /// As written: `+3`, `-0.5`.
    pub points_text: String,
    pub theory: String,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SeverityReport {
    Error,
    Warning,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PhaseReport {
    Syntax,
    Semantics,
    Evaluation,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DiagnosticReport {
    pub severity: SeverityReport,
    pub phase: PhaseReport,
    /// The message's catalog key, stable across languages: `evaluation.chord_placeholder`.
    pub code: String,
    pub message: String,
    pub location: Location,
    pub labels: Vec<LabelReport>,
    pub hints: Vec<String>,
    /// Edits that resolve it, best first.
    pub fixes: Vec<FixReport>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Report {
    /// The module checked or run.
    pub entry: String,
    pub diagnostics: Vec<DiagnosticReport>,
    pub errors: usize,
    pub warnings: usize,
    /// Stopped from outside before it finished; what is here is what was found by then.
    pub cancelled: bool,
    /// `main` ran to its end (only ever for a run).
    pub ran: bool,
    /// What `main` played, in order.
    pub scores: Vec<Score>,
    /// What `main` printed, one entry per `print`.
    pub output: Vec<String>,
    /// The diagnostics as a person reads them, in the report's language.
    pub rendered: String,
    /// From a [`crate::Worker`]: how many `SetDocument` / `CloseDocument` commands it had
    /// applied when it made the report. A client that counts what it sent can tell a
    /// report about the text it has now from one about older text.
    pub edits: u64,
}

impl Report {
    pub fn has_errors(&self) -> bool {
        self.errors > 0
    }

    pub(crate) fn build(
        entry: &str,
        program: &Program,
        mut diagnostics: Vec<Diagnostic>,
        language: &str,
    ) -> Report {
        typed_music_diagnostics::sort(&mut diagnostics);
        let catalog = Catalog::for_language(language);
        let reporter = typed_music_diagnostics::Reporter::new(program, language);
        let rendered = if diagnostics.is_empty() {
            String::new()
        } else {
            reporter.render(&mut diagnostics.clone())
        };
        let errors = diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.severity == Severity::Error)
            .count();
        Report {
            entry: entry.to_string(),
            errors,
            warnings: diagnostics.len() - errors,
            diagnostics: diagnostics
                .iter()
                .map(|diagnostic| diagnostic_report(program, &catalog, diagnostic))
                .collect(),
            cancelled: false,
            ran: false,
            scores: Vec::new(),
            output: Vec::new(),
            rendered,
            edits: 0,
        }
    }
}

pub(crate) fn location(program: &Program, file: u32, span: &std::ops::Range<usize>) -> Location {
    let unit = &program.units[file as usize];
    let source = unit.ast.source();
    let (line, column) = line_column(source, span.start);
    let (end_line, end_column) = line_column(source, span.end);
    Location {
        module: unit.module.clone(),
        file: unit.display_name.clone(),
        start: span.start,
        end: span.end,
        from: Position { line, column },
        to: Position {
            line: end_line,
            column: end_column,
        },
    }
}

fn diagnostic_report(program: &Program, catalog: &Catalog, diagnostic: &Diagnostic) -> DiagnosticReport {
    DiagnosticReport {
        severity: match diagnostic.severity {
            Severity::Error => SeverityReport::Error,
            Severity::Warning => SeverityReport::Warning,
        },
        phase: match diagnostic.phase {
            Phase::Syntax => PhaseReport::Syntax,
            Phase::Semantics => PhaseReport::Semantics,
            Phase::Evaluation => PhaseReport::Evaluation,
        },
        code: diagnostic.message.key.to_string(),
        message: catalog.render(&diagnostic.message),
        location: location(program, diagnostic.file, &diagnostic.span),
        labels: diagnostic
            .labels
            .iter()
            .map(|label| LabelReport {
                location: location(program, label.file, &label.span),
                message: catalog.render(&label.message),
            })
            .collect(),
        hints: diagnostic.hints.iter().map(|hint| catalog.render(hint)).collect(),
        fixes: diagnostic
            .fixes
            .iter()
            .map(|fix| FixReport {
                message: catalog.render(&fix.message),
                edits: fix
                    .edits
                    .iter()
                    .map(|edit| EditReport {
                        location: location(program, edit.file, &edit.span),
                        text: edit.text.clone(),
                    })
                    .collect(),
                score: fix.score.map(|points| points.to_f64()),
                reasons: fix
                    .reasons
                    .iter()
                    .map(|reason| ReasonReport {
                        points: reason.points.to_f64(),
                        points_text: reason.points.to_string(),
                        theory: reason.theory.clone(),
                        message: catalog.render(&reason.message),
                    })
                    .collect(),
            })
            .collect(),
    }
}
