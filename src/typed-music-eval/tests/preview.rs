//! Previews: one constant played by itself.

mod common;

use typed_music_eval::{EvalErrorKind, EvalOptions, RecordingHost};
use typed_music_semantics::analyze;

fn preview(main: &str, name: &str) -> (typed_music_eval::Outcome, RecordingHost) {
    typed_music_eval::with_stack(|| {
        let program = common::program(main);
        let analysis = analyze(&program);
        let mut host = RecordingHost::default();
        let outcome = typed_music_eval::preview(&analysis, name, 90, &mut host, &EvalOptions::default());
        (outcome, host)
    })
}

const SONG: &str = r#"
const chords MAIN = chords in C major { | C | G7 | }
const phrase TUNE = phrase over MAIN { | E5:2 D5 | D5:1 | }
const TEMPO = 120
"#;

#[test]
fn a_progression_plays_as_block_chords() {
    let (outcome, host) = preview(SONG, "MAIN");
    assert!(outcome.diagnostics.is_empty(), "{:?}", outcome.diagnostics);
    assert!(outcome.ran);
    let score = &host.scores[0];
    assert_eq!(score.tempo, 90);
    assert_eq!(score.tracks.len(), 1);
    // C: bass C2 plus C3 E3 G3
    let first: Vec<u8> = score.tracks[0].notes.iter().filter(|note| note.start.is_zero()).map(|note| note.key).collect();
    assert!(first.contains(&48) && first.contains(&52) && first.contains(&55), "{first:?}");
}

#[test]
fn a_phrase_plays_over_its_progression() {
    let (outcome, host) = preview(SONG, "TUNE");
    assert!(outcome.ran, "{:?}", outcome.diagnostics);
    let score = &host.scores[0];
    assert_eq!(score.tracks.len(), 2);
    assert_eq!(score.tracks[0].notes[0].key, 76);
    assert!(score.tracks[1].volume < 1.0);
}

#[test]
fn only_music_constants_play() {
    let (outcome, host) = preview(SONG, "TEMPO");
    assert!(!outcome.ran);
    assert!(host.scores.is_empty());
    assert_eq!(outcome.diagnostics[0].message.key, EvalErrorKind::NotPlayable { name: String::new() }.message_key());
}
