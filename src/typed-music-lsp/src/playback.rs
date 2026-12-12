//! What a client needs to show what is sounding while a score plays.
//!
//! A client that asks for them (`"playbackEvents": true` in the initialization options)
//! gets three notifications for each score played:
//!
//! - [`STARTED`]: the whole timeline at once. Every place a note was written at is a
//!   span (a range in a file, a note or a chord symbol), and every sounding of a span is
//!   an event: track, span, and when it starts and ends, in seconds.
//! - [`POSITION`]: where playback is, a few times a second. The client moves its own
//!   clock on between them, so highlights move smoothly.
//! - [`STOPPED`]: the score ended or was stopped.
//!
//! A chord symbol stays lit from its first note until the next chord of its track (at
//! most a bar after its last note): its tones may only be struck now and then, but it is
//! the chord all the while.

use std::collections::HashMap;

use lsp_types::{Position, Range};
use serde::Serialize;
use typed_music_eval::{Score, SourceKind, SourceRef};
use typed_music_semantics::Rational;
use typed_music_ide::LineIndex;

pub const STARTED: &str = "typedMusic/playbackStarted";
pub const POSITION: &str = "typedMusic/playbackPosition";
pub const STOPPED: &str = "typedMusic/playbackStopped";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Started {
    pub id: u64,
    /// In seconds.
    pub duration: f64,
    /// Quarter notes per minute.
    pub tempo: u32,
    pub meter: (i64, i64),
    pub tracks: Vec<String>,
    pub files: Vec<TimelineFile>,
    pub spans: Vec<Span>,
    /// Sorted by start.
    pub events: Vec<Event>,
}

#[derive(Debug, Clone, Serialize)]
pub struct TimelineFile {
    pub uri: String,
    /// The version of the open document the ranges are in; `None` for a file on disk.
    pub version: Option<i32>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Span {
    /// Index into `files`.
    pub file: usize,
    pub range: Range,
    pub kind: SpanKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SpanKind {
    Note,
    Chord,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Event {
    pub track: usize,
    /// Index into `spans`.
    pub span: usize,
    pub start: f64,
    pub end: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct PositionParams {
    pub id: u64,
    pub seconds: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct StoppedParams {
    pub id: u64,
}

/// A file the notes of a score were written in, as the client knows it.
pub struct SourceText {
    pub uri: String,
    pub version: Option<i32>,
    pub text: String,
}

/// The timeline of a score. `locate` finds the text of a module; notes written in
/// modules it cannot find are left out.
pub fn timeline(id: u64, score: &Score, mut locate: impl FnMut(&str) -> Option<SourceText>) -> Started {
    let mut files: Vec<TimelineFile> = Vec::new();
    // module -> index into `files` and its text, or `None` if it cannot be shown
    let mut modules: HashMap<String, Option<(usize, String, LineIndex)>> = HashMap::new();
    let mut spans: Vec<Span> = Vec::new();
    let mut known: HashMap<(usize, usize, usize, SpanKind), usize> = HashMap::new();
    let mut span_of = |source: &SourceRef| -> Option<usize> {
        let entry = modules.entry(source.module.to_string()).or_insert_with(|| {
            let found = locate(&source.module)?;
            files.push(TimelineFile {
                uri: found.uri,
                version: found.version,
            });
            let index = LineIndex::new(&found.text);
            Some((files.len() - 1, found.text, index))
        });
        let (file, text, index) = entry.as_ref()?;
        if source.end > text.len() || source.start > source.end {
            return None;
        }
        let kind = match source.kind {
            SourceKind::Note => SpanKind::Note,
            SourceKind::Chord => SpanKind::Chord,
        };
        let key = (*file, source.start, source.end, kind);
        if let Some(span) = known.get(&key) {
            return Some(*span);
        }
        let position = |offset: usize| {
            let at = index.position(text, offset);
            Position::new(at.line, at.column)
        };
        spans.push(Span {
            file: *file,
            range: Range::new(position(source.start), position(source.end)),
            kind,
        });
        known.insert(key, spans.len() - 1);
        Some(spans.len() - 1)
    };

    let bar = score.seconds(Rational::new(score.meter.0, score.meter.1.max(1)));
    let mut events = Vec::new();
    for (track, notes) in score.tracks.iter().enumerate() {
        let mut own: Vec<(Event, SpanKind)> = Vec::new();
        for note in &notes.notes {
            let start = score.seconds(note.start);
            // as written: a staccato note still holds its place
            let end = score.seconds(note.start + note.written);
            for source in &note.sources {
                if let Some(span) = span_of(source) {
                    let kind = match source.kind {
                        SourceKind::Note => SpanKind::Note,
                        SourceKind::Chord => SpanKind::Chord,
                    };
                    own.push((Event { track, span, start, end }, kind));
                }
            }
        }
        events.extend(merge(own, bar));
    }
    events.sort_by(|a, b| a.start.total_cmp(&b.start).then(a.track.cmp(&b.track)));

    Started {
        id,
        duration: score.duration_seconds(),
        tempo: score.tempo,
        meter: score.meter,
        tracks: score.tracks.iter().map(|track| track.name.clone()).collect(),
        files,
        spans,
        events,
    }
}

/// The events of one track: those of a span that overlap become one, and a chord holds
/// until the next chord (by at most `hold` seconds past its end).
fn merge(mut events: Vec<(Event, SpanKind)>, hold: f64) -> Vec<Event> {
    events.sort_by(|a, b| a.0.start.total_cmp(&b.0.start));
    let chord_starts: Vec<(f64, usize)> = events
        .iter()
        .filter(|(_, kind)| *kind == SpanKind::Chord)
        .map(|(event, _)| (event.start, event.span))
        .collect();
    let mut out: Vec<Event> = Vec::with_capacity(events.len());
    // the last event of each span, in `out`
    let mut last: HashMap<usize, usize> = HashMap::new();
    for (mut event, kind) in events {
        if kind == SpanKind::Chord {
            let next = chord_starts
                .iter()
                .find(|(start, span)| *start > event.start && *span != event.span)
                .map(|(start, _)| *start);
            if let Some(next) = next {
                event.end = event.end.max(next.min(event.end + hold));
            }
        }
        if let Some(&index) = last.get(&event.span)
            && out[index].end >= event.start - 1e-9
        {
            out[index].end = out[index].end.max(event.end);
            continue;
        }
        last.insert(event.span, out.len());
        out.push(event);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use typed_music_eval::{InstrumentSpec, ScoreNote, ScoreTrack};

    fn source(start: usize, end: usize, kind: SourceKind) -> SourceRef {
        SourceRef {
            module: Arc::from("main"),
            start,
            end,
            kind,
        }
    }

    fn note(start: (i64, i64), written: (i64, i64), sources: Vec<SourceRef>) -> ScoreNote {
        ScoreNote {
            start: Rational::new(start.0, start.1),
            length: Rational::new(written.0, written.1),
            written: Rational::new(written.0, written.1),
            key: 60,
            velocity: 80,
            sources,
        }
    }

    fn score(notes: Vec<ScoreNote>) -> Score {
        Score {
            tempo: 60,
            meter: (4, 4),
            tracks: vec![ScoreTrack {
                name: "piano".to_string(),
                instrument: InstrumentSpec::Sine,
                volume: 1.0,
                notes,
            }],
            length: Rational::integer(4),
        }
    }

    fn locate(module: &str) -> Option<SourceText> {
        (module == "main").then(|| SourceText {
            uri: "file:///song.tm".to_string(),
            version: Some(3),
            text: "| C4 é D4 |\n| Gm7 C7 |\n".to_string(),
        })
    }

    #[test]
    fn notes_become_spans_in_utf16() {
        use SourceKind::Note;
        let started = timeline(
            1,
            &score(vec![note((0, 1), (1, 4), vec![source(2, 4, Note)]), note((1, 4), (1, 4), vec![source(8, 10, Note)])]),
            locate,
        );
        assert_eq!(started.files.len(), 1);
        assert_eq!(started.files[0].version, Some(3));
        assert_eq!(started.spans.len(), 2);
        // `é` is two bytes and one UTF-16 unit
        assert_eq!(started.spans[1].range, Range::new(Position::new(0, 7), Position::new(0, 9)));
        // at 60 bpm a quarter note is a second
        assert_eq!(started.events[1].start, 1.0);
        assert_eq!(started.events[1].end, 2.0);
        assert_eq!(started.duration, 16.0);
    }

    #[test]
    fn a_chord_holds_until_the_next_one() {
        use SourceKind::Chord;
        let gm7 = || vec![source(14, 17, Chord)];
        let c7 = || vec![source(18, 20, Chord)];
        let started = timeline(
            1,
            &score(vec![
                // two stabs of Gm7, both tones of each
                note((0, 1), (1, 4), gm7()),
                note((0, 1), (1, 4), gm7()),
                note((3, 8), (1, 8), gm7()),
                note((1, 1), (1, 4), c7()),
            ]),
            locate,
        );
        let events: Vec<(usize, f64, f64)> =
            started.events.iter().map(|event| (event.span, event.start, event.end)).collect();
        // Gm7 from the first stab to C7, then C7 for its own quarter
        assert_eq!(events, [(0, 0.0, 4.0), (1, 4.0, 5.0)]);
        assert_eq!(started.spans[0].kind, SpanKind::Chord);
    }

    #[test]
    fn unknown_modules_and_bad_spans_are_left_out() {
        use SourceKind::Note;
        let mut elsewhere = source(0, 2, Note);
        elsewhere.module = Arc::from("other");
        let started = timeline(
            1,
            &score(vec![note((0, 1), (1, 4), vec![elsewhere]), note((0, 1), (1, 4), vec![source(5, 500, Note)])]),
            locate,
        );
        assert!(started.events.is_empty());
        assert!(started.spans.is_empty());
    }
}
