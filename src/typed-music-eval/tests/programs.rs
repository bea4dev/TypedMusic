//! Programs that run: what they print and play.

mod common;

use common::{output, render, run, score};
use typed_music_diagnostics::Severity;

#[test]
fn arithmetic() {
    let printed = output(
        r#"
function main() {
    print((1 + 2 * 3).to_string())
    print((7 / 2).to_string())
    print((1 / 2 + 1 / 3).to_string())
    print((7 % 3).to_string())
    print((-7 % 3).to_string())
    let half: real = 1.0 / 2.0
    print(half.to_string())
    print((2.5 * 2.0).to_string())
    print(("a" + "b").to_string())
    print((3 / 4 < 1).to_string())
    print((10 / 4).floor().to_string())
    print((1.5).round().to_string())
    print((-3).abs().to_string())
}
"#,
    );
    assert_eq!(
        printed,
        ["7", "7/2", "5/6", "1", "2", "0.5", "5.0", "ab", "true", "2", "2", "3"]
    );
}

#[test]
fn control_flow() {
    let printed = output(
        r#"
function collatz(n: int) -> int {
    var steps = 0
    var current = n
    while current != 1 {
        if current % 2 == 0 { current = (current / 2).floor() } else { current = 3 * current + 1 }
        steps += 1
    }
    steps
}

function first_over(xs: [int], limit: int) -> int? {
    for x in xs {
        if x > limit { return x }
    }
    none
}

function main() {
    print(collatz(6).to_string())
    var total = 0
    for i in 0..10 {
        if i == 3 { continue }
        if i == 6 { break }
        total += i
    }
    print(total.to_string())
    print(first_over([1, 5, 9], 4).unwrap_or(0).to_string())
    print(first_over([1, 2], 4).unwrap_or(-1).to_string())
}
"#,
    );
    assert_eq!(printed, ["8", "12", "5", "-1"]);
}

#[test]
fn values_are_copied() {
    let printed = output(
        r#"
type Counter {
    count: int = 0
    function bump(var this) { this.count += 1 }
}

type Box { counter: Counter }

function main() {
    var a = new Counter {}
    var b = a
    b.bump()
    b.bump()
    print(a.count.to_string() + " " + b.count.to_string())

    var xs = [1, 2]
    let ys = xs
    xs.push(3)
    print(xs.len().to_string() + " " + ys.len().to_string())

    var boxed = new Box { counter: new Counter { count: 5 } }
    boxed.counter.bump()
    boxed.counter.count += 10
    print(boxed.counter.count.to_string())

    var grid = [[1, 2], [3, 4]]
    grid[1][0] = 30
    print(grid[1][0].to_string() + " " + grid[0][0].to_string())
}
"#,
    );
    assert_eq!(printed, ["0 2", "3 2", "16", "30 1"]);
}

#[test]
fn closures_capture_copies() {
    let printed = output(
        r#"
function apply(f: function(int) -> int, x: int) -> int { f(x) }

function main() {
    var base = 10
    let add = |x: int| x + base
    base = 100
    print(apply(add, 1).to_string())
    let doubled = [1, 2, 3].map(|x| x * 2)
    print(doubled.len().to_string() + " " + doubled[2].to_string())
    print([1, 2, 3].filter(|x| x > 1).len().to_string())
    print([1, 2, 3].any(|x| x == 2).to_string() + " " + [1, 2, 3].all(|x| x > 1).to_string())
    let names = [3, 4].map(|x| x.to_string())
    print(names[0] + names[1])
}
"#,
    );
    assert_eq!(printed, ["11", "3 6", "2", "true false", "34"]);
}

#[test]
fn interfaces_dispatch_on_the_value() {
    let printed = output(
        r#"
interface Named {
    function name(let this) -> string
    function greet(let this) -> string { "hello " + this.name() }
    static function make() -> This
}

type Dog: Named {
    function name(let this) -> string { "dog" }
    static function make() -> This { new Dog {} }
}

type Cat: Named {
    lives: int = 9
    function name(let this) -> string { "cat" }
    function greet(let this) -> string { "meow" }
    static function make() -> This { new Cat {} }
}

function greet_all<T>(xs: [T]) -> string where T: Named {
    var out = ""
    for x in xs { out = out + x.greet() + ";" }
    out
}

function fresh<T: Named>() -> string { T.make().name() }

function main() {
    print(greet_all([new Dog {}, new Dog {}]))
    print(greet_all([new Cat {}]))
    print(fresh::<Cat>() + fresh::<Dog>())
}
"#,
    );
    assert_eq!(printed, ["hello dog;hello dog;", "meow;", "catdog"]);
}

#[test]
fn enums_and_patterns() {
    let printed = output(
        r#"
enum Shape {
    Circle(int)
    Rect(int, int)
    Dot
}

function describe(shape: Shape) -> string {
    match shape {
        Shape.Circle(0) => "point",
        Shape.Circle(r) => "circle " + r.to_string(),
        Shape.Rect(w, h) => (w * h).to_string(),
        Dot => "dot"
    }
}

function kind(n: int) -> string {
    match n {
        0 => "zero",
        1 | 2 | 3 => "small",
        -1 => "minus one",
        _ => "big"
    }
}

function main() {
    print(describe(Shape.Circle(0)) + "," + describe(Shape.Circle(2)) + "," + describe(Shape.Rect(2, 3)) + "," + describe(Shape.Dot))
    print(kind(0) + "," + kind(2) + "," + kind(-1) + "," + kind(7))
    let make = Shape.Circle
    print(describe(make(5)))
    let mode = key"A minor".mode()
    print(match mode { Mode.Minor => "minor", _ => "other" })
}
"#,
    );
    assert_eq!(
        printed,
        ["point,circle 2,6,dot", "zero,small,minus one,big", "circle 5", "minor"]
    );
}

#[test]
fn generic_types() {
    let printed = output(
        r#"
type Pair<A, B> {
    first: A
    second: B
    function swap(let this) -> Pair<B, A> { new Pair { first: this.second, second: this.first } }
}

function main() {
    let pair = new Pair { first: "a", second: 1 }.swap()
    print(pair.first.to_string() + pair.second)
}
"#,
    );
    assert_eq!(printed, ["1a"]);
}

#[test]
fn constants_are_evaluated_once_in_order() {
    let printed = output(
        r#"
const BASE = 4
const DOUBLE = BASE * 2
const NAMES = ["a", "b"].concat(["c"])
const function square(x: int) -> int { x * x }
const AREA = square(DOUBLE)

function main() {
    print(AREA.to_string() + NAMES.len().to_string())
}
"#,
    );
    assert_eq!(printed, ["643"]);
}

#[test]
fn music_values() {
    let printed = output(
        r#"
import * from "std/interval"

function main() {
    let key = key"Eb major"
    print(key.degree(3).name() + " " + key.degree(7).name())
    print(note"B4".transpose(m2).name() + " " + note"C4".midi().to_string())
    let chord = chord"D7(b9)/F#"
    var names = ""
    for tone in chord.tones() { names = names + tone.name() + " " }
    print(names + chord.bass.unwrap().name())
    let c = note"C4".pitch()
    print(chord.contains(c).to_string() + " " + chord.quality.symbols[0])
    print(c.transpose(P5).name() + " " + note"Bb0".pitch().at(3).midi().to_string())
}
"#,
    );
    assert_eq!(
        printed,
        ["G D", "C5 60", "D F# A C Eb F#", "true 7", "G 58"]
    );
}

#[test]
fn the_sample_song_runs_with_its_placeholders_filled() {
    let song = common::song::SONG
        .replace("| ? | % |", "| Fb | Gb |")
        .replace("| C#m | ? |", "| C#m | F#m |")
        .replace("| b7, ?:2. |", "| 7:4 5:2. |")
        .replace("@96 ?:1", "@96 Gb5:1");
    let (program, outcome, host) = run(&song);
    let errors: Vec<_> = outcome
        .diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.severity == Severity::Error)
        .collect();
    assert!(errors.is_empty(), "{}", render(&program, &outcome.diagnostics));
    assert!(outcome.ran);
    assert_eq!(host.output, ["0", "1", "2", "3", "bright12.56"]);
    assert_eq!(host.scores.len(), 1);
    let score = &host.scores[0];
    assert_eq!(score.tempo, 120);
    match &score.tracks[0].instrument {
        typed_music_eval::InstrumentSpec::SoundFont { path, program } => {
            assert_eq!(path, "assets/piano.sf2");
            assert_eq!(*program, 0);
        }
        other => panic!("{other:?}"),
    }
    // the four InKey warnings stay; they do not stop the song
    let warnings = outcome
        .diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.message.key == "evaluation.theory_violation")
        .count();
    assert_eq!(warnings, 4);
}

#[test]
fn a_phrase_plays_at_its_positions() {
    let score = score(
        r#"
const phrase TUNE = phrase in C major, 3/4 {
    | 5:8 6 | 1':2 7:4 | (3 1:8 2 3) 4:2 | % |
}

function main() {
    play(new Song { tempo: 90, tracks: [new Track { instrument: Instrument.sine(), phrase: TUNE, name: "tune" }] })
}
"#,
    );
    let notes: Vec<(String, u8)> = score.tracks[0]
        .notes
        .iter()
        .map(|note| (note.start.to_string(), note.key))
        .collect();
    // the pickup bar is a quarter long, so the first full bar starts at 1/4
    assert_eq!(
        notes,
        [
            ("0", 67),
            ("1/8", 69),
            ("1/4", 72),
            ("3/4", 71),
            ("1", 60),
            ("13/12", 62),
            ("7/6", 64),
            ("5/4", 65),
            ("7/4", 60),
            ("11/6", 62),
            ("23/12", 64),
            ("2", 65),
        ]
        .map(|(start, key)| (start.to_string(), key))
    );
    assert_eq!(score.tracks[0].name, "tune");
    assert_eq!(score.length.to_string(), "5/2");
    assert_eq!(score.meter, (3, 4));
    // 90 quarter notes a minute: a whole note lasts 8/3 seconds
    assert!((score.duration_seconds() - 2.5 * 240.0 / 90.0).abs() < 1e-9);
}

#[test]
fn maps() {
    let printed = output(
        r#"
const NAMES: Map<string, string> = ["ja": "王道進行", "en": "Royal road"]

function main() {
    var counts: Map<string, int> = [:]
    counts.insert("C", 1)
    counts.insert("G", 2)
    counts.insert("C", 3)
    print(counts.len().to_string())
    print(counts.get("C").unwrap().to_string())
    print(counts.get("F").is_none().to_string())
    print(counts.remove("G").unwrap().to_string())
    print(counts.contains_key("G").to_string())
    print(NAMES.get("ja").unwrap_or("?"))
    print(NAMES.keys().len().to_string())
    let same = ["a": 1, "b": 2] == ["b": 2, "a": 1]
    print(same.to_string())
}
"#,
    );
    assert_eq!(printed, ["2", "3", "true", "2", "false", "王道進行", "2", "true"]);
}
