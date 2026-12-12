//! Music knowledge for the editor: chord tones, scale degrees, roman numerals.
//!
//! Everything here is read off the syntax trees without evaluating: the `ChordQuality`
//! and `Interval` constants (`std/chord`, `std/interval`, and any the program declares)
//! are `new` expressions of literals, so their symbols and intervals can be read as
//! written. Keys come from `in C major`, or a constant `key"C major"`.

use std::collections::HashMap;

use typed_music_parser::ast::{
    ChordRoot, ChordSymbol, ContextItem, Expression, KeySpec, Letter, Literal, MusicContext, PitchClass, SourceFile,
    TopItem,
};
use typed_music_semantics::{Analysis, FileId, SymbolKind, SyntaxRef};

use crate::index::Resolver;

/// A spelled pitch class: a letter and its accidental.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Spelled {
    /// 0 = C ... 6 = B.
    pub letter: u8,
    pub accidental: i8,
}

impl Spelled {
    pub fn of(pitch: &PitchClass) -> Spelled {
        Spelled {
            letter: letter_index(pitch.letter),
            accidental: pitch.accidental,
        }
    }

    /// Semitones above C, 0 to 11.
    pub fn pitch_class(self) -> i32 {
        (NATURAL[self.letter as usize] + self.accidental as i32).rem_euclid(12)
    }

    /// The pitch `degree` steps and `semitones` above this one, spelled from the degree.
    pub fn up(self, degree: i32, semitones: i32) -> Spelled {
        let letter = (self.letter as i32 + degree - 1).rem_euclid(7) as u8;
        let target = (self.pitch_class() + semitones).rem_euclid(12);
        let mut accidental = target - NATURAL[letter as usize];
        if accidental > 6 {
            accidental -= 12;
        }
        if accidental < -6 {
            accidental += 12;
        }
        Spelled {
            letter,
            accidental: accidental as i8,
        }
    }

    pub fn name(self) -> String {
        let mut name = ["C", "D", "E", "F", "G", "A", "B"][self.letter as usize].to_string();
        let mark = if self.accidental < 0 { 'b' } else { '#' };
        name.extend(std::iter::repeat_n(mark, self.accidental.unsigned_abs() as usize));
        name
    }
}

const NATURAL: [i32; 7] = [0, 2, 4, 5, 7, 9, 11];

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

/// Semitones of each degree of a mode, from the tonic.
pub fn mode_scale(mode: &str) -> Option<[i32; 7]> {
    Some(match mode {
        "major" | "ionian" => [0, 2, 4, 5, 7, 9, 11],
        "minor" | "aeolian" => [0, 2, 3, 5, 7, 8, 10],
        "dorian" => [0, 2, 3, 5, 7, 9, 10],
        "phrygian" => [0, 1, 3, 5, 7, 8, 10],
        "lydian" => [0, 2, 4, 6, 7, 9, 11],
        "mixolydian" => [0, 2, 4, 5, 7, 9, 10],
        "locrian" => [0, 1, 3, 5, 6, 8, 10],
        "harmonic_minor" => [0, 2, 3, 5, 7, 8, 11],
        "melodic_minor" => [0, 2, 3, 5, 7, 9, 11],
        _ => return None,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Key {
    pub tonic: Spelled,
    pub scale: [i32; 7],
    pub is_major: bool,
}

impl Key {
    pub fn new(tonic: Spelled, mode: &str) -> Option<Key> {
        let scale = mode_scale(mode)?;
        Some(Key {
            tonic,
            scale,
            is_major: scale[2] == 4,
        })
    }

    /// The pitch of a scale degree (1 to 7) with an accidental.
    pub fn degree(&self, degree: u8, accidental: i8) -> Spelled {
        let index = (degree.clamp(1, 7) - 1) as usize;
        self.tonic.up(degree as i32, self.scale[index] + accidental as i32)
    }

    /// Which degree a pitch is, and how far it is from the scale's own note there.
    pub fn degree_of(&self, pitch: Spelled) -> (u8, i32) {
        let degree = (pitch.letter as i32 - self.tonic.letter as i32).rem_euclid(7) as u8 + 1;
        let scale_tone = self.degree(degree, 0);
        let mut difference = (pitch.pitch_class() - scale_tone.pitch_class()).rem_euclid(12);
        if difference > 6 {
            difference -= 12;
        }
        (degree, difference)
    }
}

/// One `ChordQuality` constant, as written.
#[derive(Debug, Clone)]
pub struct Quality {
    pub name: String,
    pub symbols: Vec<String>,
    /// `(degree, semitones)` from the root.
    pub intervals: Vec<(i32, i32)>,
}

impl Quality {
    fn has(&self, semitones: i32) -> bool {
        self.intervals.iter().any(|(_, s)| *s == semitones)
    }
}

/// The qualities and intervals the program declares.
#[derive(Debug, Default)]
pub struct Theory {
    pub qualities: Vec<Quality>,
    intervals: HashMap<String, (i32, i32)>,
}

impl Theory {
    pub fn read(analysis: &Analysis) -> Theory {
        Theory::from_files(analysis.program.files().map(|file| analysis.program.unit(file).ast.ast()))
    }

    /// The qualities and intervals some syntax trees declare.
    pub fn from_files<'s>(files: impl IntoIterator<Item = &'s SourceFile<'s, 's>>) -> Theory {
        let mut theory = Theory::default();
        let mut quality_fields = Vec::new();
        for ast in files {
            for item in ast.items.iter() {
                let TopItem::Binding(binding) = item else { continue };
                let (Ok(name), Ok(Expression::New(new))) = (&binding.name, &binding.value) else {
                    continue;
                };
                let Ok(path) = &new.type_path else { continue };
                let Ok(fields) = &new.fields else { continue };
                let field = |wanted: &str| {
                    fields
                        .iter()
                        .find(|field| field.name.value == wanted)
                        .and_then(|field| field.value.as_ref().ok())
                };
                match path.segments.last().map(|segment| segment.value) {
                    Some("Interval") => {
                        if let (Some(degree), Some(semitones)) = (integer(field("degree")), integer(field("semitones"))) {
                            theory.intervals.insert(name.value.to_string(), (degree, semitones));
                        }
                    }
                    Some("ChordQuality") => {
                        let strings = |expression: Option<&Expression>| -> Vec<String> {
                            match expression {
                                Some(Expression::Array(array)) => array
                                    .elements
                                    .iter()
                                    .filter_map(|element| match element {
                                        Expression::Literal(Literal::String(text)) => {
                                            Some(text.value.trim_matches('"').to_string())
                                        }
                                        _ => None,
                                    })
                                    .collect(),
                                _ => Vec::new(),
                            }
                        };
                        let names = |expression: Option<&Expression>| -> Vec<String> {
                            match expression {
                                Some(Expression::Array(array)) => array
                                    .elements
                                    .iter()
                                    .filter_map(|element| match element {
                                        Expression::Identifier(name) => Some(name.value.to_string()),
                                        _ => None,
                                    })
                                    .collect(),
                                _ => Vec::new(),
                            }
                        };
                        quality_fields.push((name.value.to_string(), strings(field("symbols")), names(field("intervals"))));
                    }
                    _ => {}
                }
            }
        }
        for (name, symbols, intervals) in quality_fields {
            let intervals = intervals
                .iter()
                .filter_map(|interval| theory.intervals.get(interval).copied())
                .collect();
            theory.qualities.push(Quality { name, symbols, intervals });
        }
        theory
    }

    /// The quality a chord symbol body (`m7`) names.
    pub fn quality(&self, body: &str) -> Option<&Quality> {
        self.qualities.iter().find(|quality| quality.symbols.iter().any(|symbol| symbol == body))
    }

    /// The tones of a chord, root first, tensions after.
    pub fn tones(&self, root: Spelled, symbol: &ChordSymbol) -> Option<Vec<(i32, Spelled)>> {
        let quality = self.quality(symbol.body.value)?;
        let mut tones: Vec<(i32, Spelled)> = quality
            .intervals
            .iter()
            .map(|(degree, semitones)| (*degree, root.up(*degree, *semitones)))
            .collect();
        if let Some(tensions) = &symbol.tensions {
            for tension in tensions.value.split([',', ' ']).filter(|part| !part.is_empty()) {
                let accidental: i32 = tension.chars().take_while(|c| matches!(c, 'b' | '#')).map(|c| if c == 'b' { -1 } else { 1 }).sum();
                let digits: String = tension.chars().filter(char::is_ascii_digit).collect();
                if let Ok(degree) = digits.parse::<i32>() {
                    let octave = (degree - 1) / 7;
                    let semitones = NATURAL[((degree - 1) % 7) as usize] + 12 * octave + accidental;
                    tones.push((degree, root.up(degree, semitones)));
                }
            }
        }
        Some(tones)
    }

    /// The chord as a roman numeral in a key: `V7`, `ii`, `bVII`, `vii°`.
    pub fn roman(&self, key: &Key, root: Spelled, body: &str) -> String {
        let (degree, difference) = key.degree_of(root);
        let quality = self.quality(body);
        let minor = quality.is_some_and(|q| q.has(3) && !q.has(4));
        let diminished = quality.is_some_and(|q| q.has(3) && q.has(6) && !q.has(7));
        let augmented = quality.is_some_and(|q| q.has(4) && q.has(8) && !q.has(7));
        let numeral = ["I", "II", "III", "IV", "V", "VI", "VII"][(degree - 1) as usize];
        let mut text = String::new();
        let mark = if difference < 0 { 'b' } else { '#' };
        text.extend(std::iter::repeat_n(mark, difference.unsigned_abs() as usize));
        if minor || diminished {
            text.push_str(&numeral.to_lowercase());
        } else {
            text.push_str(numeral);
        }
        let suffix = match body {
            "" | "M" | "maj" | "m" | "min" | "-" => String::new(),
            "dim" | "o" => "°".to_string(),
            "dim7" | "o7" => "°7".to_string(),
            "m7b5" | "ø" => "ø7".to_string(),
            "aug" | "+" => "+".to_string(),
            _ if augmented => format!("+{}", body.trim_start_matches(['+']).trim_start_matches("aug")),
            _ if minor => body
                .strip_prefix("min")
                .or_else(|| body.strip_prefix('m'))
                .or_else(|| body.strip_prefix('-'))
                .unwrap_or(body)
                .to_string(),
            _ => body.to_string(),
        };
        text.push_str(&suffix);
        text
    }
}

fn integer(expression: Option<&Expression>) -> Option<i32> {
    match expression? {
        Expression::Literal(Literal::Integer(text)) => text.value.replace('_', "").parse().ok(),
        _ => None,
    }
}

/// The key a music literal is in: `in C major`, `in KEY` (a constant `key"..."`), or the
/// key of the progression it is `over`.
pub fn literal_key(analysis: &Analysis, resolver: &Resolver, file: FileId, context: Option<&MusicContext>) -> Option<Key> {
    let context = context?;
    for item in context.items.iter() {
        match item {
            ContextItem::Key { key: Ok(KeySpec::Literal { tonic, mode, .. }), .. } => {
                return Key::new(Spelled::of(tonic), mode.value);
            }
            ContextItem::Key { key: Ok(KeySpec::Path(path)), .. } => {
                let segment = path.segments.last()?;
                let symbol = resolver.resolve(file, segment.value, segment.span.start)?;
                return constant_key(analysis, symbol);
            }
            _ => {}
        }
    }
    for item in context.items.iter() {
        if let ContextItem::Over { progression: Ok(path), .. } = item {
            let segment = path.segments.last()?;
            let symbol = resolver.resolve(file, segment.value, segment.span.start)?;
            let SyntaxRef::Const(binding) = analysis.table.symbol(symbol).syntax else { return None };
            if let Ok(Expression::Chords(literal)) = &binding.value {
                return literal_key(analysis, resolver, analysis.table.symbol(symbol).file, literal.context.as_ref().ok());
            }
        }
    }
    None
}

fn constant_key(analysis: &Analysis, symbol: typed_music_semantics::SymbolId) -> Option<Key> {
    let symbol = analysis.table.symbol(symbol);
    if symbol.kind != SymbolKind::Const {
        return None;
    }
    let SyntaxRef::Const(binding) = symbol.syntax else { return None };
    let Ok(Expression::Literal(Literal::Tagged { tag, content, .. })) = &binding.value else {
        return None;
    };
    if tag.value != "key" {
        return None;
    }
    let text = content.value.trim_matches('"');
    let (tonic, mode) = text.split_once(' ')?;
    let pitch = typed_music_parser::music::parse_pitch_class(tonic, 0)?;
    Key::new(Spelled::of(&pitch), mode.trim())
}

/// The root of a chord symbol, a degree read in `key`.
pub fn chord_root(root: &ChordRoot, key: Option<&Key>) -> Option<Spelled> {
    match root {
        ChordRoot::Pitch(pitch) => Some(Spelled::of(pitch)),
        ChordRoot::Degree(degree) => key.map(|key| key.degree(degree.degree, degree.accidental)),
    }
}

/// `1/4` -> `quarter` and so on, for the common note values: the end of a message key.
pub fn note_value_name(numerator: i64, denominator: i64) -> Option<&'static str> {
    Some(match (numerator, denominator) {
        (1, 1) => "whole",
        (1, 2) => "half",
        (1, 4) => "quarter",
        (1, 8) => "eighth",
        (1, 16) => "sixteenth",
        (1, 32) => "thirty_second",
        (3, 2) => "dotted_whole",
        (3, 4) => "dotted_half",
        (3, 8) => "dotted_quarter",
        (3, 16) => "dotted_eighth",
        (7, 8) => "double_dotted_half",
        (7, 16) => "double_dotted_quarter",
        (1, 3) => "half_triplet",
        (1, 6) => "quarter_triplet",
        (1, 12) => "eighth_triplet",
        _ => return None,
    })
}

/// "3rd", "7th", from a chord degree.
pub fn ordinal(degree: i32) -> String {
    let suffix = match (degree % 10, degree % 100) {
        (1, 11) | (2, 12) | (3, 13) => "th",
        (1, _) => "st",
        (2, _) => "nd",
        (3, _) => "rd",
        _ => "th",
    };
    format!("{degree}{suffix}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spelled(name: &str) -> Spelled {
        Spelled::of(&typed_music_parser::music::parse_pitch_class(name, 0).unwrap())
    }

    #[test]
    fn spelling() {
        assert_eq!(spelled("C").up(3, 4).name(), "E");
        assert_eq!(spelled("Eb").up(3, 4).name(), "G");
        assert_eq!(spelled("F#").up(7, 10).name(), "E");
        assert_eq!(spelled("Cb").up(5, 7).name(), "Gb");
        assert_eq!(spelled("B").up(3, 3).name(), "D");
    }

    #[test]
    fn degrees_in_keys() {
        let c = Key::new(spelled("C"), "major").unwrap();
        assert_eq!(c.degree_of(spelled("G")), (5, 0));
        assert_eq!(c.degree_of(spelled("Bb")), (7, -1));
        let a = Key::new(spelled("A"), "minor").unwrap();
        assert_eq!(a.degree(3, 0).name(), "C");
        assert_eq!(a.degree_of(spelled("G#")), (7, 1));
    }
}
