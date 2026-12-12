//! Previews: one `chords` or `phrase` constant as a [`Score`] of its own.

use std::sync::Arc;

use typed_music_semantics::{Rational, SymbolId};

use super::{Interp, R};
use crate::error::EvalErrorKind;
use crate::score::{InstrumentSpec, Performance, Score, ScoreTrack, SourceKind, SourceRef};
use crate::value::{Source, Value};

/// Block chords: an octave under middle C, softly.
const CHORD_OCTAVE: i64 = 3;
const CHORD_VELOCITY: u8 = 72;
/// How loud the progression under a phrase is.
const ACCOMPANIMENT_VOLUME: f64 = 0.45;

impl<'a, 'ast> Interp<'a, 'ast> {
    pub(crate) fn preview(&mut self, constant: SymbolId, tempo: u32) -> R<'ast, Score> {
        let symbol = self.a.table.symbol(constant);
        let (file, span) = (symbol.file, symbol.span.clone());
        let name = symbol.name.to_string();
        let value = self.constant(constant, file, &span)?;

        let program = self.a.program;
        let module_of = |source: &Source| SourceRef {
            module: Arc::from(program.unit(source.file).module.as_str()),
            start: source.span.start,
            end: source.span.end,
            kind: SourceKind::Note,
        };
        let performance = Performance::default();
        let track = |name: String, volume: f64, phrase: &crate::music::PhraseValue| ScoreTrack {
            name,
            instrument: InstrumentSpec::Sine,
            volume,
            notes: performance.notes(phrase, Rational::ZERO, &module_of),
        };

        // a progression's block chords stay within range; a phrase is checked as `play` does
        if let Value::Phrase(phrase) = &value {
            for event in &phrase.events {
                if let Some(note) = event.notes.iter().find(|note| !(0..=127).contains(&note.midi())) {
                    let (file, span) = match &event.source {
                        Some(source) => (source.file, source.span.clone()),
                        None => (file, span.clone()),
                    };
                    return self.fail(EvalErrorKind::NoteOutOfRange { note: note.name() }, file, &span);
                }
            }
        }

        let (tracks, meter, length) = match &value {
            Value::Phrase(phrase) => {
                let mut tracks = vec![track(name, 1.0, phrase)];
                let mut length = phrase.length;
                if let Some(over) = &phrase.over {
                    let chords = self.block_voicing(over, CHORD_OCTAVE, CHORD_VELOCITY);
                    length = length.max(chords.length);
                    tracks.push(track(String::new(), ACCOMPANIMENT_VOLUME, &chords));
                }
                (tracks, phrase.meter, length)
            }
            Value::Chords(chords) => {
                let phrase = self.block_voicing(chords, CHORD_OCTAVE, CHORD_VELOCITY);
                (vec![track(name, 1.0, &phrase)], chords.meter, phrase.length)
            }
            _ => return self.fail(EvalErrorKind::NotPlayable { name }, file, &span),
        };
        Ok(Score {
            tempo,
            meter,
            tracks,
            length,
        })
    }
}
