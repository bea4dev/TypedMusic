// std/texture: progressions into parts.
//
// A chord part is voiced before it is played: `voice_lead` gives every chord of a
// progression the inversion and octave that moves least from the one before, so the
// tones that travel are heard moving by a semitone instead of the whole chord jumping.
// The textures build parts on it -- held, struck on a rhythm, retriggered like a pad
// under sidechain compression -- along with a bass, an anchor tone and a way to sound
// two phrases as one.

import * from "std/harmony"

/// The tones of a chord stacked upwards from its root in `octave`: root position, with no
/// regard for the chord before. Use `voice_lead` for a part.
/// ---ja
/// コードの構成音を、`octave` のルートから上へ積み上げます。前のコードを考えない基本形なので、
/// パートには `voice_lead` を使ってください。
export const function voicing(chord: Chord, octave: int = 4) -> [Note] {
    var notes: [Note] = []
    var level = octave
    var previous = -1
    for tone in chord.tones() {
        if tone.semitone() <= previous {
            level += 1
        }
        notes.push(tone.at(level))
        previous = tone.semitone()
    }
    notes
}

/// Voice leading: each chord of a progression in close position, in the inversion and
/// octave that moves least from the chord before. Common tones are held and the other
/// voices take the nearest step, so a chromatic tone is heard moving by a semitone instead
/// of the whole chord jumping. The top voice counts double, and a voicing whose average
/// strays more than four semitones from `center` pays for it, so the part does not drift.
/// Every voicing lies between `low` and `high` (MIDI note numbers).
/// ---ja
/// 声部連結。進行の各コードを密集配分にし、前のコードから最も動かない転回形と音域を選びます。
/// 共通音は保ち、ほかの声部は最も近い音へ進むので、和音全体が跳ばずに、変化音が半音で動くのが
/// 聴こえます。最上声の動きは 2 倍に数え、平均が `center` から 4 半音より離れる配置は減点するので、
/// パートが上下に流れていきません。どの配置も `low` から `high`（MIDI ノート番号）の間に収めます。
export const function voice_lead(chords: Chords, center: int = 69, low: int = 57, high: int = 86) -> [[Note]] {
    var out: [[Note]] = []
    var previous: [Note] = []
    for event in chords.events() {
        if event.chord.is_none() {
            out.push(previous)
            continue
        }
        let chord = event.chord.unwrap()
        let options = positions(chord, low, high)
        var best: [Note] = options.first().unwrap_or(voicing(chord))
        var best_cost = 1000000
        for option in options {
            var cost = drift(option, center) + roughness(chord, option)
            if !previous.is_empty() {
                cost += motion(previous, option) + unresolved(chords.key(), previous, option)
            }
            if cost < best_cost {
                best = option
                best_cost = cost
            }
        }
        out.push(best)
        previous = best
    }
    out
}

/// Every close-position voicing of a chord, from each of its tones in each octave, between
/// `low` and `high`: the tones in order of pitch above the lowest, within an octave.
const function positions(chord: Chord, low: int, high: int) -> [[Note]] {
    let tones = chord.tones()
    var out: [[Note]] = []
    for bottom in tones {
        var order: [PitchClass] = []
        for distance in 0..12 {
            for tone in tones {
                if (tone.semitone() - bottom.semitone() + 12) % 12 == distance && !order.any(|seen| seen.semitone() == tone.semitone()) {
                    order.push(tone)
                }
            }
        }
        for octave in 2..7 {
            var notes: [Note] = []
            var below = -1
            for tone in order {
                var level = octave
                var note = tone.at(level)
                while note.midi() <= below {
                    level += 1
                    note = tone.at(level)
                }
                notes.push(note)
                below = note.midi()
            }
            if notes.first().unwrap().midi() >= low && notes.last().unwrap().midi() <= high {
                out.push(notes)
            }
        }
    }
    out
}

/// What a voicing costs by itself: a tension (a ninth or above) at the bottom, every
/// semitone between neighbouring voices, and every second low enough to muddy the sound.
const function roughness(chord: Chord, notes: [Note]) -> int {
    var cost = 0
    let lowest = notes.first().unwrap().pitch().semitone()
    for interval in chord.quality.intervals {
        if interval.degree >= 9 && (chord.root.semitone() + interval.semitones) % 12 == lowest {
            cost += 8
        }
    }
    for index in 1..notes.len() {
        let gap = notes[index].midi() - notes[index - 1].midi()
        if gap == 1 {
            cost += 3
        }
        // seconds below D4 muddy a saw
        if gap <= 2 && notes[index - 1].midi() < 62 {
            cost += 3
        }
    }
    cost
}

/// What leaving a tendency tone hanging costs: a tone of `a` outside the key that `b` has
/// neither held nor moved a semitone on, in the direction it was altered. Most in the top
/// voice, where it is heard most.
const function unresolved(key: Key?, a: [Note], b: [Note]) -> int {
    if key.is_none() {
        return 0
    }
    var cost = 0
    let top = a.last().unwrap().midi()
    for note in a {
        let direction = alteration(key.unwrap(), note.pitch())
        if direction == 0 {
            continue
        }
        let goal = note.midi() + direction
        if b.any(|next| next.midi() == goal || next.midi() == note.midi()) {
            continue
        }
        if b.any(|next| (next.midi() - note.midi()).abs() == 1) {
            // the other way, as a neighbour or an enharmonic reading: fine, if second best
            cost += 2
        } else {
            // the top voice is heard most
            cost += if note.midi() == top { 10 } else { 6 }
        }
    }
    cost
}

/// How far the nearest of `notes` is from `midi`, in semitones.
const function nearest(notes: [Note], midi: int) -> int {
    var best = 1000
    for note in notes {
        best = best.min((note.midi() - midi).abs())
    }
    best
}

/// How much the voices move from `a` to `b`: every note's distance to the nearest note of
/// the other chord, both ways, and the top voice's move once more.
const function motion(a: [Note], b: [Note]) -> int {
    var total = 0
    for note in b {
        total += nearest(a, note.midi())
    }
    for note in a {
        total += nearest(b, note.midi())
    }
    total + 2 * (a.last().unwrap().midi() - b.last().unwrap().midi()).abs()
}

/// What straying from `center` costs: nothing within four semitones on average.
const function drift(notes: [Note], center: int) -> int {
    var sum = 0
    for note in notes {
        sum += note.midi()
    }
    ((sum - center * notes.len()).abs() - 4 * notes.len()).max(0)
}

/// Every texture below plays only the bars `from` (counted from 0) up to, not including,
/// `to`, so the parts of one progression can come in and go out section by section. They
/// voice the whole progression with `voice_lead` around `center` first, so a part that
/// comes in mid-song continues the voice leading from the bars before it.
/// ---ja
/// 以下のテクスチャはどれも、`from` 小節目（0 始まり）から `to` 小節目の手前までだけを鳴らします。
/// ひとつの進行から、セクションごとにパートを出し入れできます。先に進行全体を `center` の周りで
/// `voice_lead` するので、途中から入るパートも、それまでの声部連結の続きになります。

/// A progression as a pumping supersaw part: every chord retriggered on sixteenths, the
/// velocity rising through each beat like a pad under sidechain compression.
/// ---ja
/// 進行を、ポンピングするスーパーソウのパートにします。各コードを 16 分で刻み直し、拍ごとに
/// ベロシティを上げていくので、サイドチェインのかかったパッドのように揺れます。
export const function pump(chords: Chords, from: int = 0, to: int = 100000, center: int = 69, ramp: [int] = [28, 58, 88, 108]) -> Phrase {
    let bar = chords.meter().bar_length()
    let all = chords.events()
    let voiced = voice_lead(chords, center)
    var events: [NoteEvent] = []
    for index in 0..all.len() {
        let event = all[index]
        if event.chord.is_none() || event.measure < from || event.measure >= to {
            continue
        }
        var at = event.start
        var step = 0
        while at < event.start + event.length {
            events.push(new NoteEvent {
                notes: voiced[index],
                placeholder: false,
                start: at,
                length: 1 / 16,
                measure: (at / bar).floor(),
                velocity: ramp.get(step % ramp.len()).unwrap(),
                articulations: ["tenuto"],
                tied: false,
                unchecked: false,
            })
            at = at + 1 / 16
            step += 1
        }
    }
    Phrase.from_events(events, chords.meter(), chords.key())
}

/// A progression as chord stabs on a rhythm: `hits` are the sixteenths of each bar a chord
/// is struck on (0 is the downbeat), each `length` sixteenths long.
/// ---ja
/// 進行を、リズムに乗せたコードスタブにします。`hits` は各小節でコードを鳴らす 16 分の位置
/// （0 が頭）で、それぞれ `length` 個分の 16 分の長さで鳴らします。
export const function stabs(chords: Chords, hits: [int], from: int = 0, to: int = 100000, length: int = 2, center: int = 69, velocity: int = 100) -> Phrase {
    let bar = chords.meter().bar_length()
    let all = chords.events()
    let voiced = voice_lead(chords, center)
    var events: [NoteEvent] = []
    for index in 0..all.len() {
        let event = all[index]
        if event.chord.is_none() || event.measure < from || event.measure >= to {
            continue
        }
        let first = (event.start / bar).floor()
        let last = ((event.start + event.length) / bar).floor()
        for measure in first..last + 1 {
            for hit in hits {
                let at = bar * measure + hit / 16
                if at >= event.start && at < event.start + event.length {
                    events.push(new NoteEvent {
                        notes: voiced[index],
                        placeholder: false,
                        start: at,
                        length: length / 16,
                        measure: measure,
                        velocity: if hit == 0 { velocity } else { velocity - 14 },
                        articulations: [],
                        tied: false,
                        unchecked: false,
                    })
                }
            }
        }
    }
    Phrase.from_events(events, chords.meter(), chords.key())
}

/// The bass of a progression: each chord's bass (its root, unless it is a slash chord)
/// held for as long as the chord, in `octave`.
/// ---ja
/// 進行のベース。各コードのベース音（分数コードでなければルート）を、`octave` でコードの
/// 長さだけ伸ばします。
export const function roots(chords: Chords, from: int = 0, to: int = 100000, octave: int = 2, velocity: int = 100) -> Phrase {
    let bar = chords.meter().bar_length()
    var events: [NoteEvent] = []
    for event in chords.events() {
        if event.chord.is_none() || event.measure < from || event.measure >= to {
            continue
        }
        let chord = event.chord.unwrap()
        let bass = if chord.bass.is_some() { chord.bass.unwrap() } else { chord.root }
        events.push(new NoteEvent {
            notes: [bass.at(octave)],
            placeholder: false,
            start: event.start,
            length: event.length,
            measure: (event.start / bar).floor(),
            velocity: velocity,
            articulations: ["tenuto"],
            tied: false,
            unchecked: true,
        })
    }
    Phrase.from_events(events, chords.meter(), chords.key())
}

/// Two phrases sounding together, as one phrase: the notes of both, where each has them.
/// ---ja
/// 2 つのフレーズを重ねて 1 つにします。どちらの音も、それぞれの位置で鳴ります。
export const function layer(a: Phrase, b: Phrase) -> Phrase {
    Phrase.from_events(a.events().concat(b.events()), a.meter(), a.key())
}

/// An anchor: one tone held high through every chord that has it, silent where a chord
/// does not. Held through a progression, it glues the chords together; where it drops out
/// (on a chord that travels far from the key) the ground seems to fall away for a moment.
/// ---ja
/// アンカー。1 つの音を、その音を含むコードの間だけ高い音域で鳴らし続け、含まないコードでは
/// 休みます。進行全体をつなぎとめ、キーから遠くへ行くコードで抜けると、一瞬足場がなくなった
/// ように聴こえます。
export const function anchor(chords: Chords, tone: PitchClass, octave: int = 6, from: int = 0, to: int = 100000, velocity: int = 56) -> Phrase {
    let all = chords.events()
    var events: [NoteEvent] = []
    for index in 0..all.len() {
        let event = all[index]
        if event.chord.is_none() || event.measure < from || event.measure >= to || !holds(event.chord.unwrap(), tone) {
            continue
        }
        let more = index + 1 < all.len()
        let tie = more &&
            all[index + 1].chord.is_some() &&
            holds(all[index + 1].chord.unwrap(), tone) &&
            all[index + 1].measure < to &&
            all[index + 1].start == event.start + event.length
        events.push(new NoteEvent {
            notes: [tone.at(octave)],
            placeholder: false,
            start: event.start,
            length: event.length,
            measure: event.measure,
            velocity: velocity,
            articulations: ["tenuto"],
            tied: tie,
            unchecked: true,
        })
    }
    Phrase.from_events(events, chords.meter(), chords.key())
}

const function holds(chord: Chord, tone: PitchClass) -> bool {
    chord.tones().any(|other| other.semitone() == tone.semitone()) || bass_of(chord).semitone() == tone.semitone()
}
