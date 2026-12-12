//! Helpers shared by the integration tests.

#![allow(dead_code)]

pub mod song;

use typed_music_diagnostics::Reporter;
use typed_music_semantics::{Analysis, MemoryLoader, Program, SemanticErrorKind, analyze};

/// Loads `main` (and `extra` modules) from memory.
pub fn program(main: &str, extra: &[(&str, &str)]) -> Program {
    let mut modules = vec![("main", main)];
    modules.extend_from_slice(extra);
    let mut loader = MemoryLoader::new(modules);
    Program::load("main", &mut loader)
}

/// Every diagnostic, rendered in English, for assertion messages.
pub fn report(analysis: &Analysis) -> String {
    let reporter = Reporter::new(analysis.program, "en");
    let mut diagnostics = analysis.diagnostics();
    reporter.render(&mut diagnostics)
}

/// Analyses `main` and asserts that nothing at all is reported.
pub fn assert_clean(main: &str) {
    let program = program(main, &[]);
    let analysis = analyze(&program);
    assert!(analysis.diagnostics().is_empty(), "{}", report(&analysis));
}

/// The kinds of the semantic errors and warnings in `main` (not the std modules).
pub fn error_kinds(main: &str) -> Vec<SemanticErrorKind> {
    let program = program(main, &[]);
    let analysis = analyze(&program);
    let main_file = program.file_of("main").unwrap();
    let syntax: Vec<_> = program
        .parse_errors()
        .filter(|(file, _)| *file == main_file)
        .collect();
    assert!(syntax.is_empty(), "syntax errors: {syntax:?}");
    let std_errors: Vec<_> = analysis
        .errors
        .iter()
        .filter(|error| program.unit(error.file).is_std)
        .collect();
    assert!(std_errors.is_empty(), "errors in std: {}", report(&analysis));
    analysis
        .errors
        .iter()
        .filter(|error| error.file == main_file)
        .map(|error| error.kind.clone())
        .collect()
}

/// Asserts that `main` reports exactly one error, of a kind `matches` accepts.
pub fn assert_one(main: &str, matches: impl Fn(&SemanticErrorKind) -> bool) {
    let kinds = error_kinds(main);
    assert!(
        kinds.len() == 1 && matches(&kinds[0]),
        "expected one matching error, got {kinds:#?}"
    );
}
