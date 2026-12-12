//! Music values and the arithmetic of pitches.
//!
//! Pitches keep their spelling: `Eb` and `D#` sound the same but are different pitch
//! classes, so a transposed or derived pitch is spelled from the letter the interval
//! lands on (a third above `C` is an `E` of some kind, never an `Fb`... unless the
//! interval says so).

use std::sync::Arc;

use typed_music_parser::ast::{Letter, PitchClass as PitchSyntax};
use typed_music_semantics::{FileId, Rational};

use crate::value::{Source, Value};

/// Semitones of the natural letters above C.
const LETTER_SEMITONES: [i64; 7] = [0, 2, 4, 5, 7, 9, 11];
const LETTER_NAMES: [char; 7] = ['C', 'D', 'E', 'F', 'G', 'A', 'B'];

/// What a pitch was written as: the music it comes from, so a player can show what is
/// sounding. A pitch derived from another one (transposed, put in an octave, a tone of a
/// chord) keeps the origin of the one it comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Origin {
    pub file: FileId,
    pub start: u32,
    pub end: u32,
    pub kind: OriginKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OriginKind {
    /// A note of a phrase, or a note written in code.
    Note,
    /// A chord symbol: the tones of the chord come from it.
    Chord,
}

impl Origin {
    pub fn new(file: FileId, span: &std::ops::Range<usize>, kind: OriginKind) -> Origin {
        Origin {
            file,
            start: span.start as u32,
            end: span.end as u32,
            kind,
        }
    }

    pub fn source(self) -> Source {
        Source {
            file: self.file,
            span: self.start as usize..self.end as usize,
        }
    }
}

/// A pitch class, as spelled: a letter (0 is C, 6 is B) and accidentals (sharps
/// positive). Its origin is not part of what it is: `==` and hashing ignore it.
#[derive(Debug, Clone, Copy)]
pub struct Pitch {
    pub letter: u8,
    pub accidental: i8,
    pub origin: Option<Origin>,
}

impl PartialEq for Pitch {
    fn eq(&self, other: &Self) -> bool {
        self.letter == other.letter && self.accidental == other.accidental
    }
}

impl Eq for Pitch {}

impl std::hash::Hash for Pitch {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.letter.hash(state);
        self.accidental.hash(state);
    }
}

impl Pitch {
    pub fn new(letter: u8, accidental: i8) -> Pitch {
        Pitch {
            letter,
            accidental,
            origin: None,
        }
    }

    pub fn from_syntax(pitch: &PitchSyntax) -> Pitch {
        Pitch::new(letter_index(pitch.letter), pitch.accidental)
    }

    pub fn with_origin(self, origin: Option<Origin>) -> Pitch {
        Pitch { origin, ..self }
    }

    /// 0 for C up to 11 for B.
    pub fn semitone(self) -> i64 {
        (LETTER_SEMITONES[self.letter as usize] + self.accidental as i64).rem_euclid(12)
    }

    pub fn name(self) -> String {
        let mut name = LETTER_NAMES[self.letter as usize].to_string();
        let mark = if self.accidental > 0 { '#' } else { 'b' };
        for _ in 0..self.accidental.unsigned_abs() {
            name.push(mark);
        }
        name
    }

    /// Up by an interval: `degree` letters (1 is a unison) and `semitones`.
    pub fn transpose(self, degree: i64, semitones: i64) -> Pitch {
        let note = NoteValue {
            pitch: self,
            octave: 4,
        };
        note.transpose(degree, semitones)
            .map(|note| note.pitch)
            .unwrap_or(self)
    }

    pub fn at(self, octave: i64) -> NoteValue {
        NoteValue {
            pitch: self,
            octave: octave as i32,
        }
    }
}

pub fn letter_index(letter: Letter) -> u8 {
    match letter {
        Letter::C => 0,
        Letter::D => 1,
        Letter::E => 2,
        Letter::F => 3,
        Letter::G => 4,
        Letter::A => 5,
        Letter::B => 6,
    }
}

/// A pitch in an octave. Scientific pitch notation: C4 is middle C, MIDI 60. Its origin
/// is its pitch's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct NoteValue {
    pub pitch: Pitch,
    pub octave: i32,
}

impl NoteValue {
    /// The MIDI note number. `B#3` is 60, like `C4`.
    pub fn midi(self) -> i64 {
        (self.octave as i64 + 1) * 12
            + LETTER_SEMITONES[self.pitch.letter as usize]
            + self.pitch.accidental as i64
    }

    pub fn name(self) -> String {
        format!("{}{}", self.pitch.name(), self.octave)
    }

    pub fn with_origin(self, origin: Option<Origin>) -> NoteValue {
        NoteValue {
            pitch: self.pitch.with_origin(origin),
            ..self
        }
    }

    /// Up (or down, for a negative `degree`) by an interval. `None` when the spelling
    /// would need more accidentals than fit.
    pub fn transpose(self, degree: i64, semitones: i64) -> Option<NoteValue> {
        let steps = if degree >= 1 {
            degree - 1
        } else if degree <= -1 {
            degree + 1
        } else {
            0
        };
        let absolute = self.octave as i64 * 7 + self.pitch.letter as i64 + steps;
        let octave = absolute.div_euclid(7);
        let letter = absolute.rem_euclid(7) as u8;
        let natural = (octave + 1) * 12 + LETTER_SEMITONES[letter as usize];
        let target = self.midi() + semitones;
        let accidental = i8::try_from(target - natural).ok()?;
        Some(NoteValue {
            pitch: Pitch {
                letter,
                accidental,
                origin: self.pitch.origin,
            },
            octave: i32::try_from(octave).ok()?,
        })
    }
}

/// The modes `in` and `key"..."` accept, with their names in `std/core`'s `Mode` and the
/// semitones of their seven degrees.
pub const MODES: &[(&str, &str, [i64; 7])] = &[
    ("major", "Major", [0, 2, 4, 5, 7, 9, 11]),
    ("minor", "Minor", [0, 2, 3, 5, 7, 8, 10]),
    ("ionian", "Ionian", [0, 2, 4, 5, 7, 9, 11]),
    ("dorian", "Dorian", [0, 2, 3, 5, 7, 9, 10]),
    ("phrygian", "Phrygian", [0, 1, 3, 5, 7, 8, 10]),
    ("lydian", "Lydian", [0, 2, 4, 6, 7, 9, 11]),
    ("mixolydian", "Mixolydian", [0, 2, 4, 5, 7, 9, 10]),
    ("aeolian", "Aeolian", [0, 2, 3, 5, 7, 8, 10]),
    ("locrian", "Locrian", [0, 1, 3, 5, 6, 8, 10]),
    ("harmonic_minor", "HarmonicMinor", [0, 2, 3, 5, 7, 8, 11]),
    ("melodic_minor", "MelodicMinor", [0, 2, 3, 5, 7, 9, 11]),
];

pub const MAJOR_SCALE: [i64; 7] = [0, 2, 4, 5, 7, 9, 11];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct KeyValue {
    pub tonic: Pitch,
    /// Index into [`MODES`].
    pub mode: usize,
}

impl KeyValue {
    pub fn from_name(tonic: Pitch, mode: &str) -> Option<KeyValue> {
        MODES
            .iter()
            .position(|(name, _, _)| *name == mode)
            .map(|mode| KeyValue { tonic, mode })
    }

    pub fn scale(self) -> [i64; 7] {
        MODES[self.mode].2
    }

    pub fn name(self) -> String {
        format!("{} {}", self.tonic.name(), MODES[self.mode].0)
    }

    /// The pitch of a scale degree (1 to 7, wrapping), spelled on the right letter.
    pub fn degree(self, degree: i64) -> Pitch {
        let index = (degree - 1).rem_euclid(7);
        self.tonic.transpose(index + 1, self.scale()[index as usize])
    }

    pub fn contains(self, pitch: Pitch) -> bool {
        (1..=7).any(|degree| self.degree(degree).semitone() == pitch.semitone())
    }

    /// A degree with accidentals in an octave: the tonic sits in `octave`, the degrees
    /// above it count up from there, and each `'` / `,` moves an octave.
    pub fn degree_note(self, degree: i64, accidental: i64, octave: i64) -> Option<NoteValue> {
        let index = (degree - 1).rem_euclid(7);
        let tonic = self.tonic.at(octave);
        tonic.transpose(index + 1, self.scale()[index as usize] + accidental)
    }
}

/// Semitones of a degree of the major scale, counted past the octave: 9 is 14.
pub fn major_degree_semitones(degree: i64) -> i64 {
    let index = (degree - 1).rem_euclid(7);
    MAJOR_SCALE[index as usize] + 12 * (degree - 1).div_euclid(7)
}

/// The usual space of a tuplet: a triplet takes the time of two, a quintuplet of four.
pub fn default_tuplet_space(count: i64) -> i64 {
    if count == 2 {
        return 3;
    }
    let mut space = 1;
    while space * 2 < count {
        space *= 2;
    }
    space
}

/// The MIDI velocity of a dynamic mark, and whether it lasts (`sfz` and `fp` change only
/// the next note; `fp` then drops to `p`).
pub fn dynamic_velocity(name: &str) -> Option<(u8, Option<u8>)> {
    Some(match name {
        "ppp" => (20, None),
        "pp" => (36, None),
        "p" => (52, None),
        "mp" => (66, None),
        "mf" => (80, None),
        "f" => (96, None),
        "ff" => (112, None),
        "fff" => (124, None),
        "sfz" => (112, Some(0)),
        "fp" => (96, Some(52)),
        _ => return None,
    })
}

/// The velocity notes get before any dynamic: `mf`.
pub const DEFAULT_VELOCITY: u8 = 80;

/// One chord of a progression, placed in time.
#[derive(Debug, Clone)]
pub struct ChordEventData<'ast> {
    /// A `Chord` struct; `None` for a `?`.
    pub chord: Option<Value<'ast>>,
    pub start: Rational,
    pub length: Rational,
    pub measure: i64,
    pub unchecked: bool,
    /// The chord item.
    pub source: Option<Source>,
    /// The `?` itself, which a suggestion replaces.
    pub placeholder: Option<Source>,
}

#[derive(Debug, Clone)]
pub struct ChordsValue<'ast> {
    pub key: Option<KeyValue>,
    pub meter: (i64, i64),
    pub measures: i64,
    pub events: Vec<ChordEventData<'ast>>,
    /// The literal, for diagnostics about the whole progression.
    pub source: Option<Source>,
}

impl ChordsValue<'_> {
    pub fn events_equal(&self, other: &ChordsValue) -> bool {
        self.key == other.key
            && self.meter == other.meter
            && self.events.len() == other.events.len()
            && self.events.iter().zip(&other.events).all(|(a, b)| {
                a.chord == b.chord && a.start == b.start && a.length == b.length
            })
    }

    pub fn bar(&self) -> Rational {
        Rational::new(self.meter.0, self.meter.1)
    }
}

/// One note, chord, rest or placeholder of a phrase, placed in time.
#[derive(Debug, Clone, PartialEq)]
pub struct NoteEventData {
    pub notes: Vec<NoteValue>,
    pub placeholder: bool,
    pub start: Rational,
    pub length: Rational,
    pub measure: i64,
    pub velocity: u8,
    pub articulations: Vec<Arc<str>>,
    pub tied: bool,
    pub unchecked: bool,
    /// The note item.
    pub source: Option<Source>,
    /// The `?` itself, which a suggestion replaces.
    pub placeholder_source: Option<Source>,
}

#[derive(Debug, Clone)]
pub struct PhraseValue<'ast> {
    pub key: Option<KeyValue>,
    pub meter: (i64, i64),
    pub events: Vec<NoteEventData>,
    /// In whole notes.
    pub length: Rational,
    /// The progression the phrase is `over`, for the theories.
    pub over: Option<Arc<ChordsValue<'ast>>>,
    pub source: Option<Source>,
}

impl PhraseValue<'_> {
    pub fn events_equal(&self, other: &PhraseValue) -> bool {
        self.key == other.key
            && self.meter == other.meter
            && self.length == other.length
            && self.events.len() == other.events.len()
            && self.events.iter().zip(&other.events).all(|(a, b)| {
                a.notes == b.notes && a.start == b.start && a.length == b.length && a.velocity == b.velocity
            })
    }

    pub fn bar(&self) -> Rational {
        Rational::new(self.meter.0, self.meter.1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pitch(letter: u8, accidental: i8) -> Pitch {
        Pitch::new(letter, accidental)
    }

    #[test]
    fn spelling_follows_the_interval() {
        // a major third above C is E, above Eb is G, above B is D#
        assert_eq!(pitch(0, 0).transpose(3, 4).name(), "E");
        assert_eq!(pitch(2, -1).transpose(3, 4).name(), "G");
        assert_eq!(pitch(6, 0).transpose(3, 4).name(), "D#");
        // a diminished fifth above B is F
        assert_eq!(pitch(6, 0).transpose(5, 6).name(), "F");
    }

    #[test]
    fn notes_cross_octaves() {
        let b4 = pitch(6, 0).at(4);
        assert_eq!(b4.midi(), 71);
        let up = b4.transpose(2, 1).unwrap();
        assert_eq!(up.name(), "C5");
        let down = pitch(0, 0).at(4).transpose(-2, -1).unwrap();
        assert_eq!(down.name(), "B3");
        assert_eq!(pitch(6, 1).at(3).midi(), 60);
    }

    #[test]
    fn keys_spell_their_degrees() {
        let e_flat_major = KeyValue::from_name(pitch(2, -1), "major").unwrap();
        let degrees: Vec<String> = (1..=7).map(|d| e_flat_major.degree(d).name()).collect();
        assert_eq!(degrees, ["Eb", "F", "G", "Ab", "Bb", "C", "D"]);
        let a_minor = KeyValue::from_name(pitch(5, 0), "minor").unwrap();
        assert_eq!(a_minor.degree_note(3, 0, 4).unwrap().name(), "C5");
        assert!(a_minor.contains(pitch(6, 0)));
        assert!(!a_minor.contains(pitch(6, -1)));
    }

    #[test]
    fn extended_degrees() {
        assert_eq!(major_degree_semitones(9), 14);
        assert_eq!(major_degree_semitones(11), 17);
        assert_eq!(major_degree_semitones(13), 21);
    }
}
