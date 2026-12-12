//! What `play` hands over: notes, their lengths, velocities and sources.

mod common;

use common::{program, score};
use typed_music_eval::Score;

fn play(phrase: &str) -> String {
    format!(
        r#"
import * from "std/interval"
{phrase}
function main() {{
    play(new Song {{ tempo: 120, tracks: [new Track {{ instrument: Instrument.sine(), phrase: TUNE }}] }})
}}
"#
    )
}

/// `(start, length, key, velocity)` of every note.
fn notes(score: &Score) -> Vec<(String, String, u8, u8)> {
    score.tracks[0]
        .notes
        .iter()
        .map(|note| (note.start.to_string(), note.length.to_string(), note.key, note.velocity))
        .collect()
}

fn n(start: &str, length: &str, key: u8, velocity: u8) -> (String, String, u8, u8) {
    (start.to_string(), length.to_string(), key, velocity)
}

#[test]
fn articulations_and_dynamics() {
    let score = score(&play(
        "const phrase TUNE = phrase { | C4:4^stacc @f D4^ten E4^accent @sfz F4 | G4:1 | }",
    ));
    assert_eq!(
        notes(&score),
        [
            n("0", "1/8", 60, 80),
            n("1/4", "1/4", 62, 96),
            n("1/2", "9/40", 64, 116),
            n("3/4", "9/40", 65, 112),
            n("1", "9/10", 67, 96),
        ]
    );
}

#[test]
fn ties_join_notes() {
    let score = score(&play(
        "const phrase TUNE = phrase { | C4:2~ C4:4~ C4:4 | [C4 E4]:2~ [C4 E4]:2 | }",
    ));
    let written: Vec<(String, String, u8)> = score.tracks[0]
        .notes
        .iter()
        .map(|note| (note.start.to_string(), note.written.to_string(), note.key))
        .collect();
    assert_eq!(
        written,
        [
            ("0".to_string(), "1".to_string(), 60),
            ("1".to_string(), "1".to_string(), 60),
            ("1".to_string(), "1".to_string(), 64),
        ]
    );
    // a tied note remembers every item it was written as
    assert_eq!(score.tracks[0].notes[0].sources.len(), 3);
}

#[test]
fn sources_point_at_the_notes() {
    let source = play("const phrase TUNE = phrase { | C4:2 Eb4:2 | }");
    let score = score(&source);
    let program = program(&source);
    let main = program.file_of("main").unwrap();
    let texts: Vec<&str> = score.tracks[0]
        .notes
        .iter()
        .map(|note| {
            assert_eq!(&*note.sources[0].module, "main");
            program.text(main, &(note.sources[0].start..note.sources[0].end))
        })
        .collect();
    assert_eq!(texts, ["C4:2", "Eb4:2"]);
}

#[test]
fn chords_become_a_phrase_with_block() {
    let score = score(&play(
        r#"
const chords HARMONY = chords in C major { | C G/B | Am7 | }
const phrase TUNE = HARMONY.block(octave: 4)
"#,
    ));
    let keys: Vec<(String, u8)> = score.tracks[0]
        .notes
        .iter()
        .map(|note| (note.start.to_string(), note.key))
        .collect();
    let expected = [
        ("0", 60),
        ("0", 64),
        ("0", 67),
        // G/B: the bass B an octave down, then G B D upwards
        ("1/2", 59),
        ("1/2", 67),
        ("1/2", 71),
        ("1/2", 74),
        // Am7: A C E G
        ("1", 69),
        ("1", 72),
        ("1", 76),
        ("1", 79),
    ];
    assert_eq!(keys, expected.map(|(start, key)| (start.to_string(), key)));
    // the notes of a chord point at the chord symbol they came from
    let program = program(&play(
        r#"
const chords HARMONY = chords in C major { | C G/B | Am7 | }
const phrase TUNE = HARMONY.block(octave: 4)
"#,
    ));
    let main = program.file_of("main").unwrap();
    let source = &score.tracks[0].notes[3].sources[0];
    assert_eq!(program.text(main, &(source.start..source.end)), "G/B");
}

#[test]
fn phrases_join_repeat_and_transpose() {
    let score = score(&play(
        r#"
const phrase A = phrase { | C4:2 D4:2 | }
const phrase TUNE = A.then(A.transpose(P5)).repeat(2)
"#,
    ));
    let keys: Vec<(String, u8)> = score.tracks[0]
        .notes
        .iter()
        .map(|note| (note.start.to_string(), note.key))
        .collect();
    let expected = [
        ("0", 60),
        ("1/2", 62),
        ("1", 67),
        ("3/2", 69),
        ("2", 60),
        ("5/2", 62),
        ("3", 67),
        ("7/2", 69),
    ];
    assert_eq!(keys, expected.map(|(start, key)| (start.to_string(), key)));
    assert_eq!(score.length.to_string(), "4");
}

#[test]
fn embedded_phrases_and_degrees() {
    let score = score(&play(
        r#"
const phrase MOTIF = phrase in D major, octave 4 { | 1:8 2 3 4 5:2 | }
const phrase TUNE = phrase in D major, octave 4 { | { MOTIF } | 5:4 b7 1':2 | }
"#,
    ));
    let keys: Vec<u8> = score.tracks[0].notes.iter().map(|note| note.key).collect();
    // D E F# G A, then A C D'
    assert_eq!(keys, [62, 64, 66, 67, 69, 69, 72, 74]);
}

#[test]
fn a_score_serializes_for_tools() {
    let score = score(&play("const phrase TUNE = phrase { | C4:2 E4:2 | }"));
    let json = serde_json::to_value(&score).unwrap();
    assert_eq!(json["tempo"], 120);
    assert_eq!(json["tracks"][0]["instrument"]["kind"], "sine");
    assert_eq!(json["tracks"][0]["notes"][1]["start"], "1/2");
    assert_eq!(json["tracks"][0]["notes"][1]["key"], 64);
    assert_eq!(json["tracks"][0]["notes"][0]["sources"][0]["module"], "main");
}

/// The text every note of a track comes from, and of what kind.
fn source_texts(source: &str, track: usize) -> Vec<(String, typed_music_eval::SourceKind)> {
    let score = score(source);
    let program = program(source);
    let main = program.file_of("main").unwrap();
    score.tracks[track]
        .notes
        .iter()
        .flat_map(|note| &note.sources)
        .map(|source| (program.text(main, &(source.start..source.end)).to_string(), source.kind))
        .collect()
}

#[test]
fn notes_rebuilt_in_code_keep_where_they_were_written() {
    use typed_music_eval::SourceKind::Note;
    let source = play(
        r#"
const phrase LINE = phrase { | C4:4 [E4 G4]:4 r:2 | }
const function later(line: Phrase) -> Phrase {
    let events = line.events().map(|event| new NoteEvent {
        notes: event.notes.map(|note| note.transpose(M2)),
        placeholder: false,
        start: event.start + 1 / 8,
        length: event.length,
        measure: event.measure,
        velocity: event.velocity,
        articulations: [],
        tied: false,
        unchecked: false,
    })
    Phrase.from_events(events, line.meter(), line.key())
}
const phrase TUNE = later(LINE)
"#,
    );
    assert_eq!(
        source_texts(&source, 0),
        [("C4:4".to_string(), Note), ("E4".to_string(), Note), ("G4".to_string(), Note)]
    );
}

#[test]
fn notes_made_from_chords_point_at_the_chord_symbols() {
    use typed_music_eval::SourceKind::Chord;
    let source = play(
        r#"
const chords CHANGES = chords in C major { | Dm7 | G7 | }
const function roots(changes: Chords) -> Phrase {
    var events: [NoteEvent] = []
    for step in changes.events() {
        let tones = step.chord.unwrap().tones()
        events.push(new NoteEvent {
            notes: [tones[0].at(3), tones[2].transpose(m2).at(4)],
            placeholder: false,
            start: step.start,
            length: step.length,
            measure: step.measure,
            velocity: 80,
            articulations: [],
            tied: false,
            unchecked: false,
        })
    }
    Phrase.from_events(events, changes.meter(), changes.key())
}
const phrase TUNE = roots(CHANGES)
"#,
    );
    let texts = source_texts(&source, 0);
    assert_eq!(texts.len(), 4);
    assert!(texts.iter().all(|(_, kind)| *kind == Chord), "{texts:?}");
    let symbols: Vec<&str> = texts.iter().map(|(text, _)| text.as_str()).collect();
    assert_eq!(symbols, ["Dm7", "Dm7", "G7", "G7"]);
}
