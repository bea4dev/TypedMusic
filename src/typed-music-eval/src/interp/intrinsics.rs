//! The functions `std/core` declares without a body.

use std::ops::Range;
use std::sync::Arc;

use typed_music_semantics::types::Substitution;
use typed_music_semantics::{FileId, Rational, SymbolId};

use super::{Interp, R};
use crate::error::EvalErrorKind;
use crate::music::{ChordsValue, KeyValue, MODES, NoteEventData, PhraseValue};
use crate::score::InstrumentSpec;
use crate::value::{Value, describe, real_text};

type Site = (FileId, Range<usize>);

impl<'a, 'ast> Interp<'a, 'ast> {
    pub(super) fn intrinsic(
        &mut self,
        symbol: SymbolId,
        substitution: &Substitution,
        this: Option<Value<'ast>>,
        args: Vec<Value<'ast>>,
        site: &Site,
    ) -> R<'ast, (Value<'ast>, Option<Value<'ast>>)> {
        let _ = substitution;
        let table = &self.a.table;
        let declaration = table.symbol(symbol);
        let owner = declaration
            .parent
            .filter(|parent| table.symbol(*parent).kind.is_type())
            .map(|parent| table.symbol(parent).name)
            .unwrap_or("");
        let name = declaration.name;
        let arg = |index: usize| args.get(index).cloned().unwrap_or(Value::Unit);

        // `var this` methods give back the changed receiver
        if let (Some(Value::Array(values)), "Array") = (&this, owner) {
            match name {
                "push" => {
                    let mut values = values.clone();
                    Arc::make_mut(&mut values).push(arg(0));
                    return Ok((Value::Unit, Some(Value::Array(values))));
                }
                "pop" => {
                    let mut values = values.clone();
                    let popped = Arc::make_mut(&mut values).pop();
                    return Ok((Value::optional(popped), Some(Value::Array(values))));
                }
                _ => {}
            }
        }

        if let (Some(Value::Map(entries)), "Map") = (&this, owner) {
            match name {
                "insert" => {
                    let mut entries = entries.clone();
                    let (key, value) = (arg(0), arg(1));
                    let map = Arc::make_mut(&mut entries);
                    match map.iter_mut().find(|(existing, _)| *existing == key) {
                        Some(entry) => entry.1 = value,
                        None => map.push((key, value)),
                    }
                    return Ok((Value::Unit, Some(Value::Map(entries))));
                }
                "remove" => {
                    let mut entries = entries.clone();
                    let key = arg(0);
                    let map = Arc::make_mut(&mut entries);
                    let removed = map
                        .iter()
                        .position(|(existing, _)| *existing == key)
                        .map(|at| map.remove(at).1);
                    return Ok((Value::optional(removed), Some(Value::Map(entries))));
                }
                _ => {}
            }
        }

        if let (Some(text), "Text", "arg") = (&this, owner, name) {
            let Some(mut localized) = self.localized(text) else {
                return self.unknown(site);
            };
            let hole = format!("{{{}}}", arg(0).as_str().unwrap_or_default());
            let value = arg(1);
            let words = |language: Option<&str>| -> String {
                match self.localized(&value) {
                    Some(inner) => match language {
                        Some(language) => inner.pick(language).to_string(),
                        None => inner.en,
                    },
                    None => {
                        let mut out = String::new();
                        describe(&value, &mut out);
                        out
                    }
                }
            };
            localized.en = localized.en.replace(&hole, &words(None));
            for (language, translation) in &mut localized.translations {
                *translation = translation.replace(&hole, &words(Some(language)));
            }
            return Ok((self.text_value(&localized)?, None));
        }

        let value = match (owner, name, &this) {
            // ---- numbers -------------------------------------------------------------
            ("int", _, Some(Value::Int(value))) => {
                let value = *value;
                match name {
                    "abs" => match value.checked_abs() {
                        Some(value) => Value::Int(value),
                        None => return self.fail(EvalErrorKind::Overflow, site.0, &site.1),
                    },
                    "min" => Value::Int(value.min(arg(0).as_int().unwrap_or(value))),
                    "max" => Value::Int(value.max(arg(0).as_int().unwrap_or(value))),
                    "to_real" => Value::Real(value as f64),
                    "to_rational" => Value::Rational(Rational::integer(value)),
                    "to_string" => Value::string(value.to_string()),
                    _ => return self.unknown(site),
                }
            }
            ("rational", _, Some(this_value)) => {
                let Some(value) = this_value.as_rational() else {
                    return self.unknown(site);
                };
                match name {
                    "numerator" => Value::Int(value.numerator()),
                    "denominator" => Value::Int(value.denominator()),
                    "floor" => Value::Int(value.floor()),
                    "to_real" => Value::Real(value.to_f64()),
                    "to_string" => Value::string(value.to_string()),
                    _ => return self.unknown(site),
                }
            }
            ("real", _, Some(Value::Real(value))) => {
                let value = *value;
                let integer = |interp: &Self, real: f64| {
                    if real.is_finite() && real.abs() < 9.2e18 {
                        Ok(Value::Int(real as i64))
                    } else {
                        interp.fail(EvalErrorKind::Overflow, site.0, &site.1)
                    }
                };
                match name {
                    "abs" => Value::Real(value.abs()),
                    "floor" => integer(self, value.floor())?,
                    "round" => integer(self, value.round())?,
                    "to_string" => Value::string(real_text(value)),
                    _ => return self.unknown(site),
                }
            }
            ("bool", "to_string", Some(Value::Bool(value))) => Value::string(value.to_string()),
            ("string", _, Some(Value::String(text))) => match name {
                "len" => Value::Int(text.chars().count() as i64),
                "is_empty" => Value::Bool(text.is_empty()),
                "contains" => Value::Bool(arg(0).as_str().is_some_and(|part| text.contains(part))),
                "to_string" => Value::String(text.clone()),
                _ => return self.unknown(site),
            },

            // ---- collections --------------------------------------------------------
            ("Map", _, Some(Value::Map(entries))) => {
                let found = |key: &Value<'ast>| entries.iter().find(|(existing, _)| existing == key);
                match name {
                    "len" => Value::Int(entries.len() as i64),
                    "is_empty" => Value::Bool(entries.is_empty()),
                    "get" => Value::optional(found(&arg(0)).map(|(_, value)| value.clone())),
                    "contains_key" => Value::Bool(found(&arg(0)).is_some()),
                    "keys" => Value::array(entries.iter().map(|(key, _)| key.clone()).collect()),
                    "values" => Value::array(entries.iter().map(|(_, value)| value.clone()).collect()),
                    _ => return self.unknown(site),
                }
            }
            ("Array", _, Some(Value::Array(values))) => {
                let values = values.clone();
                match name {
                    "len" => Value::Int(values.len() as i64),
                    "is_empty" => Value::Bool(values.is_empty()),
                    "get" => {
                        let index = arg(0).as_int().unwrap_or(-1);
                        Value::optional(usize::try_from(index).ok().and_then(|i| values.get(i)).cloned())
                    }
                    "first" => Value::optional(values.first().cloned()),
                    "last" => Value::optional(values.last().cloned()),
                    "contains" => {
                        let needle = arg(0);
                        Value::Bool(values.contains(&needle))
                    }
                    "concat" => {
                        let mut joined = (*values).clone();
                        if let Some(other) = arg(0).as_array() {
                            joined.extend(other.iter().cloned());
                        }
                        Value::array(joined)
                    }
                    "map" | "filter" | "any" | "all" => {
                        let f = arg(0);
                        let mut mapped = Vec::new();
                        for value in values.iter() {
                            self.tick(site.0, &site.1)?;
                            let result = self.call_value(&f, vec![value.clone()], site.clone())?;
                            match name {
                                "map" => mapped.push(result),
                                "filter" => {
                                    if result.as_bool() == Some(true) {
                                        mapped.push(value.clone());
                                    }
                                }
                                "any" if result.as_bool() == Some(true) => {
                                    return Ok((Value::Bool(true), None));
                                }
                                "all" if result.as_bool() != Some(true) => {
                                    return Ok((Value::Bool(false), None));
                                }
                                _ => {}
                            }
                        }
                        match name {
                            "any" => Value::Bool(false),
                            "all" => Value::Bool(true),
                            _ => Value::array(mapped),
                        }
                    }
                    _ => return self.unknown(site),
                }
            }
            ("Optional", _, Some(value)) => match name {
                "is_some" => Value::Bool(!value.is_none()),
                "is_none" => Value::Bool(value.is_none()),
                "unwrap" => match value {
                    Value::None => return self.fail(EvalErrorKind::UnwrapNone, site.0, &site.1),
                    value => value.clone(),
                },
                "unwrap_or" => match value {
                    Value::None => arg(0),
                    value => value.clone(),
                },
                _ => return self.unknown(site),
            },
            ("Range", _, Some(Value::Range(start, end))) => match name {
                "len" => Value::Int((end - start).max(0)),
                "contains" => {
                    let value = arg(0).as_int().unwrap_or(i64::MIN);
                    Value::Bool(*start <= value && value < *end)
                }
                _ => return self.unknown(site),
            },

            // ---- pitches --------------------------------------------------------------
            ("PitchClass", _, Some(Value::PitchClass(pitch))) => match name {
                "semitone" => Value::Int(pitch.semitone()),
                "name" => Value::string(pitch.name()),
                "at" => {
                    let octave = arg(0).as_int().unwrap_or(4);
                    if !(-1..=9).contains(&octave) {
                        return self.fail(EvalErrorKind::InvalidOctave { octave }, site.0, &site.1);
                    }
                    Value::Note(pitch.at(octave))
                }
                "transpose" => {
                    let (degree, semitones) = self.interval_parts(&arg(0)).unwrap_or((1, 0));
                    Value::PitchClass(pitch.transpose(degree, semitones))
                }
                _ => return self.unknown(site),
            },
            ("Note", _, Some(Value::Note(note))) => match name {
                "pitch" => Value::PitchClass(note.pitch),
                "octave" => Value::Int(note.octave as i64),
                "midi" => Value::Int(note.midi()),
                "name" => Value::string(note.name()),
                "transpose" => {
                    let (degree, semitones) = self.interval_parts(&arg(0)).unwrap_or((1, 0));
                    match note.transpose(degree, semitones) {
                        Some(note) => Value::Note(note),
                        None => return self.fail(EvalErrorKind::Overflow, site.0, &site.1),
                    }
                }
                _ => return self.unknown(site),
            },
            ("Key", _, Some(Value::Key(key))) => match name {
                "tonic" => Value::PitchClass(key.tonic),
                "mode" => self.variant(self.std.mode, MODES[key.mode].1),
                "degree" => Value::PitchClass(key.degree(arg(0).as_int().unwrap_or(1))),
                "contains" => match arg(0) {
                    Value::PitchClass(pitch) => Value::Bool(key.contains(pitch)),
                    _ => Value::Bool(false),
                },
                _ => return self.unknown(site),
            },
            ("Meter", _, Some(Value::Meter(numerator, denominator))) => match name {
                "numerator" => Value::Int(*numerator),
                "denominator" => Value::Int(*denominator),
                "bar_length" => Value::Rational(Rational::new(*numerator, *denominator)),
                _ => return self.unknown(site),
            },
            ("Chord", _, Some(chord)) => match name {
                "tones" => Value::array(self.chord_tones(chord).into_iter().map(Value::PitchClass).collect()),
                "contains" => match arg(0) {
                    Value::PitchClass(pitch) => Value::Bool(
                        self.chord_tones(chord)
                            .iter()
                            .any(|tone| tone.semitone() == pitch.semitone()),
                    ),
                    _ => Value::Bool(false),
                },
                _ => return self.unknown(site),
            },

            // ---- music ------------------------------------------------------------------
            ("Chords", _, Some(Value::Chords(chords))) => {
                let chords = chords.clone();
                match name {
                    "key" => Value::optional(chords.key.map(Value::Key)),
                    "meter" => Value::Meter(chords.meter.0, chords.meter.1),
                    "len" => Value::Int(chords.measures),
                    "events" => {
                        let mut events = Vec::with_capacity(chords.events.len());
                        for event in &chords.events {
                            events.push(self.chord_event_value(event)?);
                        }
                        Value::array(events)
                    }
                    "transpose" => {
                        let (degree, semitones) = self.interval_parts(&arg(0)).unwrap_or((1, 0));
                        Value::Chords(Arc::new(self.transpose_chords(&chords, degree, semitones)?))
                    }
                    "block" => {
                        let octave = arg(0).as_int().unwrap_or(3);
                        if !(0..=8).contains(&octave) {
                            return self.fail(EvalErrorKind::InvalidOctave { octave }, site.0, &site.1);
                        }
                        let velocity = arg(1).as_int().unwrap_or(72).clamp(0, 127) as u8;
                        Value::Phrase(Arc::new(self.block_voicing(&chords, octave, velocity)))
                    }
                    _ => return self.unknown(site),
                }
            }
            ("Phrase", "from_events", None) => {
                let mut events = Vec::new();
                for value in arg(0).as_array().unwrap_or(&[]) {
                    match self.note_event_data(value) {
                        Some(event) => events.push(event),
                        None => return self.unknown(site),
                    }
                }
                events.sort_by_key(|event| event.start);
                let length = events
                    .iter()
                    .map(|event| event.start + event.length)
                    .max()
                    .unwrap_or(Rational::ZERO);
                let meter = match arg(1) {
                    Value::Meter(numerator, denominator) => (numerator, denominator),
                    _ => (4, 4),
                };
                let key = match arg(2) {
                    Value::Key(key) => Some(key),
                    _ => None,
                };
                Value::Phrase(Arc::new(PhraseValue {
                    key,
                    meter,
                    events,
                    length,
                    over: None,
                    source: None,
                }))
            }
            ("Phrase", _, Some(Value::Phrase(phrase))) => {
                let phrase = phrase.clone();
                match name {
                    "key" => Value::optional(phrase.key.map(Value::Key)),
                    "meter" => Value::Meter(phrase.meter.0, phrase.meter.1),
                    "length" => Value::Rational(phrase.length),
                    "events" => {
                        let mut events = Vec::with_capacity(phrase.events.len());
                        for event in &phrase.events {
                            events.push(self.note_event_value(event)?);
                        }
                        Value::array(events)
                    }
                    "transpose" => {
                        let (degree, semitones) = self.interval_parts(&arg(0)).unwrap_or((1, 0));
                        Value::Phrase(Arc::new(self.transpose_phrase(&phrase, degree, semitones, site)?))
                    }
                    "then" => match arg(0) {
                        Value::Phrase(next) => Value::Phrase(Arc::new(join(&phrase, &next))),
                        _ => return self.unknown(site),
                    },
                    "repeat" => {
                        let times = arg(0).as_int().unwrap_or(1);
                        if !(0..=10_000).contains(&times) {
                            return self.fail(EvalErrorKind::InvalidRepeatCount { count: times }, site.0, &site.1);
                        }
                        let mut joined = PhraseValue {
                            key: phrase.key,
                            meter: phrase.meter,
                            events: Vec::new(),
                            length: Rational::ZERO,
                            over: None,
                            source: phrase.source.clone(),
                        };
                        for _ in 0..times {
                            self.tick(site.0, &site.1)?;
                            joined = join(&joined, &phrase);
                        }
                        Value::Phrase(Arc::new(joined))
                    }
                    _ => return self.unknown(site),
                }
            }
            ("Instrument", "sine", None) => Value::Instrument(Arc::new(InstrumentSpec::Sine)),
            ("Instrument", "soundfont", None) => {
                let path = arg(0).as_str().unwrap_or_default().to_string();
                let program = arg(1).as_int().unwrap_or(0).clamp(0, 127) as u8;
                Value::Instrument(Arc::new(InstrumentSpec::SoundFont { path, program }))
            }

            // ---- the host ------------------------------------------------------------
            ("", "print", None) => {
                let mut text = String::new();
                describe(&arg(0), &mut text);
                self.host.print(&text);
                Value::Unit
            }
            ("", "play", None) => {
                let score = self.score(&arg(0), site)?;
                self.host.play(score);
                Value::Unit
            }
            _ => return self.unknown(site),
        };
        Ok((value, None))
    }

    fn unknown<T>(&self, site: &Site) -> R<'ast, T> {
        self.fail(EvalErrorKind::NotEvaluable, site.0, &site.1)
    }

    /// `Chords.block`: each chord in close position from its root in `octave`.
    pub(super) fn block_voicing(&self, chords: &ChordsValue<'ast>, octave: i64, velocity: u8) -> PhraseValue<'ast> {
        let mut events = Vec::with_capacity(chords.events.len());
        for event in &chords.events {
            let mut notes = Vec::new();
            if let Some(chord) = &event.chord {
                if let Some(Value::PitchClass(bass)) = self.field(chord, "bass") {
                    notes.push(bass.at(octave - 1));
                }
                let mut current = octave;
                let mut previous = i64::MIN;
                for pitch in self.chord_tones(chord) {
                    if pitch.at(current).midi() <= previous {
                        current += 1;
                    }
                    let note = pitch.at(current);
                    previous = note.midi();
                    notes.push(note);
                }
            }
            events.push(NoteEventData {
                notes,
                placeholder: event.chord.is_none(),
                start: event.start,
                length: event.length,
                measure: event.measure,
                velocity,
                articulations: Vec::new(),
                tied: false,
                unchecked: event.unchecked,
                source: event.source.clone(),
                placeholder_source: None,
            });
        }
        PhraseValue {
            key: chords.key,
            meter: chords.meter,
            events,
            length: Rational::integer(chords.measures) * chords.bar(),
            over: None,
            source: chords.source.clone(),
        }
    }

    fn transpose_chords(&mut self, chords: &ChordsValue<'ast>, degree: i64, semitones: i64) -> R<'ast, ChordsValue<'ast>> {
        let mut out = chords.clone();
        out.key = chords.key.map(|key| KeyValue {
            tonic: key.tonic.transpose(degree, semitones),
            mode: key.mode,
        });
        for event in &mut out.events {
            if let Some(chord) = &event.chord {
                event.chord = Some(self.transpose_chord(chord, degree, semitones)?);
            }
        }
        Ok(out)
    }

    fn transpose_phrase(
        &mut self,
        phrase: &PhraseValue<'ast>,
        degree: i64,
        semitones: i64,
        site: &Site,
    ) -> R<'ast, PhraseValue<'ast>> {
        let mut out = phrase.clone();
        out.key = phrase.key.map(|key| KeyValue {
            tonic: key.tonic.transpose(degree, semitones),
            mode: key.mode,
        });
        for event in &mut out.events {
            for note in &mut event.notes {
                match note.transpose(degree, semitones) {
                    Some(moved) => *note = moved,
                    None => return self.fail(EvalErrorKind::Overflow, site.0, &site.1),
                }
            }
        }
        if let Some(over) = &phrase.over {
            out.over = Some(Arc::new(self.transpose_chords(over, degree, semitones)?));
        }
        Ok(out)
    }
}

/// `first.then(second)`.
fn join<'ast>(first: &PhraseValue<'ast>, second: &PhraseValue<'ast>) -> PhraseValue<'ast> {
    let measures = first
        .events
        .iter()
        .map(|event| event.measure + 1)
        .max()
        .unwrap_or(0)
        .max(bars(first));
    let mut events = first.events.clone();
    events.extend(second.events.iter().map(|event| NoteEventData {
        start: first.length + event.start,
        measure: measures + event.measure,
        ..event.clone()
    }));
    PhraseValue {
        key: first.key.or(second.key),
        meter: first.meter,
        events,
        length: first.length + second.length,
        over: None,
        source: first.source.clone(),
    }
}

/// Whole bars a phrase fills, rounded up.
fn bars(phrase: &PhraseValue) -> i64 {
    let bar = phrase.bar();
    if !bar.is_positive() {
        return 0;
    }
    let count = phrase.length / bar;
    if count.is_integer() { count.floor() } else { count.floor() + 1 }
}
