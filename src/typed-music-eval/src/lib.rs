//! Evaluation for TypedMusic: compile-time constants and theories, and running `main`.
//!
//! Two entry points, both over a finished [`Analysis`]:
//!
//! - [`check`] does what a compiler does after type checking: it evaluates every
//!   constant, runs every theory over the music it is attached to, and turns each `?`
//!   into an error with ranked candidates (as [`Fix`](typed_music_diagnostics::Fix)es
//!   an editor can apply).
//! - [`run`] checks, then -- only if nothing is an error -- runs `main`. What the program
//!   plays and prints goes to a [`Host`]; `play` hands over a [`Score`] and returns, so
//!   when and how it sounds is the host's business.
//!
//! Nothing here does I/O or needs a thread of its own, so it runs wherever the host does
//! (a worker thread, a browser). A [`CancelToken`] stops a long evaluation from outside,
//! and [`Limits`] stop runaway ones.
//!
//! ```
//! use typed_music_eval::{EvalOptions, RecordingHost, run};
//! use typed_music_semantics::{MemoryLoader, Program, analyze};
//!
//! let mut loader = MemoryLoader::new([(
//!     "main",
//!     "const phrase MELODY = phrase in C major { | 1:4 2 3 5 | 1':1 | }\n\
//!      function main() {\n\
//!          play(new Song { tracks: [new Track { instrument: Instrument.sine(), phrase: MELODY }] })\n\
//!      }",
//! )]);
//! let program = Program::load("main", &mut loader);
//! let analysis = analyze(&program);
//! let mut host = RecordingHost::default();
//! let outcome = run(&analysis, &mut host, &EvalOptions::default());
//! assert!(outcome.diagnostics.is_empty(), "{:?}", outcome.diagnostics);
//! let notes: Vec<u8> = host.scores[0].tracks[0].notes.iter().map(|note| note.key).collect();
//! assert_eq!(notes, [60, 62, 64, 67, 72]);
//! ```

pub mod error;
mod interp;
pub mod music;
pub mod score;
mod theory;
pub mod value;

use typed_music_diagnostics::{Diagnostic, Severity};
use typed_music_semantics::{Analysis, SymbolKind, SyntaxRef};

pub use error::{EvalError, EvalErrorKind};
pub use interp::{CancelToken, Host, Limits, RecordingHost};
pub use score::{InstrumentSpec, Performance, Score, ScoreNote, ScoreTrack, SourceKind, SourceRef};

use crate::interp::{Flow, Interp};

/// The stack a thread evaluating with the default [`Limits`] should have: each call the
/// program makes nests a few frames of the interpreter.
pub const STACK_SIZE: usize = 64 << 20;

/// Runs `f` on a new thread with a [`STACK_SIZE`] stack and waits for it. Load, analyse
/// and evaluate inside `f`: the syntax trees stay on the thread that parsed them.
#[cfg(not(target_family = "wasm"))]
pub fn with_stack<T: Send>(f: impl FnOnce() -> T + Send) -> T {
    std::thread::scope(|scope| {
        let handle = std::thread::Builder::new()
            .name("typed-music-eval".to_string())
            .stack_size(STACK_SIZE)
            .spawn_scoped(scope, f)
            .expect("a thread for the evaluation");
        match handle.join() {
            Ok(value) => value,
            Err(panic) => std::panic::resume_unwind(panic),
        }
    })
}

#[derive(Debug, Clone)]
pub struct EvalOptions {
    pub limits: Limits,
    pub cancel: Option<CancelToken>,
    /// How many candidates a `?` lists at most.
    pub candidates: usize,
}

impl Default for EvalOptions {
    fn default() -> Self {
        EvalOptions {
            limits: Limits::default(),
            cancel: None,
            candidates: 5,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Outcome {
    /// Every diagnostic, syntax and semantics included, sorted.
    pub diagnostics: Vec<Diagnostic>,
    /// The evaluation was cancelled; the diagnostics are those found before it was.
    pub cancelled: bool,
    /// `main` ran to its end.
    pub ran: bool,
}

impl Outcome {
    pub fn has_errors(&self) -> bool {
        self.diagnostics
            .iter()
            .any(|diagnostic| diagnostic.severity == Severity::Error)
    }
}

struct NoHost;

impl Host for NoHost {
    fn play(&mut self, _: Score) {}
    fn print(&mut self, _: &str) {}
}

/// Evaluates the constants and runs the theories. Nothing is evaluated when the program
/// already has errors: its syntax trees may have holes.
pub fn check(analysis: &Analysis, options: &EvalOptions) -> Outcome {
    let mut host = NoHost;
    let mut interp = Interp::new(analysis, options.limits, options.cancel.clone(), &mut host);
    let mut outcome = Outcome {
        diagnostics: analysis.diagnostics(),
        ..Outcome::default()
    };
    if analysis.has_errors() {
        return outcome;
    }
    let errors = check_constants(&mut interp, options);
    finish(&mut outcome, errors, interp.is_cancelled());
    outcome
}

/// Checks, then runs `main` in the entry module if nothing is an error.
pub fn run(analysis: &Analysis, host: &mut dyn Host, options: &EvalOptions) -> Outcome {
    execute(analysis, host, options, Target::Main, 120)
}

/// Plays one top-level `chords` or `phrase` constant of the entry module by itself, the
/// way an editor previews what is under the cursor: a progression in block chords, a
/// phrase on a sine (over the block chords of its progression, quietly, when it is
/// `over` one), at `tempo`. Checks first, like [`run`]; errors stop it, warnings do not.
pub fn preview(analysis: &Analysis, constant: &str, tempo: u32, host: &mut dyn Host, options: &EvalOptions) -> Outcome {
    execute(analysis, host, options, Target::Constant(constant), tempo)
}

enum Target<'n> {
    Main,
    Constant(&'n str),
}

fn execute(analysis: &Analysis, host: &mut dyn Host, options: &EvalOptions, target: Target, tempo: u32) -> Outcome {
    let mut outcome = Outcome {
        diagnostics: analysis.diagnostics(),
        ..Outcome::default()
    };
    if analysis.has_errors() {
        return outcome;
    }
    let mut interp = Interp::new(analysis, options.limits, options.cancel.clone(), host);
    let mut errors = check_constants(&mut interp, options);
    if interp.is_cancelled() {
        finish(&mut outcome, errors, true);
        return outcome;
    }
    if errors.iter().any(|error| error.severity() == Severity::Error) {
        finish(&mut outcome, errors, false);
        return outcome;
    }

    let result = match target {
        Target::Main => find_main(analysis).map(|main| interp.run_function(main).map(|_| ())),
        Target::Constant(name) => find_music_constant(analysis, name).map(|constant| {
            let score = interp.preview(constant, tempo)?;
            interp.host.play(score);
            Ok(())
        }),
    };
    match result {
        Err(error) => errors.push(*error),
        Ok(Ok(())) => outcome.ran = true,
        Ok(Err(Flow::Error(error))) => {
            if !error.kind.is_silent() {
                errors.push(*error);
            }
        }
        Ok(Err(_)) => {}
    }
    let cancelled = interp.is_cancelled();
    finish(&mut outcome, errors, cancelled);
    outcome
}

fn finish(outcome: &mut Outcome, errors: Vec<EvalError>, cancelled: bool) {
    outcome.cancelled = cancelled;
    outcome
        .diagnostics
        .extend(errors.iter().map(EvalError::to_diagnostic));
    typed_music_diagnostics::sort(&mut outcome.diagnostics);
}

/// Every constant, in dependency order, then the theories of those that have any.
fn check_constants(interp: &mut Interp, options: &EvalOptions) -> Vec<EvalError> {
    let analysis = interp.a;
    let mut errors = Vec::new();
    let keep = |result: Result<(), Flow>, errors: &mut Vec<EvalError>| match result {
        Ok(()) => true,
        Err(Flow::Error(error)) if error.kind == EvalErrorKind::Cancelled => false,
        Err(Flow::Error(error)) if error.kind.is_silent() => true,
        Err(Flow::Error(error)) => {
            if !errors.contains(&error) {
                errors.push(*error);
            }
            true
        }
        Err(_) => true,
    };

    for &constant in &analysis.const_order {
        let symbol = analysis.table.symbol(constant);
        let result = interp.constant(constant, symbol.file, &symbol.span).map(|_| ());
        if !keep(result, &mut errors) {
            return errors;
        }
    }

    for &constant in &analysis.const_order {
        if interp.constant_failed(constant) {
            continue;
        }
        let symbol = analysis.table.symbol(constant);
        let SyntaxRef::Const(binding) = symbol.syntax else {
            continue;
        };
        if binding.music_kind.is_none() {
            continue;
        }
        let key = typed_music_semantics::NodeKey::new(symbol.file, &binding.span);
        let theories = analysis.bodies.theories.get(&key).cloned().unwrap_or_default();
        let result = interp.check_music_constant(constant, binding, &theories, options.candidates, &mut errors);
        if !keep(result, &mut errors) {
            return errors;
        }
    }
    errors
}

fn find_music_constant(analysis: &Analysis, name: &str) -> Result<typed_music_semantics::SymbolId, Box<EvalError>> {
    let not_playable = |file| Box::new(EvalError::new(EvalErrorKind::NotPlayable { name: name.to_string() }, file, 0..0));
    let entry = analysis.program.entry().ok_or_else(|| not_playable(typed_music_semantics::FileId(0)))?;
    let module = analysis.table.module(entry);
    analysis
        .table
        .symbol(module)
        .members
        .iter()
        .copied()
        .find(|member| {
            let member = analysis.table.symbol(*member);
            member.kind == SymbolKind::Const
                && member.name == name
                && matches!(member.syntax, SyntaxRef::Const(binding) if binding.music_kind.is_some())
        })
        .ok_or_else(|| not_playable(entry))
}

fn find_main(analysis: &Analysis) -> Result<typed_music_semantics::SymbolId, Box<EvalError>> {
    let Some(entry) = analysis.program.entry() else {
        return Err(Box::new(EvalError::new(EvalErrorKind::MissingMain, typed_music_semantics::FileId(0), 0..0)));
    };
    let module = analysis.table.module(entry);
    let main = analysis
        .table
        .symbol(module)
        .members
        .iter()
        .copied()
        .find(|member| {
            let member = analysis.table.symbol(*member);
            member.kind == SymbolKind::Function && member.name == "main"
        });
    let Some(main) = main else {
        return Err(Box::new(EvalError::new(EvalErrorKind::MissingMain, entry, 0..0)));
    };
    let has_params = analysis
        .signatures
        .functions
        .get(&main)
        .is_some_and(|signature| !signature.params.is_empty() || signature.receiver.is_some());
    if has_params {
        let span = analysis.table.symbol(main).span.clone();
        return Err(Box::new(EvalError::new(EvalErrorKind::MainHasParameters, entry, span)));
    }
    Ok(main)
}
