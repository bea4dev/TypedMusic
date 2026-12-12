//! Scores made by real programs, rendered.

use typed_music_eval::{EvalOptions, RecordingHost, Score};
use typed_music_render::{MemoryFonts, RenderError, RenderOptions, Renderer, render, to_midi, to_wav};
use typed_music_semantics::{MemoryLoader, Program, analyze};

fn score_of(main: &str) -> Score {
    typed_music_eval::with_stack(|| {
        let mut loader = MemoryLoader::new([("main", main)]);
        let program = Program::load("main", &mut loader);
        let analysis = analyze(&program);
        let mut host = RecordingHost::default();
        let outcome = typed_music_eval::run(&analysis, &mut host, &EvalOptions::default());
        assert!(outcome.diagnostics.is_empty(), "{:?}", outcome.diagnostics);
        host.scores.remove(0)
    })
}

const SONG: &str = r#"
const chords HARMONY = chords in C major, 3/4 { | C | G7 | }
const phrase TUNE = phrase over HARMONY { | E5:4 D5 C5 | B4:2. | }
function main() {
    play(new Song {
        tempo: 90,
        tracks: [
            new Track { instrument: Instrument.sine(), phrase: TUNE, name: "tune" },
            new Track { instrument: Instrument.sine(), phrase: HARMONY.block(), volume: 0.5 },
        ],
    })
}
"#;

#[test]
fn midi_files_read_back() {
    let score = score_of(SONG);
    let bytes = to_midi(&score);
    assert_eq!(&bytes[0..4], b"MThd");
    let midi = rustysynth::MidiFile::new(&mut bytes.as_slice()).expect("a valid MIDI file");
    // two bars of 3/4 at 90 quarter notes a minute: 6 quarters, 4 seconds
    assert!((midi.get_length() - 4.0).abs() < 0.05, "{}", midi.get_length());
}

#[test]
fn sine_tracks_sound_where_the_notes_are() {
    let score = score_of(SONG);
    let options = RenderOptions {
        sample_rate: 8_000,
        tail_seconds: 0.5,
    };
    let samples = render(&score, options, &mut MemoryFonts::default()).unwrap();
    // 4 seconds and the tail, two channels
    assert_eq!(samples.len(), (4.5 * 8_000.0) as usize * 2);
    let loudest = samples.iter().fold(0.0f32, |max, sample| max.max(sample.abs()));
    assert!(loudest > 0.05 && loudest <= 1.0, "{loudest}");
    // the very end of the tail is silent
    assert!(samples[samples.len() - 200..].iter().all(|sample| sample.abs() < 1e-6));
    let wav = to_wav(&samples, 8_000);
    assert_eq!(wav.len(), 44 + samples.len() * 2);
}

#[test]
fn rendering_in_pieces_is_rendering_at_once() {
    let score = score_of(SONG);
    let options = RenderOptions {
        sample_rate: 8_000,
        tail_seconds: 0.2,
    };
    let whole = render(&score, options, &mut MemoryFonts::default()).unwrap();
    let mut renderer = Renderer::new(&score, options, &mut MemoryFonts::default()).unwrap();
    let mut pieces = Vec::new();
    let mut buffer = vec![0.0; 2 * 333];
    loop {
        let frames = renderer.render(&mut buffer);
        pieces.extend_from_slice(&buffer[..frames * 2]);
        if frames == 0 {
            break;
        }
    }
    assert!(renderer.is_finished());
    assert_eq!(whole.len(), pieces.len());
    let differs = whole.iter().zip(&pieces).any(|(a, b)| (a - b).abs() > 1e-5);
    assert!(!differs);

    // seeking skips to the frame asked for
    renderer.seek(8_000);
    assert_eq!(renderer.position(), 8_000);
}

#[test]
fn a_missing_soundfont_is_an_error() {
    let score = score_of(
        r#"
const phrase TUNE = phrase { | C4:1 | }
function main() {
    play(new Song { tracks: [new Track { instrument: Instrument.soundfont("piano.sf2"), phrase: TUNE }] })
}
"#,
    );
    let error = Renderer::new(&score, RenderOptions::default(), &mut MemoryFonts::default()).err();
    assert!(matches!(error, Some(RenderError::SoundFont { path, .. }) if path == "piano.sf2"));
}

#[test]
fn the_player_plays_to_the_end() {
    // ALSA's `null` device swallows the sound; without ALSA there is no device at all
    unsafe { std::env::set_var("TYPED_MUSIC_AUDIO_DEVICE", "null") };
    let score = score_of(
        r#"
const phrase TUNE = phrase { | C5:16 D5 E5 F5 G5:4 r:2 | }
function main() { play(new Song { tempo: 240, tracks: [new Track { instrument: Instrument.sine(), phrase: TUNE }] }) }
"#,
    );
    let options = RenderOptions {
        sample_rate: 48_000,
        tail_seconds: 0.1,
    };
    let renderer = Renderer::new(&score, options, &mut MemoryFonts::default()).unwrap();
    match typed_music_render::player::Player::start(renderer) {
        Ok(player) => {
            let duration = player.duration_seconds();
            assert!((duration - 1.1).abs() < 0.01, "{duration}");
            let started = std::time::Instant::now();
            while !player.is_finished() && started.elapsed().as_secs() < 10 {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            assert!(player.is_finished());
            assert!((player.position_seconds() - duration).abs() < 0.01);
        }
        Err(error) => eprintln!("no device here: {error}"),
    }
}
