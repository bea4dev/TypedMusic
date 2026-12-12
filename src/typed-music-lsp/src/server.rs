//! Requests, notifications, and the events of the checking workers.

use std::collections::{HashMap, HashSet, VecDeque};
use std::rc::Rc;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, Sender, select};
use lsp_server::{Connection, ErrorCode, Message, Notification, Request, RequestId, Response};
use lsp_types::notification::{
    DidChangeTextDocument, DidCloseTextDocument, DidOpenTextDocument, DidSaveTextDocument, LogMessage,
    Notification as _, PublishDiagnostics, ShowMessage,
};
use lsp_types::request::{
    CodeActionRequest, CodeLensRequest, Completion, DocumentHighlightRequest, DocumentSymbolRequest, ExecuteCommand,
    Formatting, GotoDeclaration, GotoDefinition, GotoImplementation, GotoTypeDefinition, HoverRequest, InlayHintRequest,
    PrepareRenameRequest, References, Rename, Request as _, SemanticTokensFullRequest, SignatureHelpRequest,
    WorkspaceSymbolRequest,
};
use lsp_types::*;
use serde_json::Value;
use typed_music_diagnostics::{Catalog, Message as Text, language_from_locale};
use typed_music_eval::Score;
use typed_music_ide::{
    CompletionKind, PatternLibrary, HighlightKind, HintKind, HintOptions, Ide, LensKind, LineColumn, LineIndex, OutlineKind,
    RenameError, TOKEN_MODIFIERS, TOKEN_TYPES, Target, completion_source,
};
use typed_music_render::player::Player;
use typed_music_render::{FileFonts, RenderOptions, Renderer};
use typed_music_package::Project;
use typed_music_semantics::program::STD_MODULES;
use typed_music_semantics::{FileId, SourceLoader, analyze};
use typed_music_session::{Command as WorkerCommand, DiagnosticReport, Event, Report, SeverityReport, Session, Worker};

use crate::playback::{self, SourceText};
use crate::workspace::{Built, Document, Workspace, path_to_uri, uri_to_path};

pub const COMMAND_RUN: &str = "typed-music.run";
pub const COMMAND_PLAY: &str = "typed-music.play";
pub const COMMAND_STOP: &str = "typed-music.stop";
/// Fetches the packages of the project of a document (its URI is the argument).
pub const COMMAND_FETCH: &str = "typed-music.fetch";

/// The problems of a project that `typed-music fetch` mends: shown on the imports of
/// packages, with the fetch as their code action.
const FETCH_PROBLEMS: &[&str] = &["package.not_fetched", "package.lock_out_of_date", "package.lock_invalid"];

type Error = Box<dyn std::error::Error + Send + Sync>;

/// What the workers report, tagged with their root.
type Events = (Sender<(PathBuf, Event)>, Receiver<(PathBuf, Event)>);

/// How fetches running on their own threads end, by root.
type FetchResult = Result<Vec<Text>, Text>;
type Fetches = (Sender<(PathBuf, FetchResult)>, Receiver<(PathBuf, FetchResult)>);

struct RootWorker {
    worker: Worker,
    /// `SetDocument` / `CloseDocument` commands sent: a report with fewer is stale.
    sent_edits: u64,
    /// The project the worker's loader was made from.
    project: ProjectKey,
}

/// What tells one reading of a project from another, for a worker's loader.
#[derive(Debug, Clone, PartialEq, Eq)]
struct ProjectKey {
    problems: Vec<String>,
    packages: Vec<PathBuf>,
}

impl ProjectKey {
    fn of(project: &Project) -> ProjectKey {
        let mut packages = project.package_dirs();
        packages.sort();
        ProjectKey {
            problems: project.problems.iter().map(|problem| problem.key.to_string()).collect(),
            packages,
        }
    }
}

struct Server {
    connection: Connection,
    workspace: Workspace,
    workers: HashMap<PathBuf, RootWorker>,
    events: Events,
    fetches: Fetches,
    /// The roots being fetched.
    fetching: HashSet<PathBuf>,
    catalog: Catalog,
    language: String,
    hints: HintOptions,
    preview_tempo: u32,
    /// The diagnostics last published, by URI, for code actions.
    published: HashMap<String, Vec<DiagnosticReport>>,
    player: Option<Player>,
    /// Scores waiting for the player, with the root their SoundFonts are found from.
    queue: VecDeque<(PathBuf, Score)>,
    /// Whether the client wants the `typedMusic/playback*` notifications.
    playback_events: bool,
    /// The score playing, as the notifications name it, and when its position was last
    /// sent.
    playing: Option<(u64, Instant)>,
    playbacks: u64,
    /// What the run in progress printed.
    printed: Vec<String>,
    /// The progressions completion offers, by root, with the package directories they
    /// were read from: a fetch changes those.
    patterns: HashMap<PathBuf, (Vec<PathBuf>, Rc<PatternLibrary>)>,
}

pub fn serve(connection: Connection) -> Result<(), Error> {
    let (id, params) = connection.initialize_start()?;
    let params: InitializeParams = serde_json::from_value(params)?;
    let options = params.initialization_options.unwrap_or(Value::Null);
    let language = options
        .get("language")
        .and_then(Value::as_str)
        .map(str::to_string)
        .or_else(|| {
            ["LC_ALL", "LC_MESSAGES", "LANG"]
                .iter()
                .filter_map(|name| std::env::var(name).ok())
                .find(|value| !value.is_empty())
                .and_then(|locale| language_from_locale(&locale).map(str::to_string))
        })
        .unwrap_or_else(|| "en".to_string());
    let flag = |name: &str| {
        options
            .get("inlayHints")
            .and_then(|hints| hints.get(name))
            .and_then(Value::as_bool)
            .unwrap_or(true)
    };
    let hints = HintOptions {
        types: flag("types"),
        chord_degrees: flag("chordDegrees"),
    };
    let preview_tempo = options
        .get("previewTempo")
        .and_then(Value::as_u64)
        .filter(|tempo| (1..=1000).contains(tempo))
        .unwrap_or(120) as u32;
    let playback_events = options.get("playbackEvents").and_then(Value::as_bool).unwrap_or(false);

    let result = InitializeResult {
        capabilities: capabilities(),
        server_info: Some(ServerInfo {
            name: "typed-music".to_string(),
            version: Some(env!("CARGO_PKG_VERSION").to_string()),
        }),
    };
    connection.initialize_finish(id, serde_json::to_value(result)?)?;

    let mut server = Server {
        connection,
        workspace: Workspace::new(),
        workers: HashMap::new(),
        events: crossbeam_channel::unbounded(),
        fetches: crossbeam_channel::unbounded(),
        fetching: HashSet::new(),
        catalog: Catalog::for_language(&language),
        language,
        hints,
        preview_tempo,
        published: HashMap::new(),
        player: None,
        queue: VecDeque::new(),
        playback_events,
        playing: None,
        playbacks: 0,
        printed: Vec::new(),
        patterns: HashMap::new(),
    };
    server.run()
}

fn capabilities() -> ServerCapabilities {
    ServerCapabilities {
        position_encoding: Some(PositionEncodingKind::UTF16),
        text_document_sync: Some(TextDocumentSyncCapability::Options(TextDocumentSyncOptions {
            open_close: Some(true),
            change: Some(TextDocumentSyncKind::INCREMENTAL),
            save: Some(TextDocumentSyncSaveOptions::Supported(true)),
            ..TextDocumentSyncOptions::default()
        })),
        hover_provider: Some(HoverProviderCapability::Simple(true)),
        completion_provider: Some(CompletionOptions {
            trigger_characters: Some([".", "@", "^", "\"", "{"].iter().map(|c| c.to_string()).collect()),
            ..CompletionOptions::default()
        }),
        signature_help_provider: Some(SignatureHelpOptions {
            trigger_characters: Some(vec!["(".to_string(), ",".to_string()]),
            retrigger_characters: None,
            work_done_progress_options: WorkDoneProgressOptions::default(),
        }),
        definition_provider: Some(OneOf::Left(true)),
        declaration_provider: Some(DeclarationCapability::Simple(true)),
        type_definition_provider: Some(TypeDefinitionProviderCapability::Simple(true)),
        implementation_provider: Some(ImplementationProviderCapability::Simple(true)),
        references_provider: Some(OneOf::Left(true)),
        document_highlight_provider: Some(OneOf::Left(true)),
        document_symbol_provider: Some(OneOf::Left(true)),
        workspace_symbol_provider: Some(OneOf::Left(true)),
        code_action_provider: Some(CodeActionProviderCapability::Options(CodeActionOptions {
            code_action_kinds: Some(vec![CodeActionKind::QUICKFIX]),
            ..CodeActionOptions::default()
        })),
        code_lens_provider: Some(CodeLensOptions {
            resolve_provider: Some(false),
        }),
        document_formatting_provider: Some(OneOf::Left(true)),
        rename_provider: Some(OneOf::Right(RenameOptions {
            prepare_provider: Some(true),
            work_done_progress_options: WorkDoneProgressOptions::default(),
        })),
        execute_command_provider: Some(ExecuteCommandOptions {
            commands: vec![
                COMMAND_RUN.to_string(),
                COMMAND_PLAY.to_string(),
                COMMAND_STOP.to_string(),
                COMMAND_FETCH.to_string(),
            ],
            work_done_progress_options: WorkDoneProgressOptions::default(),
        }),
        semantic_tokens_provider: Some(SemanticTokensServerCapabilities::SemanticTokensOptions(SemanticTokensOptions {
            legend: SemanticTokensLegend {
                token_types: TOKEN_TYPES.iter().map(|name| SemanticTokenType::new(name)).collect(),
                token_modifiers: TOKEN_MODIFIERS.iter().map(|name| SemanticTokenModifier::new(name)).collect(),
            },
            full: Some(SemanticTokensFullOptions::Bool(true)),
            range: None,
            work_done_progress_options: WorkDoneProgressOptions::default(),
        })),
        inlay_hint_provider: Some(OneOf::Left(true)),
        ..ServerCapabilities::default()
    }
}

/// A request handler: the params in, the result or an error message out.
type Handler<R> = fn(
    &mut Server,
    <R as lsp_types::request::Request>::Params,
) -> Result<<R as lsp_types::request::Request>::Result, String>;

impl Server {
    fn run(&mut self) -> Result<(), Error> {
        loop {
            let receiver = self.connection.receiver.clone();
            let events = self.events.1.clone();
            let fetches = self.fetches.1.clone();
            select! {
                recv(receiver) -> message => match message {
                    Ok(Message::Request(request)) => {
                        if self.connection.handle_shutdown(&request)? {
                            self.stop_playing();
                            return Ok(());
                        }
                        self.request(request);
                    }
                    Ok(Message::Notification(notification)) => {
                        if notification.method == lsp_types::notification::Exit::METHOD {
                            return Ok(());
                        }
                        self.notification(notification);
                    }
                    Ok(Message::Response(_)) => {}
                    Err(_) => return Ok(()),
                },
                recv(events) -> event => if let Ok((root, event)) = event {
                    self.event(root, event);
                },
                recv(fetches) -> fetched => if let Ok((root, outcome)) = fetched {
                    self.fetched(root, outcome);
                },
                default(Duration::from_millis(if self.player.is_some() { 100 } else { 200 })) => {}
            }
            self.advance_player();
            self.report_position();
        }
    }

    fn say(&self, message: Text) -> String {
        self.catalog.render(&message)
    }

    fn send(&self, message: Message) {
        let _ = self.connection.sender.send(message);
    }

    fn notify<N: lsp_types::notification::Notification>(&self, params: N::Params) {
        self.send(Message::Notification(Notification::new(N::METHOD.to_string(), params)));
    }

    fn show(&self, typ: MessageType, message: String) {
        self.notify::<ShowMessage>(ShowMessageParams { typ, message });
    }

    // ---- dispatch --------------------------------------------------------------

    fn request(&mut self, request: Request) {
        let id = request.id.clone();
        let response = match request.method.as_str() {
            HoverRequest::METHOD => self.respond::<HoverRequest>(request, Server::hover),
            GotoDefinition::METHOD => self.respond::<GotoDefinition>(request, Server::definition),
            GotoDeclaration::METHOD => self.respond::<GotoDeclaration>(request, Server::definition),
            GotoTypeDefinition::METHOD => self.respond::<GotoTypeDefinition>(request, Server::type_definition),
            GotoImplementation::METHOD => self.respond::<GotoImplementation>(request, Server::implementation),
            References::METHOD => self.respond::<References>(request, Server::references),
            DocumentHighlightRequest::METHOD => self.respond::<DocumentHighlightRequest>(request, Server::highlight),
            DocumentSymbolRequest::METHOD => self.respond::<DocumentSymbolRequest>(request, Server::document_symbols),
            WorkspaceSymbolRequest::METHOD => self.respond::<WorkspaceSymbolRequest>(request, Server::workspace_symbols),
            Completion::METHOD => self.respond::<Completion>(request, Server::completion),
            SignatureHelpRequest::METHOD => self.respond::<SignatureHelpRequest>(request, Server::signature_help),
            CodeActionRequest::METHOD => self.respond::<CodeActionRequest>(request, Server::code_action),
            CodeLensRequest::METHOD => self.respond::<CodeLensRequest>(request, Server::code_lens),
            ExecuteCommand::METHOD => self.respond::<ExecuteCommand>(request, Server::execute_command),
            Formatting::METHOD => self.respond::<Formatting>(request, Server::formatting),
            PrepareRenameRequest::METHOD => self.respond::<PrepareRenameRequest>(request, Server::prepare_rename),
            Rename::METHOD => self.respond::<Rename>(request, Server::rename),
            SemanticTokensFullRequest::METHOD => self.respond::<SemanticTokensFullRequest>(request, Server::semantic_tokens),
            InlayHintRequest::METHOD => self.respond::<InlayHintRequest>(request, Server::inlay_hints),
            _ => Response::new_err(id, ErrorCode::MethodNotFound as i32, format!("unknown request {}", request.method)),
        };
        self.send(Message::Response(response));
    }

    fn respond<R: lsp_types::request::Request>(&mut self, request: Request, handler: Handler<R>) -> Response {
        let id: RequestId = request.id.clone();
        let params: R::Params = match serde_json::from_value(request.params) {
            Ok(params) => params,
            Err(error) => return Response::new_err(id, ErrorCode::InvalidParams as i32, error.to_string()),
        };
        match handler(self, params) {
            Ok(result) => Response::new_ok(id, result),
            Err(message) => Response::new_err(id, ErrorCode::RequestFailed as i32, message),
        }
    }

    fn notification(&mut self, notification: Notification) {
        match notification.method.as_str() {
            DidOpenTextDocument::METHOD => {
                if let Ok(params) = serde_json::from_value::<DidOpenTextDocumentParams>(notification.params) {
                    let document = params.text_document;
                    self.open(document.uri, document.text, document.version);
                }
            }
            DidChangeTextDocument::METHOD => {
                if let Ok(params) = serde_json::from_value::<DidChangeTextDocumentParams>(notification.params) {
                    self.change(params);
                }
            }
            DidCloseTextDocument::METHOD => {
                if let Ok(params) = serde_json::from_value::<DidCloseTextDocumentParams>(notification.params) {
                    self.close(params.text_document.uri);
                }
            }
            DidSaveTextDocument::METHOD => {
                if let Ok(params) = serde_json::from_value::<DidSaveTextDocumentParams>(notification.params)
                    && let Some(path) = uri_to_path(&params.text_document.uri)
                {
                    self.check_around(&path);
                }
            }
            _ => {}
        }
    }

    // ---- documents and checking --------------------------------------------------

    fn open(&mut self, uri: Uri, text: String, version: i32) {
        let Some(path) = uri_to_path(&uri) else { return };
        let mut document = Document::new(text, path.clone());
        document.version = version;
        self.workspace.documents.insert(uri.as_str().to_string(), document);
        if self.workspace.is_library_file(&path) {
            return;
        }
        self.ensure_worker(&self.workspace.root_of(&path));
        self.sync(&path);
        self.check_around(&path);
    }

    fn change(&mut self, params: DidChangeTextDocumentParams) {
        let key = params.text_document.uri.as_str().to_string();
        let Some(document) = self.workspace.documents.get_mut(&key) else { return };
        document.version = params.text_document.version;
        for change in params.content_changes {
            match change.range {
                None => document.set_text(change.text),
                Some(range) => {
                    let start = offset(document, range.start);
                    let end = offset(document, range.end).max(start);
                    let mut text = std::mem::take(&mut document.text);
                    text.replace_range(start..end, &change.text);
                    document.set_text(text);
                }
            }
        }
        let path = document.path.clone();
        if self.workspace.is_library_file(&path) {
            return;
        }
        self.sync(&path);
        self.check_around(&path);
    }

    fn close(&mut self, uri: Uri) {
        let Some(document) = self.workspace.documents.remove(uri.as_str()) else { return };
        for (root, worker) in self.workers.iter_mut() {
            if let Some(module) = self.workspace.module_of(root, &document.path) {
                worker.worker.send(WorkerCommand::CloseDocument { module });
                worker.sent_edits += 1;
            }
        }
        self.published.remove(uri.as_str());
        self.notify::<PublishDiagnostics>(PublishDiagnosticsParams {
            uri,
            diagnostics: Vec::new(),
            version: None,
        });
    }

    fn ensure_worker(&mut self, root: &Path) {
        let project = self.workspace.project(root);
        let key = ProjectKey::of(&project);
        match self.workers.get(root) {
            Some(worker) if worker.project == key => return,
            // the project changed: a worker with a new loader
            Some(_) => {
                if let Some(old) = self.workers.remove(root) {
                    old.worker.send(WorkerCommand::Cancel);
                }
            }
            None => {}
        }
        let mut session = Session::new(Box::new(project.loader()));
        session.language = self.language.clone();
        let sender = self.events.0.clone();
        let tag = root.to_path_buf();
        let worker = Worker::spawn(session, move |event| {
            let _ = sender.send((tag.clone(), event));
        });
        let mut state = RootWorker {
            worker,
            sent_edits: 0,
            project: key,
        };
        // the open documents under the new root
        for (module, document) in self.workspace.documents_under(root) {
            state.worker.send(WorkerCommand::SetDocument {
                module,
                text: document.text.clone(),
            });
            state.sent_edits += 1;
        }
        self.workers.insert(root.to_path_buf(), state);
    }

    /// Hands a document's text to every worker whose root it is under.
    fn sync(&mut self, path: &Path) {
        let Some(text) = path_to_uri(path)
            .and_then(|uri| self.workspace.documents.get(uri.as_str()))
            .map(|document| document.text.clone())
        else {
            return;
        };
        for (root, worker) in self.workers.iter_mut() {
            if let Some(module) = self.workspace.module_of(root, path) {
                worker.worker.send(WorkerCommand::SetDocument {
                    module,
                    text: text.clone(),
                });
                worker.sent_edits += 1;
            }
        }
    }

    /// Checks a document, and the other open documents of its root (they may import it).
    fn check_around(&mut self, path: &Path) {
        if self.workspace.is_library_file(path) {
            return;
        }
        let root = self.workspace.root_of(path);
        // a manifest edited, a lock written, packages fetched since
        self.ensure_worker(&root);
        let Some(module) = self.workspace.module_of(&root, path) else { return };
        let mut entries = vec![module.clone()];
        for document in self.workspace.documents.values() {
            if !self.workspace.is_library_file(&document.path)
                && self.workspace.root_of(&document.path) == root
                && let Some(other) = self.workspace.module_of(&root, &document.path)
                && other != module
            {
                entries.push(other);
            }
        }
        if let Some(worker) = self.workers.get(&root) {
            for entry in entries {
                worker.worker.send(WorkerCommand::Check { entry });
            }
        }
    }

    fn event(&mut self, root: PathBuf, event: Event) {
        match event {
            Event::Checked(report) => {
                let fresh = self.workers.get(&root).is_some_and(|worker| worker.sent_edits == report.edits);
                if fresh {
                    self.publish(&root, &report);
                }
            }
            Event::Ran(report) => {
                let fresh = self.workers.get(&root).is_some_and(|worker| worker.sent_edits == report.edits);
                if fresh {
                    self.publish(&root, &report);
                }
                let printed = std::mem::take(&mut self.printed);
                if !printed.is_empty() {
                    self.show(MessageType::INFO, printed.join("\n"));
                }
                if report.has_errors() && !report.ran {
                    self.show(
                        MessageType::ERROR,
                        format!(
                            "{} {}",
                            self.say(Text::key("evaluation.not_played_with_errors")),
                            self.say(Text::key("lsp.run_with_errors").arg("count", report.errors))
                        ),
                    );
                } else if report.has_errors() {
                    self.show(MessageType::ERROR, self.say(Text::key("lsp.run_with_errors").arg("count", report.errors)));
                } else if report.scores.is_empty() && report.ran {
                    self.show(MessageType::INFO, self.say(Text::key("cli.nothing_played")));
                }
            }
            Event::Printed(text) => {
                self.notify::<LogMessage>(LogMessageParams {
                    typ: MessageType::LOG,
                    message: text.clone(),
                });
                self.printed.push(text);
            }
            Event::Played(score) => {
                self.queue.push_back((root, score));
                self.advance_player();
            }
        }
    }

    /// Publishes the diagnostics a report has about its entry file.
    fn publish(&mut self, root: &Path, report: &Report) {
        let Some(path) = self.workspace.module_file(root, &report.entry) else { return };
        let Some(uri) = path_to_uri(&path) else { return };
        let Some(document) = self.workspace.documents.get(uri.as_str()) else { return };
        let own: Vec<DiagnosticReport> = report
            .diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.location.module == report.entry)
            .cloned()
            .collect();
        let mut diagnostics = self.project_diagnostics(root, document);
        diagnostics.extend(own.iter().map(|diagnostic| self.diagnostic(root, document, diagnostic)));
        self.published.insert(uri.as_str().to_string(), own);
        self.notify::<PublishDiagnostics>(PublishDiagnosticsParams {
            uri,
            diagnostics,
            version: None,
        });
    }

    fn diagnostic(&self, root: &Path, document: &Document, report: &DiagnosticReport) -> Diagnostic {
        let mut message = report.message.clone();
        for hint in &report.hints {
            message.push('\n');
            message.push_str(hint);
        }
        let related = report
            .labels
            .iter()
            .filter_map(|label| {
                Some(DiagnosticRelatedInformation {
                    location: self.report_location(root, &label.location)?,
                    message: label.message.clone(),
                })
            })
            .collect::<Vec<_>>();
        Diagnostic {
            range: range(document, report.location.start..report.location.end),
            severity: Some(match report.severity {
                SeverityReport::Error => DiagnosticSeverity::ERROR,
                SeverityReport::Warning => DiagnosticSeverity::WARNING,
            }),
            code: Some(NumberOrString::String(report.code.clone())),
            source: Some("typed-music".to_string()),
            message,
            related_information: (!related.is_empty()).then_some(related),
            ..Diagnostic::default()
        }
    }

    /// What is wrong with the project of a document, as diagnostics: on the imports of
    /// packages when fetching mends it, else at the top of the file.
    fn project_diagnostics(&self, root: &Path, document: &Document) -> Vec<Diagnostic> {
        let project = self.workspace.project(root);
        let mut diagnostics = Vec::new();
        for problem in &project.problems {
            let ranges: Vec<std::ops::Range<usize>> = if FETCH_PROBLEMS.contains(&problem.key.as_ref()) {
                package_imports(&document.text)
            } else {
                std::iter::once(0..0).collect()
            };
            for span in ranges {
                diagnostics.push(Diagnostic {
                    range: range(document, span),
                    severity: Some(DiagnosticSeverity::ERROR),
                    code: Some(NumberOrString::String(problem.key.to_string())),
                    source: Some("typed-music".to_string()),
                    message: self.say(problem.clone()),
                    ..Diagnostic::default()
                });
            }
        }
        diagnostics
    }

    /// A location from a report: in an open document, a file of the project, or std.
    fn report_location(&self, root: &Path, location: &typed_music_session::Location) -> Option<Location> {
        let path = self.workspace.module_file(root, &location.module)?;
        let uri = path_to_uri(&path)?;
        let text = self.workspace.text_of(&path)?;
        let index = LineIndex::new(&text);
        Some(Location {
            uri,
            range: span_range(&text, &index, location.start..location.end),
        })
    }

    // ---- running -------------------------------------------------------------------

    fn advance_player(&mut self) {
        if self.player.as_ref().is_some_and(|player| !player.is_finished()) {
            return;
        }
        self.player = None;
        self.end_playback();
        let Some((root, score)) = self.queue.pop_front() else { return };
        let renderer = Renderer::new(&score, RenderOptions::default(), &mut FileFonts::new(&root));
        match renderer {
            Ok(renderer) => match Player::start(renderer) {
                Ok(player) => {
                    let seconds = format!("{:.1}", player.duration_seconds());
                    self.show(MessageType::INFO, self.say(Text::key("cli.playing").arg("seconds", seconds)));
                    self.player = Some(player);
                    self.begin_playback(&root, &score);
                }
                Err(error) => {
                    self.queue.clear();
                    let message = format!("{}\n{}", self.say(error.message()), self.say(Text::key("cli.no_sound_device")));
                    self.show(MessageType::WARNING, message);
                }
            },
            Err(error) => {
                self.show(MessageType::ERROR, self.say(Text::key("cli.render_failed").arg("error", error)));
            }
        }
    }

    fn stop_playing(&mut self) {
        self.queue.clear();
        if let Some(player) = self.player.take() {
            player.stop();
        }
        self.end_playback();
    }

    /// Tells the client what the score that just started plays, and where it was written.
    fn begin_playback(&mut self, root: &Path, score: &Score) {
        if !self.playback_events {
            return;
        }
        self.playbacks += 1;
        let id = self.playbacks;
        let started = playback::timeline(id, score, |module| {
            let path = self.workspace.module_file(root, module)?;
            let uri = path_to_uri(&path)?;
            let version = self.workspace.documents.get(uri.as_str()).map(|document| document.version);
            Some(SourceText {
                uri: uri.as_str().to_string(),
                version,
                text: self.workspace.text_of(&path)?,
            })
        });
        self.send(Message::Notification(Notification::new(playback::STARTED.to_string(), started)));
        self.playing = Some((id, Instant::now()));
    }

    /// Where the score playing is, every tenth of a second.
    fn report_position(&mut self) {
        let (Some((id, sent)), Some(player)) = (self.playing, &self.player) else { return };
        if sent.elapsed() < Duration::from_millis(90) {
            return;
        }
        let seconds = player.position_seconds();
        self.send(Message::Notification(Notification::new(
            playback::POSITION.to_string(),
            playback::PositionParams { id, seconds },
        )));
        self.playing = Some((id, Instant::now()));
    }

    fn end_playback(&mut self) {
        if let Some((id, _)) = self.playing.take() {
            self.send(Message::Notification(Notification::new(
                playback::STOPPED.to_string(),
                playback::StoppedParams { id },
            )));
        }
    }

    fn execute_command(&mut self, params: ExecuteCommandParams) -> Result<Option<Value>, String> {
        let argument = |index: usize| params.arguments.get(index).and_then(Value::as_str).map(str::to_string);
        if params.command == COMMAND_STOP {
            self.stop_playing();
            for worker in self.workers.values() {
                worker.worker.send(WorkerCommand::Cancel);
            }
            self.show(MessageType::INFO, self.say(Text::key("lsp.stopped")));
            return Ok(None);
        }
        let uri = argument(0).ok_or("the command needs the document's URI")?;
        let path = uri.parse::<Uri>().ok().and_then(|uri| uri_to_path(&uri)).ok_or("not a file URI")?;
        let root = self.workspace.root_of(&path);
        if params.command == COMMAND_FETCH {
            self.fetch(root);
            return Ok(None);
        }
        let entry = self.workspace.module_of(&root, &path).ok_or("not a TypedMusic file")?;
        self.ensure_worker(&root);
        self.stop_playing();
        self.printed.clear();
        let command = match params.command.as_str() {
            COMMAND_RUN => WorkerCommand::Run { entry },
            COMMAND_PLAY => WorkerCommand::Preview {
                entry,
                name: argument(1).ok_or("`typed-music.play` needs the constant's name")?,
                tempo: params
                    .arguments
                    .get(2)
                    .and_then(Value::as_u64)
                    .map(|tempo| tempo as u32)
                    .unwrap_or(self.preview_tempo),
            },
            other => return Err(format!("unknown command {other}")),
        };
        if let Some(worker) = self.workers.get(&root) {
            worker.worker.send(command);
        }
        Ok(None)
    }

    /// Fetches the packages of the project at `root` on a thread of its own: it goes to
    /// the network, which the server does not wait on.
    fn fetch(&mut self, root: PathBuf) {
        if !root.join(typed_music_package::MANIFEST).is_file() {
            self.show(MessageType::WARNING, self.say(Text::key("package.no_manifest").arg("dir", root.display())));
            return;
        }
        if !self.fetching.insert(root.clone()) {
            return;
        }
        self.show(MessageType::INFO, self.say(Text::key("lsp.fetching")));
        let sender = self.fetches.0.clone();
        std::thread::spawn(move || {
            let outcome = match typed_music_package::cache_root() {
                Some(cache) => {
                    let mut git = typed_music_package::Git { cache: cache.clone() };
                    typed_music_package::commands::fetch(&root, &mut git, &cache)
                }
                None => Err(Text::key("package.no_cache")),
            };
            let _ = sender.send((root, outcome));
        });
    }

    fn fetched(&mut self, root: PathBuf, outcome: FetchResult) {
        self.fetching.remove(&root);
        match outcome {
            Ok(lines) => {
                let text: Vec<String> = lines.into_iter().map(|line| self.say(line)).collect();
                self.show(MessageType::INFO, text.join("\n"));
            }
            Err(problem) => self.show(MessageType::ERROR, self.say(problem)),
        }
        // check the open documents of the project with what was fetched
        let paths: Vec<PathBuf> = self
            .workspace
            .documents
            .values()
            .filter(|document| !self.workspace.is_library_file(&document.path))
            .filter(|document| self.workspace.root_of(&document.path) == root)
            .map(|document| document.path.clone())
            .collect();
        if let Some(path) = paths.first() {
            self.check_around(path);
        }
    }

    // ---- queries -------------------------------------------------------------------

    /// Analyses the program of a document and hands an IDE over it to `f`.
    fn with_ide<T>(
        &self,
        uri: &Uri,
        patched: Option<&str>,
        f: impl FnOnce(&Ide, &Built, &Document) -> T,
    ) -> Option<T> {
        self.with_ide_and(uri, patched, None, f)
    }

    /// [`Server::with_ide`], with the progressions to offer in chord bodies.
    fn with_ide_and<T>(
        &self,
        uri: &Uri,
        patched: Option<&str>,
        patterns: Option<&PatternLibrary>,
        f: impl FnOnce(&Ide, &Built, &Document) -> T,
    ) -> Option<T> {
        let document = self.workspace.documents.get(uri.as_str())?;
        let built = self.workspace.build(&document.path, patched)?;
        let analysis = analyze(&built.program);
        let mut ide = Ide::new(&analysis, &self.language);
        if let Some(patterns) = patterns {
            ide = ide.with_patterns(patterns);
        }
        Some(f(&ide, &built, document))
    }

    /// The progressions of std and of the packages a root depends on, read again when the
    /// packages change.
    fn pattern_library(&mut self, root: &Path) -> Rc<PatternLibrary> {
        let project = self.workspace.project(root);
        let mut dirs = project.package_dirs();
        dirs.sort();
        if let Some((read, library)) = self.patterns.get(root)
            && *read == dirs
        {
            return library.clone();
        }
        let mut loader = project.loader();
        let mut modules: Vec<(String, String)> = STD_MODULES
            .iter()
            .map(|(name, source)| {
                let source = loader.std_module(name).map(|(source, _)| source).unwrap_or_else(|| source.to_string());
                (name.to_string(), source)
            })
            .collect();
        for dir in &dirs {
            for path in tm_files(dir) {
                let Some(module) = project.module_of(&path) else { continue };
                if module.starts_with("std/") {
                    continue;
                }
                if let Ok(source) = std::fs::read_to_string(&path) {
                    modules.push((module, source));
                }
            }
        }
        let library = Rc::new(PatternLibrary::read(&modules, STD_MODULES));
        self.patterns.insert(root.to_path_buf(), (dirs, library.clone()));
        library
    }

    fn location(&self, built: &Built, file: FileId, span: std::ops::Range<usize>) -> Option<Location> {
        let uri = self.workspace.uri_of(built, file)?;
        let text = built.program.unit(file).ast.source();
        let index = LineIndex::new(text);
        Some(Location {
            uri,
            range: span_range(text, &index, span),
        })
    }

    fn hover(&mut self, params: HoverParams) -> Result<Option<Hover>, String> {
        let position = params.text_document_position_params;
        Ok(self
            .with_ide(&position.text_document.uri, None, |ide, built, document| {
                let hover = ide.hover(built.file, offset(document, position.position))?;
                Some(Hover {
                    contents: HoverContents::Markup(MarkupContent {
                        kind: MarkupKind::Markdown,
                        value: hover.markdown,
                    }),
                    range: Some(range(document, hover.span)),
                })
            })
            .flatten())
    }

    fn definition(&mut self, params: GotoDefinitionParams) -> Result<Option<GotoDefinitionResponse>, String> {
        let position = params.text_document_position_params;
        Ok(self
            .with_ide(&position.text_document.uri, None, |ide, built, document| {
                let target = ide.definition(built.file, offset(document, position.position))?;
                self.location(built, target.file, target.span).map(GotoDefinitionResponse::Scalar)
            })
            .flatten())
    }

    fn type_definition(&mut self, params: GotoDefinitionParams) -> Result<Option<GotoDefinitionResponse>, String> {
        let position = params.text_document_position_params;
        Ok(self
            .with_ide(&position.text_document.uri, None, |ide, built, document| {
                let target = ide.type_definition(built.file, offset(document, position.position))?;
                self.location(built, target.file, target.span).map(GotoDefinitionResponse::Scalar)
            })
            .flatten())
    }

    fn implementation(&mut self, params: GotoDefinitionParams) -> Result<Option<GotoDefinitionResponse>, String> {
        let position = params.text_document_position_params;
        Ok(self.with_ide(&position.text_document.uri, None, |ide, built, document| {
            let found = ide.implementations(built.file, offset(document, position.position));
            GotoDefinitionResponse::Array(
                found
                    .into_iter()
                    .filter_map(|target| self.location(built, target.file, target.span))
                    .collect(),
            )
        }))
    }

    /// Every place `target`'s declaration is referred to, in this program and in the
    /// programs of the other open documents of the same root.
    fn references_everywhere(&self, uri: &Uri, position: Position, include_declaration: bool) -> Vec<Location> {
        let mut found: Vec<Location> = Vec::new();
        let mut declaration: Option<(PathBuf, std::ops::Range<usize>, bool)> = None;
        self.with_ide(uri, None, |ide, built, document| {
            let at = offset(document, position);
            let Some(reference) = ide.index.at(built.file, at) else { return };
            let declared = ide.declaration(reference.target);
            if let Some(path) = self.workspace.path_of(built, declared.file) {
                declaration = Some((path, declared.span, matches!(reference.target, Target::Local(_))));
            }
            for range in ide.references(built.file, at, include_declaration) {
                found.extend(self.location(built, range.file, range.span));
            }
        });
        let Some((declared_path, span, is_local)) = declaration else { return found };
        if is_local {
            return found;
        }
        let this = uri_to_path(uri);
        let others: Vec<String> = self
            .workspace
            .documents
            .iter()
            .filter(|(_, document)| Some(&document.path) != this.as_ref() && !self.workspace.is_library_file(&document.path))
            .map(|(uri, _)| uri.clone())
            .collect();
        for other in others {
            let Ok(other) = other.parse::<Uri>() else { continue };
            self.with_ide(&other, None, |ide, built, _| {
                let Some(file) = built
                    .program
                    .files()
                    .find(|file| self.workspace.path_of(built, *file).as_ref() == Some(&declared_path))
                else {
                    return;
                };
                let Some(reference) = ide.index.at(file, span.start) else { return };
                for found_reference in ide.index.references(reference.target) {
                    if !include_declaration && found_reference.declaration {
                        continue;
                    }
                    found.extend(self.location(built, found_reference.file, found_reference.span.clone()));
                }
            });
        }
        let mut seen = HashSet::new();
        found.retain(|location| {
            seen.insert((
                location.uri.as_str().to_string(),
                location.range.start.line,
                location.range.start.character,
                location.range.end.character,
            ))
        });
        found
    }

    fn references(&mut self, params: ReferenceParams) -> Result<Option<Vec<Location>>, String> {
        let position = params.text_document_position;
        Ok(Some(self.references_everywhere(
            &position.text_document.uri,
            position.position,
            params.context.include_declaration,
        )))
    }

    fn highlight(&mut self, params: DocumentHighlightParams) -> Result<Option<Vec<DocumentHighlight>>, String> {
        let position = params.text_document_position_params;
        Ok(self.with_ide(&position.text_document.uri, None, |ide, built, document| {
            ide.highlights(built.file, offset(document, position.position))
                .into_iter()
                .map(|(span, kind)| DocumentHighlight {
                    range: range(document, span),
                    kind: Some(match kind {
                        HighlightKind::Read => DocumentHighlightKind::READ,
                        HighlightKind::Write => DocumentHighlightKind::WRITE,
                    }),
                })
                .collect()
        }))
    }

    fn rename_error(&self, error: RenameError) -> String {
        match error {
            RenameError::NothingHere => self.say(Text::key("lsp.nothing_to_rename")),
            RenameError::InStd => self.say(Text::key("lsp.rename_in_std")),
            RenameError::NotAnIdentifier(name) => self.say(Text::key("lsp.not_an_identifier").arg("name", name)),
        }
    }

    fn prepare_rename(&mut self, params: TextDocumentPositionParams) -> Result<Option<PrepareRenameResponse>, String> {
        let result = self.with_ide(&params.text_document.uri, None, |ide, built, document| {
            ide.prepare_rename(built.file, offset(document, params.position))
                .map(|span| PrepareRenameResponse::Range(range(document, span)))
        });
        match result {
            Some(Ok(response)) => Ok(Some(response)),
            Some(Err(error)) => Err(self.rename_error(error)),
            None => Ok(None),
        }
    }

    #[allow(clippy::mutable_key_type, reason = "`WorkspaceEdit::changes` is keyed by `Uri`; it is never mutated")]
    fn rename(&mut self, params: RenameParams) -> Result<Option<WorkspaceEdit>, String> {
        let position = params.text_document_position;
        let checked = self.with_ide(&position.text_document.uri, None, |ide, built, document| {
            let at = offset(document, position.position);
            ide.prepare_rename(built.file, at)?;
            if !typed_music_ide::is_identifier(&params.new_name) {
                return Err(RenameError::NotAnIdentifier(params.new_name.clone()));
            }
            Ok(())
        });
        match checked {
            Some(Err(error)) => return Err(self.rename_error(error)),
            None => return Ok(None),
            Some(Ok(())) => {}
        }
        let mut changes: HashMap<Uri, Vec<TextEdit>> = HashMap::new();
        for location in self.references_everywhere(&position.text_document.uri, position.position, true) {
            changes.entry(location.uri).or_default().push(TextEdit {
                range: location.range,
                new_text: params.new_name.clone(),
            });
        }
        Ok(Some(WorkspaceEdit {
            changes: Some(changes),
            ..WorkspaceEdit::default()
        }))
    }

    fn document_symbols(&mut self, params: DocumentSymbolParams) -> Result<Option<DocumentSymbolResponse>, String> {
        Ok(self.with_ide(&params.text_document.uri, None, |ide, built, document| {
            #[allow(deprecated)]
            fn convert(entry: typed_music_ide::Outline, document: &Document) -> DocumentSymbol {
                DocumentSymbol {
                    name: entry.name,
                    detail: (!entry.detail.is_empty()).then_some(entry.detail),
                    kind: outline_kind(entry.kind),
                    tags: None,
                    deprecated: None,
                    range: range(document, entry.span),
                    selection_range: range(document, entry.name_span),
                    children: (!entry.children.is_empty())
                        .then(|| entry.children.into_iter().map(|child| convert(child, document)).collect()),
                }
            }
            DocumentSymbolResponse::Nested(
                ide.outline(built.file)
                    .into_iter()
                    .map(|entry| convert(entry, document))
                    .collect(),
            )
        }))
    }

    fn workspace_symbols(&mut self, params: WorkspaceSymbolParams) -> Result<Option<WorkspaceSymbolResponse>, String> {
        let mut found: Vec<SymbolInformation> = Vec::new();
        let mut seen = HashSet::new();
        let uris: Vec<String> = self.workspace.documents.keys().cloned().collect();
        for uri in uris {
            let Ok(uri) = uri.parse::<Uri>() else { continue };
            self.with_ide(&uri, None, |ide, built, _| {
                for (file, entry) in ide.workspace_symbols(&params.query) {
                    let Some(location) = self.location(built, file, entry.name_span.clone()) else { continue };
                    if !seen.insert((location.uri.as_str().to_string(), location.range.start)) {
                        continue;
                    }
                    #[allow(deprecated)]
                    found.push(SymbolInformation {
                        name: entry.name,
                        kind: outline_kind(entry.kind),
                        tags: None,
                        deprecated: None,
                        location,
                        container_name: None,
                    });
                }
            });
        }
        Ok(Some(WorkspaceSymbolResponse::Flat(found)))
    }

    fn completion(&mut self, params: CompletionParams) -> Result<Option<CompletionResponse>, String> {
        let position = params.text_document_position;
        let uri = position.text_document.uri;
        let Some(document) = self.workspace.documents.get(uri.as_str()) else { return Ok(None) };
        let at = offset(document, position.position);
        let candidates = self.placeholder_candidates(uri.as_str(), at);
        let patched = completion_source(&document.text, at);
        let root = self.workspace.root_of(&document.path);
        let library = self.pattern_library(&root);
        let response = self.with_ide_and(&uri, patched.as_deref(), Some(&library), |ide, built, document| {
            let items = ide
                .completions(built.file, at)
                .into_iter()
                .enumerate()
                .map(|(rank, item)| CompletionItem {
                    label: item.label.clone(),
                    kind: Some(completion_kind(item.kind)),
                    detail: (!item.detail.is_empty()).then_some(item.detail),
                    documentation: (!item.documentation.is_empty()).then(|| {
                        Documentation::MarkupContent(MarkupContent {
                            kind: MarkupKind::Markdown,
                            value: item.documentation.clone(),
                        })
                    }),
                    sort_text: Some(format!("{rank:05}")),
                    filter_text: Some(item.label),
                    text_edit: Some(CompletionTextEdit::Edit(TextEdit {
                        range: range(document, item.replace),
                        new_text: item.insert,
                    })),
                    ..CompletionItem::default()
                })
                .collect();
            CompletionResponse::Array(items)
        });
        // at a `?`: what the theories ranked, best first, ahead of everything else
        Ok(match (response, candidates.is_empty()) {
            (response, true) => response,
            (Some(CompletionResponse::Array(rest)), false) => Some(CompletionResponse::Array(
                candidates.into_iter().chain(rest).collect(),
            )),
            (_, false) => Some(CompletionResponse::Array(candidates)),
        })
    }

    /// The candidates the last check found for the `?` at `at`, with their points as the
    /// detail and the reasons as the documentation.
    fn placeholder_candidates(&self, uri: &str, at: usize) -> Vec<CompletionItem> {
        let Some(document) = self.workspace.documents.get(uri) else { return Vec::new() };
        let Some(reports) = self.published.get(uri) else { return Vec::new() };
        let Some(report) = reports.iter().find(|report| {
            let span = report.location.start..report.location.end;
            matches!(report.code.as_str(), "evaluation.chord_placeholder" | "evaluation.note_placeholder")
                && span.start <= at
                && at <= span.end
                // the text may have moved since the check
                && document.text.get(span.clone()) == Some("?")
        }) else {
            return Vec::new();
        };
        let span = report.location.start..report.location.end;
        report
            .fixes
            .iter()
            .enumerate()
            .filter_map(|(rank, fix)| {
                let text = fix.edits.first()?.text.clone();
                let reasons: Vec<String> = fix
                    .reasons
                    .iter()
                    .map(|reason| format!("- **{}** {} _({})_", reason.points_text, reason.message, reason.theory))
                    .collect();
                Some(CompletionItem {
                    label: text.clone(),
                    kind: Some(CompletionItemKind::VALUE),
                    detail: fix.score.map(|_| fix.message.clone()),
                    documentation: (!reasons.is_empty()).then(|| {
                        Documentation::MarkupContent(MarkupContent {
                            kind: MarkupKind::Markdown,
                            value: reasons.join("\n"),
                        })
                    }),
                    sort_text: Some(format!("!{rank:05}")),
                    filter_text: Some(format!("?{text}")),
                    preselect: Some(rank == 0),
                    text_edit: Some(CompletionTextEdit::Edit(TextEdit {
                        range: range(document, span.clone()),
                        new_text: text,
                    })),
                    ..CompletionItem::default()
                })
            })
            .collect()
    }

    fn signature_help(&mut self, params: SignatureHelpParams) -> Result<Option<SignatureHelp>, String> {
        let position = params.text_document_position_params;
        Ok(self
            .with_ide(&position.text_document.uri, None, |ide, built, document| {
                let help = ide.signature_help(built.file, offset(document, position.position))?;
                let utf16 = |byte: usize| help.label[..byte].encode_utf16().count() as u32;
                let parameters = help
                    .parameters
                    .iter()
                    .map(|span| ParameterInformation {
                        label: ParameterLabel::LabelOffsets([utf16(span.start), utf16(span.end)]),
                        documentation: None,
                    })
                    .collect();
                Some(SignatureHelp {
                    signatures: vec![SignatureInformation {
                        label: help.label.clone(),
                        documentation: (!help.documentation.is_empty()).then(|| {
                            Documentation::MarkupContent(MarkupContent {
                                kind: MarkupKind::Markdown,
                                value: help.documentation.clone(),
                            })
                        }),
                        parameters: Some(parameters),
                        active_parameter: help.active.map(|active| active as u32),
                    }],
                    active_signature: Some(0),
                    active_parameter: help.active.map(|active| active as u32),
                })
            })
            .flatten())
    }

    #[allow(clippy::mutable_key_type, reason = "`WorkspaceEdit::changes` is keyed by `Uri`; it is never mutated")]
    fn code_action(&mut self, params: CodeActionParams) -> Result<Option<CodeActionResponse>, String> {
        let uri = params.text_document.uri;
        let Some(document) = self.workspace.documents.get(uri.as_str()) else { return Ok(None) };
        let root = self.workspace.root_of(&document.path);
        let mut actions = Vec::new();
        let fetch_mends = params.context.diagnostics.iter().find(|diagnostic| {
            matches!(&diagnostic.code, Some(NumberOrString::String(code)) if FETCH_PROBLEMS.contains(&code.as_str()))
        });
        if let Some(diagnostic) = fetch_mends {
            actions.push(CodeActionOrCommand::CodeAction(CodeAction {
                title: self.say(Text::key("lsp.fetch_packages")),
                kind: Some(CodeActionKind::QUICKFIX),
                diagnostics: Some(vec![diagnostic.clone()]),
                command: Some(lsp_types::Command {
                    title: self.say(Text::key("lsp.fetch_packages")),
                    command: COMMAND_FETCH.to_string(),
                    arguments: Some(vec![Value::from(uri.as_str())]),
                }),
                is_preferred: Some(true),
                ..CodeAction::default()
            }));
        }
        let Some(reports) = self.published.get(uri.as_str()) else { return Ok(Some(actions)) };
        let wanted = offset(document, params.range.start)..offset(document, params.range.end);
        for report in reports {
            let span = report.location.start..report.location.end;
            if span.end < wanted.start || wanted.end < span.start {
                continue;
            }
            let diagnostic = self.diagnostic(&root, document, report);
            for (rank, fix) in report.fixes.iter().enumerate() {
                let mut changes: HashMap<Uri, Vec<TextEdit>> = HashMap::new();
                for edit in &fix.edits {
                    let Some(location) = self.report_location(&root, &edit.location) else { continue };
                    changes.entry(location.uri).or_default().push(TextEdit {
                        range: location.range,
                        new_text: edit.text.clone(),
                    });
                }
                actions.push(CodeActionOrCommand::CodeAction(CodeAction {
                    title: fix.message.clone(),
                    kind: Some(CodeActionKind::QUICKFIX),
                    diagnostics: Some(vec![diagnostic.clone()]),
                    edit: Some(WorkspaceEdit {
                        changes: Some(changes),
                        ..WorkspaceEdit::default()
                    }),
                    is_preferred: Some(rank == 0),
                    ..CodeAction::default()
                }));
            }
        }
        Ok(Some(actions))
    }

    fn code_lens(&mut self, params: CodeLensParams) -> Result<Option<Vec<CodeLens>>, String> {
        let uri = params.text_document.uri;
        if uri_to_path(&uri).is_some_and(|path| self.workspace.is_library_file(&path)) {
            return Ok(Some(Vec::new()));
        }
        Ok(self.with_ide(&uri, None, |ide, built, document| {
            ide.lenses(built.file)
                .into_iter()
                .map(|lens| {
                    let start = document.index.position(&document.text, lens.span.start);
                    let line = Range {
                        start: Position::new(start.line, 0),
                        end: Position::new(start.line, 0),
                    };
                    let (command, arguments) = match lens.kind {
                        LensKind::Run => (COMMAND_RUN, vec![Value::from(uri.as_str())]),
                        LensKind::Stop => (COMMAND_STOP, Vec::new()),
                        LensKind::Play(name) => (COMMAND_PLAY, vec![Value::from(uri.as_str()), Value::from(name)]),
                    };
                    CodeLens {
                        range: line,
                        command: Some(lsp_types::Command {
                            title: lens.title,
                            command: command.to_string(),
                            arguments: Some(arguments),
                        }),
                        data: None,
                    }
                })
                .collect()
        }))
    }

    fn formatting(&mut self, params: DocumentFormattingParams) -> Result<Option<Vec<TextEdit>>, String> {
        let Some(document) = self.workspace.documents.get(params.text_document.uri.as_str()) else {
            return Ok(None);
        };
        match typed_music_format::format(&document.text) {
            Ok(formatted) => Ok(Some(minimal_edit(document, &formatted).into_iter().collect())),
            Err(typed_music_format::FormatError::Syntax(_)) => Ok(None),
            Err(error) => Err(self.say(Text::key("lsp.cannot_format").arg("error", error))),
        }
    }

    fn semantic_tokens(&mut self, params: SemanticTokensParams) -> Result<Option<SemanticTokensResult>, String> {
        Ok(self.with_ide(&params.text_document.uri, None, |ide, built, document| {
            let mut data = Vec::new();
            let (mut last_line, mut last_start) = (0u32, 0u32);
            for token in ide.semantic_tokens(built.file) {
                // one LSP token per line of a token
                let mut start = token.span.start;
                while start < token.span.end {
                    let line_end = document.text[start..token.span.end]
                        .find('\n')
                        .map(|at| start + at)
                        .unwrap_or(token.span.end);
                    let part = document.text[start..line_end].trim_end_matches('\r');
                    let position = document.index.position(&document.text, start);
                    let length = part.encode_utf16().count() as u32;
                    if length > 0 {
                        let delta_line = position.line - last_line;
                        let delta_start = if delta_line == 0 { position.column - last_start } else { position.column };
                        data.push(SemanticToken {
                            delta_line,
                            delta_start,
                            length,
                            token_type: token.ty as u32,
                            token_modifiers_bitset: token.modifiers,
                        });
                        last_line = position.line;
                        last_start = position.column;
                    }
                    start = line_end + 1;
                }
            }
            SemanticTokensResult::Tokens(SemanticTokens { result_id: None, data })
        }))
    }

    fn inlay_hints(&mut self, params: InlayHintParams) -> Result<Option<Vec<InlayHint>>, String> {
        let options = self.hints;
        Ok(self.with_ide(&params.text_document.uri, None, |ide, built, document| {
            let span = offset(document, params.range.start)..offset(document, params.range.end);
            ide.inlay_hints(built.file, span, options)
                .into_iter()
                .map(|hint| InlayHint {
                    position: position(document, hint.offset),
                    label: InlayHintLabel::String(hint.label),
                    kind: match hint.kind {
                        HintKind::Type => Some(InlayHintKind::TYPE),
                        HintKind::Music => None,
                    },
                    text_edits: None,
                    tooltip: None,
                    padding_left: Some(hint.kind == HintKind::Music),
                    padding_right: None,
                    data: None,
                })
                .collect()
        }))
    }
}

// ---- conversions --------------------------------------------------------------------

/// The spans of the package paths (`"@jazz/ii-v"`) in the import lines of a text.
/// The `.tm` files under a directory, at any depth.
fn tm_files(dir: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir) else { return found };
    for entry in entries.flatten() {
        let path = entry.path();
        match entry.file_type() {
            Ok(kind) if kind.is_dir() => found.extend(tm_files(&path)),
            Ok(kind) if kind.is_file() && path.extension().is_some_and(|extension| extension == "tm") => found.push(path),
            _ => {}
        }
    }
    found.sort();
    found
}

fn package_imports(text: &str) -> Vec<std::ops::Range<usize>> {
    let mut spans = Vec::new();
    let mut line_start = 0;
    for line in text.split_inclusive('\n') {
        if line.trim_start().starts_with("import")
            && let Some(start) = line.find("\"@")
        {
            let end = line[start + 1..].find('"').map_or(line.trim_end().len(), |end| start + end + 2);
            spans.push(line_start + start..line_start + end);
        }
        line_start += line.len();
    }
    spans
}

fn offset(document: &Document, position: Position) -> usize {
    document.index.offset(
        &document.text,
        LineColumn {
            line: position.line,
            column: position.character,
        },
    )
}

fn position(document: &Document, offset: usize) -> Position {
    let at = document.index.position(&document.text, offset);
    Position::new(at.line, at.column)
}

fn range(document: &Document, span: std::ops::Range<usize>) -> Range {
    span_range(&document.text, &document.index, span)
}

fn span_range(text: &str, index: &LineIndex, span: std::ops::Range<usize>) -> Range {
    let start = index.position(text, span.start);
    let end = index.position(text, span.end);
    Range {
        start: Position::new(start.line, start.column),
        end: Position::new(end.line, end.column),
    }
}

/// One edit from `document` to `formatted`: the lines between their common start and end.
fn minimal_edit(document: &Document, formatted: &str) -> Option<TextEdit> {
    let old = &document.text;
    if old == formatted {
        return None;
    }
    let old_lines: Vec<&str> = old.split_inclusive('\n').collect();
    let new_lines: Vec<&str> = formatted.split_inclusive('\n').collect();
    let prefix = old_lines.iter().zip(&new_lines).take_while(|(a, b)| a == b).count();
    let suffix = old_lines[prefix..]
        .iter()
        .rev()
        .zip(new_lines[prefix..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let start: usize = old_lines[..prefix].iter().map(|line| line.len()).sum();
    let end: usize = old.len() - old_lines[old_lines.len() - suffix..].iter().map(|line| line.len()).sum::<usize>();
    let new_text: String = new_lines[prefix..new_lines.len() - suffix].concat();
    Some(TextEdit {
        range: range(document, start..end),
        new_text,
    })
}

fn outline_kind(kind: OutlineKind) -> SymbolKind {
    match kind {
        OutlineKind::Function => SymbolKind::FUNCTION,
        OutlineKind::Method => SymbolKind::METHOD,
        OutlineKind::Type => SymbolKind::STRUCT,
        OutlineKind::Interface => SymbolKind::INTERFACE,
        OutlineKind::Enum => SymbolKind::ENUM,
        OutlineKind::Variant => SymbolKind::ENUM_MEMBER,
        OutlineKind::Field => SymbolKind::FIELD,
        OutlineKind::Constant => SymbolKind::CONSTANT,
        OutlineKind::Progression | OutlineKind::Phrase => SymbolKind::EVENT,
        OutlineKind::Import => SymbolKind::MODULE,
    }
}

fn completion_kind(kind: CompletionKind) -> CompletionItemKind {
    match kind {
        CompletionKind::Function => CompletionItemKind::FUNCTION,
        CompletionKind::Method => CompletionItemKind::METHOD,
        CompletionKind::Field => CompletionItemKind::FIELD,
        CompletionKind::Variable => CompletionItemKind::VARIABLE,
        CompletionKind::Constant => CompletionItemKind::CONSTANT,
        CompletionKind::Type => CompletionItemKind::STRUCT,
        CompletionKind::Interface => CompletionItemKind::INTERFACE,
        CompletionKind::Enum => CompletionItemKind::ENUM,
        CompletionKind::EnumMember => CompletionItemKind::ENUM_MEMBER,
        CompletionKind::TypeParameter => CompletionItemKind::TYPE_PARAMETER,
        CompletionKind::Keyword => CompletionItemKind::KEYWORD,
        CompletionKind::Module => CompletionItemKind::MODULE,
        CompletionKind::Music => CompletionItemKind::VALUE,
        CompletionKind::Progression => CompletionItemKind::SNIPPET,
    }
}
