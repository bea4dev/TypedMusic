//! The theories and textures of std: std/harmony, std/theory, std/texture and
//! std/futurebass, on the cases they were written for.

mod common;

use common::{check, evaluation, render};
use typed_music_diagnostics::{Diagnostic, Severity};

fn placeholders(diagnostics: &[Diagnostic]) -> Vec<&Diagnostic> {
    diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.message.key == "evaluation.chord_placeholder")
        .collect()
}

fn fixes(diagnostic: &Diagnostic) -> Vec<String> {
    diagnostic.fixes.iter().map(|fix| fix.edits[0].text.clone()).collect()
}

/// The warnings a theory gave, as the text they point at.
fn warnings_of(program: &typed_music_semantics::Program, outcome: &typed_music_eval::Outcome, theory: &str) -> Vec<String> {
    outcome
        .diagnostics
        .iter()
        .zip(evaluation(program, outcome))
        .filter(|(diagnostic, _)| diagnostic.message.argument("theory") == Some(theory))
        .map(|(_, (_, severity, text))| {
            assert_eq!(severity, Severity::Warning);
            text
        })
        .collect()
}

#[test]
fn parsimony_builds_the_hexatonic_lift_out_of_lines() {
    // the bass climbs F#, A#, C# while the voices make a cliché on IV (E to E#): the
    // minor-major ninth on #IV is far from the key, yet a semitone from both neighbours
    let (program, outcome) = check(
        r#"
import { Parsimony } from "std/theory"
import { Lush } from "std/futurebass"

const chords LIFT: Parsimony + Lush = chords in E major, 4/4 { | F#m7 ? | C#m11 | }
"#,
    );
    let found = placeholders(&outcome.diagnostics);
    assert_eq!(found.len(), 1, "{}", render(&program, &outcome.diagnostics));
    assert_eq!(fixes(found[0])[0], "A#mM9");
    assert!(found[0].fixes[0].reasons.iter().any(|reason| reason.theory == "Parsimony"));
}

#[test]
fn available_tensions_hear_altered_tensions_corrected_on_a_major_chord() {
    // #9 and #5 of E are A minor's: on A major they turn into G# and C#. #9 of D# is in
    // G# minor, and a dominant whose tensions move over its root is judged past them.
    let (program, outcome) = check(
        r#"
import { AvailableTensions } from "std/theory"
import * from "std/chord"

const chords SONG: AvailableTensions = chords in E major, 4/4 {
    | G#m7 E7#9#5 | AM9 | C#m7:2 D#7#9:4 D#7b13:4 | G#m7 | F#m7 E13 | AM9 |
}
"#,
    );
    assert_eq!(
        warnings_of(&program, &outcome, "AvailableTensions"),
        ["E7#9#5"],
        "{}",
        render(&program, &outcome.diagnostics)
    );
}

#[test]
fn placement_keeps_tension_off_the_downbeat() {
    // a whole bar of D#7#9 from the downbeat sticks out; the same chord on the third beat,
    // for a beat, does not
    let (program, outcome) = check(
        r#"
import { Placement } from "std/theory"

const chords SONG: Placement = chords in E major, 4/4 {
    | AM9 | D#7#9 | G#m7 | C#m7:2 D#7#9:4 D#7b13:4 | G#m7 |
}
"#,
    );
    let found = warnings_of(&program, &outcome, "Placement");
    assert_eq!(found, ["D#7#9"], "{}", render(&program, &outcome.diagnostics));
    let at = outcome
        .diagnostics
        .iter()
        .find(|diagnostic| diagnostic.message.argument("theory") == Some("Placement"))
        .unwrap();
    // the first one, a whole bar from the downbeat
    let text = &program.units[at.file as usize].ast.text(&(0..at.span.start));
    assert!(text.ends_with("| AM9 | "), "{text}");
}

#[test]
fn tendency_tones_follow_a_chromatic_tone_in_and_out() {
    // leapt into, left by a leap and outlining a diminished fourth, against C, C#, D
    let (program, outcome) = check(
        r#"
import { TendencyTones } from "std/theory"

const phrase MELODY: TendencyTones = phrase in F major, 4/4 {
    | A5:4 C#6 F6 r | C5:4 C#5 D5 r |
}
"#,
    );
    let mut found = warnings_of(&program, &outcome, "TendencyTones");
    found.sort();
    assert_eq!(found, ["C#6", "C#6", "F6"], "{}", render(&program, &outcome.diagnostics));
}

#[test]
fn voice_lead_resolves_what_root_position_blocks_leave_hanging() {
    let source = |part: &str| {
        format!(
            r#"
import {{ VoiceLeading }} from "std/theory"
import * from "std/texture"

const chords SONG = chords in F major, 4/4 {{ | F | C/E Caug | Gm9 | Am7 Aaug7 | Dm9 | }}
{part}
"#
        )
    };
    // the textures voice the progression so that G# goes to A and C# to D
    let (program, outcome) = check(&source("const phrase PART: VoiceLeading = stabs(SONG, [0, 8])"));
    assert!(
        warnings_of(&program, &outcome, "VoiceLeading").is_empty(),
        "{}",
        render(&program, &outcome.diagnostics)
    );
    // the whole chord jumps an octave: G# has nowhere to go and the top voice leaps
    let (program, outcome) = check(&source(
        "const phrase PART: VoiceLeading = phrase in F major, 4/4 { | [E4 G#4 C5]:1 | [D5 F5 A5 C6]:1 | }",
    ));
    assert_eq!(
        warnings_of(&program, &outcome, "VoiceLeading").len(),
        2,
        "{}",
        render(&program, &outcome.diagnostics)
    );
}

#[test]
fn betrayal_breaks_a_repetition_only_at_its_turn() {
    let (program, outcome) = check(
        r#"
import { Betrayal } from "std/futurebass"

const chords SONG: Betrayal = chords in C major, 4/4 {
    | FM9 | G7sus4 G7 | Em7 | Am9 |
    | FM9 | G7sus4 G7 | Em7 | Am9 ? |
    | FM9 |
}
"#,
    );
    let found = placeholders(&outcome.diagnostics);
    assert_eq!(found.len(), 1, "{}", render(&program, &outcome.diagnostics));
    let first = &found[0].fixes[0];
    assert_ne!(fixes(found[0])[0], "Am9");
    assert!(first.reasons.iter().any(|reason| reason.theory == "Betrayal"), "{first:?}");
}

#[test]
fn futurebass_progressions_and_qualities_are_in_std() {
    let (program, outcome) = check(
        r#"
import * from "std/futurebass"
import * from "std/progressions"
import * from "std/texture"

const PADS = pump(KAWAII_ROYAL).then(stabs(HEXATONIC_LIFT, [0, 3, 6]))
const chords SPICE = chords in C major { | CM7sus2 | G9sus4 G13sus4 | B7#9 B7#9#5 B7b13 B7b9 | Em7 FM13#11 | }
"#,
    );
    assert!(
        !outcome.diagnostics.iter().any(|diagnostic| diagnostic.severity == Severity::Error),
        "{}",
        render(&program, &outcome.diagnostics)
    );
}
