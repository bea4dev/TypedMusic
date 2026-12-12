//! Broken programs never make the evaluator panic: every prefix of a program, and the
//! program with one character deleted, are checked and run (sampled, to stay quick).

mod common;

use typed_music_eval::{EvalOptions, Limits, RecordingHost};
use typed_music_semantics::{MemoryLoader, Program, analyze};

fn survive(source: &str) {
    let options = EvalOptions {
        limits: Limits {
            fuel: 200_000,
            ..Limits::default()
        },
        ..EvalOptions::default()
    };
    let mut loader = MemoryLoader::new([("main", source)]);
    let program = Program::load("main", &mut loader);
    let analysis = analyze(&program);
    let checked = typed_music_eval::check(&analysis, &options);
    let mut host = RecordingHost::default();
    let ran = typed_music_eval::run(&analysis, &mut host, &options);
    for diagnostic in checked.diagnostics.iter().chain(&ran.diagnostics) {
        let text = program.units[diagnostic.file as usize].ast.source();
        assert!(diagnostic.span.end <= text.len(), "{diagnostic:?}");
    }
}

fn filled_song() -> String {
    common::song::SONG
        .replace("| ? | % |", "| Fb | Gb |")
        .replace("| C#m | ? |", "| C#m | F#m |")
        .replace("| b7, ?:2. |", "| 7:4 5:2. |")
        .replace("@96 ?:1", "@96 Gb5:1")
}

#[test]
fn prefixes() {
    let song = filled_song();
    typed_music_eval::with_stack(|| {
        let boundaries: Vec<usize> = (0..=song.len()).filter(|i| song.is_char_boundary(*i)).collect();
        for end in boundaries.iter().step_by(37) {
            survive(&song[..*end]);
        }
    });
}

#[test]
fn deletions() {
    let song = filled_song();
    typed_music_eval::with_stack(|| {
        let positions: Vec<usize> = song.char_indices().map(|(i, _)| i).collect();
        for start in positions.iter().step_by(23) {
            let width = song[*start..].chars().next().map(char::len_utf8).unwrap_or(1);
            let mut broken = song.clone();
            broken.replace_range(*start..*start + width, "");
            survive(&broken);
        }
    });
}
