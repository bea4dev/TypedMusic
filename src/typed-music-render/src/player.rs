//! Playing a score live, on a thread of its own.
//!
//! The player renders ahead of the sound card a little at a time, so starting is
//! immediate and stopping takes effect within the device's latency. Its position is what
//! is being heard, not what was rendered.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread::JoinHandle;

use crate::synth::Renderer;
use crate::wav::to_i16;

/// Frames rendered per write.
const CHUNK: usize = 1024;

/// Why nothing can be played.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlayError {
    /// `TYPED_MUSIC_AUDIO_DEVICE` is `none`.
    Disabled,
    /// The system's sound library is not there: ALSA's `libasound.so.2`, on Linux.
    NoLibrary,
    /// The device would not open.
    CannotOpen { device: String, reason: String },
}

impl PlayError {
    /// What to tell the person, in a catalog's words.
    pub fn message(&self) -> typed_music_diagnostics::Message {
        use typed_music_diagnostics::Message;
        match self {
            PlayError::Disabled => Message::key("cli.sound_disabled"),
            PlayError::NoLibrary => Message::key("cli.no_sound_library"),
            PlayError::CannotOpen { device, reason } => Message::key("cli.cannot_open_device")
                .arg("device", device)
                .arg("reason", reason),
        }
    }
}

impl std::fmt::Display for PlayError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PlayError::Disabled => f.write_str("sound is off (TYPED_MUSIC_AUDIO_DEVICE=none)"),
            PlayError::NoLibrary => f.write_str("ALSA's libasound.so.2 was not found"),
            PlayError::CannotOpen { device, reason } => write!(f, "cannot open the sound device `{device}`: {reason}"),
        }
    }
}

impl std::error::Error for PlayError {}

struct Shared {
    stop: AtomicBool,
    /// Frames heard so far.
    heard: AtomicU64,
    finished: AtomicBool,
}

pub struct Player {
    shared: Arc<Shared>,
    rate: u32,
    total: u64,
    thread: Option<JoinHandle<()>>,
}

impl Player {
    /// Starts playing at once.
    pub fn start(mut renderer: Renderer) -> Result<Player, PlayError> {
        let rate = renderer.sample_rate();
        let mut output = crate::audio::open(rate)?;
        let shared = Arc::new(Shared {
            stop: AtomicBool::new(false),
            heard: AtomicU64::new(renderer.position()),
            finished: AtomicBool::new(false),
        });
        let total = renderer.total_frames();
        let thread = {
            let shared = shared.clone();
            std::thread::Builder::new()
                .name("typed-music-player".to_string())
                .spawn(move || {
                    let mut samples = vec![0.0f32; CHUNK * 2];
                    let mut pcm = vec![0i16; CHUNK * 2];
                    while !shared.stop.load(Ordering::Relaxed) && !renderer.is_finished() {
                        let frames = renderer.render(&mut samples);
                        for (out, sample) in pcm.iter_mut().zip(&samples[..frames * 2]) {
                            *out = to_i16(*sample);
                        }
                        if !output.write(&pcm[..frames * 2]) {
                            break;
                        }
                        let pending = (output.delay() * rate as f64) as u64;
                        shared
                            .heard
                            .store(renderer.position().saturating_sub(pending), Ordering::Relaxed);
                    }
                    if shared.stop.load(Ordering::Relaxed) {
                        output.flush();
                    } else {
                        // Let what was written be heard. The delay is not to be trusted to
                        // reach zero: PipeWire, once nothing more comes, reports its own
                        // latency for ever. So wait as long as it said at the end, no longer.
                        let deadline = std::time::Instant::now()
                            + std::time::Duration::from_secs_f64(output.delay())
                            + std::time::Duration::from_millis(50);
                        while output.delay() > 0.0
                            && std::time::Instant::now() < deadline
                            && !shared.stop.load(Ordering::Relaxed)
                        {
                            std::thread::sleep(std::time::Duration::from_millis(10));
                            let pending = (output.delay() * rate as f64) as u64;
                            shared
                                .heard
                                .store(renderer.position().saturating_sub(pending), Ordering::Relaxed);
                        }
                    }
                    shared.heard.store(renderer.position(), Ordering::Relaxed);
                    shared.finished.store(true, Ordering::Relaxed);
                })
                .expect("a thread for the player")
        };
        Ok(Player {
            shared,
            rate,
            total,
            thread: Some(thread),
        })
    }

    /// Seconds heard so far.
    pub fn position_seconds(&self) -> f64 {
        self.shared.heard.load(Ordering::Relaxed) as f64 / self.rate as f64
    }

    pub fn duration_seconds(&self) -> f64 {
        self.total as f64 / self.rate as f64
    }

    pub fn is_finished(&self) -> bool {
        self.shared.finished.load(Ordering::Relaxed)
    }

    /// Stops soon; [`Player::wait`] returns once it has.
    pub fn stop(&self) {
        self.shared.stop.store(true, Ordering::Relaxed);
    }

    /// Waits until the end, or until stopped.
    pub fn wait(mut self) {
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.stop();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
