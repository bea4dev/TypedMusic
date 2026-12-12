//! Each rule, broken once.

mod common;

use common::{assert_one, error_kinds};
use typed_music_semantics::SemanticErrorKind as K;

// ---- names ----------------------------------------------------------------------

#[test]
fn duplicate_definitions() {
    assert_one("const A = 1\nconst A = 2", |k| matches!(k, K::DuplicateDefinition { name } if name == "A"));
    assert_one("type T { a: int, a: int }", |k| matches!(k, K::DuplicateDefinition { .. }));
}

#[test]
fn unknown_names_suggest_close_ones() {
    assert_one("const TEMPO = 1\nconst X = TEMP", |k| {
        matches!(k, K::UnknownName { name, suggestion: Some(s) } if name == "TEMP" && s == "TEMPO")
    });
    assert_one("const X: Strin = \"a\"", |k| {
        matches!(k, K::UnknownType { suggestion: Some(s), .. } if s == "string")
    });
}

#[test]
fn imports() {
    assert_one("import * from \"./missing\"", |k| matches!(k, K::ModuleNotFound { .. }));
    assert_one("import { Nothing } from \"std/theory\"", |k| matches!(k, K::ImportNameNotFound { .. }));
}

#[test]
fn types_and_values_are_not_interchangeable() {
    assert_one("const X = Chord", |k| matches!(k, K::NotAValue { .. }));
    assert_one("const A = 1\nconst X: A = 1", |k| matches!(k, K::NotAType { .. }));
    assert_one("function f(x: ChordTheory) {}", |k| matches!(k, K::InterfaceAsType { .. }));
    assert_one("type T: int {}", |k| matches!(k, K::NotAnInterface { .. }));
}

#[test]
fn generic_argument_counts() {
    assert_one("const X: Array<int, int>? = none", |k| matches!(k, K::WrongGenericArgumentCount { .. }));
    assert_one("type P<A, B = int> { a: A, b: B }\nfunction f(p: P) {}", |k| {
        matches!(k, K::WrongGenericArgumentCount { expected: 2, found: 0, .. })
    });
    assert!(error_kinds("type P<A, B = int> { a: A, b: B }\nfunction f(p: P<string>) {}").is_empty());
}

#[test]
fn alias_cycles() {
    let kinds = error_kinds("type A = B\ntype B = A");
    assert!(!kinds.is_empty() && kinds.iter().all(|k| matches!(k, K::AliasCycle { .. })), "{kinds:?}");
}

// ---- declarations ----------------------------------------------------------------

#[test]
fn receivers() {
    assert_one("function f(let this) {}", |k| matches!(k, K::ReceiverOutsideType));
    assert_one("type T { static function f(let this) {} }", |k| matches!(k, K::StaticWithReceiver));
    assert_one("function f(x) {}", |k| matches!(k, K::MissingParameterType { .. }));
    assert_one("function f(x: int, x: int) {}", |k| matches!(k, K::DuplicateParameter { .. }));
    assert_one("function f() -> This { f() }", |k| matches!(k, K::ThisTypeOutsideType));
}

#[test]
fn implementations() {
    let interface = "interface Shape { function area(let this) -> real\n function grow(var this, by: real) }\n";
    assert_one(&format!("{interface}type Sq: Shape {{ function area(let this) -> real {{ 1.0 }} }}"), |k| {
        matches!(k, K::MissingImplementation { member, .. } if member == "grow")
    });
    assert_one(
        &format!("{interface}type Sq: Shape {{ function area(let this) -> int {{ 1 }}\n function grow(var this, by: real) {{}} }}"),
        |k| matches!(k, K::ImplementationMismatch { member, .. } if member == "area"),
    );
    assert_one(
        &format!("{interface}type Sq: Shape {{ function area(let this) -> real {{ 1.0 }}\n function grow(let this, by: real) {{}} }}"),
        |k| matches!(k, K::ReceiverMismatch { member, .. } if member == "grow"),
    );
    // a default body need not be implemented, and `This` is the implementing type
    assert!(error_kinds(
        "interface Twice { function value(let this) -> int\n function twice(let this) -> int { this.value() * 2 }\n function copy(let this) -> This }\n\
         type N: Twice { n: int\n function value(let this) -> int { this.n }\n function copy(let this) -> N { this } }\n\
         function f(x: N) -> int { x.twice() + x.copy().value() }"
    )
    .is_empty());
}

#[test]
fn associated_types() {
    let interface = "interface Source { type Item\n function next(var this) -> Item? }\n";
    assert!(error_kinds(&format!(
        "{interface}type Count: Source {{ n: int\n type Item = int\n function next(var this) -> int? {{ this.n += 1; this.n }} }}\n\
         function first<S: Source>(s: S) -> S.Item? {{ var t = s; t.next() }}"
    ))
    .is_empty());
    assert_one(
        &format!("{interface}type Count: Source {{ function next(var this) -> int? {{ none }} }}"),
        |k| matches!(k, K::MissingImplementation { member, .. } if member == "Item"),
    );
}

#[test]
fn const_rules_on_declarations() {
    assert_one("const interface I { function f(let this) }", |k| {
        matches!(k, K::ConstInterfaceMemberNotConst { .. })
    });
    let kinds = error_kinds(
        "type Loose: ChordTheory {\n const static function init() -> This { new Loose {} }\n const function check(let this, ctx: ChordContext, step: ChordEvent) -> [Violation] { [] } }",
    );
    assert!(kinds.iter().any(|k| matches!(k, K::ConstInterfaceNeedsConstType { .. })), "{kinds:?}");
    assert_one("const type T { song: Song }", |k| matches!(k, K::NotConstUsable { .. }));
    assert_one("const function f(i: Instrument) {}", |k| matches!(k, K::NotConstUsable { .. }));
}

// ---- bodies ------------------------------------------------------------------------

#[test]
fn type_mismatches() {
    assert_one("const X: int = \"a\"", |k| {
        matches!(k, K::TypeMismatch { expected, found } if expected == "int" && found == "string")
    });
    assert_one("function f() -> string { 1 }", |k| matches!(k, K::TypeMismatch { .. }));
    assert_one("function f(xs: [int]) -> [string] { xs }", |k| {
        matches!(k, K::TypeMismatch { expected, found } if expected == "[string]" && found == "[int]")
    });
    // `T` goes into `T?`, and integer literals into reals
    assert!(error_kinds("const X: int? = 1\nconst Y: real = 2\nconst Z: [real?] = [1, none]").is_empty());
}

#[test]
fn numeric_promotions() {
    assert!(error_kinds("const A: rational = 1 / 4 + 2\nconst B: real = 1.5 * 2\nconst C: int = 7 % 2").is_empty());
    assert_one("const A = 1.5 + 1 / 2", |k| matches!(k, K::InvalidOperands { .. }));
    assert_one("const A: int = 1 / 2", |k| matches!(k, K::TypeMismatch { .. }));
    assert_one("const A = \"a\" - \"b\"", |k| matches!(k, K::InvalidOperands { .. }));
    assert_one("const A = !1", |k| matches!(k, K::TypeMismatch { .. }));
}

#[test]
fn inference_needs_something_to_go_on() {
    assert_one("function f() { let xs = [] }", |k| matches!(k, K::CannotInferType { name } if name == "xs"));
    assert!(error_kinds("function f() { var xs = []\n xs.push(\"a\") }").is_empty());
}

#[test]
fn members_and_fields() {
    assert_one("function f(c: Chord) -> int { c.size }", |k| {
        matches!(k, K::UnknownMember { name, .. } if name == "size")
    });
    assert_one("const V = new Violation { message: \"a\", level: 1 }", |k| matches!(k, K::UnknownField { .. }));
    assert_one("const I = new Interval { degree: 1 }", |k| {
        matches!(k, K::MissingFields { fields, .. } if fields == &vec!["semitones".to_string()])
    });
    assert_one("const X = new Key {}", |k| matches!(k, K::CannotConstruct { .. }));
    assert_one("const X = new ChordTheory {}", |k| matches!(k, K::CannotConstruct { .. }));
}

#[test]
fn calls() {
    let f = "function f(a: int, b: string = \"\") {}\n";
    assert!(error_kinds(&format!("{f}function g() {{ f(1)\n f(1, \"x\")\n f(1, b: \"y\")\n f(b: \"z\", a: 2) }}")).is_empty());
    assert_one(&format!("{f}function g() {{ f() }}"), |k| matches!(k, K::MissingArgument { name } if name == "a"));
    assert_one(&format!("{f}function g() {{ f(1, \"a\", 3) }}"), |k| matches!(k, K::ArgumentCountMismatch { .. }));
    assert_one(&format!("{f}function g() {{ f(1, c: 2) }}"), |k| matches!(k, K::UnknownArgumentName { .. }));
    assert_one(&format!("{f}function g() {{ f(b: \"x\", 1) }}"), |k| matches!(k, K::PositionalAfterNamed));
    assert_one("function g() { let x = 1\n x() }", |k| matches!(k, K::NotCallable { .. }));
    assert_one("function g() { Instrument.soundfont(\"a\").soundfont(\"b\") }", |k| {
        matches!(k, K::StaticCalledOnValue { .. })
    });
    assert_one("function g() { Chord.tones() }", |k| matches!(k, K::MethodCalledOnType { .. }));
}

#[test]
fn generic_bounds_are_checked_at_the_call() {
    let source = "interface Loud { function volume(let this) -> int }\n\
                  function loudest<T: Loud>(xs: [T]) -> int { xs.map(|x| x.volume()).len() }\n";
    assert_one(&format!("{source}function g() {{ loudest([1, 2]) }}"), |k| {
        matches!(k, K::BoundNotSatisfied { ty, bound } if ty == "int" && bound == "Loud")
    });
    // without the bound, `x.volume()` is unknown
    assert_one("function f<T>(x: T) -> int { x.volume() }", |k| matches!(k, K::UnknownMember { .. }));
}

#[test]
fn mutability() {
    assert_one("function f() { let x = 1\n x = 2 }", |k| matches!(k, K::AssignToImmutable { .. }));
    assert_one("function f(x: int) { x += 1 }", |k| matches!(k, K::AssignToImmutable { .. }));
    assert_one("function f() { let xs = [1]\n xs.push(2) }", |k| matches!(k, K::MutatingMethodOnImmutable { .. }));
    assert_one("function f() { var n = 0\n let g = || { n = 1 } }", |k| {
        matches!(k, K::MutateCapturedVariable { name } if name == "n")
    });
    assert_one("function f() { var n = [0]\n let g = |x: int| n.push(x) }", |k| {
        matches!(k, K::MutateCapturedVariable { .. })
    });
    assert_one("type C { n: int\n function set(let this) { this.n = 1 } }", |k| {
        matches!(k, K::AssignToImmutable { name } if name == "this")
    });
    assert!(error_kinds("type C { n: int\n function set(var this) { this.n = 1 } }").is_empty());
    assert_one("function f() { 1 = 2 }", |k| matches!(k, K::InvalidAssignmentTarget));
}

#[test]
fn control_flow() {
    assert_one("function f() { break }", |k| matches!(k, K::BreakOutsideLoop));
    assert_one("function f() { continue }", |k| matches!(k, K::ContinueOutsideLoop));
    assert_one("function f() -> int { return }", |k| matches!(k, K::MissingReturnValue { .. }));
    assert_one("const X = { return 1 }", |k| matches!(k, K::ReturnOutsideFunction));
    assert_one("function f() { this }", |k| matches!(k, K::ThisOutsideMethod));
    assert_one("function f() { for x in 3 {} }", |k| matches!(k, K::NotIterable { .. }));
    assert!(error_kinds("function f(c: bool) -> int { if c { return 1 } else { return 2 } }").is_empty());
    assert!(error_kinds("function f(c: bool) -> int { if c { 1 } else { 2 } }").is_empty());
    assert_one("function f(c: bool) -> int { if c { 1 } else { \"a\" } }", |k| matches!(k, K::TypeMismatch { .. }));
}

#[test]
fn const_contexts_call_only_const_functions() {
    assert_one("function now() -> int { 1 }\nconst X = now()", |k| matches!(k, K::NonConstCall { name } if name == "now"));
    // `Song` is not a const type either
    let kinds = error_kinds("const function f() { play(new Song { tracks: [] }) }");
    assert!(kinds.iter().any(|k| matches!(k, K::NonConstCall { name } if name == "play")), "{kinds:?}");
    assert_one("type Loose { a: int }\nconst X = new Loose { a: 1 }", |k| matches!(k, K::NotConstUsable { .. }));
    // a run-time function may call const ones, and a const local is checked like a constant
    assert!(error_kinds("const function one() -> int { 1 }\nfunction f() -> int { one() }").is_empty());
    assert_one("function now() -> int { 1 }\nfunction f() { const X = now() }", |k| matches!(k, K::NonConstCall { .. }));
}

#[test]
fn constants_that_need_themselves() {
    assert_one("const A = B\nconst B = A", |k| matches!(k, K::ConstTypeCycle { .. }));
    assert_one("const A: int = f()\nconst function f() -> int { A }", |k| {
        matches!(k, K::ConstEvaluationCycle { name } if name == "A")
    });
}

#[test]
fn literals() {
    assert_one("const X = 99999999999999999999", |k| matches!(k, K::InvalidIntegerLiteral));
    assert_one("const X = \"a\\q\"", |k| matches!(k, K::InvalidEscape { escape } if escape == "\\q"));
    assert!(error_kinds("const X = \"\\n\\t\\\"\\u{1F3B5}\"").is_empty());
    assert_one("const X = key\"H major\"", |k| matches!(k, K::InvalidKey { .. }));
    assert_one("const X = key\"C happy\"", |k| matches!(k, K::UnknownMode { .. }));
    assert_one("const X = chord\"V7\"", |k| matches!(k, K::InvalidChordLiteral { .. }));
    assert_one("const X = note\"E\"", |k| matches!(k, K::InvalidNoteLiteral { .. }));
    assert_one("const X = tempo\"120\"", |k| matches!(k, K::UnknownTag { .. }));
    assert!(error_kinds("const K: Key = key\"F# dorian\"\nconst C: Chord = chord\"C#m7(b9)/E\"\nconst N: Note = note\"Eb5\"").is_empty());
}

// ---- patterns --------------------------------------------------------------------

#[test]
fn matches() {
    let shape = "enum Shape { Circle(real), Square(real), Dot }\n";
    assert_one(&format!("{shape}function f(s: Shape) -> int {{ match s {{ Shape.Circle(r) => 1, Shape.Dot => 2 }} }}"), |k| {
        matches!(k, K::NonExhaustiveMatch { missing } if missing == &vec!["Shape.Square".to_string()])
    });
    assert_one(&format!("{shape}function f(s: Shape) -> int {{ match s {{ Shape.Circle(a, b) => 1, _ => 2 }} }}"), |k| {
        matches!(k, K::VariantFieldCountMismatch { expected: 1, found: 2 })
    });
    assert_one(&format!("{shape}function f(s: Shape) -> int {{ match s {{ Shape.Cube => 1, _ => 2 }} }}"), |k| {
        matches!(k, K::UnknownVariant { .. })
    });
    assert_one(&format!("{shape}function f(s: Shape) -> int {{ match s {{ _ => 1, Shape.Dot => 2 }} }}"), |k| {
        matches!(k, K::UnreachablePattern)
    });
    assert_one(&format!("{shape}function f(s: Shape) -> real {{ match s {{ Shape.Circle(x) | Shape.Square(y) => x, Shape.Dot => 0.0 }} }}"), |k| {
        matches!(k, K::OrPatternBindingMismatch)
    });
    // bare variant names of the scrutinee's enum, and bools
    assert!(error_kinds(&format!(
        "{shape}function f(s: Shape) -> real {{ match s {{ Circle(r) | Square(r) => r, Dot => 0.0 }} }}\n\
         function g(b: bool) -> int {{ match b {{ true => 1, false => 0 }} }}"
    ))
    .is_empty());
    assert_one("function g(b: bool) -> int { match b { true => 1 } }", |k| matches!(k, K::NonExhaustiveMatch { .. }));
    assert_one("function g(n: int) -> int { match n { 1 => 1, 2 => 2 } }", |k| matches!(k, K::NonExhaustiveMatch { .. }));
}

#[test]
fn generic_enums_infer_their_arguments() {
    let source = "enum Maybe<T> { Just(T), Nothing }\n\
                  function get(m: Maybe<int>) -> int { match m { Maybe.Just(x) => x, Maybe.Nothing => 0 } }\n\
                  function make() -> Maybe<string> { Maybe.Just(\"a\") }\n";
    assert!(error_kinds(source).is_empty());
    assert_one(&format!("{source}function bad() -> Maybe<string> {{ Maybe.Just(1) }}"), |k| matches!(k, K::TypeMismatch { .. }));
}

// ---- music ---------------------------------------------------------------------------

#[test]
fn bars_must_fill_the_meter() {
    assert_one("const C = chords in C major, 3/4 { | C:2 | }", |k| {
        matches!(k, K::MeasureLengthMismatch { expected, found } if expected == "3/4" && found == "1/2")
    });
    assert_one("const C = chords in C major { | C:1 Dm | }", |k| matches!(k, K::NoRoomInMeasure));
    // the first bar may be short, as a pickup; the others must be full
    assert!(error_kinds("const P = phrase in C major { | C4:4 D4 | E4:1 | }").is_empty());
    assert_one("const P = phrase in C major { | C4:4 D4 | E4:2 | }", |k| {
        matches!(k, K::MeasureLengthMismatch { expected, found } if expected == "1" && found == "1/2")
    });
    assert!(error_kinds("const P = phrase in C major { | C4:4 | D4:1 | }").is_empty());
    assert_one("const P = phrase in C major { | C4:2 D4:2 E4:4 | }", |k| matches!(k, K::MeasureLengthMismatch { .. }));
    assert!(error_kinds("const P = phrase in C major, 6/8 { | (3 C4:8 D4 E4) F4:2 | (2 G4:4 A4) | }").is_empty());
    assert_one("const C = chords in C major { | % | }", |k| matches!(k, K::RepeatWithoutMeasure));
}

#[test]
fn note_values_and_meters() {
    assert_one("const C = chords in C major { | C:3 | }", |k| matches!(k, K::InvalidNoteValue { .. }));
    assert_one("const C = chords in C major, 4/3 { | C | }", |k| matches!(k, K::InvalidMeter));
    assert_one("const P = phrase in C major, octave 12 { | 1:1 | }", |k| matches!(k, K::InvalidOctave));
}

#[test]
fn degrees_need_a_key() {
    assert_one("const C = chords 4/4 { | I | }", |k| matches!(k, K::DegreeWithoutKey));
    assert_one("const P = phrase { | 1:1 | }", |k| matches!(k, K::DegreeWithoutKey));
    assert!(error_kinds("const C = chords in C major { | I | }\nconst P = phrase over C { | 1:1 | }").is_empty());
    assert_one("const C = chords in C major { | C/V | }", |k| matches!(k, K::InvalidSlash));
}

#[test]
fn contexts() {
    assert_one("const C = chords in C major, octave 4 { | C | }", |k| matches!(k, K::ContextItemNotAllowed { item: "octave" }));
    assert_one("const C = chords in C major, in D major { | C | }", |k| matches!(k, K::DuplicateContextItem { item: "in" }));
    assert_one("const C = chords in C happy { | C | }", |k| matches!(k, K::UnknownMode { .. }));
    assert_one("const K = 1\nconst C = chords in K { | C | }", |k| matches!(k, K::TypeMismatch { .. }));
    assert_one("const K = 1\nconst P = phrase over K { | C4:1 | }", |k| matches!(k, K::TypeMismatch { .. }));
    assert_one("const C = chords in C major { | C | G |}\nconst P = phrase over C { | C4:1 | }", |k| {
        matches!(k, K::MeasureCountMismatch { phrase: 1, chords: 2 })
    });
}

#[test]
fn notes() {
    assert_one("const P = phrase in C major { | C4:2~ D4:2 | }", |k| matches!(k, K::TieToDifferentPitch));
    assert_one("const P = phrase in C major { | C4:1~ | }", |k| matches!(k, K::TieWithoutNextNote));
    assert!(error_kinds("const P = phrase in C major { | [C4 E4]:2~ [E4 C4]:2 | }").is_empty());
    assert_one("const P = phrase in C major { | @loud C4:1 | }", |k| matches!(k, K::UnknownDynamic { .. }));
    assert_one("const P = phrase in C major { | @200 C4:1 | }", |k| matches!(k, K::InvalidVelocity));
    assert_one("const P = phrase in C major { | C4:1^wiggle | }", |k| matches!(k, K::UnknownArticulation { .. }));
    assert_one("const P = phrase in C major { | (1 C4:1) | }", |k| matches!(k, K::InvalidTuplet));
    assert_one("const P = phrase in C major { | { 1 } | }", |k| matches!(k, K::TypeMismatch { .. }));
}

#[test]
fn theories() {
    assert_one("const chords C: Violation = chords in C major { | C | }", |k| {
        matches!(k, K::TheoryNotImplemented { interface, .. } if interface == "ChordTheory")
    });
    assert_one("import * from \"std/theory\"\nconst phrase P: InKey = phrase in C major { | C4:1 | }", |k| {
        matches!(k, K::TheoryNotImplemented { interface, .. } if interface == "PhraseTheory")
    });
    assert_one("import * from \"std/theory\"\nfunction f() { let chords c: InKey = chords in C major { | C | } }", |k| {
        matches!(k, K::TheoriesRequireConst)
    });
    assert_one("const chords C = phrase in C major { | C4:1 | }", |k| matches!(k, K::TypeMismatch { .. }));
}

// ---- more of the language ------------------------------------------------------------

#[test]
fn local_functions() {
    assert!(error_kinds(
        "function f() -> int {\n function twice<T>(x: T, g: function(T) -> T) -> T { g(g(x)) }\n twice(1, |n| n + 1) }"
    )
    .is_empty());
    // a local function sees neither the locals nor the generics around it
    assert_one("function f() { let a = 1\n function g() -> int { a } }", |k| {
        matches!(k, K::UnknownName { name, .. } if name == "a")
    });
    assert_one("function f() { function g() {} }\nfunction h() { g() }", |k| {
        matches!(k, K::UnknownName { name, .. } if name == "g")
    });
}

#[test]
fn static_functions_through_bounds() {
    let source = "import * from \"std/theory\"\n\
                  const function make<T: ChordTheory>() -> T { T.init() }\n\
                  const type Mine: ChordTheory {\n\
                    const static function init() -> This { This.fresh() }\n\
                    const static function fresh() -> Mine { new Mine {} }\n\
                    const function check(let this, ctx: ChordContext, step: ChordEvent) -> [Violation] { [] } }\n\
                  const A: InKey = make::<InKey>()\n\
                  const B = make::<Mine>()\n";
    assert!(error_kinds(source).is_empty(), "{:?}", error_kinds(source));
    assert_one(&format!("{source}const C = make::<int>()"), |k| {
        matches!(k, K::BoundNotSatisfied { ty, bound } if ty == "int" && bound == "ChordTheory")
    });
}

#[test]
fn explicit_generic_arguments() {
    let source = "const function id<T>(x: T) -> T { x }\n";
    assert!(error_kinds(&format!("{source}const A: string = id::<string>(\"a\")")).is_empty());
    assert_one(&format!("{source}const A = id::<string>(1)"), |k| matches!(k, K::TypeMismatch { .. }));
    assert_one(&format!("{source}const A = id::<string, int>(\"a\")"), |k| {
        matches!(k, K::WrongGenericArgumentCount { .. })
    });
}

#[test]
fn const_generic_parameters() {
    let source = "const type Grid<const N: int> { cells: [int] }\nconst SIZE = 4\n";
    assert!(error_kinds(&format!("{source}function f(g: Grid<4>) -> Grid<4> {{ g }}\nfunction h(g: Grid<SIZE>) -> Grid<SIZE> {{ g }}")).is_empty());
    assert_one(&format!("{source}function f(g: Grid<4>) -> Grid<3> {{ g }}"), |k| {
        matches!(k, K::TypeMismatch { expected, found } if expected == "Grid<3>" && found == "Grid<4>")
    });
    assert_one(&format!("{source}function f(g: Grid<int>) {{}}"), |k| matches!(k, K::ExpectedConstArgument));
}

#[test]
fn indexing_and_ranges() {
    assert!(error_kinds("function f(xs: [string]) -> string { xs[0] }\nfunction g() -> int { var n = 0\n for i in 0..10 { n += i }\n n }").is_empty());
    assert_one("function f(xs: [string]) -> string { xs[\"a\"] }", |k| matches!(k, K::TypeMismatch { .. }));
    assert_one("function f(x: int) -> int { x[0] }", |k| matches!(k, K::NotIndexable { .. }));
}

#[test]
fn optionals() {
    assert!(error_kinds("function f(x: int?) -> int { if x == none { 0 } else { x.unwrap() } }\nfunction g(x: int?) -> int { x.unwrap_or(3) }").is_empty());
    assert_one("function f(x: int?) -> int { x }", |k| {
        matches!(k, K::TypeMismatch { expected, found } if expected == "int" && found == "int?")
    });
}
