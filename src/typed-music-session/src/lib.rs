//! The service the tools around TypedMusic talk to: an editor (through an LSP server), a
//! UI, a command line, an AI.
//!
//! - [`Session`] holds the open documents and checks or runs them, synchronously. It
//!   does no I/O of its own beyond its loader, so it works in a browser as well.
//! - [`Worker`] runs a session on a thread of its own and talks in messages, so a UI
//!   thread never waits on an evaluation; newer edits cancel older checks.
//! - [`Report`] is what comes back: diagnostics with their places, fixes and rendered
//!   text, what was played and printed -- all plain data, serializable to JSON.
//!
//! ```
//! use typed_music_session::Session;
//!
//! let mut session = Session::in_memory();
//! session.set_document("main", "const chords A = chords in C major { | C | ? | }");
//! let report = typed_music_eval::with_stack(|| session.check("main", None));
//! assert_eq!(report.errors, 1);
//! let placeholder = &report.diagnostics[0];
//! assert_eq!(placeholder.code, "evaluation.chord_placeholder");
//! assert_eq!(placeholder.fixes[0].edits[0].text, "C");
//! assert_eq!(placeholder.location.from.column, 44);
//! ```

mod report;
mod session;
#[cfg(not(target_family = "wasm"))]
mod worker;

pub use report::{
    DiagnosticReport, EditReport, FixReport, LabelReport, Location, PhaseReport, Position,
    Report, SeverityReport,
};
pub use session::Session;
#[cfg(not(target_family = "wasm"))]
pub use worker::{Command, Event, Worker};
