//! Literals, including the tagged ones: `key"Cb major"`, `chord"C#m7"`, `note"Eb5"`.

use std::ops::Range;

use typed_music_parser::ast::{ChordRoot, Literal, Tone};
use typed_music_parser::music::{NoteText, parse_chord_symbol, parse_note, parse_pitch_class};

use super::{Checker, Expect};
use crate::error::SemanticErrorKind;
use crate::semantics::resolve::parse_integer;
use crate::types::Type;

/// The modes a key may name: `C major`, `D dorian`, `A harmonic_minor`.
pub const MODES: &[&str] = &[
    "major",
    "minor",
    "ionian",
    "dorian",
    "phrygian",
    "lydian",
    "mixolydian",
    "aeolian",
    "locrian",
    "harmonic_minor",
    "melodic_minor",
];

impl<'c, 'a, 'ast> Checker<'c, 'a, 'ast> {
    pub(super) fn check_literal(&mut self, literal: &Literal<'ast>, expect: &Expect) -> Type {
        let lang = self.cx.lang;
        match literal {
            Literal::Integer(text) => {
                if parse_integer(text.value).is_none() {
                    self.error(SemanticErrorKind::InvalidIntegerLiteral, text.span.clone());
                }
                let _ = expect;
                self.infer.fresh_integral()
            }
            Literal::Real(text) => {
                if text.value.replace('_', "").parse::<f64>().is_err() {
                    self.error(SemanticErrorKind::InvalidRealLiteral, text.span.clone());
                }
                lang.real()
            }
            Literal::String(text) => {
                self.check_escapes(text.value, text.span.start);
                // where a `Text` is wanted, the literal is one, with only English: the
                // evaluator reads that from the literal's recorded type
                let wants_text = expect
                    .ty()
                    .map(|ty| self.infer.shallow(ty))
                    .is_some_and(|ty| matches!(ty, Type::Named { symbol, .. } if symbol == lang.text));
                if wants_text {
                    return Type::named(lang.text);
                }
                lang.string()
            }
            Literal::Bool(_) => lang.bool(),
            Literal::None(_) => {
                let inner = self.infer.fresh();
                lang.optional(inner)
            }
            Literal::Tagged { tag, content, .. } => {
                self.check_escapes(content.value, content.span.start);
                let text = content
                    .value
                    .strip_prefix('"')
                    .and_then(|rest| rest.strip_suffix('"'))
                    .unwrap_or(content.value);
                let offset = content.span.start + 1;
                let span = content.span.clone();
                match tag.value {
                    "key" => {
                        self.check_key_text(text, offset, &span);
                        Type::named(lang.key)
                    }
                    "chord" => {
                        match parse_chord_symbol(text, offset) {
                            Ok(symbol)
                                if matches!(symbol.root, ChordRoot::Pitch(_))
                                    && !matches!(symbol.slash, Some(ChordRoot::Degree(_))) => {}
                            _ => self.error(
                                SemanticErrorKind::InvalidChordLiteral {
                                    text: text.to_string(),
                                },
                                span,
                            ),
                        }
                        Type::named(lang.chord)
                    }
                    "note" => {
                        match parse_note(text, offset) {
                            Ok(NoteText::Tone(Tone::Note(_))) => {}
                            _ => self.error(
                                SemanticErrorKind::InvalidNoteLiteral {
                                    text: text.to_string(),
                                },
                                span,
                            ),
                        }
                        Type::named(lang.note)
                    }
                    other => {
                        self.error(
                            SemanticErrorKind::UnknownTag {
                                tag: other.to_string(),
                            },
                            tag.span.clone(),
                        );
                        Type::Error
                    }
                }
            }
        }
    }

    /// `Cb major`: a pitch class and a mode.
    fn check_key_text(&mut self, text: &str, offset: usize, span: &Range<usize>) {
        let mut words = text.split_whitespace();
        let (Some(tonic), Some(mode), None) = (words.next(), words.next(), words.next()) else {
            self.error(
                SemanticErrorKind::InvalidKey {
                    text: text.to_string(),
                },
                span.clone(),
            );
            return;
        };
        if parse_pitch_class(tonic, offset).is_none() {
            self.error(
                SemanticErrorKind::InvalidKey {
                    text: text.to_string(),
                },
                span.clone(),
            );
            return;
        }
        if !MODES.contains(&mode) {
            self.error(
                SemanticErrorKind::UnknownMode {
                    mode: mode.to_string(),
                },
                span.clone(),
            );
        }
    }

    /// Reports escapes other than `\n \t \r \0 \\ \" \'` and `\u{...}`.
    fn check_escapes(&mut self, quoted: &str, start: usize) {
        let mut chars = quoted.char_indices().peekable();
        while let Some((index, c)) = chars.next() {
            if c != '\\' {
                continue;
            }
            let Some((next_index, next)) = chars.next() else {
                break;
            };
            let valid = match next {
                'n' | 't' | 'r' | '0' | '\\' | '"' | '\'' => true,
                'u' => {
                    let rest = &quoted[next_index + 1..];
                    match rest.strip_prefix('{').and_then(|rest| rest.find('}').map(|end| &rest[..end])) {
                        Some(hex)
                            if !hex.is_empty()
                                && u32::from_str_radix(hex, 16)
                                    .ok()
                                    .and_then(char::from_u32)
                                    .is_some() =>
                        {
                            for _ in 0..hex.len() + 2 {
                                chars.next();
                            }
                            true
                        }
                        _ => false,
                    }
                }
                _ => false,
            };
            if !valid {
                let end = next_index + next.len_utf8();
                self.error(
                    SemanticErrorKind::InvalidEscape {
                        escape: quoted[index..end].to_string(),
                    },
                    start + index..start + end,
                );
            }
        }
    }
}
