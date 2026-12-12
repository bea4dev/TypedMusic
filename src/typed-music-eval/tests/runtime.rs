//! Run-time errors, limits and cancellation.

mod common;

use common::{check, evaluation, render, run, run_with};
use typed_music_eval::{CancelToken, EvalOptions, Limits};

fn one_error(main: &str) -> (String, String, Vec<String>) {
    let (program, outcome, _) = run(main);
    assert!(!outcome.ran);
    let found = evaluation(&program, &outcome);
    assert_eq!(found.len(), 1, "{}", render(&program, &outcome.diagnostics));
    let diagnostic = outcome
        .diagnostics
        .iter()
        .find(|diagnostic| diagnostic.phase == typed_music_diagnostics::Phase::Evaluation)
        .unwrap();
    let labels = diagnostic
        .labels
        .iter()
        .map(|label| program.units[label.file as usize].ast.text(&label.span).to_string())
        .collect();
    (found[0].0.clone(), found[0].2.clone(), labels)
}

#[test]
fn unwrap_none_points_at_the_call_and_its_callers() {
    let (key, text, labels) = one_error(
        r#"
function inner(xs: [int]) -> int { xs.first().unwrap() }
function outer() -> int { inner([]) }
function main() { print(outer().to_string()) }
"#,
    );
    assert_eq!(key, "evaluation.unwrap_none");
    assert_eq!(text, "xs.first().unwrap()");
    assert_eq!(labels, ["inner([])", "outer()"]);
}

#[test]
fn index_out_of_bounds() {
    let (key, text, _) = one_error("function main() { let xs = [1, 2]\n print(xs[2].to_string()) }");
    assert_eq!(key, "evaluation.index_out_of_bounds");
    assert_eq!(text, "2");
}

#[test]
fn division_by_zero_and_overflow() {
    let (key, _, _) = one_error("function main() { let zero = 0\n print((1 / zero).to_string()) }");
    assert_eq!(key, "evaluation.division_by_zero");
    let (key, _, _) = one_error("function main() { var x = 9223372036854775807\n x += 1 }");
    assert_eq!(key, "evaluation.overflow");
}

#[test]
fn deep_recursion_is_stopped() {
    let (key, _, labels) = one_error("function down(n: int) -> int { down(n + 1) }\nfunction main() { down(0) }");
    assert_eq!(key, "evaluation.stack_overflow");
    assert!(labels.len() <= 8, "{labels:?}");
}

#[test]
fn an_endless_loop_runs_out_of_fuel() {
    let options = EvalOptions {
        limits: Limits {
            fuel: 10_000,
            ..Limits::default()
        },
        ..EvalOptions::default()
    };
    let (program, outcome, _) = run_with("function main() { while true { } }", &options);
    let found = evaluation(&program, &outcome);
    assert_eq!(found[0].0, "evaluation.out_of_fuel");
}

#[test]
fn constants_fail_at_compile_time() {
    let (program, outcome) = check(
        r#"
const XS: [int] = []
const FIRST = XS.first().unwrap()
const SECOND = FIRST + 1
"#,
    );
    let found = evaluation(&program, &outcome);
    // reported once, at the first failure, not again for what depends on it
    assert_eq!(found.len(), 1, "{}", render(&program, &outcome.diagnostics));
    assert_eq!(found[0].0, "evaluation.unwrap_none");
}

#[test]
fn an_unknown_chord_quality_suggests_a_spelling() {
    let (program, outcome) = check("const chords MAIN = chords 4/4 { | C | Dmin8 | }");
    let found = evaluation(&program, &outcome);
    assert_eq!(found[0].0, "evaluation.unknown_chord_quality");
    assert_eq!(found[0].2, "min8");
    let hint = &outcome.diagnostics[0].hints[0];
    let suggestion = hint.argument("name").unwrap();
    assert!(["min", "min7", "min9"].contains(&suggestion), "{suggestion}");
}

#[test]
fn chord_qualities_of_your_own_are_matched() {
    let (program, outcome) = check(
        r#"
import * from "std/interval"
const Mystic = new ChordQuality { symbols: ["mystic"], intervals: [P1, A4, m7, M9] }
const chords MAIN = chords 4/4 { | Cmystic | C(b9,#11) | Cmaj7(13) | }
"#,
    );
    assert!(outcome.diagnostics.is_empty(), "{}", render(&program, &outcome.diagnostics));
    let (program, outcome) = check("const chords MAIN = chords 4/4 { | C(x9) | }");
    let found = evaluation(&program, &outcome);
    assert_eq!(found[0].0, "evaluation.invalid_tension");
}

#[test]
fn a_cancelled_evaluation_reports_nothing_more() {
    let cancel = CancelToken::new();
    cancel.cancel();
    let options = EvalOptions {
        cancel: Some(cancel),
        ..EvalOptions::default()
    };
    let (program, outcome, host) = run_with(
        "function main() { var i = 0\n while true { i += 1 } }",
        &options,
    );
    assert!(outcome.cancelled);
    assert!(!outcome.ran);
    assert!(host.output.is_empty());
    assert!(evaluation(&program, &outcome).is_empty());
}

#[test]
fn running_needs_a_main() {
    let (program, outcome, _) = run("const X = 1");
    assert_eq!(evaluation(&program, &outcome)[0].0, "evaluation.missing_main");
}

#[test]
fn nothing_is_evaluated_after_type_errors() {
    let (program, outcome, host) = run("function main() { print(1) }");
    assert!(!outcome.ran);
    assert!(host.output.is_empty());
    assert!(evaluation(&program, &outcome).is_empty());
    assert!(outcome.has_errors());
}
