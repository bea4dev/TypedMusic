// std/core: the prelude, imported into every module.
//
// Two things are special about the std modules:
// - A function declared here without a body is an *intrinsic*: the evaluator implements
//   it. Everywhere else a function needs a body.
// - The primitive types are ordinary declarations here, so that their methods can be
//   declared like any other. `[T]` is `Array<T>`, `T?` is `Optional<T>`, and `a..b` is a
//   `Range`. These, and the music values the literals produce, cannot be built with `new`.

// ============================================================================
// primitives
// ============================================================================

export const type unit

export const type bool {
    const function to_string(let this) -> string
}

export const type int {
    const function abs(let this) -> int
    const function min(let this, other: int) -> int
    const function max(let this, other: int) -> int
    const function to_real(let this) -> real
    const function to_rational(let this) -> rational
    const function to_string(let this) -> string
}

/// An exact fraction. `/` between two `int`s yields one, so note values stay exact.
/// ---ja
/// 正確な分数。`int` 同士の `/` はこれになるので、音価が誤差なく保たれます。
export const type rational {
    const function numerator(let this) -> int
    const function denominator(let this) -> int
    const function floor(let this) -> int
    const function to_real(let this) -> real
    const function to_string(let this) -> string
}

export const type real {
    const function abs(let this) -> real
    const function floor(let this) -> int
    const function round(let this) -> int
    const function to_string(let this) -> string
}

export const type string {
    const function len(let this) -> int
    const function is_empty(let this) -> bool
    const function contains(let this, part: string) -> bool
    const function to_string(let this) -> string
}

/// `[T]`
/// ---ja
/// `[T]`
export const type Array<T> {
    const function len(let this) -> int
    const function is_empty(let this) -> bool
    const function get(let this, index: int) -> T?
    const function first(let this) -> T?
    const function last(let this) -> T?
    const function contains(let this, value: T) -> bool
    const function push(var this, value: T)
    const function pop(var this) -> T?
    const function concat(let this, other: [T]) -> [T]
    const function map<U>(let this, f: function(T) -> U) -> [U]
    const function filter(let this, f: function(T) -> bool) -> [T]
    const function any(let this, f: function(T) -> bool) -> bool
    const function all(let this, f: function(T) -> bool) -> bool
}

/// `[K: V]`: values found by their keys, in the order the keys were first written.
/// `["ja": "...", "de": "..."]`; `[:]` is the empty map.
/// ---ja
/// `[K: V]`: キーから値を引く表。キーを最初に書いた順に並びます。
/// `["ja": "...", "de": "..."]`、`[:]` は空の Map です。
export const type Map<K, V> {
    const function len(let this) -> int
    const function is_empty(let this) -> bool
    const function get(let this, key: K) -> V?
    const function contains_key(let this, key: K) -> bool
    /// Adds the entry, or replaces the value of a key already there.
    /// ---ja
    /// 要素を加えます。キーがすでにあればその値を置き換えます。
    const function insert(var this, key: K, value: V)
    const function remove(var this, key: K) -> V?
    const function keys(let this) -> [K]
    const function values(let this) -> [V]
}

/// `T?`: a value, or `none`.
/// ---ja
/// `T?`: 値、または `none`。
export const type Optional<T> {
    const function is_some(let this) -> bool
    const function is_none(let this) -> bool
    /// Stops the evaluation when the value is `none`.
    /// ---ja
    /// 値が `none` なら評価を止めます。
    const function unwrap(let this) -> T
    const function unwrap_or(let this, fallback: T) -> T
}

/// `start..end`, end excluded.
/// ---ja
/// `start..end`。`end` は含みません。
export const type Range {
    const function len(let this) -> int
    const function contains(let this, value: int) -> bool
}

// ============================================================================
// music values
// ============================================================================

/// The distance between two pitches: the scale step it spans and its size.
/// ---ja
/// 2 つの音の隔たり: またがる音階の度数と、その大きさ（半音数）。
export const type Interval {
    degree: int
    semitones: int
}

/// `C` / `F#` / `Bb`: a pitch without an octave.
/// ---ja
/// `C` / `F#` / `Bb`: オクターブを持たない音名。
export const type PitchClass {
    /// 0 for C up to 11 for B.
    /// ---ja
    /// C の 0 から B の 11 まで。
    const function semitone(let this) -> int
    const function transpose(let this, by: Interval) -> PitchClass
    const function name(let this) -> string
    /// This pitch class in an octave: `C.at(4)` is middle C.
    /// ---ja
    /// この音名をあるオクターブに置いた音。`C.at(4)` は中央のド。
    const function at(let this, octave: int) -> Note
}

/// `Eb5`: a pitch class in an octave.
/// ---ja
/// `Eb5`: オクターブに置かれた音名。
export const type Note {
    const function pitch(let this) -> PitchClass
    const function octave(let this) -> int
    /// The MIDI note number: 60 is C4.
    /// ---ja
    /// MIDI のノート番号。60 が C4。
    const function midi(let this) -> int
    const function transpose(let this, by: Interval) -> Note
    const function name(let this) -> string
}

export const enum Mode {
    Major, Minor, Ionian, Dorian, Phrygian, Lydian, Mixolydian, Aeolian, Locrian,
    HarmonicMinor, MelodicMinor
}

/// `key"Cb major"` / `in Cb major`
/// ---ja
/// `key"Cb major"` / `in Cb major`
export const type Key {
    const function tonic(let this) -> PitchClass
    const function mode(let this) -> Mode
    /// The pitch of a scale degree, 1 to 7.
    /// ---ja
    /// 音階の度数（1 〜 7）の音名。
    const function degree(let this, degree: int) -> PitchClass
    const function contains(let this, pitch: PitchClass) -> bool
}

/// `4/4`
/// ---ja
/// `4/4`
export const type Meter {
    const function numerator(let this) -> int
    const function denominator(let this) -> int
    /// The length of one bar in whole notes: `3/4` for 3/4.
    /// ---ja
    /// 1 小節の長さ（全音符単位）。3/4 拍子なら `3/4`。
    const function bar_length(let this) -> rational
}

/// What a chord symbol body (`m7`, `maj9`, ...) means: the symbols that spell it and the
/// intervals above the root. The chord symbols in a progression are matched against the
/// `ChordQuality` constants in scope.
/// ---ja
/// コードシンボルの本体（`m7`、`maj9` など）の意味: それを表す綴りと、ルートからの音程。
/// 進行の中のコードシンボルは、スコープにある `ChordQuality` 定数と照らし合わされます。
export const type ChordQuality {
    symbols: [string]
    intervals: [Interval]
}

export const type Chord {
    root: PitchClass
    quality: ChordQuality
    tensions: [Interval]
    /// The bass of a slash chord.
    /// ---ja
    /// 分数コードのベース。
    bass: PitchClass?
    /// The symbol as written.
    /// ---ja
    /// 書かれたとおりのシンボル。
    symbol: string
    const function tones(let this) -> [PitchClass]
    const function contains(let this, pitch: PitchClass) -> bool
}

/// One chord of a progression, placed in time. Lengths and positions are in whole notes.
/// ---ja
/// 時間の上に置かれた、進行の 1 コード。長さと位置は全音符単位です。
export const type ChordEvent {
    /// `none` for a `?` placeholder.
    /// ---ja
    /// `?` のプレースホルダーでは `none`。
    chord: Chord?
    start: rational
    length: rational
    /// The bar, counted from 0.
    /// ---ja
    /// 小節。0 から数えます。
    measure: int
    /// Written with `!`: the transition into it is not checked.
    /// ---ja
    /// `!` 付きで書かれたもの: そこへの進行は検査されません。
    unchecked: bool
}

/// One note, chord, rest or placeholder of a phrase, placed in time.
/// ---ja
/// 時間の上に置かれた、フレーズの 1 音・和音・休符・プレースホルダー。
export const type NoteEvent {
    /// Empty for a rest or a placeholder.
    /// ---ja
    /// 休符とプレースホルダーでは空。
    notes: [Note]
    placeholder: bool
    start: rational
    length: rational
    measure: int
    /// 0 to 127.
    /// ---ja
    /// 0 〜 127。
    velocity: int
    articulations: [string]
    /// Tied to the next event.
    /// ---ja
    /// 次のイベントとタイでつながっています。
    tied: bool
    unchecked: bool
}

/// The value of a `chords { ... }` literal.
/// ---ja
/// `chords { ... }` リテラルの値。
export const type Chords {
    const function key(let this) -> Key?
    const function meter(let this) -> Meter
    const function events(let this) -> [ChordEvent]
    /// The number of bars.
    /// ---ja
    /// 小節数。
    const function len(let this) -> int
    const function transpose(let this, by: Interval) -> Chords

    /// Every chord as one block, in close position upwards from its root in `octave`;
    /// the bass of a slash chord an octave lower. Each note keeps pointing at the chord
    /// symbol it comes from.
    /// ---ja
    /// すべてのコードを、`octave` のルートから上へ密集配置したブロックにします。
    /// 分数コードのベースは 1 オクターブ下。各音は元のコードシンボルを指したままです。
    const function block(let this, octave: int = 3, velocity: int = 72) -> Phrase
}

/// The value of a `phrase { ... }` literal.
/// ---ja
/// `phrase { ... }` リテラルの値。
export const type Phrase {
    const function key(let this) -> Key?
    const function meter(let this) -> Meter
    const function events(let this) -> [NoteEvent]
    /// The length in whole notes.
    /// ---ja
    /// 長さ（全音符単位）。
    const function length(let this) -> rational
    const function transpose(let this, by: Interval) -> Phrase
    /// This phrase, then `next` right after it.
    /// ---ja
    /// このフレーズのすぐ後に `next` を続けます。
    const function then(let this, next: Phrase) -> Phrase
    /// This phrase `times` times over.
    /// ---ja
    /// このフレーズを `times` 回繰り返します。
    const function repeat(let this, times: int) -> Phrase
    /// A phrase made of events. `start`s are from the start of the phrase, in whole notes;
    /// the phrase lasts until its last event ends.
    /// ---ja
    /// イベントから作るフレーズ。`start` はフレーズの先頭から全音符単位で数え、
    /// フレーズは最後のイベントが終わるまで続きます。
    const static function from_events(events: [NoteEvent], meter: Meter, key: Key? = none) -> Phrase
}

// ============================================================================
// text
// ============================================================================

/// Words for people to read, in English and in the other languages given. Where a `Text`
/// is wanted, a plain string literal is one: `"the leap is too wide"`. The language is
/// picked where the text is shown, by the editor or the command line.
///
/// ```
/// new Text {
///     en: "a leap of {n} semitones is too wide",
///     translations: ["ja": "{n} 半音の跳躍は広すぎます"],
/// }.arg("n", leap)
/// ```
/// ---ja
/// 人が読む言葉。英語と、与えられたほかの言語で書きます。`Text` が求められる場所では
/// 普通の文字列リテラル `"the leap is too wide"` もそのまま `Text` になります。
/// どの言語で見せるかは、表示する側（エディタやコマンドライン）が決めます。
export const type Text {
    en: string
    /// By language code: `"ja"`, `"pt-BR"`.
    /// ---ja
    /// 言語コードごと: `"ja"`、`"pt-BR"`。
    translations: Map<string, string> = [:]

    /// Fills `{name}` with the value, in English and in every translation; a `Text`
    /// value fills each language with its own words.
    /// ---ja
    /// 英語とすべての翻訳の `{name}` を値で埋めます。値が `Text` なら、
    /// 各言語をその言語の言葉で埋めます。
    const function arg<T>(let this, name: string, value: T) -> Text

    /// The words for a language code, or English when there is no translation for it.
    /// ---ja
    /// その言語コードの言葉。翻訳がなければ英語。
    const function localized(let this, language: string) -> string {
        this.translations.get(language).unwrap_or(this.en)
    }
}

// ============================================================================
// theories
// ============================================================================

/// How much a violation matters: an `Error` is a clear mistake and stops the program from
/// being played; a `Warning` is worth a second look.
/// ---ja
/// 違反の重さ: `Error` は明らかな誤りで、プログラムは再生されません。
/// `Warning` は見直す価値があるもの。
export const enum Severity { Error, Warning }

/// What a theory says about a chord or a note.
/// ---ja
/// 理論がコードや音について言うこと。
export const type Violation {
    message: Text
    severity: Severity = Severity.Error
}

/// One reason a theory gives for a score: how many points (more is better, below zero
/// counts against) and why. The `?` quick fixes show them next to each candidate.
/// ---ja
/// 理論が点数に付ける理由のひとつ: 何点か（多いほど良く、0 未満は減点）と、その理由。
/// `?` の修正案では、候補ごとにこれが並びます。
export const type Reason {
    points: real
    message: Text
}

/// What a chord theory sees of the progression around the chord it checks.
/// ---ja
/// コード理論から見える、検査するコードの周りの進行。
export const type ChordContext {
    key: Key?
    meter: Meter
    /// The chords before the one being checked, oldest first.
    /// ---ja
    /// 検査するコードより前のコード。古い順。
    history: [ChordEvent]
    /// The chords after it.
    /// ---ja
    /// その後のコード。
    upcoming: [ChordEvent]
}

/// What a phrase theory sees of the phrase around the note it checks.
/// ---ja
/// フレーズ理論から見える、検査する音の周りのフレーズ。
export const type PhraseContext {
    key: Key?
    meter: Meter
    /// The chord sounding under the note, from `over`.
    /// ---ja
    /// その音の下で鳴っているコード（`over` から）。
    chord: ChordEvent?
    history: [NoteEvent]
    upcoming: [NoteEvent]
}

/// A theory a chord progression is checked against: `const chords X: Theory = ...`.
/// A bare type name in that position stands for `Theory.init()`.
/// ---ja
/// コード進行を検査する理論: `const chords X: Theory = ...`。
/// この位置に型名だけを書くと `Theory.init()` の意味になります。
export const interface ChordTheory {
    const static function init() -> This
    const function check(let this, ctx: ChordContext, step: ChordEvent) -> [Violation]
    /// Why the chord deserves points (or loses them). Ranks the candidates for a `?`: the
    /// one with the most points in all comes first, its reasons shown beside it.
    /// ---ja
    /// そのコードが点を得る（または失う）理由。`?` の候補はこれで順位が付き、
    /// 合計点の最も高いものが先頭に、理由と一緒に並びます。
    const function score(let this, ctx: ChordContext, step: ChordEvent) -> [Reason] { [] }
    /// Candidates for a `?`.
    /// ---ja
    /// `?` の候補。
    const function suggest(let this, ctx: ChordContext) -> [Chord] { [] }
}

/// A theory a phrase is checked against: `const phrase X: Theory = ...`.
/// ---ja
/// フレーズを検査する理論: `const phrase X: Theory = ...`。
export const interface PhraseTheory {
    const static function init() -> This
    const function check(let this, ctx: PhraseContext, step: NoteEvent) -> [Violation]
    const function score(let this, ctx: PhraseContext, step: NoteEvent) -> [Reason] { [] }
    const function suggest(let this, ctx: PhraseContext) -> [Note] { [] }
}

// ============================================================================
// playback (run time only)
// ============================================================================

export type Instrument {
    static function soundfont(path: string, program: int = 0) -> Instrument
    static function sine() -> Instrument
}

export type Track {
    instrument: Instrument
    phrase: Phrase
    /// 0.0 to 1.0.
    /// ---ja
    /// 0.0 〜 1.0。
    volume: real = 1.0
    /// Shown by players and written into MIDI files.
    /// ---ja
    /// プレイヤーに表示され、MIDI ファイルにも書かれます。
    name: string = ""
}

export type Song {
    /// Quarter notes per minute.
    /// ---ja
    /// 1 分あたりの 4 分音符の数。
    tempo: int = 120
    tracks: [Track]
}

/// Hands the song to whoever runs the program: a player, an editor, a file.
/// ---ja
/// プログラムを実行している側（プレイヤー、エディタ、ファイル）に曲を渡します。
export function play(song: Song)
export function print(text: string)
