//! Broken programs: the analysis must finish, without panicking, whatever the parser
//! left of them, and every span it reports must lie inside its file.

mod common;

use typed_music_semantics::analyze;

fn analyse_without_panicking(source: &str) {
    let program = common::program(source, &[]);
    let analysis = analyze(&program);
    for error in &analysis.errors {
        let length = program.unit(error.file).ast.source().len();
        assert!(
            error.span.start <= error.span.end && error.span.end <= length,
            "{error:?} lies outside its file"
        );
    }
    let _ = analysis.diagnostics();
}

fn char_boundaries(source: &str) -> Vec<usize> {
    (0..=source.len()).filter(|index| source.is_char_boundary(*index)).collect()
}

#[test]
fn every_prefix_of_the_song() {
    let song = common::song::SONG;
    for end in char_boundaries(song).into_iter().step_by(4) {
        analyse_without_panicking(&song[..end]);
    }
}

#[test]
fn the_song_with_one_character_deleted() {
    let song = common::song::SONG;
    let boundaries = char_boundaries(song);
    for window in boundaries.windows(2).step_by(3) {
        let mut source = song[..window[0]].to_string();
        source.push_str(&song[window[1]..]);
        analyse_without_panicking(&source);
    }
}
