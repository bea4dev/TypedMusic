// std/futurebass: future bass.
//
// The genre's stock progressions, `Lush` for the colour of its chords and `Betrayal` for
// breaking a repeated progression at its turn. They work with the general theories of
// std/theory and the parts of std/texture:
//
//     import * from "std/theory"
//     import * from "std/texture"
//     import { Lush, Betrayal } from "std/futurebass"
//
//     const chords SONG: Betrayal + Parsimony + Lush + Placement + AvailableTensions = ...
//     const phrase PUMP: VoiceLeading = pump(SONG)

import * from "std/interval"
import * from "std/chord"
import * from "std/harmony"

/// Kawaii royal road (IVM9–V7sus4 V7–iii7–vi9)
///
/// The royal road dressed in ninths and a suspended dominant: the backbone of kawaii
/// future bass.
/// ---ja
/// Kawaii 王道進行 (IVM9–V7sus4 V7–iii7–vi9)
///
/// 王道進行に 9th と sus4 のドミナントを足したもの。Kawaii Future Bass の定番です。
export const chords KAWAII_ROYAL = chords in C major, 4/4 {
    | FM9 | G7sus4 G7 | Em7 | Am9 |
}

/// Minor four turn (IVM7–iv6–iii7–VI7)
///
/// The fourth turns minor, then a secondary dominant pulls into ii: the bittersweet turn
/// of an emotional drop.
/// ---ja
/// マイナー・フォー (IVM7–iv6–iii7–VI7)
///
/// IV が同主調の iv に曇り、VI7 が ii へ引っ張ります。エモいドロップの定番の切り返しです。
export const chords MINOR_FOUR = chords in C major, 4/4 {
    | FM7 | Fm6 | Em7 | A7 |
}

/// Lift (vi9–IVM9–I–V/vii)
///
/// Starts on the minor sixth and climbs with the bass walking down to the leading tone:
/// a drop that lifts.
/// ---ja
/// リフト (vi9–IVM9–I–V/vii)
///
/// vi から始まり、ベースが導音へ下りながら持ち上がっていく、ドロップ向きの進行です。
export const chords LIFT = chords in C major, 4/4 {
    | Am9 | FM9 | C | G/B |
}

/// The colour future bass chords are made of: ninths, elevenths and thirteenths, and the
/// open sound of suspensions. It also keeps a chord from clashing with its own bass: a
/// tone a semitone above the bass (a minor ninth against it) muddies everything above.
/// ---ja
/// future bass のコードの色彩。9th・11th・13th と、sus の開いた響きに加点します。ベースと
/// 上声が半音でぶつかる配置（ベースに対する短 9 度）は全体を濁らせるので減点します。
export const type Lush: ChordTheory {
    const static function init() -> This { new Lush {} }

    const function check(let this, ctx: ChordContext, step: ChordEvent) -> [Violation] { [] }

    const function score(let this, ctx: ChordContext, step: ChordEvent) -> [Reason] {
        if step.chord.is_none() {
            return []
        }
        let chord = step.chord.unwrap()
        let intervals = chord.quality.intervals.concat(chord.tensions)
        var reasons: [Reason] = []
        if intervals.any(|interval| interval.degree >= 9) {
            reasons.push(reason(0.5, "a ninth or above: the lushness of future bass",
                "9th 以上のテンション: future bass らしいふくらみ"))
        } else if intervals.any(|interval| interval.degree == 2 || interval.degree == 4) && !intervals.any(|interval| interval.degree == 3) {
            reasons.push(reason(0.25, "suspended: open, neither major nor minor",
                "sus: 開いた響きで、長調とも短調とも決まらない"))
        }
        let bass = bass_of(chord).semitone()
        if chord.tones().any(|tone| (tone.semitone() - bass + 12) % 12 == 1) && !is_dominant(chord) {
            reasons.push(reason(-1.0, "a tone a semitone above the bass clashes with it",
                "ベースの半音上の音がベースとぶつかって濁る"))
        }
        reasons
    }
}

/// Rewards breaking a progression where it repeats.
///
/// When the chords of a `cycle` bars long progression come back, a listener expects the
/// rest of it to come back too. `Betrayal` finds the chord the repetition would bring and
/// scores the step against it: in the last `turn` bars of a cycle, a chord that breaks the
/// expectation earns points (a little more when it keeps the root, or is augmented), and
/// the expected chord loses some. Earlier in the cycle the other way round: let the
/// repetition be heard first. At a `?` it suggests the chords that break the expected one.
///
/// It only says whether and when to break. How the breaking chord moves in and out is
/// `Parsimony`'s question, where it sits and for how long `Placement`'s, and whether its
/// tensions suit where it goes `AvailableTensions'`. Write `| Dm9 ? |` rather than `| ? |`:
/// the first half keeps the promise, the second breaks it.
/// ---ja
/// 繰り返されたコード進行を裏切るコードを高く評価します。
///
/// `cycle` 小節の進行が 2 周目に入ると、聴き手は残りも同じだと予想します。`Betrayal` は
/// 繰り返しなら来るはずのコードを求め、それと比べて点を付けます。各周の最後の `turn` 小節
/// では予想を裏切るコードに加点し（ルートを保つか aug なら少し多く）、予想どおりのコードは
/// 減点します。周の前半はその逆で、まず繰り返しを聴かせます。`?` には、予想されるコードを
/// 裏切る候補を出します。
///
/// この理論が決めるのは、裏切るかどうかと、いつ裏切るかだけです。裏切る和音がどう入りどう
/// 抜けるかは `Parsimony`、どこにどれだけ置くかは `Placement`、テンションが解決先に合うかは
/// `AvailableTensions` が判断します。`| ? |` ではなく `| Dm9 ? |` と書けば、前半で予想を守り、
/// 後半で裏切れます。
export const type Betrayal: ChordTheory {
    cycle: int = 4
    turn: int = 1

    const static function init() -> This { new Betrayal {} }

    const function check(let this, ctx: ChordContext, step: ChordEvent) -> [Violation] { [] }

    const function score(let this, ctx: ChordContext, step: ChordEvent) -> [Reason] {
        if step.chord.is_none() {
            return []
        }
        let expected = expected_at(ctx, step.start, this.cycle)
        if expected.is_none() || !repeating(ctx, step.start, this.cycle) {
            return []
        }
        let chord = step.chord.unwrap()
        let wanted = expected.unwrap()
        let same = same_tones(chord, wanted)
        let at_turn = step.measure % this.cycle >= this.cycle - this.turn

        var reasons: [Reason] = []
        if !at_turn {
            if same {
                reasons.push(reason(0.5, "repeats the progression, so the listener learns it",
                    "進行を繰り返して、聴き手に覚えさせる"))
            } else {
                reasons.push(reason(-1.0, "breaks the repetition before it has been heard",
                    "繰り返しが聴こえる前に崩している"))
            }
            return reasons
        }
        let bar = ctx.meter.bar_length()
        let downbeat = bar * step.measure
        if same {
            if step.start == downbeat && step.length < bar {
                reasons.push(reason(0.5, "the first half keeps the promise, so the break can come late",
                    "前半は予想どおりに聴かせて、裏切りを後ろに取っておく"))
            } else {
                reasons.push(reason(-1.0, "only what the repetition promised",
                    "繰り返しの予想どおりで、驚きがない"))
            }
            return reasons
        }

        reasons.push(new Reason {
            points: 1.0,
            message: new Text {
                en: "breaks the repetition: {expected} was expected",
                translations: ["ja": "繰り返しを裏切る（予想は {expected}）"],
            }.arg("expected", wanted.symbol),
        })
        if chord.root.semitone() == wanted.root.semitone() {
            reasons.push(reason(1.0, "keeps the root and changes only the colour",
                "ルートを保ったまま響きだけ変える"))
        }
        if is_augmented(chord) {
            reasons.push(reason(0.5, "an augmented fifth: the colour this theory was first asked for",
                "aug の色（このテーマの最初の要望）"))
        }
        // how it moves in and out (Parsimony), where it sits and for how long (Placement)
        // and whether its tensions suit where it goes (AvailableTensions) are judged by
        // the other theories: this one only says whether and when to break
        reasons
    }

    const function suggest(let this, ctx: ChordContext) -> [Chord] {
        let last = ctx.history.last()
        let start = if last.is_some() { last.unwrap().start + last.unwrap().length } else { 0 / 1 }
        let expected = expected_at(ctx, start, this.cycle)
        if expected.is_none() || !repeating(ctx, start, this.cycle) {
            return []
        }
        let wanted = expected.unwrap()
        let root = wanted.root
        var out: [Chord] = [
            wanted,
            make(root, Augmented, "aug"),
            make(root, AugmentedMajor7, "M7#5"),
            make(root, Dominant7, "7"),
            make(root, Minor, "m"),
            make(root, MinorSixth, "m6"),
        ]
        if ctx.key.is_some() {
            let tonic = ctx.key.unwrap().tonic()
            out.push(make(tonic, Augmented, "aug"))
            out.push(make(tonic, Dominant7, "7"))
        }
        let next = ctx.upcoming.filter(|event| event.chord.is_some()).first()
        if next.is_some() {
            let target = next.unwrap().chord.unwrap().root
            // the dominant a fifth above the next root, plain and augmented
            out.push(make(target.transpose(P5), Dominant7, "7"))
            out.push(make(target.transpose(P5), Augmented7, "aug7"))
            // a diminished seventh a semitone below the next root
            out.push(make(target.transpose(M7), Diminished7, "dim7"))
        }
        out
    }
}

const function make(root: PitchClass, quality: ChordQuality, spelling: string) -> Chord {
    new Chord { root: root, quality: quality, tensions: [], bass: none, symbol: root.name() + spelling }
}

/// The chord sounding one cycle before `start`, if there is one.
const function expected_at(ctx: ChordContext, start: rational, cycle: int) -> Chord? {
    let back = start - ctx.meter.bar_length() * cycle
    let found = ctx.history.filter(|event| event.start <= back && back < event.start + event.length && event.chord.is_some()).first()
    if found.is_none() {
        return none
    }
    found.unwrap().chord
}

/// Whether the cycle being written so far repeats the one before it, chord for chord.
const function repeating(ctx: ChordContext, start: rational, cycle: int) -> bool {
    let span = ctx.meter.bar_length() * cycle
    let measure = (start / ctx.meter.bar_length()).floor()
    let cycle_start = ctx.meter.bar_length() * (measure - measure % cycle)
    if cycle_start == 0 {
        return false
    }
    let current = ctx.history.filter(|event| event.start >= cycle_start)
    current.all(|event| {
        let before = ctx.history.filter(|earlier| earlier.start == event.start - span).first()
        before.is_some() && symbol_of(before.unwrap()) == symbol_of(event)
    })
}

const function symbol_of(event: ChordEvent) -> string {
    if event.chord.is_none() { "" } else { event.chord.unwrap().symbol }
}

// ---- helpers ------------------------------------------------------------------

const function reason(points: real, en: string, ja: string) -> Reason {
    new Reason { points: points, message: new Text { en: en, translations: ["ja": ja] } }
}
