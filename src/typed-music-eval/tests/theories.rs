//! Theories, and the candidates for `?`.

mod common;

use common::{check, evaluation, render, run};
use typed_music_diagnostics::{Catalog, Diagnostic, Localized, Severity};

fn placeholder<'d>(diagnostics: &'d [Diagnostic], key: &str) -> &'d Diagnostic {
    diagnostics
        .iter()
        .find(|diagnostic| diagnostic.message.key == key)
        .unwrap_or_else(|| panic!("no `{key}` in {diagnostics:?}"))
}

fn fixes(diagnostic: &Diagnostic) -> Vec<String> {
    diagnostic
        .fixes
        .iter()
        .map(|fix| fix.edits[0].text.clone())
        .collect()
}

#[test]
fn violations_are_errors_or_warnings_as_the_theory_says() {
    let (program, outcome) = check(
        r#"
import { InKey } from "std/theory"

const type NoSevenths: ChordTheory {
    const static function init() -> This { new NoSevenths {} }
    const function check(let this, ctx: ChordContext, step: ChordEvent) -> [Violation] {
        if step.chord.is_some() && step.chord.unwrap().quality.intervals.len() > 3 {
            return [new Violation { message: "no sevenths here" }]
        }
        []
    }
}

const chords MAIN: InKey + NoSevenths = chords in C major {
    | C | Eb | G7 | !Bb7 |
}
"#,
    );
    let found = evaluation(&program, &outcome);
    assert_eq!(
        found,
        [
            ("evaluation.theory_violation".to_string(), Severity::Warning, "Eb".to_string()),
            ("evaluation.theory_violation".to_string(), Severity::Error, "G7".to_string()),
        ],
        "{}",
        render(&program, &outcome.diagnostics)
    );
    let warning = &outcome.diagnostics.iter().find(|d| d.severity == Severity::Warning).unwrap();
    assert_eq!(warning.message.argument("theory"), Some("InKey"));
    let message = Localized::from_argument(warning.message.argument("message").unwrap());
    assert_eq!(message.en, "the root is not in the key");
    assert_eq!(message.pick("ja"), "ルートがキーに含まれていません");
    // the label points at the theory in the binding
    let label = &warning.labels[0];
    assert_eq!(program.units[label.file as usize].ast.text(&label.span), "InKey");
}

#[test]
fn errors_stop_the_program_and_warnings_do_not() {
    let base = |chords: &str| {
        format!(
            r#"
import {{ InKey, MaxLeap }} from "std/theory"
const chords MAIN: InKey = chords in C major {{ {chords} }}
const phrase LINE: MaxLeap = phrase {{ | C4:2 C5:2 | }}
function main() {{
    print("ran")
    play(new Song {{ tracks: [new Track {{ instrument: Instrument.sine(), phrase: MAIN.block() }}] }})
}}
"#
        )
    };
    // a warning: the program runs
    let (program, outcome, host) = run(&base("| C | Eb |"));
    assert!(outcome.ran, "{}", render(&program, &outcome.diagnostics));
    assert_eq!(host.output, ["ran"]);

    // an error: it does not
    let leap = base("| C | G |").replace("C5:2", "D5:2");
    let (program, outcome, host) = run(&leap);
    assert!(!outcome.ran);
    assert!(host.output.is_empty());
    let found = evaluation(&program, &outcome);
    assert_eq!(found[0].0, "evaluation.theory_violation");
    assert_eq!(found[0].2, "D5:2");
}

#[test]
fn a_placeholder_lists_the_key_s_chords_when_nothing_suggests() {
    let (program, outcome) = check(
        r#"
import { InKey } from "std/theory"
const chords MAIN: InKey = chords in A minor { | Am | ? | E7 | Am | }
"#,
    );
    let diagnostic = placeholder(&outcome.diagnostics, "evaluation.chord_placeholder");
    assert_eq!(diagnostic.severity, Severity::Error);
    assert_eq!(program.units[diagnostic.file as usize].ast.text(&diagnostic.span), "?");
    // the triads of A minor, in scale order
    assert_eq!(fixes(diagnostic), ["Am", "Bdim", "C", "Dm", "Em"]);
    assert!(diagnostic.hints[0].argument("candidates").unwrap().contains("Bdim"));
}

#[test]
fn candidates_come_from_suggest_filtered_by_check_ranked_by_score() {
    let (_, outcome) = check(
        r#"
// prefers a dominant before the tonic, refuses anything on Db
const type Cadence: ChordTheory {
    const static function init() -> This { new Cadence {} }
    const function check(let this, ctx: ChordContext, step: ChordEvent) -> [Violation] {
        if step.chord.is_some() && step.chord.unwrap().root.semitone() == 1 {
            return [new Violation { message: "not on Db" }]
        }
        []
    }
    const function score(let this, ctx: ChordContext, step: ChordEvent) -> [Reason] {
        if step.chord.is_some() && step.chord.unwrap().symbol == "G7" {
            return [new Reason {
                points: 2.0,
                message: new Text {
                    en: "a dominant before {tonic}",
                    translations: ["ja": "{tonic} の前のドミナント"],
                }.arg("tonic", "C"),
            }]
        }
        []
    }
    const function suggest(let this, ctx: ChordContext) -> [Chord] {
        [chord"F", chord"Db", chord"G7", chord"F"]
    }
}

const chords MAIN: Cadence = chords in C major { | C | ? | C | }
"#,
    );
    let diagnostic = placeholder(&outcome.diagnostics, "evaluation.chord_placeholder");
    assert_eq!(fixes(diagnostic), ["G7", "F"]);

    // each candidate carries its points and the reasons for them
    let best = &diagnostic.fixes[0];
    assert_eq!(best.score.map(|points| points.to_string()).as_deref(), Some("+2"));
    assert_eq!(best.reasons.len(), 1);
    assert_eq!(best.reasons[0].theory, "Cadence");
    let japanese = Catalog::for_language("ja");
    assert_eq!(japanese.render(&best.reasons[0].message), "C の前のドミナント");
    assert_eq!(japanese.render(&best.message), "`G7` と書く (+2)");
    assert!(diagnostic.fixes[1].reasons.is_empty());
    // and the diagnostic lists them: a line per candidate, then a line per reason
    let hints: Vec<String> = diagnostic.hints.iter().map(|hint| japanese.render(hint)).collect();
    assert_eq!(hints, ["1. `G7` +2", "    +2 C の前のドミナント (Cadence)", "2. `F` 0"]);
}

#[test]
fn a_candidate_must_not_spoil_the_chord_after_it() {
    let (_, outcome) = check(
        r#"
// two chords in a row may not share a root
const type Moving: ChordTheory {
    const static function init() -> This { new Moving {} }
    const function check(let this, ctx: ChordContext, step: ChordEvent) -> [Violation] {
        let previous = ctx.history.last()
        if previous.is_some() && previous.unwrap().chord.is_some() && step.chord.is_some() {
            if previous.unwrap().chord.unwrap().root == step.chord.unwrap().root {
                return [new Violation { message: "the root does not move" }]
            }
        }
        []
    }
    const function suggest(let this, ctx: ChordContext) -> [Chord] {
        [chord"C", chord"G", chord"F"]
    }
}

const chords MAIN: Moving = chords in C major { | C | ? | F | }
"#,
    );
    // C repeats the chord before, F the chord after
    let diagnostic = placeholder(&outcome.diagnostics, "evaluation.chord_placeholder");
    assert_eq!(fixes(diagnostic), ["G"]);
}

#[test]
fn a_phrase_placeholder_suggests_the_chord_tones_nearest_the_line() {
    let (program, outcome) = check(
        r#"
import { MaxLeap } from "std/theory"
const chords HARMONY = chords in C major { | C | G7 | }
const phrase LINE: MaxLeap = phrase over HARMONY { | E5:2 G5:2 | ?:2 D5:2 | }
"#,
    );
    let diagnostic = placeholder(&outcome.diagnostics, "evaluation.note_placeholder");
    // G7 under the `?`, the line at G5: G5 itself first, then the nearest tones
    let candidates = fixes(diagnostic);
    assert_eq!(candidates[0], "G5");
    assert!(candidates.contains(&"F5".to_string()));
    assert!(candidates.contains(&"B4".to_string()) || candidates.contains(&"B5".to_string()));
    assert!(candidates.iter().all(|note| ["G", "B", "D", "F"].iter().any(|pitch| note.starts_with(pitch))), "{candidates:?}");
    let _ = program;
}

#[test]
fn a_placeholder_in_an_embedded_phrase_is_reported_once() {
    let (program, outcome) = check(
        r#"
const phrase MOTIF = phrase { | C5:4 ?:4 E5:2 | }
const phrase LONG = phrase { | { MOTIF } | { MOTIF } | % | }
"#,
    );
    let found = evaluation(&program, &outcome);
    assert_eq!(found.len(), 1, "{}", render(&program, &outcome.diagnostics));
}

#[test]
fn a_failing_theory_is_reported_once_at_the_failure() {
    let (program, outcome) = check(
        r#"
const type Fragile: ChordTheory {
    const static function init() -> This { new Fragile {} }
    const function check(let this, ctx: ChordContext, step: ChordEvent) -> [Violation] {
        let previous = ctx.history.last().unwrap()
        []
    }
}
const chords MAIN: Fragile = chords 4/4 { | C | D | E | }
"#,
    );
    let found = evaluation(&program, &outcome);
    assert_eq!(found.len(), 1, "{}", render(&program, &outcome.diagnostics));
    assert_eq!(found[0].0, "evaluation.unwrap_none");
    let diagnostic = &outcome.diagnostics[0];
    let labels: Vec<&str> = diagnostic
        .labels
        .iter()
        .map(|label| program.units[label.file as usize].ast.text(&label.span))
        .collect();
    assert!(labels.contains(&"Fragile"), "{labels:?}");
}

#[test]
fn theories_given_as_values_keep_their_fields() {
    let (program, outcome) = check(
        r#"
import { MaxLeap } from "std/theory"
const function strict() -> MaxLeap { new MaxLeap { semitones: 2 } }
const phrase A: new MaxLeap { semitones: 4 } = phrase { | C4:2 E4:2 | }
const phrase B: (strict()) = phrase { | C4:2 E4:2 | }
"#,
    );
    let found = evaluation(&program, &outcome);
    assert_eq!(found.len(), 1, "{}", render(&program, &outcome.diagnostics));
    assert_eq!(found[0].2, "E4:2");
    assert_eq!(found[0].1, Severity::Error);
}
