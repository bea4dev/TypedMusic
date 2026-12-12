//! A session: the sources a person (or an AI) is working on, and the checks and runs of
//! them.
//!
//! The documents open in an editor take the place of the files they stand for, so what
//! is checked is what is on screen, saved or not. Everything here happens on the calling
//! thread; [`crate::Worker`] runs a session on a thread of its own.

use std::collections::HashMap;

use typed_music_eval::{CancelToken, EvalOptions, Host, Score};
use typed_music_semantics::{MemoryLoader, Program, SourceLoader, analyze};

use crate::report::Report;

pub struct Session {
    documents: HashMap<String, String>,
    loader: Box<dyn SourceLoader + Send>,
    /// The language reports are written in: `en`, `ja`.
    pub language: String,
    /// Limits and the number of candidates; `cancel` is set per call.
    pub options: EvalOptions,
}

/// The open documents over the loader.
struct Overlay<'s> {
    documents: &'s HashMap<String, String>,
    base: &'s mut (dyn SourceLoader + Send),
}

impl SourceLoader for Overlay<'_> {
    fn load(&mut self, module: &str) -> Option<String> {
        match self.documents.get(module) {
            Some(text) => Some(text.clone()),
            None => self.base.load(module),
        }
    }

    fn display_name(&self, module: &str) -> String {
        self.base.display_name(module)
    }

    fn resolve(&self, importer: &str, path: &str) -> String {
        self.base.resolve(importer, path)
    }

    fn std_module(&mut self, module: &str) -> Option<(String, String)> {
        self.base.std_module(module)
    }
}

/// Keeps what the program plays and prints, and passes it on.
struct Recorder<'h> {
    inner: &'h mut dyn Host,
    scores: Vec<Score>,
    output: Vec<String>,
}

impl Host for Recorder<'_> {
    fn play(&mut self, score: Score) {
        self.scores.push(score.clone());
        self.inner.play(score);
    }

    fn print(&mut self, text: &str) {
        self.output.push(text.to_string());
        self.inner.print(text);
    }
}

impl Session {
    pub fn new(loader: Box<dyn SourceLoader + Send>) -> Self {
        Session {
            documents: HashMap::new(),
            loader,
            language: "en".to_string(),
            options: EvalOptions::default(),
        }
    }

    /// A session whose modules are all documents.
    pub fn in_memory() -> Self {
        Self::new(Box::new(MemoryLoader::default()))
    }

    /// A session over the files under `root`.
    #[cfg(not(target_family = "wasm"))]
    pub fn on_disk(root: impl Into<std::path::PathBuf>) -> Self {
        Self::new(Box::new(typed_music_semantics::FileSystemLoader { root: root.into() }))
    }

    /// Opens a document, or replaces its text.
    pub fn set_document(&mut self, module: &str, text: impl Into<String>) {
        self.documents.insert(module.to_string(), text.into());
    }

    /// Closes a document: the module is read from the loader again.
    pub fn close_document(&mut self, module: &str) {
        self.documents.remove(module);
    }

    pub fn document(&self, module: &str) -> Option<&str> {
        self.documents.get(module).map(String::as_str)
    }

    fn load(&mut self, entry: &str) -> Program {
        let mut overlay = Overlay {
            documents: &self.documents,
            base: &mut *self.loader,
        };
        Program::load(entry, &mut overlay)
    }

    fn options(&self, cancel: Option<CancelToken>) -> EvalOptions {
        EvalOptions {
            cancel,
            ..self.options.clone()
        }
    }

    /// Analyses `entry` and what it imports, evaluates the constants and runs the
    /// theories. Needs a deep stack: see [`typed_music_eval::STACK_SIZE`].
    pub fn check(&mut self, entry: &str, cancel: Option<CancelToken>) -> Report {
        let options = self.options(cancel);
        let program = self.load(entry);
        let analysis = analyze(&program);
        let outcome = typed_music_eval::check(&analysis, &options);
        let mut report = Report::build(entry, &program, outcome.diagnostics, &self.language);
        report.cancelled = outcome.cancelled;
        report
    }

    /// Checks `entry`, then runs its `main` if nothing is an error. What it plays and
    /// prints goes to `host` as it happens, and into the report.
    pub fn run(&mut self, entry: &str, host: &mut dyn Host, cancel: Option<CancelToken>) -> Report {
        self.execute(entry, None, host, cancel)
    }

    /// Checks `entry`, then plays its `chords` or `phrase` constant `name` by itself, at
    /// `tempo`: see [`typed_music_eval::preview`].
    pub fn preview(
        &mut self,
        entry: &str,
        name: &str,
        tempo: u32,
        host: &mut dyn Host,
        cancel: Option<CancelToken>,
    ) -> Report {
        self.execute(entry, Some((name, tempo)), host, cancel)
    }

    fn execute(
        &mut self,
        entry: &str,
        preview: Option<(&str, u32)>,
        host: &mut dyn Host,
        cancel: Option<CancelToken>,
    ) -> Report {
        let options = self.options(cancel);
        let program = self.load(entry);
        let analysis = analyze(&program);
        let mut recorder = Recorder {
            inner: host,
            scores: Vec::new(),
            output: Vec::new(),
        };
        let outcome = match preview {
            None => typed_music_eval::run(&analysis, &mut recorder, &options),
            Some((name, tempo)) => typed_music_eval::preview(&analysis, name, tempo, &mut recorder, &options),
        };
        let mut report = Report::build(entry, &program, outcome.diagnostics, &self.language);
        report.cancelled = outcome.cancelled;
        report.ran = outcome.ran;
        report.scores = recorder.scores;
        report.output = recorder.output;
        report
    }
}
