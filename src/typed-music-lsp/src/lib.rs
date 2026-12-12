//! The TypedMusic language server.
//!
//! It speaks LSP over standard input and output (`typed-music lsp`) and offers:
//!
//! - diagnostics as you type: syntax, types, constants and theory checks, with the `?`
//!   candidates and other fixes as quick fixes;
//! - hover (signatures, doc comments, and for music the chord tones, the roman numeral
//!   in the key, how a note sits on the chord under it), go to definition / type
//!   definition / implementation, references, highlights, rename;
//! - completion, signature help, an outline, workspace symbols;
//! - semantic highlighting, inlay hints (inferred types, chord degrees);
//! - formatting (`typed-music-format`);
//! - running: code lenses "Run" over `main` and "Play" over each `chords` and `phrase`
//!   constant, and the commands `typed-music.run`, `typed-music.play`, `typed-music.stop`.
//!   What is played comes out of the speakers.
//!
//! Checking happens on a [`typed_music_session::Worker`] per root directory, so the
//! server keeps answering while a theory runs; queries are answered from a fresh
//! analysis, which takes a few milliseconds.
//!
//! Initialization options (all optional):
//!
//! ```json
//! {
//!   "language": "ja",
//!   "inlayHints": { "types": true, "chordDegrees": true },
//!   "previewTempo": 120,
//!   "playbackEvents": true
//! }
//! ```
//!
//! With `playbackEvents`, the server tells the client what is sounding while it plays
//! (see [`playback`]), so the editor can light up the notes and chords as they sound.

pub mod playback;
mod server;
mod workspace;

use std::process::ExitCode;

pub use server::{COMMAND_FETCH, COMMAND_PLAY, COMMAND_RUN, COMMAND_STOP};

/// Serves on standard input and output until the client says `exit`.
pub fn serve_stdio() -> ExitCode {
    let thread = std::thread::Builder::new()
        .name("typed-music-lsp".to_string())
        .stack_size(typed_music_eval::STACK_SIZE)
        .spawn(|| {
            let (connection, io) = lsp_server::Connection::stdio();
            let result = server::serve(connection);
            let joined = io.join();
            match (result, joined) {
                (Ok(()), Ok(())) => ExitCode::SUCCESS,
                (Err(error), _) => {
                    eprintln!("typed-music lsp: {error}");
                    ExitCode::FAILURE
                }
                (_, Err(error)) => {
                    eprintln!("typed-music lsp: {error}");
                    ExitCode::FAILURE
                }
            }
        });
    match thread.map(|thread| thread.join()) {
        Ok(Ok(code)) => code,
        _ => ExitCode::FAILURE,
    }
}

/// Serves over any connection (tests use an in-memory one). Needs a deep stack: see
/// [`typed_music_eval::STACK_SIZE`].
pub fn serve(connection: lsp_server::Connection) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    server::serve(connection)
}
