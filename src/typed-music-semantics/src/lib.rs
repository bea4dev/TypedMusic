//! Semantic analysis for TypedMusic: from parsed files to a type for every expression.
//!
//! [`analyze`] runs the phases over a [`Program`] (the source files, loaded with
//! everything they import):
//!
//! 1. [`collect`](semantics::collect): a symbol for every declaration;
//! 2. [`scope`](semantics::scope): what each top-level name in each module refers to;
//! 3. [`resolve`](semantics::resolve): the signature of every declaration, then the
//!    declaration-level rules -- interface implementations and the `const` rules;
//! 4. [`check`](semantics::check): every body, with type inference, and the music
//!    literals;
//! 5. [`consts`](semantics::consts): the order the constants are evaluated in.
//!
//! The result, [`Analysis`], borrows the program: symbol names and declaration sites
//! point into its syntax trees. It is everything the evaluator needs -- types,
//! resolutions, calls, theories, music layouts -- and the diagnostics.
//!
//! ```
//! use typed_music_semantics::{analyze, MemoryLoader, Program};
//!
//! let mut loader = MemoryLoader::new([(
//!     "main",
//!     "const chords MAIN: InKey = chords in C major, 4/4 { | C | Am | Dm7 G7 | C | }\n\
//!      import { InKey } from \"std/theory\"",
//! )]);
//! let program = Program::load("main", &mut loader);
//! let analysis = analyze(&program);
//! assert!(analysis.errors.is_empty(), "{:?}", analysis.errors);
//! ```

/// The version of the language: of the compiler and of the prelude, `std/core`. A
/// project's `typed-music = "..."` requirement is checked against it.
pub const LANGUAGE_VERSION: &str = env!("CARGO_PKG_VERSION");

pub mod docs;
pub mod error;
pub mod program;
pub mod rational;
pub mod semantics;
pub mod symbol;
pub mod types;

use typed_music_diagnostics::Diagnostic;

pub use error::{SemanticError, SemanticErrorKind, parse_error_diagnostic};
pub use program::{FileSystemLoader, MemoryLoader, Program, SourceLoader, SourceUnit};
pub use rational::Rational;
pub use semantics::check::{
    BodyCheck, CallTarget, LocalId, LocalInfo, MusicLayout, MusicSlot, NodeKey, Resolution,
    ResolvedCall, ResolvedTheory,
};
pub use semantics::lookup::{Member, TypeSystem};
pub use semantics::resolve::{Signatures, closest_name, parse_integer};
pub use semantics::check::{ARTICULATIONS, DYNAMICS, MODES};
pub use semantics::scope::Scopes;
pub use symbol::{FileId, Symbol, SymbolId, SymbolKind, SymbolTable, SyntaxRef};
pub use types::{LangItems, Type, TypeDisplay};

use crate::semantics::check::Context;
use crate::semantics::resolve::Resolve;

/// The result of analysing a program.
#[derive(Debug)]
pub struct Analysis<'ast> {
    pub program: &'ast Program,
    pub table: SymbolTable<'ast>,
    pub scopes: Scopes<'ast>,
    pub lang: LangItems,
    pub signatures: Signatures,
    pub bodies: BodyCheck,
    /// The top-level constants, each after everything its value needs.
    pub const_order: Vec<SymbolId>,
    /// Semantic errors and warnings, in no particular order; see [`Analysis::diagnostics`].
    pub errors: Vec<SemanticError>,
}

impl<'ast> Analysis<'ast> {
    pub fn system(&self) -> TypeSystem<'_, 'ast> {
        TypeSystem {
            table: &self.table,
            signatures: &self.signatures,
            lang: &self.lang,
        }
    }

    /// Writes a type the way it is written in source.
    pub fn display(&self, ty: &Type) -> String {
        TypeDisplay {
            table: &self.table,
            lang: Some(&self.lang),
        }
        .show(ty)
    }

    /// The type of the expression at `span` in `file`.
    pub fn type_at(&self, file: FileId, span: &std::ops::Range<usize>) -> Option<&Type> {
        self.bodies.expression_types.get(&NodeKey::new(file, span))
    }

    /// Syntax and semantic diagnostics together, sorted.
    pub fn diagnostics(&self) -> Vec<Diagnostic> {
        let mut diagnostics: Vec<Diagnostic> = self
            .program
            .parse_errors()
            .map(|(file, error)| parse_error_diagnostic(file, error))
            .collect();
        diagnostics.extend(self.errors.iter().map(SemanticError::to_diagnostic));
        typed_music_diagnostics::sort(&mut diagnostics);
        diagnostics
    }

    /// Whether anything at all is an error (warnings aside), syntax included.
    pub fn has_errors(&self) -> bool {
        self.program.parse_errors().next().is_some()
            || self
                .errors
                .iter()
                .any(|error| error.severity() == typed_music_diagnostics::Severity::Error)
    }
}

/// Runs every phase over the program.
pub fn analyze(program: &Program) -> Analysis<'_> {
    let (table, mut errors) = semantics::collect::collect(program);
    let scopes = semantics::scope::build_scopes(program, &table, &mut errors);
    errors.extend(docs::lint(program));
    let lang = find_lang_items(&table, &scopes);

    let (signatures, resolve_errors) = Resolve {
        table: &table,
        scopes: &scopes,
        lang: &lang,
        signatures: Signatures::default(),
        errors: Vec::new(),
    }
    .run();
    errors.extend(resolve_errors);

    let system = TypeSystem {
        table: &table,
        signatures: &signatures,
        lang: &lang,
    };
    semantics::conformance::check_conformance(system, &mut errors);

    let context = Context::new(program, &table, &scopes, &lang, &signatures);
    context.check_all();
    let bodies = context.output.into_inner();
    errors.extend(context.errors.into_inner());

    let const_order = semantics::consts::order_constants(&table, &bodies.dependencies, &mut errors);

    Analysis {
        program,
        table,
        scopes,
        lang,
        signatures,
        bodies,
        const_order,
        errors,
    }
}

fn find_lang_items(table: &SymbolTable, scopes: &Scopes) -> LangItems {
    let item = |name: &str| {
        scopes
            .prelude_item(name)
            .unwrap_or_else(|| panic!("std/core must declare `{name}`"))
    };
    let _ = table;
    LangItems {
        unit: item("unit"),
        bool: item("bool"),
        int: item("int"),
        rational: item("rational"),
        real: item("real"),
        string: item("string"),
        text: item("Text"),
        array: item("Array"),
        map: item("Map"),
        optional: item("Optional"),
        range: item("Range"),
        pitch_class: item("PitchClass"),
        note: item("Note"),
        key: item("Key"),
        meter: item("Meter"),
        chord: item("Chord"),
        chords: item("Chords"),
        phrase: item("Phrase"),
        instrument: item("Instrument"),
        chord_theory: item("ChordTheory"),
        phrase_theory: item("PhraseTheory"),
    }
}
