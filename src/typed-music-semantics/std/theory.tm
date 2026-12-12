// std/theory: ready-made theories.
//
// Theories come in two layers. Chord theories (`ChordTheory`) see pitch classes: which
// chord, how far from the key, how it moves to the next (`InKey`, `Parsimony`,
// `Placement`, `AvailableTensions`). Phrase theories (`PhraseTheory`) see the notes that
// sound: a melody (`MaxLeap`, `TendencyTones`) or a voiced chord part (`VoiceLeading`).
// Whether a chord blends in is decided by both: by what it is, and by how it is voiced,
// sung and placed.
//
// `score` only ranks the candidates for a `?`; a chord or note written by hand is never
// scored. A rule that must hold for what is written too belongs in `check`, as a warning.

import * from "std/interval"
import * from "std/chord"
import * from "std/harmony"

/// Flags chords whose root is not in the key. Only a warning: secondary dominants and
/// borrowed chords are common on purpose.
/// ---ja
/// ルートがキーにないコードを知らせます。セカンダリードミナントや借用和音は
/// 意図して使われることが多いので、警告にとどめます。
export const type InKey: ChordTheory {
    const static function init() -> This { new InKey {} }

    const function check(let this, ctx: ChordContext, step: ChordEvent) -> [Violation] {
        var violations: [Violation] = []
        if ctx.key.is_some() && step.chord.is_some() {
            let root = step.chord.unwrap().root
            if !ctx.key.unwrap().contains(root) {
                violations.push(new Violation {
                    message: new Text {
                        en: "the root is not in the key",
                        translations: ["ja": "ルートがキーに含まれていません"],
                    },
                    severity: Severity.Warning,
                })
            }
        }
        violations
    }
}

/// Flags melodic leaps wider than `semitones`.
/// ---ja
/// `semitones` より広い旋律の跳躍を知らせます。
export const type MaxLeap: PhraseTheory {
    semitones: int = 12

    const static function init() -> This { new MaxLeap {} }

    const function check(let this, ctx: PhraseContext, step: NoteEvent) -> [Violation] {
        let previous = ctx.history.filter(|event| !event.notes.is_empty()).last()
        let current = step.notes.first()
        if previous.is_none() || current.is_none() {
            return []
        }
        let from = previous.unwrap().notes.first().unwrap().midi()
        let to = current.unwrap().midi()
        let leap = (to - from).abs()
        if leap > this.semitones {
            return [new Violation {
                message: new Text {
                    en: "the leap of {leap} semitones is wider than {limit}",
                    translations: ["ja": "{leap} 半音の跳躍は {limit} 半音より広すぎます"],
                }.arg("leap", leap).arg("limit", this.semitones),
            }]
        }
        []
    }
}

/// Tendency tones in a melody, as harmony has taught them for centuries.
///
/// A tone outside the key is heard as a line when it is approached by step (a semitone or
/// a tone away) and left by a semitone, or held. Best in the direction it was altered (C#
/// to D, Eb to D), as good as a neighbour that comes back (E, E#, E), and still a line the
/// other way, heard as its enharmonic twin (E# as F, falling to E). A leap into it or out
/// of it makes it sound like a wrong note: those are warnings. So are augmented and diminished intervals between two notes in a row (C# to F, G# down to C),
/// which outline an altered chord instead of singing through it; a chromatic semitone
/// (C to C#) is fine. The top note of each event is the melody.
/// ---ja
/// 旋律の限定進行。何世紀も和声で教えられてきたとおりに、変化音の扱いを見ます。
///
/// キー外の音は、隣の音（半音か全音）から入り、半音で離れる（または保つ）と線として聴こえます。
/// 変化した方向へ進む（C# → D、Eb → D）のが最もよく、戻ってくる刺繍音（E, E#, E）も同じくらい
/// よく、逆向きでも異名同音として聴けば線になります（E# を F と聴いて E へ下りる）。跳躍で
/// 入ったり離れたりすると間違った音に聞こえるので警告します。続く 2 音の増音程・減音程（C# → F、G# → 下の C）も、和音を歌わずにアルペジオでなぞってしまうので警告します。
/// 半音階的な半音（C → C#）は問題ありません。各イベントの最高音を旋律とみなします。
export const type TendencyTones: PhraseTheory {
    const static function init() -> This { new TendencyTones {} }

    const function check(let this, ctx: PhraseContext, step: NoteEvent) -> [Violation] {
        if ctx.key.is_none() || step.notes.is_empty() {
            return []
        }
        let key = ctx.key.unwrap()
        let note = step.notes.last().unwrap()
        let previous = sounding(ctx.history, true)
        let next = sounding(ctx.upcoming, false)
        var out: [Violation] = []
        if previous.is_some() {
            let kind = interval_kind(previous.unwrap(), note)
            if kind[0] != 0 {
                out.push(new Violation {
                    message: if kind[0] > 0 {
                        new Text {
                            en: "{from} to {to} is an augmented interval: sing through the chord instead of outlining it",
                            translations: ["ja": "{from} → {to} は増{number}度: 和音をなぞらず、線で歌う"],
                        }
                    } else {
                        new Text {
                            en: "{from} to {to} is a diminished interval: sing through the chord instead of outlining it",
                            translations: ["ja": "{from} → {to} は減{number}度: 和音をなぞらず、線で歌う"],
                        }
                    }.arg("from", previous.unwrap().name()).arg("to", note.name()).arg("number", kind[1]),
                    severity: Severity.Warning,
                })
            }
        }
        let direction = alteration(key, note.pitch())
        if direction == 0 {
            return out
        }
        if previous.is_some() && (previous.unwrap().midi() - note.midi()).abs() > 2 {
            out.push(new Violation {
                message: new Text {
                    en: "{note} is outside the key and is leapt into: come from the note next to it",
                    translations: ["ja": "キー外の {note} へ跳躍で入っている: 隣の音から入る"],
                }.arg("note", note.name()),
                severity: Severity.Warning,
            })
        }
        if next.is_some() {
            let move = next.unwrap().midi() - note.midi()
            if move.abs() > 1 {
                out.push(new Violation {
                    message: new Text {
                        en: "{note} is outside the key and leaves by a leap to {next}: hold it or move a semitone",
                        translations: ["ja": "キー外の {note} が {next} へ跳躍で離れている: 保つか半音で動かす"],
                    }.arg("note", note.name()).arg("next", next.unwrap().name()),
                    severity: Severity.Warning,
                })
            }
        }
        out
    }

    const function score(let this, ctx: PhraseContext, step: NoteEvent) -> [Reason] {
        if ctx.key.is_none() || step.notes.is_empty() {
            return []
        }
        let note = step.notes.last().unwrap()
        let direction = alteration(ctx.key.unwrap(), note.pitch())
        let previous = sounding(ctx.history, true)
        let next = sounding(ctx.upcoming, false)
        var reasons: [Reason] = []
        if direction == 0 || previous.is_none() || next.is_none() || (previous.unwrap().midi() - note.midi()).abs() > 2 {
            return reasons
        }
        let move = next.unwrap().midi() - note.midi()
        if move == direction {
            reasons.push(new Reason {
                points: 1.0,
                message: new Text {
                    en: "{note} comes by step and resolves the way it was altered, to {next}",
                    translations: ["ja": "{note} が隣から入り、変化した方向の {next} へ解決する"],
                }.arg("note", note.name()).arg("next", next.unwrap().name()),
            })
        } else if next.unwrap().midi() == previous.unwrap().midi() {
            reasons.push(new Reason {
                points: 1.0,
                message: new Text {
                    en: "{note} is a chromatic neighbour: it steps out and comes back to {next}",
                    translations: ["ja": "{note} は半音の刺繍音: 一歩出て {next} へ戻る"],
                }.arg("note", note.name()).arg("next", next.unwrap().name()),
            })
        } else if move == -direction {
            reasons.push(new Reason {
                points: 0.5,
                message: new Text {
                    en: "{note} is heard as its enharmonic twin and moves the other way, to {next}",
                    translations: ["ja": "{note} を異名同音として聴き、逆向きの {next} へ進む"],
                }.arg("note", note.name()).arg("next", next.unwrap().name()),
            })
        }
        reasons
    }
}

/// The top note of the last (or the first) event that sounds.
const function sounding(events: [NoteEvent], last: bool) -> Note? {
    let notes = events.filter(|event| !event.notes.is_empty())
    let event = if last { notes.last() } else { notes.first() }
    if event.is_none() {
        return none
    }
    event.unwrap().notes.last()
}

/// The interval from `a` to `b` by its spelling: [1, number] when augmented, [-1, number]
/// when diminished, [0, number] otherwise. A chromatic semitone (C to C#) counts as neither.
const function interval_kind(a: Note, b: Note) -> [int] {
    var steps = letter(b.pitch()) + 7 * b.octave() - letter(a.pitch()) - 7 * a.octave()
    var size = b.midi() - a.midi()
    if steps < 0 || (steps == 0 && size < 0) {
        steps = -steps
        size = -size
    }
    let generic = steps % 7
    let octaves = ((steps - generic) / 7).floor()
    let within = size - 12 * octaves
    let number = steps + 1
    if generic == 0 {
        return [0, number]
    }
    let major = [0, 2, 4, 5, 7, 9, 11][generic]
    let difference = within - major
    let perfect = generic == 3 || generic == 4
    if perfect {
        if difference == 1 { return [1, number] }
        if difference == -1 { return [-1, number] }
    } else {
        if difference == 1 { return [1, number] }
        if difference == -2 { return [-1, number] }
    }
    [0, number]
}

/// Voice leading in a chord part, checked on the notes that sound.
///
/// A chord theory sees pitch classes only: it can say that C# resolves to D, but not
/// whether the voicing has a D for it to go to. This looks at a chord part (`pump`,
/// `stabs`, or written by hand) chord change by chord change: a tone outside the key must
/// be held or move a semitone, in its own octave, and the top voice must not leap more
/// than `leap` semitones. Each is a warning.
/// ---ja
/// 鳴らす音で見る、コードパートの声部連結。
///
/// コード理論はピッチクラスしか見られないので、「C# が D へ解決する」とは言えても、配置に
/// その D があるかまでは分かりません。この理論はコードパート（`pump`、`stabs`、手書きでも可）を
/// コードが変わるたびに見て、キー外の音が同じ音域で保たれるか半音で進むか、最上声が `leap`
/// 半音より跳ばないかを確かめます。どれも警告です。
export const type VoiceLeading: PhraseTheory {
    leap: int = 7

    const static function init() -> This { new VoiceLeading {} }

    const function check(let this, ctx: PhraseContext, step: NoteEvent) -> [Violation] {
        if ctx.key.is_none() || step.notes.len() < 2 {
            return []
        }
        let previous = ctx.history.filter(|event| !event.notes.is_empty()).last()
        // only where one chord follows another without a gap
        if previous.is_none() || previous.unwrap().start + previous.unwrap().length != step.start {
            return []
        }
        let before = previous.unwrap().notes
        if before.len() == step.notes.len() && before.all(|note| step.notes.any(|other| other.midi() == note.midi())) {
            return []
        }
        let key = ctx.key.unwrap()
        var out: [Violation] = []
        for note in before {
            let direction = alteration(key, note.pitch())
            if direction == 0 {
                continue
            }
            if !step.notes.any(|next| (next.midi() - note.midi()).abs() <= 1) {
                out.push(new Violation {
                    message: new Text {
                        en: "{note} does not resolve: the next chord has no note a semitone from it",
                        translations: ["ja": "{note} が解決していない: 次のコードの配置に、半音隣か同じ高さの音がない"],
                    }.arg("note", note.name()),
                    severity: Severity.Warning,
                })
            }
        }
        let jump = (step.notes.last().unwrap().midi() - before.last().unwrap().midi()).abs()
        if jump > this.leap {
            out.push(new Violation {
                message: new Text {
                    en: "the top voice leaps {jump} semitones, from {from} to {to}",
                    translations: ["ja": "最上声が {from} から {to} へ {jump} 半音跳んでいる"],
                }.arg("jump", jump).arg("from", before.last().unwrap().name()).arg("to", step.notes.last().unwrap().name()),
                severity: Severity.Warning,
            })
        }
        out
    }
}

/// Two distances, scored apart: how far a chord is from the key, and how far the voices
/// move to reach it.
///
/// A chord with tones outside the key sounds like a journey; whether it sounds like a
/// mistake depends on the voices. When every tone of it is a semitone (or a common tone)
/// from the chord before, the ear follows the lines and hears the distance as colour:
/// "far, yet near" earns the most. Far and leaping loses points. Going on to the next
/// chord the same way earns more, and so do common tones held and a bass that walks from
/// the chord before to the next by steps and thirds. A dominant of the next chord earns its
/// own point: its leading tone rises a semitone, even if its seventh falls a whole step.
/// (Cohn's hexatonic cycles and chromatic mediants; Tymoczko's voice-leading space.)
///
/// At a `?` it builds the candidates from lines instead of from chord names: one or two
/// voices of the chord before move a semitone (or one splits into two), the bass holds or
/// climbs by thirds or steps toward the next chord, and whatever sounds is named. A
/// minor-major ninth on #IV comes out of a cliché on IV over a bass walking up the thirds
/// of II. It also offers the dominants of the next chord, plain and altered.
/// ---ja
/// 2 つの距離を別々に採点します。和音がキーからどれだけ遠いかと、声部がどれだけ動くかです。
///
/// キー外の音を含む和音は「遠くへ行った」と聴こえます。それが間違いに聞こえるかは声部次第です。
/// どの音も前のコードから半音以内（または共通音）なら、耳は線を追い、遠さを色彩として聴きます。
/// この「遠いのに近い」に最も加点し、遠いうえに跳ぶものは減点します。次のコードへも同じように
/// 進むこと、共通音を保つこと、ベースが前後のコードを 2 度・3 度で結ぶことにも加点します。
/// 次のコードへのドミナントにも 1 点を与えます。7 度の音が全音で下がっても、導音が半音で上がるからです。
/// （Cohn の六音音階系とクロマチック・メディアント、Tymoczko の声部連結空間）
///
/// `?` には、コード名からではなく線から候補を作ります。前のコードの 1〜2 声を半音動かし（または
/// 1 声を 2 つに分け）、ベースは保つか、次のコードへ 3 度か 2 度で進めて、鳴った音に名前を付けます。
/// IV の上のクリシェと、II の 3 度を上るベースから、#IV のマイナーメジャーナインスが生まれます。
/// 次のコードへのドミナント（オルタードを含む）も出します。
export const type Parsimony: ChordTheory {
    const static function init() -> This { new Parsimony {} }

    const function check(let this, ctx: ChordContext, step: ChordEvent) -> [Violation] { [] }

    const function score(let this, ctx: ChordContext, step: ChordEvent) -> [Reason] {
        if step.chord.is_none() || ctx.key.is_none() {
            return []
        }
        let chord = step.chord.unwrap()
        let far = outside(ctx.key.unwrap(), chord)
        var reasons: [Reason] = []
        let previous = ctx.history.filter(|event| event.chord.is_some()).last()
        if previous.is_some() && far >= 1 {
            let before = previous.unwrap().chord.unwrap()
            let near = farthest_move(before, chord)
            if far >= 2 && near <= 1 {
                // the farther it goes at the same smoothness, the more colour
                reasons.push(new Reason {
                    points: (1.5 + 0.25 * far.to_real()).abs(),
                    message: new Text {
                        en: "{far} tones outside the key, yet every tone is a semitone or less from {before}: far, yet near",
                        translations: ["ja": "キー外の音が {far} つあるのに、どの音も {before} から半音以内（遠いのに近い）"],
                    }.arg("far", far).arg("before", before.symbol),
                })
            } else if far >= 2 && near == 2 {
                reasons.push(new Reason {
                    points: 1.0,
                    message: new Text {
                        en: "{far} tones outside the key, each a step or less from {before}",
                        translations: ["ja": "キー外の音が {far} つ、どれも {before} から全音以内"],
                    }.arg("far", far).arg("before", before.symbol),
                })
            } else if far >= 2 {
                reasons.push(new Reason {
                    points: -1.0,
                    message: new Text {
                        en: "far from the key and the voices leap {near} semitones from {before}: it sounds like a mistake",
                        translations: ["ja": "キーから遠いうえに、{before} から {near} 半音跳ぶ声部がある（間違いに聞こえる）"],
                    }.arg("near", near).arg("before", before.symbol),
                })
            } else if near <= 1 {
                reasons.push(reason(0.5, "one tone outside the key, a semitone from the chord before: a tint",
                    "キー外の 1 音が前のコードから半音: さりげない色づけ"))
            }
        }
        if previous.is_some() && far >= 1 {
            let before = previous.unwrap().chord.unwrap()
            let shared = common_tones(before, chord)
            if shared >= 2 {
                reasons.push(new Reason {
                    points: 0.5,
                    message: new Text {
                        en: "holds {count} tones of {before} while the others move",
                        translations: ["ja": "{before} の {count} 音を保ったまま、ほかの音だけが動く"],
                    }.arg("count", shared).arg("before", before.symbol),
                })
            }
        }
        let next = ctx.upcoming.filter(|event| event.chord.is_some()).first()
        if previous.is_some() && next.is_some() {
            let from = bass_of(previous.unwrap().chord.unwrap())
            let here = bass_of(chord)
            let to = bass_of(next.unwrap().chord.unwrap())
            let rise = (here.semitone() - from.semitone() + 12) % 12
            let onward = (to.semitone() - here.semitone() + 12) % 12
            let falling = (from.semitone() - here.semitone() + 12) % 12
            let downward = (here.semitone() - to.semitone() + 12) % 12
            if rise >= 1 && rise <= 4 && onward >= 1 && onward <= 4 {
                reasons.push(new Reason {
                    points: 1.0,
                    message: new Text {
                        en: "the bass climbs {from}, {here}, {to} by steps and thirds",
                        translations: ["ja": "ベースが {from} → {here} → {to} と 2 度・3 度で上っていく"],
                    }.arg("from", from.name()).arg("here", here.name()).arg("to", to.name()),
                })
            } else if falling >= 1 && falling <= 4 && downward >= 1 && downward <= 4 {
                reasons.push(new Reason {
                    points: 1.0,
                    message: new Text {
                        en: "the bass falls {from}, {here}, {to} by steps and thirds",
                        translations: ["ja": "ベースが {from} → {here} → {to} と 2 度・3 度で下っていく"],
                    }.arg("from", from.name()).arg("here", here.name()).arg("to", to.name()),
                })
            }
        }
        if next.is_some() {
            let after = next.unwrap().chord.unwrap()
            // a dominant of the next chord: its leading tone rises a semitone into the root
            if is_dominant(chord) && (chord.root.semitone() - after.root.semitone() + 12) % 12 == 7 {
                reasons.push(new Reason {
                    points: 1.0,
                    message: new Text {
                        en: "a dominant of {next}: its leading tone {tone} rises a semitone into it",
                        translations: ["ja": "{next} へのドミナント: 導音 {tone} が半音上がって解決する"],
                    }.arg("next", after.symbol).arg("tone", chord.tones()[1].name()),
                })
            }
        }
        if next.is_some() && far >= 1 {
            let after = next.unwrap().chord.unwrap()
            // every tone of this chord, to the nearest tone of the next
            if farthest_move(after, chord) == 2 {
                reasons.push(new Reason {
                    points: 0.5,
                    message: new Text {
                        en: "every tone goes on to {next} by a step or less",
                        translations: ["ja": "次の {next} へ、全部の音が全音以内で進む"],
                    }.arg("next", after.symbol),
                })
            }
            if farthest_move(after, chord) <= 1 {
                reasons.push(new Reason {
                    points: 1.0,
                    message: new Text {
                        en: "every tone goes on to {next} by a semitone or less",
                        translations: ["ja": "次の {next} へ、全部の音が半音以内で進む"],
                    }.arg("next", after.symbol),
                })
            }
        }
        reasons
    }

    const function suggest(let this, ctx: ChordContext) -> [Chord] {
        let previous = ctx.history.filter(|event| event.chord.is_some()).last()
        if previous.is_none() {
            return []
        }
        let before = previous.unwrap().chord.unwrap()
        let following = ctx.upcoming.filter(|event| event.chord.is_some()).first()
        let next: Chord? = if following.is_some() { following.unwrap().chord } else { none }
        var out: [Chord] = []
        for chord in lines(ctx.key, before, next) {
            if !out.any(|seen| seen.symbol == chord.symbol) {
                out.push(chord)
            }
        }
        if next.is_some() {
            let dominant = next.unwrap().root.transpose(P5)
            for quality in [Dominant7, Dominant9, Dominant13, Dominant7Sus4, Dominant9Sus4, Dominant7Sharp9, Dominant7Flat13, Dominant7Flat9, Dominant7Sharp9Sharp5] {
                out.push(chord_named(ctx.key, dominant, quality, dominant))
            }
        }
        out
    }
}

/// The chords that lines make out of `before`: its upper voices with one or two moved a
/// semitone, or one split in two, over a bass that holds, takes the next root, or climbs
/// or falls toward it by thirds or steps. Only what can be named is kept.
const function lines(key: Key?, before: Chord, next: Chord?) -> [Chord] {
    let bass = if before.bass.is_some() { before.bass.unwrap() } else { before.root }
    let upper = before.tones().filter(|tone| tone.semitone() != bass.semitone())

    var voicings: [[PitchClass]] = []
    for i in 0..upper.len() {
        for by in [1, -1] {
            var moved = upper.map(|tone| tone)
            moved = replace_at(moved, i, shifted(upper[i], by))
            voicings.push(moved)
            // and one more voice split off a semitone from another
            for j in 0..moved.len() {
                for split in [1, -1] {
                    if j != i {
                        voicings.push(moved.concat([shifted(moved[j], split)]))
                    }
                }
            }
            for j in i + 1..upper.len() {
                for other in [1, -1] {
                    voicings.push(replace_at(moved, j, shifted(upper[j], other)))
                }
            }
        }
    }

    var basses: [PitchClass] = [bass]
    if next.is_some() {
        let target = next.unwrap().root
        basses.push(target)
        let gap = (target.semitone() - bass.semitone() + 12) % 12
        for step in [M3, m3, M2] {
            let middle = bass.transpose(step)
            let rest = (target.semitone() - middle.semitone() + 12) % 12
            if rest == 3 || rest == 4 || rest == 1 || rest == 2 {
                basses.push(middle)
            }
        }
        if gap == 0 {
            basses.push(bass.transpose(M7))
        }
    }

    var out: [Chord] = []
    for voices in voicings {
        for low in basses {
            let named = name_chord(key, voices.concat([low]), low)
            if named.is_some() {
                out.push(named.unwrap())
            }
        }
    }
    out
}

const function replace_at(tones: [PitchClass], index: int, tone: PitchClass) -> [PitchClass] {
    var out: [PitchClass] = []
    for k in 0..tones.len() {
        out.push(if k == index { tone } else { tones[k] })
    }
    out
}

/// Where a tense chord may stand, and for how long.
///
/// Counterpoint has always put consonance on strong beats and dissonance on weak ones: a
/// dissonance on a strong beat is either prepared (a suspension) or gone at once (an
/// appoggiatura). Harmony follows suit: a chord's tension (tones outside the key, and the
/// altered tensions b9, #9, b5, #5 and b13) belongs on the weak end of a bar and for a beat
/// or two, so that the resolution lands on the strong beat after it. A suspended chord
/// counts as prepared, so it may stand on a downbeat. In a reference track the spiced-up
/// chords lasted a beat (median) against two for the others, and 86% of them half a bar or
/// less.
///
/// A tense chord on a downbeat held longer than `beats` beats is a warning, written by hand
/// or not. At a `?` the tense chord on a weak beat, short, wins; so does a tension that
/// moves a semitone over a held root (D#7#9 to D#7b13: a cliché on the dominant), which
/// is how a tension may last longer and stay alive. It suggests those moves too.
/// ---ja
/// 緊張の強い和音をどこに、どれだけの長さで置けるか。
///
/// 対位法は昔から、協和を強拍に、不協和を弱拍に置いてきました。強拍の不協和は、前から準備
/// されている（掛留）か、すぐ消える（倚音）かのどちらかです。和声も同じで、和音の緊張（キー外の
/// 音と、b9・#9・b5・#5・b13 のオルタード・テンション）は小節の弱い後ろ側に 1〜2 拍だけ置き、
/// 解決が次の強拍に来るようにします。sus は準備された不協和とみなし、小節の頭に置けます。
/// 参考曲では、スパイスの効いたコードの長さの中央値は 1 拍（ほかは 2 拍）で、86% が半小節以下でした。
///
/// 緊張の強い和音が小節の頭から `beats` 拍より長く続くと、手書きでも警告します。`?` では、弱拍に
/// 短く置いた緊張に加点し、根音を保ったままテンションだけが半音動く形（D#7#9 → D#7b13: ドミナント
/// の上のクリシェ）にも加点します。緊張を長く保つなら、こうして中で動かし続けます。その動きも
/// 候補に出します。
export const type Placement: ChordTheory {
    beats: int = 2
    tense: int = 3

    const static function init() -> This { new Placement {} }

    const function check(let this, ctx: ChordContext, step: ChordEvent) -> [Violation] {
        if step.chord.is_none() || ctx.key.is_none() {
            return []
        }
        let chord = step.chord.unwrap()
        let level = tension(ctx.key.unwrap(), chord)
        let beat = 1 / ctx.meter.denominator()
        let downbeat = step.start == ctx.meter.bar_length() * step.measure
        if level >= this.tense && downbeat && step.length > beat * this.beats {
            return [new Violation {
                message: new Text {
                    en: "{chord} is tense ({level}) and holds the downbeat for {beats} beats: move it to the end of the bar, shorten it, or let its tensions move",
                    translations: ["ja": "{chord} は緊張が強い（{level}）のに、小節の頭から {beats} 拍続いている: 小節の後ろに寄せるか、短くするか、テンションを動かす"],
                }.arg("chord", chord.symbol).arg("level", level).arg("beats", (step.length / beat).floor()),
                severity: Severity.Warning,
            }]
        }
        []
    }

    const function score(let this, ctx: ChordContext, step: ChordEvent) -> [Reason] {
        if step.chord.is_none() || ctx.key.is_none() {
            return []
        }
        let key = ctx.key.unwrap()
        let chord = step.chord.unwrap()
        let level = tension(key, chord)
        let beat = 1 / ctx.meter.denominator()
        let downbeat = step.start == ctx.meter.bar_length() * step.measure
        var reasons: [Reason] = []
        if level >= 2 {
            if !downbeat && step.length <= beat * 2 {
                reasons.push(reason(1.0, "tension on a weak beat, for two beats or less",
                    "緊張を弱拍に、2 拍以内だけ置く"))
            } else if downbeat && step.length <= beat {
                reasons.push(reason(0.5, "tension on the downbeat, gone after a beat, like an appoggiatura",
                    "強拍の緊張だが 1 拍で抜ける（倚音のように）"))
            } else if downbeat && step.length > beat * this.beats {
                reasons.push(reason(-1.5, "tension holding the downbeat: it sticks out",
                    "強拍に緊張が居座って浮く"))
            }
            let next = ctx.upcoming.filter(|event| event.chord.is_some()).first()
            if next.is_some() {
                let after = next.unwrap()
                if after.start == ctx.meter.bar_length() * after.measure && tension(key, after.chord.unwrap()) < level {
                    reasons.push(reason(0.5, "the resolution lands on the next downbeat",
                        "解決が次の小節の頭（強拍）に来る"))
                }
            }
        }
        let previous = ctx.history.filter(|event| event.chord.is_some()).last()
        if previous.is_some() {
            let before = previous.unwrap().chord.unwrap()
            let same_root = before.root.semitone() == chord.root.semitone()
            let moving = is_dominant(before) && is_dominant(chord) && !same_tones(before, chord) && farthest_move(before, chord) <= 1
            if level >= 2 && same_root && moving {
                reasons.push(new Reason {
                    points: 1.0,
                    message: new Text {
                        en: "{before} to {chord}: the root holds and a tension moves a semitone, a cliché on the dominant",
                        translations: ["ja": "{before} → {chord}: 根音を保ったままテンションだけが半音動く（ドミナントの上のクリシェ）"],
                    }.arg("before", before.symbol).arg("chord", chord.symbol),
                })
            }
        }
        reasons
    }

    const function suggest(let this, ctx: ChordContext) -> [Chord] {
        let previous = ctx.history.filter(|event| event.chord.is_some()).last()
        if previous.is_none() || !is_dominant(previous.unwrap().chord.unwrap()) {
            return []
        }
        let root = previous.unwrap().chord.unwrap().root
        let qualities = [Dominant7Sharp9, Dominant7Flat13, Dominant7Sharp9Sharp5, Dominant7Flat9, Augmented7, Dominant7]
        qualities.map(|quality| chord_named(ctx.key, root, quality, root))
    }
}

/// The tensions a dominant may carry depend on the chord it resolves to (chord-scale
/// theory's available tensions; in classical harmony, the major ninth of V in a major key
/// and the minor ninth in a minor one).
///
/// Every tension of a dominant -- its ninth, eleventh, thirteenth and an altered fifth --
/// should be a note of the scale of the chord it moves to (its resolution a fifth below,
/// or any other chord after it): the major scale for a major target, so 9 and 13; the minor scale with its raised
/// seventh for a minor target, so b9, #9 and b13. Altered tensions announce minor: landing
/// on major after them sounds like a correction (E7#9#5 to A: G and C are A minor's, and
/// turn into G# and C# on arrival). A target without a third (sus) takes either. A
/// dominant whose tensions move over a held root (D#7#9, D#7b13) is judged against the
/// chord after it. A foreign tension is a warning, written by hand or not.
/// ---ja
/// ドミナントに付けられるテンションは、解決先の和音で決まります（コード・スケール理論の
/// アヴェイラブル・テンション。古典和声では、長調の V は長 9 度、短調の V は短 9 度）。
///
/// ドミナントのテンション（9th・11th・13th と、変化した 5 度）は、進む先の和音（根音が 5 度下の
/// 解決先に限らず、次に来る和音）の音階の音であるべきです。解決先がメジャーなら長音階なので 9 と 13、
/// マイナーなら導音を上げた短音階なので b9・#9・b13 です。オルタード・テンションは短調を予告するので、そのあとにメジャーへ
/// 着地すると「訂正」に聞こえます（E7#9#5 → A: G と C は A マイナーの音で、着地した瞬間に G# と
/// C# に変わる）。3 度のない解決先（sus）ならどちらでも構いません。根音を保ってテンションだけが
/// 動くドミナント（D#7#9 → D#7b13）は、その先の和音に対して判定します。音階にないテンションは、
/// 手書きでも警告します。
export const type AvailableTensions: ChordTheory {
    const static function init() -> This { new AvailableTensions {} }

    const function check(let this, ctx: ChordContext, step: ChordEvent) -> [Violation] {
        let judged = judge_tensions(ctx, step)
        if judged.is_none() || judged.unwrap()[0].is_empty() {
            return []
        }
        let found = judged.unwrap()
        [new Violation {
            message: new Text {
                en: "{chord} resolves to {target}, but its tensions {foreign} are not in {target}'s scale: they announce the other mode",
                translations: ["ja": "{chord} は {target} へ解決するのに、テンション {foreign} が {target} の音階にない（反対の長調・短調を予告してしまう）"],
            }.arg("chord", step.chord.unwrap().symbol).arg("target", found[1][0]).arg("foreign", found[0][0]),
            severity: Severity.Warning,
        }]
    }

    const function score(let this, ctx: ChordContext, step: ChordEvent) -> [Reason] {
        let judged = judge_tensions(ctx, step)
        if judged.is_none() {
            return []
        }
        let found = judged.unwrap()
        if !found[0].is_empty() {
            return [new Reason {
                points: -1.5,
                message: new Text {
                    en: "tensions {foreign} are not in {target}'s scale",
                    translations: ["ja": "テンション {foreign} が解決先 {target} の音階にない"],
                }.arg("foreign", found[0][0]).arg("target", found[1][0]),
            }]
        }
        if found[2][0] == "yes" {
            return [new Reason {
                points: 1.0,
                message: new Text {
                    en: "its tensions are all in the scale of {target}, where it resolves",
                    translations: ["ja": "テンションがすべて解決先 {target} の音階に収まる"],
                }.arg("target", found[1][0]),
            }]
        }
        []
    }
}

/// For a dominant and the chord it moves to: [[the foreign tensions, joined], [the target's
/// symbol], ["yes" when it has tensions at all]], or none when there is nothing to judge.
const function judge_tensions(ctx: ChordContext, step: ChordEvent) -> [[string]]? {
    if step.chord.is_none() {
        return none
    }
    let chord = step.chord.unwrap()
    if !is_dominant(chord) {
        return none
    }
    // past a dominant on the same root, whose tensions are still moving
    let ahead = ctx.upcoming.filter(|event| event.chord.is_some() && event.chord.unwrap().root.semitone() != chord.root.semitone()).first()
    if ahead.is_none() {
        return none
    }
    // where it goes, whether a fifth below or not: tensions that the chord after it
    // contradicts are corrected on arrival either way
    let target = ahead.unwrap().chord.unwrap()
    let thirds = target.quality.intervals.filter(|interval| interval.degree == 3)
    if thirds.is_empty() {
        return none
    }
    let major = thirds[0].semitones == 4
    let scale = if major { [0, 2, 4, 5, 7, 9, 11] } else { [0, 2, 3, 5, 7, 8, 10, 11] }
    var foreign: [string] = []
    var any = false
    for interval in chord.quality.intervals.concat(chord.tensions) {
        let extension = interval.degree >= 9 || (interval.degree == 5 && interval.semitones != 7)
        if !extension {
            continue
        }
        any = true
        let tone = chord.root.transpose(interval)
        if !scale.contains((tone.semitone() - target.root.semitone() + 24) % 12) {
            foreign.push(tone.name())
        }
    }
    var joined = ""
    for name in foreign {
        joined = if joined == "" { name } else { joined + ", " + name }
    }
    [if foreign.is_empty() { [] } else { [joined] }, [target.symbol], [if any { "yes" } else { "no" }]]
}

// ---- helpers ------------------------------------------------------------------

const function reason(points: real, en: string, ja: string) -> Reason {
    new Reason { points: points, message: new Text { en: en, translations: ["ja": ja] } }
}
