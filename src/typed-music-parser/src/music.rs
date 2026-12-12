//! Scanners for music notation text.
//!
//! The parser collects a run of adjacent tokens (see [`crate::lexer::Lexer::take_adjacent_run`])
//! and hands its text here. Every scanner takes the text and the byte offset it starts at,
//! so the spans it produces point back into the source file.

use crate::ast::{
    ChordRoot, ChordSymbol, DegreeNote, Letter, NoteSymbol, PitchClass, RomanDegree, Spanned, Tone,
};

/// Roman numerals, longest first so that `VII` is not read as `V` followed by `II`.
const ROMAN_NUMERALS: &[(&str, u8)] = &[
    ("VII", 7),
    ("III", 3),
    ("VI", 6),
    ("IV", 4),
    ("II", 2),
    ("V", 5),
    ("I", 1),
];

fn letter(byte: u8) -> Option<Letter> {
    Some(match byte {
        b'C' => Letter::C,
        b'D' => Letter::D,
        b'E' => Letter::E,
        b'F' => Letter::F,
        b'G' => Letter::G,
        b'A' => Letter::A,
        b'B' => Letter::B,
        _ => return None,
    })
}

/// `#` and `b` from the start of `text`: the accidental and the bytes read.
fn accidentals(text: &str) -> (i8, usize) {
    let mut accidental: i8 = 0;
    let mut length = 0;
    for byte in text.bytes() {
        match byte {
            b'#' => accidental = accidental.saturating_add(1),
            b'b' => accidental = accidental.saturating_sub(1),
            _ => break,
        }
        length += 1;
    }
    (accidental, length)
}

/// A pitch class at the start of `text`: a letter, then accidentals.
/// Returns the pitch and the bytes read.
pub fn scan_pitch_class(text: &str, offset: usize) -> Option<(PitchClass, usize)> {
    let letter = letter(*text.as_bytes().first()?)?;
    let (accidental, length) = accidentals(&text[1..]);
    let end = 1 + length;

    Some((
        PitchClass {
            letter,
            accidental,
            span: offset..offset + end,
        },
        end,
    ))
}

/// A pitch class that is the whole of `text`.
pub fn parse_pitch_class(text: &str, offset: usize) -> Option<PitchClass> {
    match scan_pitch_class(text, offset)? {
        (pitch, length) if length == text.len() => Some(pitch),
        _ => None,
    }
}

/// A chord root at the start of `text`: a pitch class, or accidentals and a roman numeral.
fn scan_chord_root(text: &str, offset: usize) -> Option<(ChordRoot, usize)> {
    if let Some((pitch, length)) = scan_pitch_class(text, offset) {
        return Some((ChordRoot::Pitch(pitch), length));
    }

    let (accidental, accidental_length) = accidentals(text);
    let rest = &text[accidental_length..];
    let (numeral, degree) = ROMAN_NUMERALS
        .iter()
        .find(|(numeral, _)| rest.starts_with(numeral))?;
    let end = accidental_length + numeral.len();

    Some((
        ChordRoot::Degree(RomanDegree {
            accidental,
            degree: *degree,
            span: offset..offset + end,
        }),
        end,
    ))
}

/// A chord symbol: root + body + `(tensions)` + `/slash`.
///
/// - The root is greedy about accidentals: `Cb9` is a C flat chord, write `C7(b9)` for
///   the tension.
/// - `/` is a slash only when a whole chord root follows it, so `C6/9` keeps `6/9` as
///   its body.
/// - The tensions are the last parenthesized group, and must be followed by nothing
///   but the slash.
pub fn parse_chord_symbol<'input>(
    text: &'input str,
    offset: usize,
) -> Result<ChordSymbol<'input>, ChordSymbolError> {
    let (root, root_length) = scan_chord_root(text, offset).ok_or(ChordSymbolError::InvalidRoot)?;

    let mut rest_end = text.len();

    // `/X` at the end, where X is a whole chord root
    let mut slash = None;
    if let Some(slash_index) = text.rfind('/')
        && slash_index >= root_length
    {
        let candidate = &text[slash_index + 1..];
        if let Some((slash_root, length)) = scan_chord_root(candidate, offset + slash_index + 1)
            && length == candidate.len()
        {
            slash = Some(slash_root);
            rest_end = slash_index;
        }
    }

    let rest = &text[root_length..rest_end];

    let (body_end, tensions) = match rest.find('(') {
        Some(open) => {
            let close = rest[open..]
                .find(')')
                .map(|close| open + close)
                .ok_or(ChordSymbolError::UnclosedTensions)?;
            if close + 1 != rest.len() {
                return Err(ChordSymbolError::TextAfterTensions);
            }
            let start = root_length + open + 1;
            let end = root_length + close;
            (
                root_length + open,
                Some(Spanned::new(
                    &text[start..end],
                    offset + start..offset + end,
                )),
            )
        }
        None => {
            if rest.contains(')') {
                return Err(ChordSymbolError::UnclosedTensions);
            }
            (rest_end, None)
        }
    };

    Ok(ChordSymbol {
        root,
        body: Spanned::new(
            &text[root_length..body_end],
            offset + root_length..offset + body_end,
        ),
        tensions,
        slash,
        text: Spanned::new(text, offset..offset + text.len()),
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChordSymbolError {
    /// Neither a pitch class nor a roman numeral at the start.
    InvalidRoot,
    /// `(` without `)`, or `)` without `(`.
    UnclosedTensions,
    /// `C7(b9)x`
    TextAfterTensions,
}

/// What a note run in a phrase turned out to be.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NoteText {
    Tone(Tone),
    /// `r`
    Rest,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoteError {
    /// Not a note, a degree or a rest at all.
    Invalid,
    /// `E` without an octave.
    MissingOctave,
    /// A degree outside 1 to 7.
    InvalidDegree,
}

/// A note in a phrase: `Eb5`, `C-1`, a degree like `b3` / `#4'` / `7,`, or the rest `r`.
pub fn parse_note(text: &str, offset: usize) -> Result<NoteText, NoteError> {
    if text == "r" {
        return Ok(NoteText::Rest);
    }

    if let Some((pitch, length)) = scan_pitch_class(text, offset) {
        let octave_text = &text[length..];
        if octave_text.is_empty() {
            return Err(NoteError::MissingOctave);
        }
        let digits = octave_text.strip_prefix('-').unwrap_or(octave_text);
        if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err(NoteError::Invalid);
        }
        let octave: i32 = octave_text.parse().map_err(|_| NoteError::Invalid)?;

        return Ok(NoteText::Tone(Tone::Note(NoteSymbol {
            pitch,
            octave,
            span: offset..offset + text.len(),
        })));
    }

    let (accidental, accidental_length) = accidentals(text);
    let rest = &text[accidental_length..];
    let digits = rest
        .bytes()
        .take_while(|byte| byte.is_ascii_digit())
        .count();
    if digits == 0 {
        return Err(NoteError::Invalid);
    }
    let degree: u8 = rest[..digits]
        .parse()
        .map_err(|_| NoteError::InvalidDegree)?;
    if !(1..=7).contains(&degree) {
        return Err(NoteError::InvalidDegree);
    }

    let mut octave_shift: i8 = 0;
    for byte in rest[digits..].bytes() {
        match byte {
            b'\'' => octave_shift = octave_shift.saturating_add(1),
            b',' => octave_shift = octave_shift.saturating_sub(1),
            _ => return Err(NoteError::Invalid),
        }
    }

    Ok(NoteText::Tone(Tone::Degree(DegreeNote {
        accidental,
        degree,
        octave_shift,
        span: offset..offset + text.len(),
    })))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chord(text: &str) -> ChordSymbol<'_> {
        parse_chord_symbol(text, 0).unwrap()
    }

    #[test]
    fn chord_symbols() {
        let symbol = chord("C#m7(b9)/E");
        assert_eq!(
            symbol.root,
            ChordRoot::Pitch(PitchClass {
                letter: Letter::C,
                accidental: 1,
                span: 0..2
            })
        );
        assert_eq!(symbol.body.value, "m7");
        assert_eq!(symbol.tensions.as_ref().unwrap().value, "b9");
        assert_eq!(symbol.tensions.as_ref().unwrap().span, 5..7);
        assert!(matches!(
            symbol.slash,
            Some(ChordRoot::Pitch(PitchClass {
                letter: Letter::E,
                accidental: 0,
                ..
            }))
        ));

        let symbol = chord("Cbdim7");
        assert!(matches!(
            symbol.root,
            ChordRoot::Pitch(PitchClass {
                letter: Letter::C,
                accidental: -1,
                ..
            })
        ));
        assert_eq!(symbol.body.value, "dim7");

        assert_eq!(chord("Eb").body.value, "");
        assert_eq!(chord("C6/9").body.value, "6/9");
        assert!(chord("C6/9").slash.is_none());
        assert_eq!(chord("CΔ7").body.value, "Δ7");
        assert_eq!(chord("C7(b9,#11)").tensions.unwrap().value, "b9,#11");
    }

    #[test]
    fn roman_chord_symbols() {
        let symbol = chord("#IVmM9");
        assert_eq!(
            symbol.root,
            ChordRoot::Degree(RomanDegree {
                accidental: 1,
                degree: 4,
                span: 0..3
            })
        );
        assert_eq!(symbol.body.value, "mM9");

        let symbol = chord("bVII7");
        assert!(matches!(
            symbol.root,
            ChordRoot::Degree(RomanDegree {
                accidental: -1,
                degree: 7,
                ..
            })
        ));
        assert_eq!(symbol.body.value, "7");

        let symbol = chord("V7/V");
        assert!(matches!(
            symbol.slash,
            Some(ChordRoot::Degree(RomanDegree { degree: 5, .. }))
        ));
    }

    #[test]
    fn invalid_chord_symbols() {
        assert_eq!(
            parse_chord_symbol("xm7", 0).unwrap_err(),
            ChordSymbolError::InvalidRoot
        );
        assert_eq!(
            parse_chord_symbol("C7(b9", 0).unwrap_err(),
            ChordSymbolError::UnclosedTensions
        );
        assert_eq!(
            parse_chord_symbol("C7(b9)x", 0).unwrap_err(),
            ChordSymbolError::TextAfterTensions
        );
    }

    #[test]
    fn notes() {
        assert_eq!(
            parse_note("Eb5", 10).unwrap(),
            NoteText::Tone(Tone::Note(NoteSymbol {
                pitch: PitchClass {
                    letter: Letter::E,
                    accidental: -1,
                    span: 10..12
                },
                octave: 5,
                span: 10..13
            }))
        );
        assert!(matches!(
            parse_note("C-1", 0).unwrap(),
            NoteText::Tone(Tone::Note(NoteSymbol { octave: -1, .. }))
        ));
        assert_eq!(parse_note("r", 0).unwrap(), NoteText::Rest);
        assert_eq!(parse_note("E", 0).unwrap_err(), NoteError::MissingOctave);
        assert_eq!(parse_note("Ex", 0).unwrap_err(), NoteError::Invalid);
    }

    #[test]
    fn degrees() {
        assert_eq!(
            parse_note("#4'", 0).unwrap(),
            NoteText::Tone(Tone::Degree(DegreeNote {
                accidental: 1,
                degree: 4,
                octave_shift: 1,
                span: 0..3
            }))
        );
        assert!(matches!(
            parse_note("b7,,", 0).unwrap(),
            NoteText::Tone(Tone::Degree(DegreeNote {
                accidental: -1,
                degree: 7,
                octave_shift: -2,
                ..
            }))
        ));
        assert_eq!(parse_note("8", 0).unwrap_err(), NoteError::InvalidDegree);
        assert_eq!(parse_note("x", 0).unwrap_err(), NoteError::Invalid);
    }
}
