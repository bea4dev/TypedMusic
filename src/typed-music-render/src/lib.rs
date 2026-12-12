//! Making sound from a [`Score`](typed_music_eval::Score): MIDI files, WAV files, and
//! live playback.
//!
//! - [`midi::to_midi`]: a standard MIDI file.
//! - [`synth::Renderer`]: samples, a piece at a time -- sine tracks synthesized here,
//!   SoundFont tracks through `rustysynth`; [`wav::to_wav`] writes them to a file.
//! - [`player::Player`]: live, on a thread of its own, through the system's sound
//!   ([`audio`]). Not on the web, where the page plays the samples itself.
//!
//! Only [`synth::FileFonts`], the player and the outputs touch the system; the rest runs
//! anywhere, the browser included.

#[cfg(not(target_family = "wasm"))]
pub mod audio;
pub mod midi;
#[cfg(not(target_family = "wasm"))]
pub mod player;
pub mod synth;
pub mod wav;

pub use midi::to_midi;
pub use synth::{FontSource, MemoryFonts, RenderError, RenderOptions, Renderer, render};
#[cfg(not(target_family = "wasm"))]
pub use synth::FileFonts;
pub use wav::to_wav;
