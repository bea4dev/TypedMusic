//! Literals.

use typed_music_parser::ast::{ChordRoot, Literal, Tone};
use typed_music_parser::music::{NoteText, parse_chord_symbol, parse_note, parse_pitch_class};
use typed_music_semantics::{Rational, Type, parse_integer};

use super::{Frame, Interp, R};
use crate::error::EvalErrorKind;
use crate::music::{KeyValue, NoteValue, Pitch};
use crate::value::Value;

impl<'a, 'ast> Interp<'a, 'ast> {
    pub(crate) fn literal(&mut self, frame: &mut Frame<'ast>, literal: &Literal<'ast>) -> R<'ast, Value<'ast>> {
        let span = literal.span();
        match literal {
            Literal::Integer(text) => {
                let Some(value) = parse_integer(text.value) else {
                    return self.fail(EvalErrorKind::Overflow, frame.file, &span);
                };
                // an integer literal is whichever number type the checker settled on
                let lang = &self.a.lang;
                Ok(match self.type_at(frame, &span).as_ref().and_then(Type::symbol) {
                    Some(symbol) if symbol == lang.real => Value::Real(value as f64),
                    Some(symbol) if symbol == lang.rational => Value::Rational(Rational::integer(value)),
                    _ => Value::Int(value),
                })
            }
            Literal::Real(text) => match text.value.replace('_', "").parse::<f64>() {
                Ok(value) => Ok(Value::Real(value)),
                Err(_) => self.fail(EvalErrorKind::NotEvaluable, frame.file, &span),
            },
            Literal::String(text) => {
                let string = Value::string(unescape(text.value));
                // a literal where a `Text` is wanted is one, in English only
                if self.type_at(frame, &span).as_ref().and_then(Type::symbol) == Some(self.a.lang.text) {
                    return self.make_struct(self.a.lang.text, vec![("en", string)], None);
                }
                Ok(string)
            }
            Literal::Bool(value) => Ok(Value::Bool(value.value)),
            Literal::None(_) => Ok(Value::None),
            Literal::Tagged { tag, content, .. } => {
                let text = unescape(content.value);
                let offset = content.span.start + 1;
                match tag.value {
                    "key" => {
                        let mut words = text.split_whitespace();
                        let key = match (words.next(), words.next(), words.next()) {
                            (Some(tonic), Some(mode), None) => parse_pitch_class(tonic, offset)
                                .and_then(|tonic| KeyValue::from_name(Pitch::from_syntax(&tonic), mode)),
                            _ => None,
                        };
                        match key {
                            Some(key) => Ok(Value::Key(key)),
                            None => self.fail(EvalErrorKind::NotEvaluable, frame.file, &span),
                        }
                    }
                    "note" => match parse_note(&text, offset) {
                        Ok(NoteText::Tone(Tone::Note(note))) => Ok(Value::Note(NoteValue {
                            pitch: Pitch::from_syntax(&note.pitch),
                            octave: note.octave,
                        })),
                        _ => self.fail(EvalErrorKind::NotEvaluable, frame.file, &span),
                    },
                    "chord" => match parse_chord_symbol(&text, offset) {
                        Ok(symbol) if matches!(symbol.root, ChordRoot::Pitch(_)) => {
                            let file = frame.file;
                            self.chord_from_symbol(file, &symbol, None, &content.span)
                        }
                        _ => self.fail(EvalErrorKind::NotEvaluable, frame.file, &span),
                    },
                    _ => self.fail(EvalErrorKind::NotEvaluable, frame.file, &span),
                }
            }
        }
    }
}

/// The text of a string literal: quotes off, escapes decoded. The checker reported any
/// escape it does not know; those are kept as written.
pub(crate) fn unescape(quoted: &str) -> String {
    let inner = quoted
        .strip_prefix('"')
        .and_then(|rest| rest.strip_suffix('"'))
        .unwrap_or(quoted);
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some('0') => out.push('\0'),
            Some('\\') => out.push('\\'),
            Some('"') => out.push('"'),
            Some('\'') => out.push('\''),
            Some('u') if chars.peek() == Some(&'{') => {
                chars.next();
                let hex: String = chars.by_ref().take_while(|c| *c != '}').collect();
                match u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32) {
                    Some(decoded) => out.push(decoded),
                    None => {
                        out.push_str("\\u{");
                        out.push_str(&hex);
                        out.push('}');
                    }
                }
            }
            Some(other) => {
                out.push('\\');
                out.push(other);
            }
            None => out.push('\\'),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::unescape;

    #[test]
    fn escapes() {
        assert_eq!(unescape(r#""a\nb""#), "a\nb");
        assert_eq!(unescape(r#""\u{1F3B5}""#), "🎵");
        assert_eq!(unescape(r#""q\"q""#), "q\"q");
    }
}
