//! `play`: a `Song` value becomes a [`Score`].

use std::ops::Range;
use std::sync::Arc;

use typed_music_semantics::{FileId, Rational};

use super::{Interp, R};
use crate::error::EvalErrorKind;
use crate::score::{InstrumentSpec, Performance, Score, ScoreTrack, SourceKind, SourceRef};
use crate::value::{Source, Value};

impl<'a, 'ast> Interp<'a, 'ast> {
    pub(super) fn score(&mut self, song: &Value<'ast>, site: &(FileId, Range<usize>)) -> R<'ast, Score> {
        let tempo = self.field(song, "tempo").and_then(Value::as_int).unwrap_or(120);
        if !(1..=10_000).contains(&tempo) {
            return self.fail(EvalErrorKind::InvalidTempo { tempo }, site.0, &site.1);
        }
        let performance = Performance::default();
        let program = self.a.program;
        let module_of = |source: &Source| SourceRef {
            module: Arc::from(program.unit(source.file).module.as_str()),
            start: source.span.start,
            end: source.span.end,
            kind: SourceKind::Note,
        };

        let mut tracks = Vec::new();
        let mut meter = None;
        let mut length = Rational::ZERO;
        let values: Vec<Value<'ast>> = self
            .field(song, "tracks")
            .and_then(Value::as_array)
            .map(<[Value]>::to_vec)
            .unwrap_or_default();
        for track in &values {
            let Some(Value::Phrase(phrase)) = self.field(track, "phrase") else {
                return self.fail(EvalErrorKind::NotEvaluable, site.0, &site.1);
            };
            for event in &phrase.events {
                for note in &event.notes {
                    if !(0..=127).contains(&note.midi()) {
                        let (file, span) = match &event.source {
                            Some(source) => (source.file, source.span.clone()),
                            None => site.clone(),
                        };
                        return self.fail(EvalErrorKind::NoteOutOfRange { note: note.name() }, file, &span);
                    }
                }
            }
            let instrument = match self.field(track, "instrument") {
                Some(Value::Instrument(instrument)) => (**instrument).clone(),
                _ => InstrumentSpec::Sine,
            };
            let volume = self
                .field(track, "volume")
                .and_then(Value::as_real)
                .unwrap_or(1.0)
                .clamp(0.0, 1.0);
            let name = self
                .field(track, "name")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            meter.get_or_insert(phrase.meter);
            length = length.max(phrase.length);
            tracks.push(ScoreTrack {
                name,
                instrument,
                volume,
                notes: performance.notes(phrase, Rational::ZERO, &module_of),
            });
        }
        Ok(Score {
            tempo: tempo as u32,
            meter: meter.unwrap_or((4, 4)),
            tracks,
            length,
        })
    }
}
