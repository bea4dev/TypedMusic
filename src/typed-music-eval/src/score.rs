//! What `play` hands over: a song as notes in time, ready to be rendered.
//!
//! A [`Score`] owns everything it holds and borrows nothing from the program, so it can
//! cross to another thread (an audio thread, a UI thread) and outlive the evaluation.
//! Every note keeps the places in the sources it was written at, so a player can show
//! what is sounding and an editor can jump from a note to its text.
//!
//! The performance rules -- how long a staccato note sounds, how much louder an accent
//! is -- are all in [`Performance`].

use std::sync::Arc;

use serde::{Serialize, Serializer};
use typed_music_semantics::Rational;

use crate::music::{NoteEventData, OriginKind, PhraseValue};

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum InstrumentSpec {
    /// A sine wave: always available.
    Sine,
    /// A SoundFont file and a program (preset) in it. The path is as written; whoever
    /// renders the score resolves it.
    SoundFont { path: String, program: u8 },
}

/// A place in the sources, by module name, so it means something without the program.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize)]
pub struct SourceRef {
    pub module: Arc<str>,
    pub start: usize,
    pub end: usize,
    pub kind: SourceKind,
}

/// What a note was written as.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceKind {
    /// A note: of a phrase, or written in code.
    Note,
    /// A chord symbol the note is a tone of.
    Chord,
}

impl From<OriginKind> for SourceKind {
    fn from(kind: OriginKind) -> Self {
        match kind {
            OriginKind::Note => SourceKind::Note,
            OriginKind::Chord => SourceKind::Chord,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ScoreNote {
    /// From the start of the song, in whole notes.
    #[serde(serialize_with = "rational_text")]
    pub start: Rational,
    /// How long it sounds, after articulations and ties.
    #[serde(serialize_with = "rational_text")]
    pub length: Rational,
    /// How long it is written, ties included.
    #[serde(serialize_with = "rational_text")]
    pub written: Rational,
    /// MIDI note number: 60 is C4.
    pub key: u8,
    /// 1 to 127.
    pub velocity: u8,
    /// What it was written as: the note items (more than one when notes are tied), or
    /// the chord symbol it is a tone of. Empty for a note made in code from nothing
    /// written.
    pub sources: Vec<SourceRef>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ScoreTrack {
    pub name: String,
    pub instrument: InstrumentSpec,
    /// 0.0 to 1.0.
    pub volume: f64,
    /// Sorted by start.
    pub notes: Vec<ScoreNote>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Score {
    /// Quarter notes per minute.
    pub tempo: u32,
    /// `(numerator, denominator)` of the first track's phrase.
    pub meter: (i64, i64),
    pub tracks: Vec<ScoreTrack>,
    /// Until the last track ends, in whole notes.
    #[serde(serialize_with = "rational_text")]
    pub length: Rational,
}

impl Score {
    /// Seconds from the start for a position in whole notes.
    pub fn seconds(&self, position: Rational) -> f64 {
        position.to_f64() * 240.0 / self.tempo.max(1) as f64
    }

    pub fn duration_seconds(&self) -> f64 {
        self.seconds(self.length)
    }
}

fn rational_text<S: Serializer>(value: &Rational, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(&value.to_string())
}

/// How written notes are played.
#[derive(Debug, Clone, Copy)]
pub struct Performance {
    /// Of the written length, for a note without an articulation that changes it.
    pub normal: (i64, i64),
    pub staccato: (i64, i64),
    pub staccatissimo: (i64, i64),
    pub tenuto: (i64, i64),
    pub accent: i64,
    pub marcato: i64,
}

impl Default for Performance {
    fn default() -> Self {
        Performance {
            normal: (9, 10),
            staccato: (1, 2),
            staccatissimo: (1, 4),
            tenuto: (1, 1),
            accent: 20,
            marcato: 30,
        }
    }
}

impl Performance {
    /// The sounding length and the velocity of a note with these articulations.
    fn shape(&self, written: Rational, velocity: u8, articulations: &[Arc<str>]) -> (Rational, u8) {
        let mut ratio = self.normal;
        let mut velocity = velocity as i64;
        for articulation in articulations {
            match &**articulation {
                "staccato" | "stacc" => ratio = self.staccato,
                "staccatissimo" => ratio = self.staccatissimo,
                "tenuto" | "ten" | "legato" | "fermata" => ratio = self.tenuto,
                "accent" => velocity += self.accent,
                "marcato" => {
                    velocity += self.marcato;
                    ratio = (3, 4);
                }
                _ => {}
            }
        }
        let length = written * Rational::new(ratio.0, ratio.1);
        (length, velocity.clamp(1, 127) as u8)
    }

    /// The notes of a phrase, shifted by `offset`. Tied notes become one note: a tie
    /// joins each pitch of an event to the same pitch in the next.
    pub fn notes(&self, phrase: &PhraseValue, offset: Rational, module_of: &dyn Fn(&crate::value::Source) -> SourceRef) -> Vec<ScoreNote> {
        let mut notes = Vec::new();
        // pitches still held by a tie: key, start, written so far, velocity, sources,
        // articulations of the first note
        let mut held: Vec<Held> = Vec::new();
        for event in &phrase.events {
            let mut still: Vec<Held> = Vec::new();
            let source = event.source.as_ref().map(module_of);
            for note in &event.notes {
                let key = note.midi().clamp(0, 127) as u8;
                // where the note itself comes from, else the event's note item
                let source = match note.pitch.origin {
                    Some(origin) => Some(SourceRef {
                        kind: origin.kind.into(),
                        ..module_of(&origin.source())
                    }),
                    None => source.clone(),
                };
                let continued = held.iter().position(|held| held.key == key);
                let mut current = match continued {
                    Some(index) => {
                        let mut previous = held.remove(index);
                        previous.written = previous.written + event.length;
                        previous.sources.extend(source.filter(|source| !previous.sources.contains(source)));
                        previous.last = event_articulations(event);
                        previous
                    }
                    None => Held {
                        key,
                        start: offset + event.start,
                        written: event.length,
                        velocity: event.velocity,
                        sources: source.into_iter().collect(),
                        last: event_articulations(event),
                    },
                };
                if event.tied {
                    still.push(current);
                } else {
                    let (length, velocity) = self.shape(current.written, current.velocity, &current.last);
                    notes.push(ScoreNote {
                        start: current.start,
                        length: if length.is_positive() { length } else { current.written },
                        written: current.written,
                        key: current.key,
                        velocity,
                        sources: std::mem::take(&mut current.sources),
                    });
                }
            }
            // a tie into a rest or other pitches ends where the tied note ends
            for unmatched in held.drain(..) {
                notes.push(self.finish(unmatched));
            }
            held = still;
        }
        for unmatched in held {
            notes.push(self.finish(unmatched));
        }
        notes.sort_by(|a, b| a.start.cmp(&b.start).then(a.key.cmp(&b.key)));
        notes
    }

    fn finish(&self, held: Held) -> ScoreNote {
        let (_, velocity) = self.shape(held.written, held.velocity, &held.last);
        ScoreNote {
            start: held.start,
            length: held.written,
            written: held.written,
            key: held.key,
            velocity,
            sources: held.sources,
        }
    }
}

fn event_articulations(event: &NoteEventData) -> Vec<Arc<str>> {
    event.articulations.clone()
}

struct Held {
    key: u8,
    start: Rational,
    written: Rational,
    velocity: u8,
    sources: Vec<SourceRef>,
    last: Vec<Arc<str>>,
}
