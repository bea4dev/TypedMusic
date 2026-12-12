//! Sound, through ALSA, which PipeWire and PulseAudio also take in. It is found at run time, so that
//! a program that plays a song still starts where there is none.
//!
//! `libasound.so.2` is looked for, in order:
//! 1. at the path in `TYPED_MUSIC_LIBASOUND`, when it is set;
//! 2. where the dynamic loader looks (`LD_LIBRARY_PATH`, the system's library directories);
//! 3. on NixOS, which has no system library directory, in the system profile and then in the
//!    newest `alsa-lib` of the Nix store.

use libloading::Library;
use std::ffi::{CStr, CString, c_char, c_int, c_long, c_uint, c_ulong, c_void};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use crate::player::PlayError;

const SND_PCM_STREAM_PLAYBACK: c_int = 0;
const SND_PCM_FORMAT_S16_LE: c_int = 2;
const SND_PCM_ACCESS_RW_INTERLEAVED: c_int = 3;

struct Alsa {
    open: unsafe extern "C" fn(*mut *mut c_void, *const c_char, c_int, c_int) -> c_int,
    set_params:
        unsafe extern "C" fn(*mut c_void, c_int, c_int, c_uint, c_uint, c_int, c_uint) -> c_int,
    writei: unsafe extern "C" fn(*mut c_void, *const c_void, c_ulong) -> c_long,
    delay: unsafe extern "C" fn(*mut c_void, *mut c_long) -> c_int,
    recover: unsafe extern "C" fn(*mut c_void, c_int, c_int) -> c_int,
    drop: unsafe extern "C" fn(*mut c_void) -> c_int,
    prepare: unsafe extern "C" fn(*mut c_void) -> c_int,
    pause: unsafe extern "C" fn(*mut c_void, c_int) -> c_int,
    close: unsafe extern "C" fn(*mut c_void) -> c_int,
    strerror: unsafe extern "C" fn(c_int) -> *const c_char,
    _library: Library,
}

fn alsa() -> Option<&'static Alsa> {
    static ALSA: OnceLock<Option<Alsa>> = OnceLock::new();
    ALSA.get_or_init(|| {
        // SAFETY: loading ALSA has no effects to care about, and the types below are what it says.
        unsafe {
            let library = candidates().into_iter().find_map(|path| Library::new(path).ok())?;
            Some(Alsa {
                open: *library.get(b"snd_pcm_open").ok()?,
                set_params: *library.get(b"snd_pcm_set_params").ok()?,
                writei: *library.get(b"snd_pcm_writei").ok()?,
                delay: *library.get(b"snd_pcm_delay").ok()?,
                recover: *library.get(b"snd_pcm_recover").ok()?,
                drop: *library.get(b"snd_pcm_drop").ok()?,
                prepare: *library.get(b"snd_pcm_prepare").ok()?,
                pause: *library.get(b"snd_pcm_pause").ok()?,
                close: *library.get(b"snd_pcm_close").ok()?,
                strerror: *library.get(b"snd_strerror").ok()?,
                _library: library,
            })
        }
    })
    .as_ref()
}

/// Where to try loading `libasound.so.2` from, in order.
fn candidates() -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    if let Some(path) = std::env::var_os("TYPED_MUSIC_LIBASOUND") {
        candidates.push(PathBuf::from(path));
    }
    // a bare name: the dynamic loader's own search
    candidates.push(PathBuf::from("libasound.so.2"));
    if Path::new("/nix/store").is_dir() {
        candidates.push(PathBuf::from("/run/current-system/sw/lib/libasound.so.2"));
        candidates.extend(newest_nix_alsa());
    }
    candidates
}

/// The `libasound.so.2` of the newest `alsa-lib` in the Nix store.
fn newest_nix_alsa() -> Option<PathBuf> {
    let mut best: Option<(Vec<u32>, PathBuf)> = None;
    for entry in std::fs::read_dir("/nix/store").ok()?.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        // `<hash>-alsa-lib-1.2.16.1`, not `-dev`, `-doc` or a plugin package
        let Some(version) = name.get(33..).and_then(|rest| rest.strip_prefix("alsa-lib-")) else {
            continue;
        };
        let Ok(parts) = version.split('.').map(str::parse::<u32>).collect::<Result<Vec<u32>, _>>() else {
            continue;
        };
        let library = entry.path().join("lib/libasound.so.2");
        if library.is_file() && best.as_ref().is_none_or(|(newest, _)| parts > *newest) {
            best = Some((parts, library));
        }
    }
    best.map(|(_, path)| path)
}

/// Sound going out, as 16 bits in two channels.
pub struct Output {
    alsa: &'static Alsa,
    pcm: *mut c_void,
    pub rate: u32,
}

// SAFETY: it is only ever used from one thread at a time.
unsafe impl Send for Output {}

impl Output {
    /// Opens an ALSA device (`default`, `null`, `hw:0`...), or says why it cannot.
    pub fn open_device(rate: u32, device: &str) -> Result<Self, PlayError> {
        let alsa = alsa().ok_or(PlayError::NoLibrary)?;
        let failed = |reason: String| PlayError::CannotOpen {
            device: device.to_string(),
            reason,
        };
        let name = CString::new(device).map_err(|_| failed("the name has a NUL in it".to_string()))?;
        let reason = |code: c_int| {
            // SAFETY: ALSA returns a static string for every code.
            unsafe { CStr::from_ptr((alsa.strerror)(code)) }.to_string_lossy().into_owned()
        };
        let mut pcm = std::ptr::null_mut();
        // SAFETY: valid strings and pointers.
        unsafe {
            let code = (alsa.open)(&mut pcm, name.as_ptr(), SND_PCM_STREAM_PLAYBACK, 0);
            if code < 0 {
                return Err(failed(reason(code)));
            }
            let code = (alsa.set_params)(
                pcm,
                SND_PCM_FORMAT_S16_LE,
                SND_PCM_ACCESS_RW_INTERLEAVED,
                2,
                rate,
                1,
                super::LATENCY.as_micros() as c_uint,
            );
            if code < 0 {
                (alsa.close)(pcm);
                return Err(failed(reason(code)));
            }
        }
        Ok(Self { alsa, pcm, rate })
    }

    /// Hands over pairs of samples, and waits for there to be room. Returns whether that worked.
    pub fn write(&mut self, mut samples: &[i16]) -> bool {
        while !samples.is_empty() {
            let frames = samples.len() / 2;
            // SAFETY: the buffer has this many frames.
            let written =
                unsafe { (self.alsa.writei)(self.pcm, samples.as_ptr().cast(), frames as c_ulong) };
            if written < 0 {
                // SAFETY: an open device, and what it just said.
                if unsafe { (self.alsa.recover)(self.pcm, written as c_int, 1) } < 0 {
                    return false;
                }
                continue;
            }
            samples = &samples[written as usize * 2..];
        }
        true
    }

    /// How many seconds of what was written are yet to be heard.
    pub fn delay(&self) -> f64 {
        let mut frames: c_long = 0;
        // SAFETY: an open device and a valid pointer.
        if unsafe { (self.alsa.delay)(self.pcm, &mut frames) } < 0 {
            return 0.0;
        }
        frames.max(0) as f64 / self.rate as f64
    }

    /// Forgets what is yet to be heard.
    pub fn flush(&mut self) {
        // SAFETY: an open device.
        unsafe {
            (self.alsa.drop)(self.pcm);
            (self.alsa.prepare)(self.pcm);
        }
    }

    /// Stops or goes on. Returns whether the device can: if not, what it held is gone.
    pub fn pause(&mut self, pause: bool) -> bool {
        // SAFETY: an open device.
        let done = unsafe { (self.alsa.pause)(self.pcm, c_int::from(pause)) } >= 0;
        if !done && pause {
            self.flush();
        }
        done
    }
}

impl Drop for Output {
    fn drop(&mut self) {
        // SAFETY: an open device, closed once.
        unsafe { (self.alsa.close)(self.pcm) };
    }
}
