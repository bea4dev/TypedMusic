// std/harmony: what theories are made of.
//
// The questions every harmony theory asks again and again -- is this tone in the key, which
// way does it want to move, how tense is this chord, how far do the voices travel between
// two chords, what is this set of notes called -- answered once, for theories in std and
// for yours.

import * from "std/interval"
import * from "std/chord"

// ============================================================================
// tones and keys
// ============================================================================

/// Whether a pitch class sounds in the key, whatever its spelling (E# is in C major).
/// ---ja
/// その音がキーの中にあるか。綴りは問いません（C メジャーなら E# も中）。
export const function in_key(key: Key, tone: PitchClass) -> bool {
    for degree in 1..8 {
        if key.degree(degree).semitone() == tone.semitone() {
            return true
        }
    }
    false
}

/// The letter of a pitch class, 0 for C to 6 for B.
/// ---ja
/// 音名の文字。C が 0、B が 6。
export const function letter(pitch: PitchClass) -> int {
    let name = pitch.name()
    let letters = ["C", "D", "E", "F", "G", "A", "B"]
    for index in 0..7 {
        if name.contains(letters[index]) {
            return index
        }
    }
    0
}

/// How a pitch is altered from the note of the key with the same letter: 1 when raised
/// (it wants to rise), -1 when lowered (it wants to fall), 0 when it is in the key.
/// ---ja
/// キーの同じ文字の音からどう変化しているか。上げた音（上へ進みたい）なら 1、下げた音
/// （下へ進みたい）なら -1、キーの中なら 0。
export const function alteration(key: Key, pitch: PitchClass) -> int {
    if in_key(key, pitch) {
        return 0
    }
    for degree in 1..8 {
        let scale = key.degree(degree)
        if letter(scale) == letter(pitch) {
            let difference = (pitch.semitone() - scale.semitone() + 12) % 12
            if difference == 1 {
                return 1
            }
            if difference == 11 {
                return -1
            }
        }
    }
    0
}

/// A pitch class moved by `by` semitones, keeping its letter: C up one is C#, down one Cb.
/// ---ja
/// 文字を保ったまま `by` 半音動かした音。C を 1 上げると C#、1 下げると Cb。
export const function shifted(pitch: PitchClass, by: int) -> PitchClass {
    pitch.transpose(new Interval { degree: 1, semitones: by })
}

/// The plainest spelling of a pitch class in a key: the key's own note when it has one,
/// else a note of the key raised or lowered by one accidental, raised first in a key
/// with sharps and lowered first in a key with flats.
/// ---ja
/// キーの中で最も素直な綴り。キーにその音があればそれ、なければキーの音に臨時記号を 1 つ
/// 付けたもの。シャープのキーでは上げる綴りを、フラットのキーでは下げる綴りを優先します。
export const function spell(key: Key?, pitch: PitchClass) -> PitchClass {
    if key.is_none() {
        return pitch
    }
    let scale = key.unwrap()
    var flats = false
    for degree in 1..8 {
        if scale.degree(degree).name().contains("b") {
            flats = true
        }
    }
    var best = pitch
    var accidentals = pitch.name().len() - 1
    for shift in if flats { [0, -1, 1] } else { [0, 1, -1] } {
        for degree in 1..8 {
            let candidate = shifted(scale.degree(degree), shift)
            let count = candidate.name().len() - 1
            if candidate.semitone() == pitch.semitone() && count < accidentals {
                best = candidate
                accidentals = count
            }
        }
    }
    best
}

// ============================================================================
// chords
// ============================================================================

/// The tones of a chord as semitones above C (0 to 11).
/// ---ja
/// コードの構成音を、C からの半音数（0〜11）で。
export const function semitones(chord: Chord) -> [int] {
    chord.tones().map(|tone| tone.semitone())
}

/// Whether two chords sound the same tones on the same root.
/// ---ja
/// 2 つのコードが、同じ根音で同じ音を鳴らすか。
export const function same_tones(a: Chord, b: Chord) -> bool {
    let left = semitones(a)
    let right = semitones(b)
    left.len() == right.len() && left.all(|tone| right.contains(tone)) && a.root.semitone() == b.root.semitone()
}

/// How many tones two chords share.
/// ---ja
/// 2 つのコードが共有する音の数。
export const function common_tones(a: Chord, b: Chord) -> int {
    let theirs = semitones(b)
    semitones(a).filter(|tone| theirs.contains(tone)).len()
}

/// The bass of a chord: its slash bass, else its root.
/// ---ja
/// コードのベース。分数コードならその音、そうでなければ根音。
export const function bass_of(chord: Chord) -> PitchClass {
    if chord.bass.is_some() { chord.bass.unwrap() } else { chord.root }
}

/// Whether a chord is a dominant: a major third and a minor seventh.
/// ---ja
/// ドミナントか（長 3 度と短 7 度を持つか）。
export const function is_dominant(chord: Chord) -> bool {
    let intervals = chord.quality.intervals
    intervals.any(|interval| interval.degree == 3 && interval.semitones == 4) &&
        intervals.any(|interval| interval.degree == 7 && interval.semitones == 10)
}

/// Whether a chord is augmented: a major third and a raised fifth.
/// ---ja
/// オーギュメントか（長 3 度と増 5 度を持つか）。
export const function is_augmented(chord: Chord) -> bool {
    let intervals = chord.quality.intervals
    intervals.any(|interval| interval.degree == 5 && interval.semitones == 8) &&
        intervals.any(|interval| interval.degree == 3 && interval.semitones == 4)
}

// ============================================================================
// distances
// ============================================================================

/// How far a chord is from the key: how many of its tones are outside it.
/// ---ja
/// コードがキーからどれだけ遠いか。キー外の構成音の数。
export const function outside(key: Key, chord: Chord) -> int {
    chord.tones().filter(|tone| !in_key(key, tone)).len()
}

/// How tense a chord is in a key: one for each tone outside the key, one for each altered
/// tension (b9, #9, b5, #5, b13). Suspensions and natural extensions add nothing.
/// ---ja
/// キーの中でのコードの緊張度。キー外の音 1 つにつき 1、オルタード・テンション（b9・#9・b5・
/// #5・b13）1 つにつき 1。sus やナチュラル・テンションは数えません。
export const function tension(key: Key, chord: Chord) -> int {
    var level = outside(key, chord)
    for interval in chord.quality.intervals.concat(chord.tensions) {
        let altered = (interval.degree == 9 && (interval.semitones == 13 || interval.semitones == 15)) ||
            (interval.degree == 5 && (interval.semitones == 6 || interval.semitones == 8)) ||
            (interval.degree == 13 && interval.semitones == 20)
        if altered {
            level += 1
        }
    }
    level
}

/// How far the voices travel from `a` to `b`: the farthest any tone of `b` is from the
/// nearest tone of `a`, in semitones (0 to 6). 1 means every tone of `b` is held or a
/// semitone away. Swap the arguments to ask how `b` goes on to `a`.
/// ---ja
/// `a` から `b` へ声部がどれだけ動くか。`b` の各音から `a` の最寄りの音までの距離のうち最大の
/// もの（半音数、0〜6）。1 なら `b` のどの音も保持か半音の移動です。引数を入れ替えると、`b` が
/// `a` へどう進むかを測れます。
export const function farthest_move(a: Chord, b: Chord) -> int {
    let theirs = semitones(a)
    var farthest = 0
    for tone in semitones(b) {
        var nearest = 12
        for other in theirs {
            let distance = (tone - other + 12) % 12
            nearest = nearest.min(distance.min(12 - distance))
        }
        farthest = farthest.max(nearest)
    }
    farthest
}

// ============================================================================
// naming
// ============================================================================

/// The qualities `name_chord` tries, in order of preference.
/// ---ja
/// `name_chord` が試すコードの種類（優先順）。
export const NAMED_QUALITIES = [
    Major, Minor, Augmented, Diminished, Suspended2, Suspended4,
    Major7, Minor7, Dominant7, MinorMajor7, AugmentedMajor7, Augmented7, HalfDiminished7, Diminished7,
    Major7Sus2, Dominant7Sus2, Dominant7Sus4, Sixth, MinorSixth, Add9, MinorAdd9,
    Major9, Minor9, Dominant9, MinorMajor9, SixNine, Dominant9Sus4,
    Dominant7Sharp9, Dominant7Sharp9Sharp5, Dominant7Flat13, Dominant7Flat9,
    Minor11, Dominant13, Dominant13Sus4, Major13Sharp11,
]

/// A chord of `quality` on `root` over `bass`, spelled plainly in the key: `A#mM9`, or
/// `FM7/A` when the bass is not the root.
/// ---ja
/// `root` の上の `quality` のコードを、`bass` の上に、キーの中で素直な綴りで作ります。
/// `A#mM9`、ベースが根音でなければ `FM7/A` のように。
export const function chord_named(key: Key?, root: PitchClass, quality: ChordQuality, bass: PitchClass) -> Chord {
    let slash = bass.semitone() != root.semitone()
    let top = spell(key, root)
    let low = spell(key, bass)
    new Chord {
        root: top,
        quality: quality,
        tensions: [],
        bass: if slash { low } else { none },
        symbol: top.name() + quality.symbols[0] + if slash { "/" + low.name() } else { "" },
    }
}

/// Names a set of pitch classes sounding over `bass`: a root among them and a quality of
/// `NAMED_QUALITIES` whose intervals are exactly the set, the bass itself as the root when
/// it can be. How a theory turns lines into chords.
/// ---ja
/// `bass` の上で鳴る音の集まりに名前を付けます。その中の 1 音を根音とし、音程がちょうど一致する
/// `NAMED_QUALITIES` の種類を探します。ベース自身を根音にできればそれを優先します。理論が線から
/// 和音を作るときに使います。
export const function name_chord(key: Key?, tones: [PitchClass], bass: PitchClass) -> Chord? {
    var unique: [PitchClass] = []
    for tone in tones {
        if !unique.any(|seen| seen.semitone() == tone.semitone()) {
            unique.push(tone)
        }
    }
    var roots: [PitchClass] = [bass]
    for tone in unique {
        if tone.semitone() != bass.semitone() {
            roots.push(tone)
        }
    }
    for root in roots {
        let wanted = unique.map(|tone| (tone.semitone() - root.semitone() + 12) % 12)
        for quality in NAMED_QUALITIES {
            let have = quality.intervals.map(|interval| interval.semitones % 12)
            if have.len() == wanted.len() && have.all(|step| wanted.contains(step)) {
                // spell the root as the set spells it
                let spelled = unique.filter(|tone| tone.semitone() == root.semitone()).first().unwrap()
                return chord_named(key, spelled, quality, bass)
            }
        }
    }
    none
}
