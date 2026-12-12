//! Run-time values.
//!
//! Values have value semantics: assigning one, passing it, or putting it in an array
//! copies it, as far as the program can tell. Underneath, compound values share their
//! contents through `Arc` and copy them only when one of the sharers changes them
//! (`Arc::make_mut`), so passing a long phrase around costs nothing.
//!
//! `T?` has no wrapper: a value of `T?` is either [`Value::None`] or a value of `T`.

use std::collections::HashMap;
use std::fmt::Write;
use std::ops::Range;
use std::sync::Arc;

use typed_music_parser::ast::LambdaExpression;
use typed_music_semantics::{FileId, LocalId, Rational, SymbolId, Type};
use typed_music_semantics::types::Substitution;

use crate::music::{ChordsValue, KeyValue, NoteValue, PhraseValue, Pitch};
use crate::score::InstrumentSpec;

/// A place in the sources: what a value was written at.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Source {
    pub file: FileId,
    pub span: Range<usize>,
}

#[derive(Debug, Clone)]
pub enum Value<'ast> {
    Unit,
    Bool(bool),
    Int(i64),
    Rational(Rational),
    Real(f64),
    String(Arc<str>),
    /// `none`
    None,
    Array(Arc<Vec<Value<'ast>>>),
    /// `[k: v]`: the entries in the order their keys were first added. Looked up by
    /// `==`, so any value can be a key; the maps a program writes are small.
    Map(Arc<Vec<(Value<'ast>, Value<'ast>)>>),
    /// `start..end`
    Range(i64, i64),
    Struct(Arc<StructValue<'ast>>),
    Enum(Arc<EnumValue<'ast>>),
    PitchClass(Pitch),
    Note(NoteValue),
    Key(KeyValue),
    /// `(numerator, denominator)`
    Meter(i64, i64),
    Chords(Arc<ChordsValue<'ast>>),
    Phrase(Arc<PhraseValue<'ast>>),
    Instrument(Arc<InstrumentSpec>),
    Function(Arc<FunctionValue<'ast>>),
}

/// A value of a `type` with fields.
#[derive(Debug, Clone)]
pub struct StructValue<'ast> {
    /// The type, generic arguments included.
    pub ty: Type,
    /// In declaration order.
    pub fields: Vec<Value<'ast>>,
    /// Where the evaluator made it from, if it made it from music written in the
    /// sources (a `ChordEvent` of a progression). Not visible to programs, and ignored by
    /// `==`; it lets an event a program passed through keep pointing at its notes.
    pub origin: Option<Source>,
}

#[derive(Debug, Clone)]
pub struct EnumValue<'ast> {
    pub ty: Type,
    pub variant: SymbolId,
    pub payload: Vec<Value<'ast>>,
}

#[derive(Debug, Clone)]
pub enum FunctionValue<'ast> {
    /// A declared function or method. A method taken from a value carries it.
    Declared {
        symbol: SymbolId,
        substitution: Substitution,
        receiver: Option<Value<'ast>>,
    },
    /// A variant with a payload, used as a function: `Shape.Circle`.
    Variant { ty: Type, variant: SymbolId },
    Closure(Closure<'ast>),
}

/// A lambda and what it captured. Captures are copies: a lambda sees the values its
/// surroundings had when it was made.
#[derive(Debug, Clone)]
pub struct Closure<'ast> {
    pub lambda: &'ast LambdaExpression<'ast, 'ast>,
    pub file: FileId,
    pub locals: Arc<HashMap<LocalId, Value<'ast>>>,
    pub this: Option<Box<Value<'ast>>>,
    pub substitution: Arc<Substitution>,
}

impl<'ast> Value<'ast> {
    pub fn string(text: impl Into<Arc<str>>) -> Self {
        Value::String(text.into())
    }

    pub fn array(values: Vec<Value<'ast>>) -> Self {
        Value::Array(Arc::new(values))
    }

    /// A map from entries; a key given twice keeps the later value, at the first place.
    pub fn map(entries: impl IntoIterator<Item = (Value<'ast>, Value<'ast>)>) -> Self {
        let mut map: Vec<(Value<'ast>, Value<'ast>)> = Vec::new();
        for (key, value) in entries {
            match map.iter_mut().find(|(existing, _)| *existing == key) {
                Some(entry) => entry.1 = value,
                None => map.push((key, value)),
            }
        }
        Value::Map(Arc::new(map))
    }

    pub fn as_map(&self) -> Option<&[(Value<'ast>, Value<'ast>)]> {
        match self {
            Value::Map(entries) => Some(entries),
            _ => None,
        }
    }

    pub fn optional(value: Option<Value<'ast>>) -> Self {
        value.unwrap_or(Value::None)
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Value::Bool(value) => Some(*value),
            _ => None,
        }
    }

    pub fn as_int(&self) -> Option<i64> {
        match self {
            Value::Int(value) => Some(*value),
            _ => None,
        }
    }

    /// An `int` or a `rational`, as a fraction.
    pub fn as_rational(&self) -> Option<Rational> {
        match self {
            Value::Int(value) => Some(Rational::integer(*value)),
            Value::Rational(value) => Some(*value),
            _ => None,
        }
    }

    pub fn as_real(&self) -> Option<f64> {
        match self {
            Value::Real(value) => Some(*value),
            Value::Int(value) => Some(*value as f64),
            Value::Rational(value) => Some(value.to_f64()),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::String(text) => Some(text),
            _ => None,
        }
    }

    pub fn as_array(&self) -> Option<&[Value<'ast>]> {
        match self {
            Value::Array(values) => Some(values),
            _ => None,
        }
    }

    pub fn as_struct(&self) -> Option<&StructValue<'ast>> {
        match self {
            Value::Struct(value) => Some(value),
            _ => None,
        }
    }

    pub fn is_none(&self) -> bool {
        matches!(self, Value::None)
    }

    /// `T?` as an `Option`.
    pub fn as_optional(&self) -> Option<&Value<'ast>> {
        match self {
            Value::None => None,
            value => Some(value),
        }
    }
}

/// `==`: structural, numbers by value across `int` and `rational`. Functions are never
/// equal (the checker does not let them be compared).
impl PartialEq for Value<'_> {
    fn eq(&self, other: &Self) -> bool {
        use Value::*;
        match (self, other) {
            (Unit, Unit) | (None, None) => true,
            (Bool(a), Bool(b)) => a == b,
            (Int(_) | Rational(_), Int(_) | Rational(_)) => self.as_rational() == other.as_rational(),
            (Real(a), Real(b)) => a == b,
            (String(a), String(b)) => a == b,
            (Array(a), Array(b)) => a == b,
            // order does not matter
            (Map(a), Map(b)) => {
                a.len() == b.len()
                    && a.iter().all(|(key, value)| b.iter().any(|(k, v)| k == key && v == value))
            }
            (Range(a, b), Range(c, d)) => a == c && b == d,
            (Struct(a), Struct(b)) => a.ty.symbol() == b.ty.symbol() && a.fields == b.fields,
            (Enum(a), Enum(b)) => a.variant == b.variant && a.payload == b.payload,
            (PitchClass(a), PitchClass(b)) => a == b,
            (Note(a), Note(b)) => a == b,
            (Key(a), Key(b)) => a == b,
            (Meter(a, b), Meter(c, d)) => a == c && b == d,
            (Chords(a), Chords(b)) => Arc::ptr_eq(a, b) || a.events_equal(b),
            (Phrase(a), Phrase(b)) => Arc::ptr_eq(a, b) || a.events_equal(b),
            (Instrument(a), Instrument(b)) => a == b,
            _ => false,
        }
    }
}

/// How a value is written by `to_string` and in diagnostics.
pub fn describe(value: &Value, out: &mut String) {
    match value {
        Value::Unit => out.push_str("()"),
        Value::Bool(value) => {
            let _ = write!(out, "{value}");
        }
        Value::Int(value) => {
            let _ = write!(out, "{value}");
        }
        Value::Rational(value) => {
            let _ = write!(out, "{value}");
        }
        Value::Real(value) => out.push_str(&real_text(*value)),
        Value::String(text) => out.push_str(text),
        Value::None => out.push_str("none"),
        Value::Array(values) => {
            out.push('[');
            for (index, value) in values.iter().enumerate() {
                if index > 0 {
                    out.push_str(", ");
                }
                describe(value, out);
            }
            out.push(']');
        }
        Value::Map(entries) => {
            if entries.is_empty() {
                out.push_str("[:]");
                return;
            }
            out.push('[');
            for (index, (key, value)) in entries.iter().enumerate() {
                if index > 0 {
                    out.push_str(", ");
                }
                describe(key, out);
                out.push_str(": ");
                describe(value, out);
            }
            out.push(']');
        }
        Value::Range(start, end) => {
            let _ = write!(out, "{start}..{end}");
        }
        Value::Struct(_) => out.push_str("{...}"),
        Value::Enum(_) => out.push_str("<enum>"),
        Value::PitchClass(pitch) => out.push_str(&pitch.name()),
        Value::Note(note) => out.push_str(&note.name()),
        Value::Key(key) => out.push_str(&key.name()),
        Value::Meter(numerator, denominator) => {
            let _ = write!(out, "{numerator}/{denominator}");
        }
        Value::Chords(_) => out.push_str("<chords>"),
        Value::Phrase(_) => out.push_str("<phrase>"),
        Value::Instrument(_) => out.push_str("<instrument>"),
        Value::Function(_) => out.push_str("<function>"),
    }
}

/// `1.0`, `0.25`, `1e300`: always with a point or an exponent, so it reads as a `real`.
pub fn real_text(value: f64) -> String {
    let text = format!("{value}");
    if text.contains(['.', 'e', 'E', 'N', 'i']) {
        text
    } else {
        format!("{text}.0")
    }
}
