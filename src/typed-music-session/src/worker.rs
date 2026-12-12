//! A session on a thread of its own, driven by messages.
//!
//! A UI keeps its own thread free: it sends [`Command`]s and gets [`Event`]s back through
//! a callback (which can forward them to the UI thread, AntiWebUI's `ui_channel` say) or
//! a channel. Edits win over checks in progress: a new text or a new check request
//! cancels the check that is running, and a burst of edits is checked once. A run is
//! never cancelled by an edit, only by [`Command::Cancel`].

use std::cell::RefCell;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;

use typed_music_eval::{CancelToken, Host, Score};

use crate::report::Report;
use crate::session::Session;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    SetDocument { module: String, text: String },
    CloseDocument { module: String },
    /// Check a module, in the background.
    Check { entry: String },
    /// Run a module's `main`.
    Run { entry: String },
    /// Stop whatever is running.
    Cancel,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    Checked(Report),
    /// The run ended; its report has everything it played and printed.
    Ran(Report),
    /// A run printed something, as it happened.
    Printed(String),
    /// A run played something, as it happened.
    Played(Score),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Check,
    Run,
}

enum Message {
    Command(Command),
    Shutdown,
}

pub struct Worker {
    commands: Sender<Message>,
    running: Arc<Mutex<Option<(Kind, CancelToken)>>>,
    thread: Option<JoinHandle<()>>,
}

impl Worker {
    /// Starts the session's thread; every event goes to `on_event`, on that thread.
    pub fn spawn(session: Session, on_event: impl FnMut(Event) + Send + 'static) -> Worker {
        let (commands, receiver) = channel();
        let running: Arc<Mutex<Option<(Kind, CancelToken)>>> = Arc::new(Mutex::new(None));
        let thread = {
            let running = running.clone();
            std::thread::Builder::new()
                .name("typed-music-session".to_string())
                .stack_size(typed_music_eval::STACK_SIZE)
                .spawn(move || serve(session, receiver, running, on_event))
                .expect("a thread for the session")
        };
        Worker {
            commands,
            running,
            thread: Some(thread),
        }
    }

    /// Starts the session's thread; the events come out of the receiver.
    pub fn with_channel(session: Session) -> (Worker, Receiver<Event>) {
        let (sender, receiver) = channel();
        let worker = Worker::spawn(session, move |event| {
            let _ = sender.send(event);
        });
        (worker, receiver)
    }

    pub fn send(&self, command: Command) {
        {
            let running = self.running.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some((kind, cancel)) = &*running {
                let stale = match &command {
                    Command::Cancel => true,
                    Command::SetDocument { .. } | Command::CloseDocument { .. } | Command::Check { .. } => {
                        *kind == Kind::Check
                    }
                    Command::Run { .. } => false,
                };
                if stale {
                    cancel.cancel();
                }
            }
        }
        let _ = self.commands.send(Message::Command(command));
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        if let Some((_, cancel)) = &*self.running.lock().unwrap_or_else(PoisonError::into_inner) {
            cancel.cancel();
        }
        let _ = self.commands.send(Message::Shutdown);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Forwards a run's output as events.
struct Forward<'e, F: FnMut(Event)> {
    on_event: &'e RefCell<F>,
}

impl<F: FnMut(Event)> Host for Forward<'_, F> {
    fn play(&mut self, score: Score) {
        (self.on_event.borrow_mut())(Event::Played(score));
    }

    fn print(&mut self, text: &str) {
        (self.on_event.borrow_mut())(Event::Printed(text.to_string()));
    }
}

fn serve(
    mut session: Session,
    receiver: Receiver<Message>,
    running: Arc<Mutex<Option<(Kind, CancelToken)>>>,
    on_event: impl FnMut(Event),
) {
    let on_event = RefCell::new(on_event);
    let start = |kind: Kind| {
        let cancel = CancelToken::new();
        *running.lock().unwrap_or_else(PoisonError::into_inner) = Some((kind, cancel.clone()));
        cancel
    };
    let finish = || *running.lock().unwrap_or_else(PoisonError::into_inner) = None;

    while let Ok(first) = receiver.recv() {
        // take everything already waiting, so a burst of edits is checked once
        let mut batch = vec![first];
        while let Ok(more) = receiver.try_recv() {
            batch.push(more);
        }
        let mut check: Option<String> = None;
        for message in batch {
            let command = match message {
                Message::Shutdown => return,
                Message::Command(command) => command,
            };
            match command {
                Command::SetDocument { module, text } => session.set_document(&module, text),
                Command::CloseDocument { module } => session.close_document(&module),
                Command::Check { entry } => check = Some(entry),
                Command::Cancel => check = None,
                Command::Run { entry } => {
                    // a run checks too: a check asked for before it is answered by it
                    if check.as_deref() == Some(entry.as_str()) {
                        check = None;
                    }
                    let cancel = start(Kind::Run);
                    let mut host = Forward { on_event: &on_event };
                    let report = session.run(&entry, &mut host, Some(cancel));
                    finish();
                    (on_event.borrow_mut())(Event::Ran(report));
                }
            }
        }
        if let Some(entry) = check {
            let cancel = start(Kind::Check);
            let report = session.check(&entry, Some(cancel));
            finish();
            // a cancelled check was overtaken by a newer request; say nothing
            if !report.cancelled {
                (on_event.borrow_mut())(Event::Checked(report));
            }
        }
    }
}
