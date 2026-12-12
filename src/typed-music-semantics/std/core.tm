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

const type unit

const type bool {
    const function to_string(let this) -> string
}

const type int {
    const function abs(let this) -> int
    const function min(let this, other: int) -> int
    const function max(let this, other: int) -> int
    const function to_real(let this) -> real
    const function to_rational(let this) -> rational
    const function to_string(let this) -> string
}

/// An exact fraction. `/` between two `int`s yields one, so note values stay exact.
const type rational {
    const function numerator(let this) -> int
    const function denominator(let this) -> int
    const function floor(let this) -> int
    const function to_real(let this) -> real
    const function to_string(let this) -> string
}

const type real {
    const function abs(let this) -> real
    const function floor(let this) -> int
    const function round(let this) -> int
    const function to_string(let this) -> string
}

const type string {
    const function len(let this) -> int
    const function is_empty(let this) -> bool
    const function contains(let this, part: string) -> bool
    const function to_string(let this) -> string
}

/// `[T]`
const type Array<T> {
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

/// `T?`: a value, or `none`.
const type Optional<T> {
    const function is_some(let this) -> bool
    const function is_none(let this) -> bool
    /// Stops the evaluation when the value is `none`.
    const function unwrap(let this) -> T
    const function unwrap_or(let this, fallback: T) -> T
}

/// `start..end`, end excluded.
const type Range {
    const function len(let this) -> int
    const function contains(let this, value: int) -> bool
}

// ============================================================================
// music values
// ============================================================================

/// The distance between two pitches: the scale step it spans and its size.
const type Interval {
    degree: int
    semitones: int
}

/// `C` / `F#` / `Bb`: a pitch without an octave.
const type PitchClass {
    /// 0 for C up to 11 for B.
    const function semitone(let this) -> int
    const function transpose(let this, by: Interval) -> PitchClass
    const function name(let this) -> string
    /// This pitch class in an octave: `C.at(4)` is middle C.
    const function at(let this, octave: int) -> Note
}

/// `Eb5`: a pitch class in an octave.
const type Note {
    const function pitch(let this) -> PitchClass
    const function octave(let this) -> int
    /// The MIDI note number: 60 is C4.
    const function midi(let this) -> int
    const function transpose(let this, by: Interval) -> Note
    const function name(let this) -> string
}

const enum Mode {
    Major, Minor, Ionian, Dorian, Phrygian, Lydian, Mixolydian, Aeolian, Locrian,
    HarmonicMinor, MelodicMinor
}

/// `key"Cb major"` / `in Cb major`
const type Key {
    const function tonic(let this) -> PitchClass
    const function mode(let this) -> Mode
    /// The pitch of a scale degree, 1 to 7.
    const function degree(let this, degree: int) -> PitchClass
    const function contains(let this, pitch: PitchClass) -> bool
}

/// `4/4`
const type Meter {
    const function numerator(let this) -> int
    const function denominator(let this) -> int
    /// The length of one bar in whole notes: `3/4` for 3/4.
    const function bar_length(let this) -> rational
}

/// What a chord symbol body (`m7`, `maj9`, ...) means: the symbols that spell it and the
/// intervals above the root. The chord symbols in a progression are matched against the
/// `ChordQuality` constants in scope.
const type ChordQuality {
    symbols: [string]
    intervals: [Interval]
}

const type Chord {
    root: PitchClass
    quality: ChordQuality
    tensions: [Interval]
    /// The bass of a slash chord.
    bass: PitchClass?
    /// The symbol as written.
    symbol: string
    const function tones(let this) -> [PitchClass]
    const function contains(let this, pitch: PitchClass) -> bool
}

/// One chord of a progression, placed in time. Lengths and positions are in whole notes.
const type ChordEvent {
    /// `none` for a `?` placeholder.
    chord: Chord?
    start: rational
    length: rational
    /// The bar, counted from 0.
    measure: int
    /// Written with `!`: the transition into it is not checked.
    unchecked: bool
}

/// One note, chord, rest or placeholder of a phrase, placed in time.
const type NoteEvent {
    /// Empty for a rest or a placeholder.
    notes: [Note]
    placeholder: bool
    start: rational
    length: rational
    measure: int
    /// 0 to 127.
    velocity: int
    articulations: [string]
    /// Tied to the next event.
    tied: bool
    unchecked: bool
}

/// The value of a `chords { ... }` literal.
const type Chords {
    const function key(let this) -> Key?
    const function meter(let this) -> Meter
    const function events(let this) -> [ChordEvent]
    /// The number of bars.
    const function len(let this) -> int
    const function transpose(let this, by: Interval) -> Chords

    /// Every chord as one block, in close position upwards from its root in `octave`;
    /// the bass of a slash chord an octave lower. Each note keeps pointing at the chord
    /// symbol it comes from.
    const function block(let this, octave: int = 3, velocity: int = 72) -> Phrase
}

/// The value of a `phrase { ... }` literal.
const type Phrase {
    const function key(let this) -> Key?
    const function meter(let this) -> Meter
    const function events(let this) -> [NoteEvent]
    /// The length in whole notes.
    const function length(let this) -> rational
    const function transpose(let this, by: Interval) -> Phrase
    /// This phrase, then `next` right after it.
    const function then(let this, next: Phrase) -> Phrase
    /// This phrase `times` times over.
    const function repeat(let this, times: int) -> Phrase
    /// A phrase made of events. `start`s are from the start of the phrase, in whole notes;
    /// the phrase lasts until its last event ends.
    const static function from_events(events: [NoteEvent], meter: Meter, key: Key? = none) -> Phrase
}

// ============================================================================
// theories
// ============================================================================

/// How much a violation matters: an `Error` is a clear mistake and stops the program from
/// being played; a `Warning` is worth a second look.
const enum Severity { Error, Warning }

const type Violation {
    message: string
    severity: Severity = Severity.Error
}

/// What a chord theory sees of the progression around the chord it checks.
const type ChordContext {
    key: Key?
    meter: Meter
    /// The chords before the one being checked, oldest first.
    history: [ChordEvent]
    /// The chords after it.
    upcoming: [ChordEvent]
}

/// What a phrase theory sees of the phrase around the note it checks.
const type PhraseContext {
    key: Key?
    meter: Meter
    /// The chord sounding under the note, from `over`.
    chord: ChordEvent?
    history: [NoteEvent]
    upcoming: [NoteEvent]
}

/// A theory a chord progression is checked against: `const chords X: Theory = ...`.
/// A bare type name in that position stands for `Theory.init()`.
const interface ChordTheory {
    const static function init() -> This
    const function check(let this, ctx: ChordContext, step: ChordEvent) -> [Violation]
    /// Higher is better. Ranks the suggestions for a `?`.
    const function score(let this, ctx: ChordContext, step: ChordEvent) -> real { 0.0 }
    /// Candidates for a `?`.
    const function suggest(let this, ctx: ChordContext) -> [Chord] { [] }
}

/// A theory a phrase is checked against: `const phrase X: Theory = ...`.
const interface PhraseTheory {
    const static function init() -> This
    const function check(let this, ctx: PhraseContext, step: NoteEvent) -> [Violation]
    const function score(let this, ctx: PhraseContext, step: NoteEvent) -> real { 0.0 }
    const function suggest(let this, ctx: PhraseContext) -> [Note] { [] }
}

// ============================================================================
// playback (run time only)
// ============================================================================

type Instrument {
    static function soundfont(path: string, program: int = 0) -> Instrument
    static function sine() -> Instrument
}

type Track {
    instrument: Instrument
    phrase: Phrase
    /// 0.0 to 1.0.
    volume: real = 1.0
    /// Shown by players and written into MIDI files.
    name: string = ""
}

type Song {
    /// Quarter notes per minute.
    tempo: int = 120
    tracks: [Track]
}

/// Hands the song to whoever runs the program: a player, an editor, a file.
function play(song: Song)
function print(text: string)
