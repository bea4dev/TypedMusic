//! What can go wrong while a program is evaluated, and how it is reported.
//!
//! Every problem becomes a [`Diagnostic`] of the evaluation phase. A run-time error
//! points at the expression that failed and, as labels, at the calls that led there,
//! innermost first.

use std::ops::Range;

use typed_music_diagnostics::{Diagnostic, Fix, Localized, Message, Phase, Severity};
use typed_music_semantics::FileId;

#[derive(Debug, Clone, PartialEq)]
pub enum EvalErrorKind {
    // ---- run-time errors ----------------------------------------------------
    UnwrapNone,
    IndexOutOfBounds { index: i64, len: usize },
    DivisionByZero,
    Overflow,
    /// The evaluation took more steps than it may.
    OutOfFuel { limit: u64 },
    /// Calls nested deeper than they may.
    StackOverflow { limit: usize },
    InvalidRepeatCount { count: i64 },
    InvalidOctave { octave: i64 },
    NoteOutOfRange { note: String },
    InvalidTempo { tempo: i64 },
    /// The evaluation was cancelled from outside. Never reported.
    Cancelled,
    /// What failed was reported where it failed (a constant something else needs).
    /// Never reported.
    AlreadyReported,
    /// A part of the syntax tree the checker already reported, or something the checker
    /// should have ruled out. Only seen when evaluating despite earlier errors.
    NotEvaluable,

    // ---- music --------------------------------------------------------------
    UnknownChordQuality { body: String, suggestion: Option<String> },
    InvalidTension { text: String },
    DegreeWithoutKey,
    ChordPlaceholder { candidates: Vec<String> },
    NotePlaceholder { candidates: Vec<String> },

    // ---- theories -----------------------------------------------------------
    TheoryViolation { theory: String, message: Localized, severity: Severity },
    /// A theory itself failed while checking; the failure is a separate diagnostic.
    TheoryFailed { theory: String },

    // ---- running ------------------------------------------------------------
    MissingMain,
    MainHasParameters,
    NotPlayedWithErrors,
    /// A preview asked for something that is not a top-level `chords` / `phrase` constant.
    NotPlayable { name: String },
}

impl EvalErrorKind {
    pub fn message_key(&self) -> &'static str {
        use EvalErrorKind::*;
        match self {
            UnwrapNone => "evaluation.unwrap_none",
            IndexOutOfBounds { .. } => "evaluation.index_out_of_bounds",
            DivisionByZero => "evaluation.division_by_zero",
            Overflow => "evaluation.overflow",
            OutOfFuel { .. } => "evaluation.out_of_fuel",
            StackOverflow { .. } => "evaluation.stack_overflow",
            InvalidRepeatCount { .. } => "evaluation.invalid_repeat_count",
            InvalidOctave { .. } => "evaluation.invalid_octave",
            NoteOutOfRange { .. } => "evaluation.note_out_of_range",
            InvalidTempo { .. } => "evaluation.invalid_tempo",
            Cancelled => "evaluation.cancelled",
            AlreadyReported => "evaluation.not_evaluable",
            NotEvaluable => "evaluation.not_evaluable",
            UnknownChordQuality { .. } => "evaluation.unknown_chord_quality",
            InvalidTension { .. } => "evaluation.invalid_tension",
            DegreeWithoutKey => "evaluation.degree_without_key",
            ChordPlaceholder { .. } => "evaluation.chord_placeholder",
            NotePlaceholder { .. } => "evaluation.note_placeholder",
            TheoryViolation { .. } => "evaluation.theory_violation",
            TheoryFailed { .. } => "evaluation.theory_failed",
            MissingMain => "evaluation.missing_main",
            MainHasParameters => "evaluation.main_has_parameters",
            NotPlayedWithErrors => "evaluation.not_played_with_errors",
            NotPlayable { .. } => "evaluation.not_playable",
        }
    }

    pub fn message(&self) -> Message {
        use EvalErrorKind::*;
        let message = Message::key(self.message_key());
        match self {
            IndexOutOfBounds { index, len } => message.arg("index", index).arg("len", len),
            OutOfFuel { limit } => message.arg("limit", limit),
            StackOverflow { limit } => message.arg("limit", limit),
            InvalidRepeatCount { count } => message.arg("count", count),
            InvalidOctave { octave } => message.arg("octave", octave),
            NoteOutOfRange { note } => message.arg("note", note),
            InvalidTempo { tempo } => message.arg("tempo", tempo),
            UnknownChordQuality { body, .. } => message.arg("body", body),
            InvalidTension { text } => message.arg("text", text),
            TheoryViolation { theory, message: text, .. } => {
                message.arg("theory", theory).localized("message", text)
            }
            TheoryFailed { theory } => message.arg("theory", theory),
            NotPlayable { name } => message.arg("name", name),
            _ => message,
        }
    }

    pub fn hint(&self) -> Option<Message> {
        match self {
            EvalErrorKind::UnknownChordQuality {
                suggestion: Some(name),
                ..
            } => Some(Message::key("evaluation.hint_did_you_mean").arg("name", name)),
            EvalErrorKind::ChordPlaceholder { candidates }
            | EvalErrorKind::NotePlaceholder { candidates }
                if !candidates.is_empty() =>
            {
                Some(Message::key("evaluation.hint_candidates").list("candidates", candidates))
            }
            EvalErrorKind::ChordPlaceholder { .. } | EvalErrorKind::NotePlaceholder { .. } => {
                Some(Message::key("evaluation.hint_no_candidates"))
            }
            EvalErrorKind::OutOfFuel { .. } | EvalErrorKind::StackOverflow { .. } => {
                Some(Message::key("evaluation.hint_infinite_loop"))
            }
            _ => None,
        }
    }

    pub fn severity(&self) -> Severity {
        match self {
            EvalErrorKind::TheoryViolation { severity, .. } => *severity,
            _ => Severity::Error,
        }
    }

    /// Kinds that stop an evaluation without being reported themselves.
    pub fn is_silent(&self) -> bool {
        matches!(self, EvalErrorKind::Cancelled | EvalErrorKind::AlreadyReported)
    }
}

/// The program's own words in a reason, which is always a `ui.text` message.
fn reason_text(message: &Message) -> Localized {
    message
        .argument("text")
        .map(Localized::from_argument)
        .unwrap_or_default()
}

/// One call on the way to an error: where it was called from.
#[derive(Debug, Clone, PartialEq)]
pub struct TraceEntry {
    pub file: FileId,
    pub span: Range<usize>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EvalError {
    pub kind: EvalErrorKind,
    pub file: FileId,
    pub span: Range<usize>,
    /// The calls that led here, innermost first.
    pub trace: Vec<TraceEntry>,
    /// Other places worth pointing at, with what to say there.
    pub labels: Vec<(FileId, Range<usize>, Message)>,
    pub fixes: Vec<Fix>,
}

impl EvalError {
    pub fn new(kind: EvalErrorKind, file: FileId, span: Range<usize>) -> Self {
        EvalError {
            kind,
            file,
            span,
            trace: Vec::new(),
            labels: Vec::new(),
            fixes: Vec::new(),
        }
    }

    pub fn severity(&self) -> Severity {
        self.kind.severity()
    }

    pub fn to_diagnostic(&self) -> Diagnostic {
        let mut diagnostic = Diagnostic::new(
            self.kind.severity(),
            Phase::Evaluation,
            self.file.0,
            self.span.clone(),
            self.kind.message(),
        );
        // a deep recursion would print a page of identical lines
        const SHOWN: usize = 8;
        for entry in self.trace.iter().take(SHOWN) {
            diagnostic = diagnostic.pointing_at(
                entry.file.0,
                entry.span.clone(),
                Message::key("evaluation.called_here"),
            );
        }
        if self.trace.len() > SHOWN {
            diagnostic = diagnostic.with_hint(
                Message::key("evaluation.hint_more_calls").arg("count", self.trace.len() - SHOWN),
            );
        }
        for (file, span, message) in &self.labels {
            diagnostic = diagnostic.pointing_at(file.0, span.clone(), message.clone());
        }
        // with points, the list below says it all
        let scored = self.fixes.iter().any(|fix| fix.score.is_some());
        if let Some(hint) = self.kind.hint()
            && !(scored && hint.key == "evaluation.hint_candidates")
        {
            diagnostic = diagnostic.with_hint(hint);
        }
        // the candidates' points and why: one line each, then a line per reason
        for (rank, fix) in self.fixes.iter().enumerate() {
            let (Some(score), Some(edit)) = (fix.score, fix.edits.first()) else { continue };
            diagnostic = diagnostic.with_hint(
                Message::key("evaluation.hint_candidate")
                    .arg("rank", rank + 1)
                    .arg("text", &edit.text)
                    .arg("points", score),
            );
            for reason in &fix.reasons {
                diagnostic = diagnostic.with_hint(
                    Message::key("evaluation.hint_reason")
                        .arg("points", reason.points)
                        .arg("theory", &reason.theory)
                        .localized("message", &reason_text(&reason.message)),
                );
            }
        }
        for fix in &self.fixes {
            diagnostic = diagnostic.with_fix(fix.clone());
        }
        diagnostic
    }
}
