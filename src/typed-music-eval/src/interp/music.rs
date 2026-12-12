//! `chords { ... }` and `phrase { ... }` literals, chord symbols, and the conversions
//! between the evaluator's music data and the `std/core` types programs see
//! (`ChordEvent`, `NoteEvent`, `Chord`, `Interval`).

use std::ops::Range;
use std::sync::Arc;

use typed_music_parser::ast::{
    ChordAtom, ChordMeasure, ChordRoot, ChordSymbol, ChordsLiteral, ContextItem, Duration,
    DynamicValue, KeySpec, Path, PhraseAtom, PhraseItem, PhraseLiteral, PhraseMeasure, Tone,
};
use typed_music_semantics::program::CHORD_QUALITIES;
use typed_music_semantics::semantics::scope::Lookup;
use typed_music_semantics::{FileId, Rational, SymbolId, SymbolKind, closest_name};

use super::{Frame, Interp, R};
use crate::error::EvalErrorKind;
use crate::music::{
    ChordEventData, ChordsValue, DEFAULT_VELOCITY, KeyValue, NoteEventData, NoteValue, Origin, OriginKind, Pitch,
    PhraseValue, default_tuplet_space, dynamic_velocity, major_degree_semitones,
};
use crate::value::{Source, Value};

/// A `ChordQuality` constant a chord symbol body can be matched against.
#[derive(Debug, Clone)]
pub(crate) struct Quality<'ast> {
    pub symbols: Vec<String>,
    pub value: Value<'ast>,
}

/// What a literal's header says.
struct Context<'ast> {
    key: Option<KeyValue>,
    meter: Option<(i64, i64)>,
    over: Option<Arc<ChordsValue<'ast>>>,
    octave: Option<i64>,
}

/// While laying out a phrase.
struct PhraseState {
    last_length: Rational,
    velocity: u8,
    /// `sfz` / `fp`: the next note's velocity, and the level after it.
    accent: Option<(u8, Option<u8>)>,
    key: Option<KeyValue>,
    octave: i64,
}

impl<'a, 'ast> Interp<'a, 'ast> {
    // ---- context ----------------------------------------------------------------

    fn context(
        &mut self,
        frame: &mut Frame<'ast>,
        items: &'ast [ContextItem<'ast, 'ast>],
    ) -> R<'ast, Context<'ast>> {
        let mut context = Context {
            key: None,
            meter: None,
            over: None,
            octave: None,
        };
        for item in items {
            match item {
                ContextItem::Key { key, span, .. } => match key {
                    Ok(KeySpec::Literal { tonic, mode, .. }) => {
                        context.key = KeyValue::from_name(Pitch::from_syntax(tonic), mode.value);
                    }
                    Ok(KeySpec::Path(path)) => match self.path_value(frame, path)? {
                        Value::Key(key) => context.key = Some(key),
                        _ => return self.fail(EvalErrorKind::NotEvaluable, frame.file, span),
                    },
                    Err(()) => {}
                },
                ContextItem::Over {
                    progression, span, ..
                } => {
                    let Ok(path) = progression else { continue };
                    match self.path_value(frame, path)? {
                        Value::Chords(chords) => context.over = Some(chords),
                        _ => return self.fail(EvalErrorKind::NotEvaluable, frame.file, span),
                    }
                }
                ContextItem::Meter(meter) => {
                    let numerator = meter.numerator.value.parse::<i64>().ok();
                    let denominator = meter
                        .denominator
                        .as_ref()
                        .ok()
                        .and_then(|text| text.value.parse::<i64>().ok());
                    if let (Some(numerator), Some(denominator)) = (numerator, denominator)
                        && numerator > 0
                        && denominator > 0
                    {
                        context.meter = Some((numerator, denominator));
                    }
                }
                ContextItem::Octave { octave, .. } => {
                    if let Ok(text) = octave {
                        context.octave = text.value.parse().ok();
                    }
                }
            }
        }
        Ok(context)
    }

    /// `KEY` / `song.main`: a path read as a value.
    pub(crate) fn path_value(&mut self, frame: &mut Frame<'ast>, path: &'ast Path<'ast, 'ast>) -> R<'ast, Value<'ast>> {
        let Some((first, rest)) = path.segments.split_first() else {
            return self.fail(EvalErrorKind::NotEvaluable, frame.file, &path.span);
        };
        let mut value = self.identifier(frame, first.value, &first.span)?;
        for segment in rest {
            let field = match self.resolution(frame.file, &segment.span) {
                Some(typed_music_semantics::Resolution::Symbol(field))
                    if self.a.table.symbol(field).kind == SymbolKind::Field =>
                {
                    field
                }
                _ => return self.fail(EvalErrorKind::NotEvaluable, frame.file, &segment.span),
            };
            value = self.read_field(frame, &value, field, &segment.span)?;
        }
        Ok(value)
    }

    /// `:4.` in whole notes.
    fn note_value(duration: &Duration) -> Option<Rational> {
        let value = duration.value.as_ref().ok()?.value.parse::<i64>().ok()?;
        if !(1..=128).contains(&value) || value & (value - 1) != 0 {
            return None;
        }
        let dots = duration.dots.min(8) as u32;
        Some(Rational::new(1, value) * Rational::new((1i64 << (dots + 1)) - 1, 1i64 << dots))
    }

    // ---- chord progressions -------------------------------------------------------

    pub(crate) fn chords_literal(
        &mut self,
        frame: &mut Frame<'ast>,
        literal: &'ast ChordsLiteral<'ast, 'ast>,
    ) -> R<'ast, Value<'ast>> {
        let context = match &literal.context {
            Ok(context) => self.context(frame, context.items)?,
            Err(()) => return self.fail(EvalErrorKind::NotEvaluable, frame.file, &literal.span),
        };
        let meter = context.meter.unwrap_or((4, 4));
        let bar = Rational::new(meter.0, meter.1);

        let mut events = Vec::new();
        let mut previous: Option<Vec<ChordEventData<'ast>>> = None;
        let mut measure = 0i64;
        let mut position = Rational::ZERO;
        for row in literal.rows.iter().flat_map(|rows| rows.iter()) {
            for written in row.measures {
                let own: Vec<ChordEventData<'ast>> = match written {
                    ChordMeasure::Repeat(_) => previous.clone().unwrap_or_default(),
                    ChordMeasure::Chords { items, .. } => {
                        let lengths: Vec<Option<Rational>> = items
                            .iter()
                            .map(|item| item.duration.as_ref().and_then(Self::note_value))
                            .collect();
                        let written_total = lengths
                            .iter()
                            .flatten()
                            .fold(Rational::ZERO, |sum, length| sum + *length);
                        let open = lengths.iter().filter(|length| length.is_none()).count();
                        let rest = bar - written_total;
                        let share = if open > 0 && rest.is_positive() {
                            rest / Rational::integer(open as i64)
                        } else {
                            Rational::ZERO
                        };

                        let mut offset = Rational::ZERO;
                        let mut own = Vec::with_capacity(items.len());
                        for (item, length) in items.iter().zip(&lengths) {
                            let length = length.unwrap_or(share);
                            let (chord, placeholder) = match &item.chord {
                                Ok(ChordAtom::Symbol(symbol)) => {
                                    let chord = self.chord_from_symbol(frame.file, symbol, context.key, &symbol.text.span)?;
                                    (Some(chord), None)
                                }
                                Ok(ChordAtom::Placeholder(span)) => (
                                    None,
                                    Some(Source {
                                        file: frame.file,
                                        span: span.clone(),
                                    }),
                                ),
                                Err(()) => {
                                    return self.fail(EvalErrorKind::NotEvaluable, frame.file, &item.span);
                                }
                            };
                            own.push(ChordEventData {
                                chord,
                                start: offset,
                                length,
                                measure: 0,
                                unchecked: item.unchecked.is_some(),
                                source: Some(Source {
                                    file: frame.file,
                                    span: item.span.clone(),
                                }),
                                placeholder,
                            });
                            offset = offset + length;
                        }
                        own
                    }
                };
                for event in &own {
                    let mut event = event.clone();
                    event.start = position + event.start;
                    event.measure = measure;
                    events.push(event);
                }
                previous = Some(own);
                measure += 1;
                position = position + bar;
            }
        }
        Ok(Value::Chords(Arc::new(ChordsValue {
            key: context.key,
            meter,
            measures: measure,
            events,
            source: Some(Source {
                file: frame.file,
                span: literal.span.clone(),
            }),
        })))
    }

    /// The `ChordQuality` constants a chord symbol in `file` may name: those the file
    /// sees, then the ones of `std/chord`.
    pub(crate) fn qualities(&mut self, file: FileId, span: &Range<usize>) -> R<'ast, Arc<Vec<Quality<'ast>>>> {
        if let Some(qualities) = self.qualities.get(&file) {
            return Ok(qualities.clone());
        }
        let quality_type = self.std.chord_quality;
        let is_quality = |interp: &Self, symbol: SymbolId| {
            interp.a.table.symbol(symbol).kind == SymbolKind::Const
                && interp
                    .a
                    .bodies
                    .const_types
                    .get(&symbol)
                    .and_then(|ty| ty.symbol())
                    == Some(quality_type)
        };

        let mut symbols: Vec<SymbolId> = Vec::new();
        for name in self.a.scopes.visible_names(file) {
            if let Lookup::Found(symbol) = self.a.scopes.lookup(file, name)
                && is_quality(self, symbol)
            {
                symbols.push(symbol);
            }
        }
        if let Some(chord_module) = self.a.program.file_of(CHORD_QUALITIES) {
            let module = self.a.table.module(chord_module);
            for member in self.a.table.symbol(module).members.clone() {
                if is_quality(self, member) && !symbols.contains(&member) {
                    symbols.push(member);
                }
            }
        }

        let mut qualities = Vec::with_capacity(symbols.len());
        for symbol in symbols {
            let value = self.constant(symbol, file, span)?;
            let spelled = self
                .field(&value, "symbols")
                .and_then(Value::as_array)
                .map(|symbols| {
                    symbols
                        .iter()
                        .filter_map(|symbol| symbol.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default();
            qualities.push(Quality {
                symbols: spelled,
                value,
            });
        }
        let qualities = Arc::new(qualities);
        self.qualities.insert(file, qualities.clone());
        Ok(qualities)
    }

    /// A `Chord` value from a chord symbol. Degrees need `key`.
    pub(crate) fn chord_from_symbol(
        &mut self,
        file: FileId,
        symbol: &ChordSymbol,
        key: Option<KeyValue>,
        span: &Range<usize>,
    ) -> R<'ast, Value<'ast>> {
        let degree_pitch = |degree: &typed_music_parser::ast::RomanDegree| {
            key.map(|key| {
                let pitch = key.degree(degree.degree as i64);
                Pitch::new(pitch.letter, pitch.accidental.saturating_add(degree.accidental))
            })
        };

        let (root, bass) = match (&symbol.root, &symbol.slash) {
            (ChordRoot::Pitch(pitch), slash) => {
                let bass = match slash {
                    Some(ChordRoot::Pitch(bass)) => Some(Pitch::from_syntax(bass)),
                    _ => None,
                };
                (Pitch::from_syntax(pitch), bass)
            }
            (ChordRoot::Degree(degree), Some(ChordRoot::Degree(of))) => {
                // `V7/V`: the chord on a degree of the key built on another degree
                let Some(base) = degree_pitch(of) else {
                    return self.fail(EvalErrorKind::DegreeWithoutKey, file, &symbol.root.span());
                };
                let step = degree.degree as i64;
                let root = base.transpose(step, major_degree_semitones(step));
                let root = Pitch::new(root.letter, root.accidental.saturating_add(degree.accidental));
                (root, None)
            }
            (ChordRoot::Degree(degree), slash) => {
                let Some(root) = degree_pitch(degree) else {
                    return self.fail(EvalErrorKind::DegreeWithoutKey, file, &symbol.root.span());
                };
                let bass = match slash {
                    Some(ChordRoot::Pitch(bass)) => Some(Pitch::from_syntax(bass)),
                    _ => None,
                };
                (root, bass)
            }
        };

        let qualities = self.qualities(file, span)?;
        let body = symbol.body.value;
        let quality = qualities
            .iter()
            .find(|quality| quality.symbols.iter().any(|spelled| spelled == body));
        let Some(quality) = quality else {
            let suggestion = closest_name(
                body,
                qualities
                    .iter()
                    .flat_map(|quality| quality.symbols.iter().map(String::as_str))
                    .filter(|spelled| !spelled.is_empty()),
            );
            let span = if symbol.body.span.is_empty() {
                symbol.text.span.clone()
            } else {
                symbol.body.span.clone()
            };
            return self.fail(
                EvalErrorKind::UnknownChordQuality {
                    body: body.to_string(),
                    suggestion,
                },
                file,
                &span,
            );
        };
        let quality = quality.value.clone();

        let mut tensions = Vec::new();
        if let Some(text) = &symbol.tensions {
            for part in text.value.split([',', ' ']).filter(|part| !part.is_empty()) {
                let Some((degree, semitones)) = parse_tension(part) else {
                    return self.fail(
                        EvalErrorKind::InvalidTension {
                            text: part.to_string(),
                        },
                        file,
                        &text.span,
                    );
                };
                tensions.push(self.interval(degree, semitones)?);
            }
        }

        // the chord's tones are derived from its root (and bass): they come from the symbol
        let origin = Some(Origin::new(file, span, OriginKind::Chord));
        let root = root.with_origin(origin);
        let bass = bass.map(|bass| bass.with_origin(origin));
        self.make_struct(
            self.std.chord,
            vec![
                ("root", Value::PitchClass(root)),
                ("quality", quality),
                ("tensions", Value::array(tensions)),
                ("bass", Value::optional(bass.map(Value::PitchClass))),
                ("symbol", Value::string(symbol.text.value)),
            ],
            None,
        )
    }

    pub(crate) fn interval(&mut self, degree: i64, semitones: i64) -> R<'ast, Value<'ast>> {
        self.make_struct(
            self.std.interval,
            vec![("degree", Value::Int(degree)), ("semitones", Value::Int(semitones))],
            None,
        )
    }

    /// `(degree, semitones)` of an `Interval` value.
    pub(crate) fn interval_parts(&self, value: &Value<'ast>) -> Option<(i64, i64)> {
        let degree = self.field(value, "degree")?.as_int()?;
        let semitones = self.field(value, "semitones")?.as_int()?;
        Some((degree, semitones))
    }

    /// The pitch classes of a `Chord`: the quality's intervals above the root, then the
    /// tensions.
    pub(crate) fn chord_tones(&self, chord: &Value<'ast>) -> Vec<Pitch> {
        let Some(Value::PitchClass(root)) = self.field(chord, "root") else {
            return Vec::new();
        };
        let mut intervals: Vec<(i64, i64)> = self
            .field(chord, "quality")
            .and_then(|quality| self.field(quality, "intervals"))
            .and_then(Value::as_array)
            .map(|intervals| intervals.iter().filter_map(|i| self.interval_parts(i)).collect())
            .unwrap_or_default();
        if let Some(tensions) = self.field(chord, "tensions").and_then(Value::as_array) {
            intervals.extend(tensions.iter().filter_map(|i| self.interval_parts(i)));
        }
        let mut tones: Vec<Pitch> = Vec::new();
        for (degree, semitones) in intervals {
            let tone = root.transpose(degree, semitones);
            if !tones.iter().any(|known| known.semitone() == tone.semitone()) {
                tones.push(tone);
            }
        }
        tones
    }

    // ---- phrases ------------------------------------------------------------------

    pub(crate) fn phrase_literal(
        &mut self,
        frame: &mut Frame<'ast>,
        literal: &'ast PhraseLiteral<'ast, 'ast>,
    ) -> R<'ast, Value<'ast>> {
        let context = match &literal.context {
            Some(context) => self.context(frame, context.items)?,
            None => Context {
                key: None,
                meter: None,
                over: None,
                octave: None,
            },
        };
        let key = context.key.or_else(|| context.over.as_ref().and_then(|over| over.key));
        let meter = context
            .meter
            .or_else(|| context.over.as_ref().map(|over| over.meter))
            .unwrap_or((4, 4));

        let mut state = PhraseState {
            last_length: Rational::new(1, 4),
            velocity: DEFAULT_VELOCITY,
            accent: None,
            key,
            octave: context.octave.unwrap_or(4),
        };
        let measures: Vec<&'ast PhraseMeasure<'ast, 'ast>> = literal
            .rows
            .iter()
            .flat_map(|rows| rows.iter())
            .flat_map(|row| row.measures.iter())
            .collect();

        let mut events: Vec<NoteEventData> = Vec::new();
        let mut previous: Option<(Vec<NoteEventData>, Rational)> = None;
        let mut position = Rational::ZERO;
        let mut measure = 0i64;
        for written in measures {
            let (own, length, extra) = match written {
                PhraseMeasure::Repeat(_) => match &previous {
                    Some((own, length)) => (own.clone(), *length, 0),
                    None => (Vec::new(), Rational::new(meter.0, meter.1), 0),
                },
                PhraseMeasure::Items { items, .. } => {
                    let mut own = Vec::new();
                    let mut extra = 0;
                    let length =
                        self.phrase_items(frame, items, Rational::integer(1), Rational::ZERO, &mut state, &mut own, &mut extra)?;
                    (own, length, extra)
                }
            };
            for event in &own {
                let mut event = event.clone();
                event.start = position + event.start;
                event.measure += measure;
                events.push(event);
            }
            previous = Some((own, length));
            position = position + length;
            measure += 1 + extra;
        }

        Ok(Value::Phrase(Arc::new(PhraseValue {
            key,
            meter,
            events,
            length: position,
            over: context.over,
            source: Some(Source {
                file: frame.file,
                span: literal.span.clone(),
            }),
        })))
    }

    /// Lays out the items of a bar or a tuplet from `start`; returns their length.
    /// `extra` counts the bars embedded phrases add beyond the one they are written in.
    #[allow(clippy::too_many_arguments)]
    fn phrase_items(
        &mut self,
        frame: &mut Frame<'ast>,
        items: &'ast [PhraseItem<'ast, 'ast>],
        scale: Rational,
        start: Rational,
        state: &mut PhraseState,
        out: &mut Vec<NoteEventData>,
        extra: &mut i64,
    ) -> R<'ast, Rational> {
        let mut offset = Rational::ZERO;
        for item in items {
            match item {
                PhraseItem::Note(note) => {
                    if let Some(length) = note.duration.as_ref().and_then(Self::note_value) {
                        state.last_length = length;
                    }
                    let length = state.last_length * scale;
                    let (notes, placeholder) = match &note.atom {
                        // a lone tone comes from the whole item, a chord's from each tone
                        Ok(PhraseAtom::Tone(tone)) => (vec![self.tone(frame, tone, &note.span, state)?], None),
                        Ok(PhraseAtom::Chord { tones, .. }) => {
                            let mut notes = Vec::with_capacity(tones.len());
                            for tone in tones.iter() {
                                notes.push(self.tone(frame, tone, &tone.span(), state)?);
                            }
                            (notes, None)
                        }
                        Ok(PhraseAtom::Rest(_)) => (Vec::new(), None),
                        Ok(PhraseAtom::Placeholder(span)) => (Vec::new(), Some(span.clone())),
                        Err(()) => return self.fail(EvalErrorKind::NotEvaluable, frame.file, &note.span),
                    };
                    let velocity = match state.accent.take() {
                        Some((velocity, after)) => {
                            if let Some(after) = after.filter(|after| *after > 0) {
                                state.velocity = after;
                            }
                            velocity
                        }
                        None => state.velocity,
                    };
                    out.push(NoteEventData {
                        notes,
                        placeholder: placeholder.is_some(),
                        start: start + offset,
                        length,
                        measure: 0,
                        velocity,
                        articulations: note
                            .articulations
                            .iter()
                            .flatten()
                            .map(|articulation| Arc::from(articulation.value))
                            .collect(),
                        tied: note.tie.is_some(),
                        unchecked: note.unchecked.is_some(),
                        source: Some(Source {
                            file: frame.file,
                            span: note.span.clone(),
                        }),
                        placeholder_source: placeholder.map(|span| Source {
                            file: frame.file,
                            span,
                        }),
                    });
                    offset = offset + length;
                }
                PhraseItem::Tuplet(tuplet) => {
                    let count = tuplet.count.value.parse::<i64>().unwrap_or(1).max(1);
                    let in_time_of = match &tuplet.in_time_of {
                        Some(Ok(text)) => text.value.parse::<i64>().unwrap_or(count).max(1),
                        _ => default_tuplet_space(count),
                    };
                    let inner = scale * Rational::new(in_time_of, count);
                    let length = self.phrase_items(frame, tuplet.items, inner, start + offset, state, out, extra)?;
                    offset = offset + length;
                }
                PhraseItem::Dynamic(dynamic) => match &dynamic.value {
                    Ok(DynamicValue::Name(name)) => match dynamic_velocity(name.value) {
                        Some((velocity, None)) => state.velocity = velocity,
                        Some((velocity, after)) => state.accent = Some((velocity, after)),
                        None => {}
                    },
                    Ok(DynamicValue::Velocity(text)) => {
                        if let Ok(velocity) = text.value.parse::<u8>() {
                            state.velocity = velocity.min(127);
                        }
                    }
                    Err(()) => {}
                },
                PhraseItem::Embed(embed) => {
                    let Ok(expression) = &embed.expression else {
                        return self.fail(EvalErrorKind::NotEvaluable, frame.file, &embed.span);
                    };
                    let Value::Phrase(phrase) = self.expression(frame, expression)? else {
                        return self.fail(EvalErrorKind::NotEvaluable, frame.file, &embed.span);
                    };
                    let mut last_measure = 0;
                    for event in &phrase.events {
                        let mut event = event.clone();
                        event.start = start + offset + event.start;
                        last_measure = last_measure.max(event.measure);
                        out.push(event);
                    }
                    *extra += last_measure;
                    offset = offset + phrase.length;
                }
            }
        }
        Ok(offset)
    }

    /// A tone of a phrase, as a note that comes from where it is written.
    fn tone(&mut self, frame: &Frame<'ast>, tone: &Tone, written: &Range<usize>, state: &PhraseState) -> R<'ast, NoteValue> {
        let origin = Some(Origin::new(frame.file, written, OriginKind::Note));
        self.tone_value(frame, tone, state).map(|note| note.with_origin(origin))
    }

    fn tone_value(&mut self, frame: &Frame<'ast>, tone: &Tone, state: &PhraseState) -> R<'ast, NoteValue> {
        match tone {
            Tone::Note(note) => Ok(NoteValue {
                pitch: Pitch::from_syntax(&note.pitch),
                octave: note.octave,
            }),
            Tone::Degree(degree) => {
                let Some(key) = state.key else {
                    return self.fail(EvalErrorKind::DegreeWithoutKey, frame.file, &degree.span);
                };
                let octave = state.octave + degree.octave_shift as i64;
                match key.degree_note(degree.degree as i64, degree.accidental as i64, octave) {
                    Some(note) => Ok(note),
                    None => self.fail(EvalErrorKind::InvalidOctave { octave }, frame.file, &degree.span),
                }
            }
        }
    }

    // ---- conversions ------------------------------------------------------------------

    pub(crate) fn chord_event_value(&mut self, event: &ChordEventData<'ast>) -> R<'ast, Value<'ast>> {
        self.make_struct(
            self.std.chord_event,
            vec![
                ("chord", Value::optional(event.chord.clone())),
                ("start", Value::Rational(event.start)),
                ("length", Value::Rational(event.length)),
                ("measure", Value::Int(event.measure)),
                ("unchecked", Value::Bool(event.unchecked)),
            ],
            event.source.clone(),
        )
    }

    pub(crate) fn note_event_value(&mut self, event: &NoteEventData) -> R<'ast, Value<'ast>> {
        self.make_struct(
            self.std.note_event,
            vec![
                (
                    "notes",
                    Value::array(event.notes.iter().map(|note| Value::Note(*note)).collect()),
                ),
                ("placeholder", Value::Bool(event.placeholder)),
                ("start", Value::Rational(event.start)),
                ("length", Value::Rational(event.length)),
                ("measure", Value::Int(event.measure)),
                ("velocity", Value::Int(event.velocity as i64)),
                (
                    "articulations",
                    Value::array(
                        event
                            .articulations
                            .iter()
                            .map(|articulation| Value::String(articulation.clone()))
                            .collect(),
                    ),
                ),
                ("tied", Value::Bool(event.tied)),
                ("unchecked", Value::Bool(event.unchecked)),
            ],
            event.source.clone(),
        )
    }

    /// A `NoteEvent` struct back into note data.
    pub(crate) fn note_event_data(&self, value: &Value<'ast>) -> Option<NoteEventData> {
        let notes = self
            .field(value, "notes")?
            .as_array()?
            .iter()
            .filter_map(|note| match note {
                Value::Note(note) => Some(*note),
                _ => None,
            })
            .collect();
        let articulations = self
            .field(value, "articulations")?
            .as_array()?
            .iter()
            .filter_map(|text| match text {
                Value::String(text) => Some(text.clone()),
                _ => None,
            })
            .collect();
        Some(NoteEventData {
            notes,
            placeholder: self.field(value, "placeholder")?.as_bool()?,
            start: self.field(value, "start")?.as_rational()?,
            length: self.field(value, "length")?.as_rational()?,
            measure: self.field(value, "measure")?.as_int()?,
            velocity: self.field(value, "velocity")?.as_int()?.clamp(0, 127) as u8,
            articulations,
            tied: self.field(value, "tied")?.as_bool()?,
            unchecked: self.field(value, "unchecked")?.as_bool()?,
            source: value.as_struct().and_then(|value| value.origin.clone()),
            placeholder_source: None,
        })
    }

    /// A chord transposed: root and bass move, the symbol is respelled.
    pub(crate) fn transpose_chord(&mut self, chord: &Value<'ast>, degree: i64, semitones: i64) -> R<'ast, Value<'ast>> {
        let mut chord = chord.clone();
        let Value::Struct(inner) = &mut chord else {
            return Ok(chord);
        };
        let fields = self.fields_of(self.std.chord);
        let index = |name: &str| fields.iter().position(|field| self.a.table.symbol(*field).name == name);
        let (Some(root_index), Some(bass_index), Some(symbol_index)) = (index("root"), index("bass"), index("symbol")) else {
            return Ok(chord);
        };
        let inner = Arc::make_mut(inner);
        let old_root = match &inner.fields[root_index] {
            Value::PitchClass(pitch) => *pitch,
            _ => return Ok(chord),
        };
        let old_bass = match &inner.fields[bass_index] {
            Value::PitchClass(pitch) => Some(*pitch),
            _ => None,
        };
        let new_root = old_root.transpose(degree, semitones);
        let new_bass = old_bass.map(|bass| bass.transpose(degree, semitones));
        inner.fields[root_index] = Value::PitchClass(new_root);
        if let Some(bass) = new_bass {
            inner.fields[bass_index] = Value::PitchClass(bass);
        }
        if let Value::String(symbol) = &inner.fields[symbol_index] {
            let mut text = symbol.to_string();
            if let Some(rest) = text.strip_prefix(&old_root.name()) {
                text = format!("{}{}", new_root.name(), rest);
            }
            if let (Some(old), Some(new)) = (old_bass, new_bass)
                && let Some(head) = text.strip_suffix(&format!("/{}", old.name()))
            {
                text = format!("{head}/{}", new.name());
            }
            inner.fields[symbol_index] = Value::string(text);
        }
        Ok(chord)
    }
}

/// `b9` / `#11` / `13`: a degree with accidentals, over the major scale.
fn parse_tension(text: &str) -> Option<(i64, i64)> {
    let digits_at = text.find(|c: char| c.is_ascii_digit())?;
    let (marks, digits) = text.split_at(digits_at);
    let mut accidental = 0i64;
    for mark in marks.chars() {
        match mark {
            '#' | '+' => accidental += 1,
            'b' | '-' => accidental -= 1,
            _ => return None,
        }
    }
    let degree: i64 = digits.parse().ok()?;
    if !(2..=15).contains(&degree) {
        return None;
    }
    Some((degree, major_degree_semitones(degree) + accidental))
}
