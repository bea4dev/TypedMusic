//! Standard MIDI files.
//!
//! Format 1: a conductor track with the tempo and the meter, then one track per score
//! track, each on its own channel (channel 10, the drums, is skipped). A SoundFont track
//! selects its program; a sine track uses program 0.

use typed_music_eval::{InstrumentSpec, Score};
use typed_music_semantics::Rational;

/// Ticks per quarter note.
pub const TICKS_PER_QUARTER: u16 = 480;

/// The score as the bytes of a `.mid` file.
pub fn to_midi(score: &Score) -> Vec<u8> {
    let mut tracks = Vec::with_capacity(score.tracks.len() + 1);
    tracks.push(conductor(score));
    for (index, track) in score.tracks.iter().enumerate() {
        tracks.push(note_track(index, track));
    }

    let mut out = Vec::new();
    out.extend_from_slice(b"MThd");
    out.extend_from_slice(&6u32.to_be_bytes());
    out.extend_from_slice(&1u16.to_be_bytes());
    out.extend_from_slice(&(tracks.len() as u16).to_be_bytes());
    out.extend_from_slice(&TICKS_PER_QUARTER.to_be_bytes());
    for track in tracks {
        out.extend_from_slice(b"MTrk");
        out.extend_from_slice(&(track.len() as u32).to_be_bytes());
        out.extend_from_slice(&track);
    }
    out
}

/// The MIDI channel of the `index`th track.
pub fn channel(index: usize) -> u8 {
    let channel = (index % 15) as u8;
    if channel >= 9 { channel + 1 } else { channel }
}

/// A position in whole notes, in ticks.
fn ticks(position: Rational) -> u64 {
    let whole = TICKS_PER_QUARTER as i128 * 4;
    let numerator = position.numerator() as i128 * whole;
    let denominator = position.denominator() as i128;
    let rounded = (2 * numerator + denominator) / (2 * denominator);
    rounded.max(0) as u64
}

fn conductor(score: &Score) -> Vec<u8> {
    let mut track = Vec::new();
    let microseconds = 60_000_000 / score.tempo.max(1);
    write_delta(&mut track, 0);
    track.extend_from_slice(&[0xFF, 0x51, 0x03]);
    track.extend_from_slice(&microseconds.to_be_bytes()[1..]);

    let (numerator, denominator) = score.meter;
    let power = (denominator.max(1) as u64).trailing_zeros() as u8;
    write_delta(&mut track, 0);
    track.extend_from_slice(&[0xFF, 0x58, 0x04, numerator.clamp(1, 255) as u8, power, 24, 8]);

    write_delta(&mut track, ticks(score.length));
    track.extend_from_slice(&[0xFF, 0x2F, 0x00]);
    track
}

fn note_track(index: usize, track: &typed_music_eval::ScoreTrack) -> Vec<u8> {
    let channel = channel(index);
    let mut out = Vec::new();

    if !track.name.is_empty() {
        write_delta(&mut out, 0);
        out.extend_from_slice(&[0xFF, 0x03]);
        write_delta(&mut out, track.name.len() as u64);
        out.extend_from_slice(track.name.as_bytes());
    }
    let program = match &track.instrument {
        InstrumentSpec::SoundFont { program, .. } => *program,
        InstrumentSpec::Sine => 0,
    };
    write_delta(&mut out, 0);
    out.extend_from_slice(&[0xC0 | channel, program & 0x7F]);
    write_delta(&mut out, 0);
    out.extend_from_slice(&[0xB0 | channel, 7, (track.volume.clamp(0.0, 1.0) * 127.0).round() as u8]);

    // (tick, is_on, key, velocity): offs before ons at the same tick
    let mut events: Vec<(u64, bool, u8, u8)> = Vec::with_capacity(track.notes.len() * 2);
    for note in &track.notes {
        let start = ticks(note.start);
        let end = ticks(note.start + note.length).max(start + 1);
        events.push((start, true, note.key, note.velocity.max(1)));
        events.push((end, false, note.key, 0));
    }
    events.sort_by_key(|(tick, on, key, _)| (*tick, *on, *key));

    let mut now = 0;
    for (tick, on, key, velocity) in events {
        write_delta(&mut out, tick - now);
        now = tick;
        if on {
            out.extend_from_slice(&[0x90 | channel, key & 0x7F, velocity & 0x7F]);
        } else {
            out.extend_from_slice(&[0x80 | channel, key & 0x7F, 0]);
        }
    }
    write_delta(&mut out, 0);
    out.extend_from_slice(&[0xFF, 0x2F, 0x00]);
    out
}

/// A variable-length quantity.
fn write_delta(out: &mut Vec<u8>, mut value: u64) {
    let mut bytes = [0u8; 10];
    let mut count = 0;
    loop {
        bytes[count] = (value & 0x7F) as u8;
        count += 1;
        value >>= 7;
        if value == 0 {
            break;
        }
    }
    for index in (0..count).rev() {
        let more = if index > 0 { 0x80 } else { 0 };
        out.push(bytes[index] | more);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn variable_length_quantities() {
        let encode = |value| {
            let mut out = Vec::new();
            write_delta(&mut out, value);
            out
        };
        assert_eq!(encode(0), [0x00]);
        assert_eq!(encode(0x7F), [0x7F]);
        assert_eq!(encode(0x80), [0x81, 0x00]);
        assert_eq!(encode(0x3FFF), [0xFF, 0x7F]);
        assert_eq!(encode(0x0FFF_FFFF), [0xFF, 0xFF, 0xFF, 0x7F]);
    }

    #[test]
    fn channels_skip_the_drums() {
        let channels: Vec<u8> = (0..11).map(channel).collect();
        assert_eq!(channels, [0, 1, 2, 3, 4, 5, 6, 7, 8, 10, 11]);
    }

    #[test]
    fn positions_round_to_ticks() {
        assert_eq!(ticks(Rational::new(1, 4)), 480);
        assert_eq!(ticks(Rational::new(1, 12)), 160);
        assert_eq!(ticks(Rational::new(1, 7)), 274);
    }
}
