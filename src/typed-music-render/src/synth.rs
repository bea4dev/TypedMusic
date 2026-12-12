//! Turning a score into samples.
//!
//! A [`Renderer`] makes the sound of a score a piece at a time, so the same code writes a
//! WAV file and feeds a sound card: ask it for the next frames, as many as fit. It can
//! start again anywhere ([`Renderer::seek`]), which is what a player's position bar needs.
//!
//! Sine tracks are synthesized here; SoundFont tracks go through `rustysynth`. Where the
//! SoundFonts come from is up to a [`FontSource`]: from files ([`FileFonts`]), or from
//! memory where there are no files.

use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;

use rustysynth::{SoundFont, Synthesizer, SynthesizerSettings};
use typed_music_eval::{InstrumentSpec, Score};

/// Finds the SoundFont a track names.
pub trait FontSource {
    fn load(&mut self, path: &str) -> Result<Arc<SoundFont>, String>;
}

/// SoundFonts from files, relative to a directory (usually the entry module's), each
/// read once.
#[cfg(not(target_family = "wasm"))]
pub struct FileFonts {
    pub base: std::path::PathBuf,
    cache: HashMap<String, Arc<SoundFont>>,
}

#[cfg(not(target_family = "wasm"))]
impl FileFonts {
    pub fn new(base: impl Into<std::path::PathBuf>) -> Self {
        FileFonts {
            base: base.into(),
            cache: HashMap::new(),
        }
    }
}

#[cfg(not(target_family = "wasm"))]
impl FontSource for FileFonts {
    fn load(&mut self, path: &str) -> Result<Arc<SoundFont>, String> {
        if let Some(font) = self.cache.get(path) {
            return Ok(font.clone());
        }
        let full = self.base.join(path);
        let file = std::fs::File::open(&full).map_err(|error| format!("{}: {error}", full.display()))?;
        let mut reader = std::io::BufReader::new(file);
        let font = SoundFont::new(&mut reader).map_err(|error| format!("{}: {error:?}", full.display()))?;
        let font = Arc::new(font);
        self.cache.insert(path.to_string(), font.clone());
        Ok(font)
    }
}

/// SoundFonts given in advance, by path.
#[derive(Default)]
pub struct MemoryFonts {
    pub fonts: HashMap<String, Arc<SoundFont>>,
}

impl FontSource for MemoryFonts {
    fn load(&mut self, path: &str) -> Result<Arc<SoundFont>, String> {
        self.fonts
            .get(path)
            .cloned()
            .ok_or_else(|| format!("{path}: not loaded"))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RenderError {
    /// A SoundFont could not be had.
    SoundFont { path: String, message: String },
}

impl fmt::Display for RenderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RenderError::SoundFont { message, .. } => write!(f, "cannot use the SoundFont {message}"),
        }
    }
}

impl std::error::Error for RenderError {}

#[derive(Debug, Clone, Copy)]
pub struct RenderOptions {
    pub sample_rate: u32,
    /// Sound after the last note ends, for it to die away.
    pub tail_seconds: f64,
}

impl Default for RenderOptions {
    fn default() -> Self {
        RenderOptions {
            sample_rate: 48_000,
            tail_seconds: 1.0,
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct Event {
    frame: u64,
    track: usize,
    key: u8,
    velocity: u8,
    on: bool,
}

struct SineVoice {
    key: u8,
    phase: f64,
    step: f64,
    amplitude: f32,
    /// Frames since it started.
    age: u64,
    /// The level when it was released, and frames since.
    released: Option<(f32, u64)>,
}

enum Voice {
    Sine(Vec<SineVoice>),
    Font(Box<Synthesizer>),
}

struct TrackVoice {
    voice: Voice,
    volume: f32,
}

/// The sound of a score, a piece at a time.
pub struct Renderer {
    rate: u32,
    events: Vec<Event>,
    next: usize,
    frame: u64,
    end: u64,
    tracks: Vec<TrackVoice>,
    left: Vec<f32>,
    right: Vec<f32>,
}

const ATTACK_SECONDS: f64 = 0.005;
const RELEASE_SECONDS: f64 = 0.08;
/// Room for a few notes at once before anything clips.
const SINE_LEVEL: f32 = 0.2;

impl Renderer {
    pub fn new(score: &Score, options: RenderOptions, fonts: &mut dyn FontSource) -> Result<Self, RenderError> {
        let rate = options.sample_rate.max(1);
        let to_frame = |seconds: f64| (seconds * rate as f64).round().max(0.0) as u64;

        let mut tracks = Vec::with_capacity(score.tracks.len());
        let mut events = Vec::new();
        for (index, track) in score.tracks.iter().enumerate() {
            let voice = match &track.instrument {
                InstrumentSpec::Sine => Voice::Sine(Vec::new()),
                InstrumentSpec::SoundFont { path, program } => {
                    let font = fonts.load(path).map_err(|message| RenderError::SoundFont {
                        path: path.clone(),
                        message,
                    })?;
                    let settings = SynthesizerSettings::new(rate as i32);
                    let mut synth = Synthesizer::new(&font, &settings).map_err(|error| RenderError::SoundFont {
                        path: path.clone(),
                        message: format!("{path}: {error:?}"),
                    })?;
                    synth.process_midi_message(0, 0xC0, *program as i32, 0);
                    Voice::Font(Box::new(synth))
                }
            };
            tracks.push(TrackVoice {
                voice,
                volume: track.volume as f32,
            });
            for note in &track.notes {
                let start = to_frame(score.seconds(note.start));
                let end = to_frame(score.seconds(note.start + note.length)).max(start + 1);
                events.push(Event {
                    frame: start,
                    track: index,
                    key: note.key,
                    velocity: note.velocity,
                    on: true,
                });
                events.push(Event {
                    frame: end,
                    track: index,
                    key: note.key,
                    velocity: 0,
                    on: false,
                });
            }
        }
        // at the same frame, a note ends before the next one starts
        events.sort_by_key(|event| (event.frame, event.on));
        let last = events.last().map(|event| event.frame).unwrap_or(0);
        let length = to_frame(score.duration_seconds()).max(last);
        Ok(Renderer {
            rate,
            events,
            next: 0,
            frame: 0,
            end: length + to_frame(options.tail_seconds),
            tracks,
            left: Vec::new(),
            right: Vec::new(),
        })
    }

    pub fn sample_rate(&self) -> u32 {
        self.rate
    }

    /// Frames from the start to the end of the sound.
    pub fn total_frames(&self) -> u64 {
        self.end
    }

    /// The next frame to be made.
    pub fn position(&self) -> u64 {
        self.frame
    }

    pub fn is_finished(&self) -> bool {
        self.frame >= self.end
    }

    /// Starts again from `frame`. Notes that began before it are not heard.
    pub fn seek(&mut self, frame: u64) {
        for track in &mut self.tracks {
            match &mut track.voice {
                Voice::Sine(voices) => voices.clear(),
                Voice::Font(synth) => synth.note_off_all(true),
            }
        }
        self.frame = frame.min(self.end);
        self.next = self.events.partition_point(|event| event.frame < self.frame);
    }

    /// Fills `out` (two channels, interleaved) with what comes next; returns the frames
    /// made, fewer than fit only at the end.
    pub fn render(&mut self, out: &mut [f32]) -> usize {
        let wanted = (out.len() / 2) as u64;
        let frames = wanted.min(self.end.saturating_sub(self.frame)) as usize;
        out[..frames * 2].fill(0.0);

        let mut done = 0usize;
        while done < frames {
            while let Some(event) = self.events.get(self.next).copied()
                && event.frame <= self.frame
            {
                self.apply(event);
                self.next += 1;
            }
            let until = self
                .events
                .get(self.next)
                .map(|event| event.frame)
                .unwrap_or(u64::MAX);
            let span = ((until - self.frame) as usize).min(frames - done);
            self.mix(&mut out[done * 2..(done + span) * 2]);
            done += span;
            self.frame += span as u64;
        }
        frames
    }

    /// Everything from here to the end.
    pub fn render_all(&mut self) -> Vec<f32> {
        let mut out = vec![0.0; (self.end.saturating_sub(self.frame) as usize) * 2];
        let made = self.render(&mut out);
        out.truncate(made * 2);
        out
    }

    fn apply(&mut self, event: Event) {
        let rate = self.rate as f64;
        let Some(track) = self.tracks.get_mut(event.track) else {
            return;
        };
        match &mut track.voice {
            Voice::Sine(voices) => {
                if event.on {
                    let frequency = 440.0 * 2f64.powf((event.key as f64 - 69.0) / 12.0);
                    let loudness = (event.velocity as f32 / 127.0).powf(1.5);
                    voices.push(SineVoice {
                        key: event.key,
                        phase: 0.0,
                        step: frequency / rate,
                        amplitude: loudness * SINE_LEVEL,
                        age: 0,
                        released: None,
                    });
                } else if let Some(voice) = voices
                    .iter_mut()
                    .find(|voice| voice.key == event.key && voice.released.is_none())
                {
                    let level = attack_level(voice.age, rate);
                    voice.released = Some((level, 0));
                }
            }
            Voice::Font(synth) => {
                if event.on {
                    synth.note_on(0, event.key as i32, event.velocity as i32);
                } else {
                    synth.note_off(0, event.key as i32);
                }
            }
        }
    }

    /// Adds every track's sound to `out`.
    fn mix(&mut self, out: &mut [f32]) {
        let frames = out.len() / 2;
        if frames == 0 {
            return;
        }
        let rate = self.rate as f64;
        let release_frames = (RELEASE_SECONDS * rate) as u64;
        for track in &mut self.tracks {
            match &mut track.voice {
                Voice::Sine(voices) => {
                    for voice in voices.iter_mut() {
                        for frame in out.as_chunks_mut::<2>().0 {
                            let envelope = match &mut voice.released {
                                None => attack_level(voice.age, rate),
                                Some((level, since)) => {
                                    let left = 1.0 - *since as f32 / release_frames.max(1) as f32;
                                    *since += 1;
                                    *level * left.max(0.0)
                                }
                            };
                            let sample = (voice.phase * std::f64::consts::TAU).sin() as f32
                                * voice.amplitude
                                * envelope
                                * track.volume;
                            frame[0] += sample;
                            frame[1] += sample;
                            voice.phase = (voice.phase + voice.step).fract();
                            voice.age += 1;
                        }
                    }
                    voices.retain(|voice| !matches!(voice.released, Some((_, since)) if since >= release_frames));
                }
                Voice::Font(synth) => {
                    self.left.resize(frames, 0.0);
                    self.right.resize(frames, 0.0);
                    synth.render(&mut self.left[..frames], &mut self.right[..frames]);
                    for (index, frame) in out.as_chunks_mut::<2>().0.iter_mut().enumerate() {
                        frame[0] += self.left[index] * track.volume;
                        frame[1] += self.right[index] * track.volume;
                    }
                }
            }
        }
    }
}

fn attack_level(age: u64, rate: f64) -> f32 {
    let attack = (ATTACK_SECONDS * rate).max(1.0);
    (age as f64 / attack).min(1.0) as f32
}

/// Renders a whole score.
pub fn render(score: &Score, options: RenderOptions, fonts: &mut dyn FontSource) -> Result<Vec<f32>, RenderError> {
    Ok(Renderer::new(score, options, fonts)?.render_all())
}
