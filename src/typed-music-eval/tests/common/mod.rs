//! Helpers shared by the evaluator's tests.

#![allow(dead_code)]

pub mod song;

use typed_music_diagnostics::{Diagnostic, Reporter, Severity};
use typed_music_eval::{EvalOptions, Outcome, RecordingHost, Score};
use typed_music_semantics::{MemoryLoader, Program, analyze};

pub fn program(main: &str) -> Program {
    let mut loader = MemoryLoader::new([("main", main)]);
    Program::load("main", &mut loader)
}

pub fn render(program: &Program, diagnostics: &[Diagnostic]) -> String {
    let reporter = Reporter::new(program, "en");
    let mut diagnostics = diagnostics.to_vec();
    reporter.render(&mut diagnostics)
}

/// Checks `main` (constants and theories).
pub fn check(main: &str) -> (Program, Outcome) {
    check_with(main, &EvalOptions::default())
}

pub fn check_with(main: &str, options: &EvalOptions) -> (Program, Outcome) {
    let outcome = typed_music_eval::with_stack(|| {
        let program = program(main);
        let analysis = analyze(&program);
        typed_music_eval::check(&analysis, options)
    });
    (program(main), outcome)
}

/// Runs `main`, returning what it played and printed.
pub fn run(main: &str) -> (Program, Outcome, RecordingHost) {
    run_with(main, &EvalOptions::default())
}

pub fn run_with(main: &str, options: &EvalOptions) -> (Program, Outcome, RecordingHost) {
    let (outcome, host) = typed_music_eval::with_stack(|| {
        let program = program(main);
        let analysis = analyze(&program);
        let mut host = RecordingHost::default();
        let outcome = typed_music_eval::run(&analysis, &mut host, options);
        (outcome, host)
    });
    // the same sources parse to the same spans, for rendering
    (program(main), outcome, host)
}

/// Runs `main`, which must report nothing, and returns its output.
pub fn run_clean(main: &str) -> RecordingHost {
    let (program, outcome, host) = run(main);
    assert!(outcome.diagnostics.is_empty(), "{}", render(&program, &outcome.diagnostics));
    assert!(outcome.ran);
    host
}

/// What `main` prints, one line per `print`.
pub fn output(main: &str) -> Vec<String> {
    run_clean(main).output
}

/// The one score `main` plays.
pub fn score(main: &str) -> Score {
    let mut host = run_clean(main);
    assert_eq!(host.scores.len(), 1);
    host.scores.remove(0)
}

/// Diagnostics of the evaluation phase: key, severity and the text at the span.
pub fn evaluation(program: &Program, outcome: &Outcome) -> Vec<(String, Severity, String)> {
    outcome
        .diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.phase == typed_music_diagnostics::Phase::Evaluation)
        .map(|diagnostic| {
            let text = program.units[diagnostic.file as usize].ast.text(&diagnostic.span).to_string();
            (diagnostic.message.key.to_string(), diagnostic.severity, text)
        })
        .collect()
}
