//! A program that uses most of the language, and analyses cleanly.

pub static SONG: &str = r#"
import * from "std/interval"
import { InKey, MaxLeap } from "std/theory"

// ---- a theory of our own ----
const type NoRepeat: ChordTheory {
    strictness: int = 1

    const static function init() -> This { new NoRepeat {} }

    const function check(let this, ctx: ChordContext, step: ChordEvent) -> [Violation] {
        var violations: [Violation] = []
        let previous = ctx.history.last()
        if previous.is_some() && this.strictness > 0 {
            let before = previous.unwrap().chord
            if before.is_some() && step.chord.is_some() {
                if before.unwrap().symbol == step.chord.unwrap().symbol {
                    violations.push(new Violation { message: "the same chord twice" })
                }
            }
        }
        violations
    }
}

const function strict(level: int) -> NoRepeat {
    new NoRepeat { strictness: level }
}

// ---- generics ----
interface Scored {
    function score(let this) -> int
}

type Pair<A, B = int> {
    first: A
    second: B

    function swap(let this) -> Pair<B, A> {
        new Pair { first: this.second, second: this.first }
    }
}

type Counter: Scored {
    count: int = 0

    function bump(var this) { this.count += 1 }
    function score(let this) -> int { this.count }
}

function best<T>(xs: [T]) -> T? where T: Scored {
    var best: T? = none
    var best_score = 0
    for x in xs {
        if x.score() > best_score {
            best = x
            best_score = x.score()
        }
    }
    best
}

function map<T, U>(xs: [T], f: function(T) -> U) -> [U] {
    var result = []
    for x in xs { result.push(f(x)) }
    result
}

enum Shape {
    Circle(real)
    Square(real)
    Dot
}

function area(shape: Shape) -> real {
    match shape {
        Shape.Circle(r) => 3.14 * r * r,
        Shape.Square(side) => side * side,
        Shape.Dot => 0.0
    }
}

function describe(mode: Mode) -> string {
    match mode {
        Mode.Major | Mode.Ionian => "bright",
        Mode.Minor | Mode.Aeolian => "dark"
        _ => "modal"
    }
}

type Beat = rational

// ---- music ----
const KEY = key"Cb major"

const chords MAIN: NoRepeat + InKey + (strict(3)) = chords in KEY, 4/4 {
    | Cb | Cbdim7 | !Bbm7 Eb | Dm7:2. Gaug7:4 |
    | ? | % | C#m7(b9)/E | #IVmM9 bVII7 |
}

const chords SUB: InKey = chords in C# minor, 3/4 { | C#m | ? | V7/V | Im | }

const phrase MOTIF = phrase in C major, octave 5 {
    | 1:4 3 5 1' | b7, ?:2. |
}

const phrase MELODY: MaxLeap + new MaxLeap { semitones: 7 } = phrase over MAIN {
    | @mf Eb5:4 Gb5:8 Ab5 Bb5:2^ten | (3 Cb6:8 Bb5 Ab5) Gb5:2. |
    | r:4 [Cb5 Eb5 Gb5]:2.~ | [Cb5 Eb5 Gb5]:4 { MOTIF.transpose(M2) } |
    | !Fb5:1^accent^stacc | @96 ?:1 |
    | % | r:1 | Cb5:1 | Cb5:1 |
}

const PICKUP = phrase in G major { | 5:8 6 | 1':2 7:4 6 | 5:1 | }

const LENGTH: Beat = 3 / 4

function main() {
    let piano = Instrument.soundfont("assets/piano.sf2", program: 0)
    let doubled = map([1, 2, 3], |x| x * 2)
    let names = doubled.map(|x| x.to_string())
    let total: real = 1 + 2.5
    let half = 1 / 2 + LENGTH
    var counter = new Counter {}
    counter.bump()
    let top = best([counter, new Counter { count: 3 }])
    let pair = new Pair { first: "a", second: 1 }.swap()
    let ok = !(total < 10.0) || names.len() != 3 && half > 1 / 4
    var count = 0
    count += 1
    while count < 4 { count = count + 1 }
    for i in 0..4 { print(i.to_string()) }
    let shape = Shape.Circle(2.0)
    print(describe(Mode.Major) + area(shape).to_string())
    let tracks = [new Track { instrument: piano, phrase: MELODY }]
    play(new Song { tempo: 120, tracks: tracks })
}
"#;
