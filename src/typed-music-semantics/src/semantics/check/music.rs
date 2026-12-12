//! `chords { ... }` and `phrase { ... }` literals: their context and their bars.
//!
//! What is checked here is what needs no theory: that the context items make sense,
//! that every bar is as long as the meter says, that degrees have a key to be degrees
//! of, that ties join equal pitches, and that dynamics, articulations and tuplets are
//! well formed. Whether a chord symbol's body names a known `ChordQuality`, and what the
//! theories make of the music, is up to the evaluator.
//!
//! Lengths are in whole notes. In a progression, the chords of a bar without a written
//! length share what the others leave of it equally. In a phrase, a note without a
//! written length takes the last written one (a quarter at the start); the first bar may
//! be short, as a pickup.

use std::ops::Range;

use typed_music_parser::ast::{
    ChordAtom, ChordMeasure, ChordRoot, ChordsLiteral, ContextItem, Duration, DynamicValue,
    Expression, KeySpec, MusicContext, MusicKind, NoteItem, Path, PhraseAtom, PhraseItem,
    PhraseLiteral, PhraseMeasure, Tone,
};

use super::literals::MODES;
use super::{Checker, Expect, NodeKey};
use crate::error::SemanticErrorKind;
use crate::rational::Rational;
use crate::semantics::scope::Lookup;
use crate::symbol::{SymbolKind, SyntaxRef};
use crate::types::Type;

pub const DYNAMICS: &[&str] = &[
    "ppp", "pp", "p", "mp", "mf", "f", "ff", "fff", "sfz", "fp",
];

pub const ARTICULATIONS: &[&str] = &[
    "staccato",
    "stacc",
    "staccatissimo",
    "tenuto",
    "ten",
    "accent",
    "marcato",
    "legato",
    "fermata",
];

/// Where everything in a literal sits in time.
#[derive(Debug, Clone)]
pub struct MusicLayout {
    pub kind: MusicKind,
    /// `(numerator, denominator)`: written, inherited through `over`, or 4/4.
    pub meter: (i64, i64),
    pub measures: usize,
    /// One per chord or note item, `%` bars repeated, in order. Dynamics and embedded
    /// phrases have none.
    pub slots: Vec<MusicSlot>,
}

#[derive(Debug, Clone)]
pub struct MusicSlot {
    /// The chord item or note item.
    pub span: Range<usize>,
    pub measure: usize,
    /// From the start of the literal.
    pub start: Rational,
    pub length: Rational,
}

/// What the context of a literal says.
#[derive(Default)]
struct ContextInfo {
    has_key: bool,
    meter: Option<(i64, i64)>,
    /// Bars of the progression a phrase is `over`, when it can be told without evaluating.
    over_measures: Option<usize>,
}

impl<'c, 'a, 'ast> Checker<'c, 'a, 'ast> {
    pub(super) fn check_chords(&mut self, literal: &'ast ChordsLiteral<'ast, 'ast>) -> Type {
        let context = match &literal.context {
            Ok(context) => self.check_context(context, MusicKind::Chords),
            Err(()) => ContextInfo::default(),
        };
        let meter = context.meter.unwrap_or((4, 4));
        let bar = Rational::new(meter.0, meter.1);

        let mut slots = Vec::new();
        let mut previous: Option<Vec<Placed>> = None;
        let mut measure_index = 0usize;
        let mut position = Rational::ZERO;
        for row in literal.rows.iter().flat_map(|rows| rows.iter()) {
            for measure in row.measures {
                let own = match measure {
                    ChordMeasure::Repeat(span) => match &previous {
                        Some(previous) => previous.clone(),
                        None => {
                            self.error(SemanticErrorKind::RepeatWithoutMeasure, span.clone());
                            Vec::new()
                        }
                    },
                    ChordMeasure::Chords { items, span } => {
                        let lengths: Vec<Option<Rational>> = items
                            .iter()
                            .map(|item| item.duration.as_ref().and_then(|d| self.note_value(d)))
                            .collect();
                        let written: Rational = lengths.iter().flatten().fold(Rational::ZERO, |a, b| a + *b);
                        let open = items
                            .iter()
                            .zip(&lengths)
                            .filter(|(item, length)| length.is_none() && item.duration.is_none())
                            .count();
                        let share = if open > 0 {
                            let rest = bar - written;
                            if !rest.is_positive() {
                                self.error(SemanticErrorKind::NoRoomInMeasure, span.clone());
                                Rational::ZERO
                            } else {
                                rest / Rational::integer(open as i64)
                            }
                        } else {
                            if written != bar && lengths.iter().all(Option::is_some) {
                                self.error(
                                    SemanticErrorKind::MeasureLengthMismatch {
                                        expected: bar.to_string(),
                                        found: written.to_string(),
                                    },
                                    span.clone(),
                                );
                            }
                            Rational::ZERO
                        };

                        let mut offset = Rational::ZERO;
                        let mut own = Vec::new();
                        for (item, length) in items.iter().zip(&lengths) {
                            if let Ok(ChordAtom::Symbol(symbol)) = &item.chord {
                                self.check_chord_roots(&symbol.root, symbol.slash.as_ref(), context.has_key);
                            }
                            let length = match (length, &item.duration) {
                                (Some(length), _) => *length,
                                (None, Some(_)) => Rational::ZERO, // already reported
                                (None, None) => share,
                            };
                            own.push((item.span.clone(), offset, length));
                            offset = offset + length;
                        }
                        own
                    }
                };
                for (span, offset, length) in &own {
                    slots.push(super::MusicSlot {
                        span: span.clone(),
                        measure: measure_index,
                        start: position + *offset,
                        length: *length,
                    });
                }
                previous = Some(own);
                measure_index += 1;
                position = position + bar;
            }
        }

        self.cx.output.borrow_mut().music.insert(
            NodeKey::new(self.file, &literal.span),
            MusicLayout {
                kind: MusicKind::Chords,
                meter,
                measures: measure_index,
                slots,
            },
        );
        Type::named(self.cx.lang.chords)
    }

    fn check_chord_roots(&mut self, root: &ChordRoot, slash: Option<&ChordRoot>, has_key: bool) {
        if let ChordRoot::Degree(degree) = root
            && !has_key
        {
            self.error(SemanticErrorKind::DegreeWithoutKey, degree.span.clone());
        }
        if let Some(ChordRoot::Degree(degree)) = slash {
            match root {
                ChordRoot::Pitch(_) => self.error(SemanticErrorKind::InvalidSlash, degree.span.clone()),
                ChordRoot::Degree(_) if !has_key => {} // reported for the root
                ChordRoot::Degree(_) => {}
            }
        }
    }

    pub(super) fn check_phrase(&mut self, literal: &'ast PhraseLiteral<'ast, 'ast>) -> Type {
        let context = match &literal.context {
            Some(context) => self.check_context(context, MusicKind::Phrase),
            None => ContextInfo::default(),
        };
        let meter = context.meter.unwrap_or((4, 4));
        let bar = Rational::new(meter.0, meter.1);

        let measures: Vec<&PhraseMeasure> = literal
            .rows
            .iter()
            .flat_map(|rows| rows.iter())
            .flat_map(|row| row.measures.iter())
            .collect();

        let mut state = PhraseState {
            last_length: Rational::new(1, 4),
            has_key: context.has_key,
            notes: Vec::new(),
            embeds: false,
        };
        let mut slots = Vec::new();
        let mut previous: Option<(Vec<Placed>, Option<Rational>)> = None;
        let mut position = Rational::ZERO;
        let mut pickup = false;
        for (index, measure) in measures.iter().enumerate() {
            let (own, length) = match measure {
                PhraseMeasure::Repeat(span) => match &previous {
                    Some(previous) => previous.clone(),
                    None => {
                        self.error(SemanticErrorKind::RepeatWithoutMeasure, span.clone());
                        (Vec::new(), Some(bar))
                    }
                },
                PhraseMeasure::Items { items, span } => {
                    let mut own = Vec::new();
                    let length = self.walk_phrase_items(items, Rational::integer(1), Rational::ZERO, &mut state, &mut own);
                    if let Some(length) = length {
                        let is_pickup = index == 0 && measures.len() > 1 && length < bar && length.is_positive();
                        if is_pickup {
                            pickup = true;
                        } else if length != bar {
                            self.error(
                                SemanticErrorKind::MeasureLengthMismatch {
                                    expected: bar.to_string(),
                                    found: length.to_string(),
                                },
                                span.clone(),
                            );
                        }
                    }
                    (own, length)
                }
            };
            for (span, offset, length) in &own {
                slots.push(super::MusicSlot {
                    span: span.clone(),
                    measure: index,
                    start: position + *offset,
                    length: *length,
                });
            }
            position = position + length.unwrap_or(bar);
            previous = Some((own, length));
        }

        self.check_ties(&state.notes);

        if let Some(over) = context.over_measures
            && !state.embeds
        {
            let own = measures.len() - usize::from(pickup);
            if own != over && !measures.is_empty() {
                self.error(
                    SemanticErrorKind::MeasureCountMismatch {
                        phrase: own,
                        chords: over,
                    },
                    literal.phrase_keyword.clone(),
                );
            }
        }

        self.cx.output.borrow_mut().music.insert(
            NodeKey::new(self.file, &literal.span),
            MusicLayout {
                kind: MusicKind::Phrase,
                meter,
                measures: measures.len(),
                slots,
            },
        );
        Type::named(self.cx.lang.phrase)
    }

    /// Lays out the items of a bar or a tuplet. Returns their total length, or `None`
    /// when an embedded phrase makes it unknown.
    fn walk_phrase_items(
        &mut self,
        items: &'ast [PhraseItem<'ast, 'ast>],
        scale: Rational,
        start: Rational,
        state: &mut PhraseState<'ast>,
        slots: &mut Vec<Placed>,
    ) -> Option<Rational> {
        let mut offset = Rational::ZERO;
        let mut known = true;
        for item in items {
            match item {
                PhraseItem::Note(note) => {
                    let written = match &note.duration {
                        Some(duration) => match self.note_value(duration) {
                            Some(length) => {
                                state.last_length = length;
                                length
                            }
                            None => state.last_length,
                        },
                        None => state.last_length,
                    };
                    let length = written * scale;
                    self.check_note(note, state.has_key);
                    slots.push((note.span.clone(), start + offset, length));
                    state.notes.push(NoteRef::Note(note));
                    offset = offset + length;
                }
                PhraseItem::Tuplet(tuplet) => {
                    let count = tuplet.count.value.parse::<i64>().ok().filter(|count| *count >= 2);
                    let in_time_of = match &tuplet.in_time_of {
                        Some(Ok(text)) => text.value.parse::<i64>().ok().filter(|value| *value >= 1),
                        Some(Err(())) => None,
                        None => count.map(default_tuplet_space),
                    };
                    let (count, in_time_of) = match (count, in_time_of) {
                        (Some(count), Some(in_time_of)) => (count, in_time_of),
                        _ => {
                            self.error(SemanticErrorKind::InvalidTuplet, tuplet.span.clone());
                            (1, 1)
                        }
                    };
                    let inner_scale = scale * Rational::new(in_time_of, count);
                    match self.walk_phrase_items(tuplet.items, inner_scale, start + offset, state, slots) {
                        Some(length) => offset = offset + length,
                        None => known = false,
                    }
                }
                PhraseItem::Dynamic(dynamic) => match &dynamic.value {
                    Ok(DynamicValue::Name(name)) => {
                        if !DYNAMICS.contains(&name.value) {
                            self.error(
                                SemanticErrorKind::UnknownDynamic {
                                    name: name.value.to_string(),
                                },
                                name.span.clone(),
                            );
                        }
                    }
                    Ok(DynamicValue::Velocity(text)) => {
                        if !text.value.parse::<u32>().is_ok_and(|velocity| velocity <= 127) {
                            self.error(SemanticErrorKind::InvalidVelocity, text.span.clone());
                        }
                    }
                    Err(()) => {}
                },
                PhraseItem::Embed(embed) => {
                    if let Ok(expression) = &embed.expression {
                        let phrase = Type::named(self.cx.lang.phrase);
                        self.check_expression(expression, Expect::Type(phrase));
                    }
                    state.notes.push(NoteRef::Embed);
                    state.embeds = true;
                    known = false;
                }
            }
        }
        known.then_some(offset)
    }

    fn check_note(&mut self, note: &'ast NoteItem<'ast, 'ast>, has_key: bool) {
        let tones: &[Tone] = match &note.atom {
            Ok(PhraseAtom::Tone(tone)) => std::slice::from_ref(tone),
            Ok(PhraseAtom::Chord { tones, .. }) => tones,
            _ => &[],
        };
        if !has_key {
            for tone in tones {
                if let Tone::Degree(degree) = tone {
                    self.error(SemanticErrorKind::DegreeWithoutKey, degree.span.clone());
                }
            }
        }
        for articulation in note.articulations.iter().flatten() {
            if !ARTICULATIONS.contains(&articulation.value) {
                self.error(
                    SemanticErrorKind::UnknownArticulation {
                        name: articulation.value.to_string(),
                    },
                    articulation.span.clone(),
                );
            }
        }
    }

    /// A tied note must be followed by a note of the same pitches.
    fn check_ties(&mut self, notes: &[NoteRef<'ast>]) {
        for (index, current) in notes.iter().enumerate() {
            let NoteRef::Note(note) = current else { continue };
            let Some(tie) = &note.tie else { continue };
            match notes.get(index + 1) {
                None => self.error(SemanticErrorKind::TieWithoutNextNote, tie.clone()),
                Some(NoteRef::Embed) => {}
                Some(NoteRef::Note(next)) => {
                    let same = match (&note.atom, &next.atom) {
                        (Ok(left), Ok(right)) => match (tones_of(left), tones_of(right)) {
                            (Some(mut left), Some(mut right)) => {
                                left.sort_by_key(tone_key);
                                right.sort_by_key(tone_key);
                                left.iter().map(tone_key).eq(right.iter().map(tone_key))
                            }
                            _ => false,
                        },
                        _ => true, // already reported
                    };
                    if !same {
                        self.error(SemanticErrorKind::TieToDifferentPitch, next.span.clone());
                    }
                }
            }
        }
    }

    /// `:4.` as a length in whole notes. `None` (reported) for a value that is not a
    /// power of two from 1 to 128.
    fn note_value(&mut self, duration: &Duration) -> Option<Rational> {
        let Ok(text) = &duration.value else {
            return None;
        };
        let value = text.value.parse::<i64>().ok().filter(|value| {
            (1..=128).contains(value) && (*value & (*value - 1)) == 0
        });
        let Some(value) = value else {
            self.error(
                SemanticErrorKind::InvalidNoteValue {
                    value: text.value.to_string(),
                },
                text.span.clone(),
            );
            return None;
        };
        let base = Rational::new(1, value);
        // each dot adds half of what the previous one added
        let dots = duration.dots.min(8) as u32;
        let factor = Rational::new((1i64 << (dots + 1)) - 1, 1i64 << dots);
        Some(base * factor)
    }

    fn check_context(&mut self, context: &'ast MusicContext<'ast, 'ast>, kind: MusicKind) -> ContextInfo {
        let mut info = ContextInfo::default();
        let mut seen: Vec<&'static str> = Vec::new();
        for item in context.items {
            let (name, span) = match item {
                ContextItem::Key { span, .. } => ("in", span),
                ContextItem::Over { span, .. } => ("over", span),
                ContextItem::Meter(meter) => ("meter", &meter.span),
                ContextItem::Octave { span, .. } => ("octave", span),
            };
            if seen.contains(&name) {
                self.error(SemanticErrorKind::DuplicateContextItem { item: name }, span.clone());
                continue;
            }
            seen.push(name);
            if kind == MusicKind::Chords && matches!(name, "over" | "octave") {
                self.error(SemanticErrorKind::ContextItemNotAllowed { item: name }, span.clone());
                continue;
            }

            match item {
                ContextItem::Key { key, .. } => {
                    info.has_key = true;
                    match key {
                        Ok(KeySpec::Literal { mode, .. }) => {
                            if !MODES.contains(&mode.value) {
                                self.error(
                                    SemanticErrorKind::UnknownMode {
                                        mode: mode.value.to_string(),
                                    },
                                    mode.span.clone(),
                                );
                            }
                        }
                        Ok(KeySpec::Path(path)) => {
                            let key = Type::named(self.cx.lang.key);
                            self.check_path_value(path, key);
                        }
                        Err(()) => {}
                    }
                }
                ContextItem::Over { progression, .. } => {
                    let Ok(path) = progression else { continue };
                    let chords = Type::named(self.cx.lang.chords);
                    self.check_path_value(path, chords);
                    match self.progression_summary(path) {
                        Some(summary) => {
                            info.has_key |= summary.has_key;
                            if info.meter.is_none() {
                                info.meter = summary.meter;
                            }
                            info.over_measures = Some(summary.measures);
                        }
                        // not known before evaluation: give it the benefit of the doubt
                        None => info.has_key = true,
                    }
                }
                ContextItem::Meter(meter) => {
                    let numerator = meter.numerator.value.parse::<i64>().ok().filter(|n| *n > 0);
                    let denominator = meter
                        .denominator
                        .as_ref()
                        .ok()
                        .and_then(|text| text.value.parse::<i64>().ok())
                        .filter(|d| (1..=64).contains(d) && (*d & (*d - 1)) == 0);
                    match (numerator, denominator) {
                        (Some(numerator), Some(denominator)) => {
                            info.meter = Some((numerator, denominator));
                        }
                        _ => {
                            if meter.denominator.is_ok() {
                                self.error(SemanticErrorKind::InvalidMeter, meter.span.clone());
                            }
                        }
                    }
                }
                ContextItem::Octave { octave, .. } => {
                    if let Ok(text) = octave
                        && !text.value.parse::<i64>().is_ok_and(|octave| (-1..=9).contains(&octave))
                    {
                        self.error(SemanticErrorKind::InvalidOctave, text.span.clone());
                    }
                }
            }
        }
        info
    }

    /// `KEY` / `song.main`: a path read as a value.
    fn check_path_value(&mut self, path: &'ast Path<'ast, 'ast>, expected: Type) {
        let Some((first, rest)) = path.segments.split_first() else {
            return;
        };
        let operand = self.check_identifier(first.value, &first.span);
        let mut ty = self.operand_value(operand, &first.span);
        for segment in rest {
            let operand = self.value_member(ty, segment.value, &segment.span);
            ty = self.operand_value(operand, &segment.span);
        }
        self.record_type(&path.span, &ty);
        self.coerce(&ty, &expected, &path.span);
    }

    /// What a progression constant's literal says, read off its syntax.
    fn progression_summary(&self, path: &Path) -> Option<ProgressionSummary> {
        let [single] = path.segments else {
            return None;
        };
        if self.lookup_local(single.value).is_some() {
            return None;
        }
        let Lookup::Found(symbol) = self.cx.scopes.lookup(self.file, single.value) else {
            return None;
        };
        let declaration = self.cx.table.symbol(symbol);
        if declaration.kind != SymbolKind::Const {
            return None;
        }
        let SyntaxRef::Const(binding) = declaration.syntax else {
            return None;
        };
        let Ok(Expression::Chords(literal)) = &binding.value else {
            return None;
        };
        let context = literal.context.as_ref().ok();
        let items = context.map(|context| context.items).unwrap_or(&[]);
        let has_key = items.iter().any(|item| matches!(item, ContextItem::Key { .. }));
        let meter = items.iter().find_map(|item| match item {
            ContextItem::Meter(meter) => {
                let numerator = meter.numerator.value.parse::<i64>().ok()?;
                let denominator = meter.denominator.as_ref().ok()?.value.parse::<i64>().ok()?;
                (numerator > 0 && denominator > 0).then_some((numerator, denominator))
            }
            _ => None,
        });
        let measures = literal
            .rows
            .iter()
            .flat_map(|rows| rows.iter())
            .map(|row| row.measures.len())
            .sum();
        Some(ProgressionSummary {
            has_key,
            meter,
            measures,
        })
    }
}

/// An item's span, its offset in its bar and its length.
type Placed = (Range<usize>, Rational, Rational);

struct ProgressionSummary {
    has_key: bool,
    meter: Option<(i64, i64)>,
    measures: usize,
}

struct PhraseState<'ast> {
    last_length: Rational,
    has_key: bool,
    /// Every note and embedded phrase, in order, for the tie check.
    notes: Vec<NoteRef<'ast>>,
    embeds: bool,
}

enum NoteRef<'ast> {
    Note(&'ast NoteItem<'ast, 'ast>),
    Embed,
}

/// The usual space of a tuplet: a triplet takes the time of two, a quintuplet of four.
fn default_tuplet_space(count: i64) -> i64 {
    if count == 2 {
        return 3;
    }
    let mut space = 1;
    while space * 2 < count {
        space *= 2;
    }
    space
}

fn tones_of<'t>(atom: &'t PhraseAtom) -> Option<Vec<&'t Tone>> {
    match atom {
        PhraseAtom::Tone(tone) => Some(vec![tone]),
        PhraseAtom::Chord { tones, .. } => Some(tones.iter().collect()),
        PhraseAtom::Rest(_) | PhraseAtom::Placeholder(_) => None,
    }
}

/// A tone without its span, for comparing.
fn tone_key(tone: &&Tone) -> (u8, i64, i64, i64) {
    match tone {
        Tone::Note(note) => (
            0,
            note.pitch.letter as i64,
            note.pitch.accidental as i64,
            note.octave as i64,
        ),
        Tone::Degree(degree) => (
            1,
            degree.degree as i64 * 16 + degree.accidental as i64,
            degree.octave_shift as i64,
            0,
        ),
    }
}
