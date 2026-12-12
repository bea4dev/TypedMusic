//! Playing a score live, on a thread of its own.
//!
//! The player renders ahead of the sound card a little at a time, so starting is
//! immediate and stopping takes effect within the device's latency. Its position is what
//! is being heard, not what was rendered.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread::JoinHandle;

use crate::audio::Output;
use crate::synth::Renderer;
use crate::wav::to_i16;

/// Frames rendered per write.
const CHUNK: usize = 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlayError {
    /// There is no sound device (or `TYPED_MUSIC_AUDIO_DEVICE` is `none`).
    NoDevice,
}

impl std::fmt::Display for PlayError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("no sound device to play on")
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
        let mut output = Output::open(rate).ok_or(PlayError::NoDevice)?;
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
                        // let what was written be heard
                        while output.delay() > 0.0 && !shared.stop.load(Ordering::Relaxed) {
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
