use crate::{
    TypedMusicAST,
    ast::{
        BinaryOperator, BindingAnnotation, BindingKind, ChordAtom, ChordMeasure, ChordRoot,
        ContextItem, DynamicValue, ElseBranch, Expression, GenericArg, GenericParam,
        InterfaceMember, KeySpec, Letter, Literal, MusicKind, Mutability, PhraseAtom, PhraseItem,
        PhraseMeasure, Statement, Theory, Tone, TopItem, TypeDefinition, TypeMember, TypeRef,
    },
    error::ParseErrorKind,
};

static SAMPLE: &str = r#"
import * from "std/theory"
import { Piano, Strings as Str } from "std/instrument"

// ---- std side ----
type Interval { degree: int, semitones: int }
const m3 = new Interval { degree: 3, semitones: 3 }

const Dominant7 = new ChordQuality { symbols: ["7"], intervals: [P1, M3, P5, m7] }

const interface Theory {
    const static function init() -> This
    const function check(let this, ctx: Context, step: Step) -> [Violation]
    const function score(let this, ctx: Context, step: Step) -> Score
    const function suggest(let this, ctx: Context) -> [Candidate]?
}

interface Transposable: Clone {
    type Output: Scored
    function transpose(var this, by: Interval) -> This
    function best<T>(let this, xs: [T]) -> T? where T: Scored, T.Output: Clone
}

const type FunctionalHarmony: Theory {
    strictness: int = 1
    const static function init() -> This {
        return new FunctionalHarmony { strictness: 1 }
    }
    const function check(let this, ctx: Context, step: Step) -> [Violation] {
        var violations: [Violation] = []
        for previous in ctx.history {
            if previous.role == step.role && this.strictness > 0 {
                violations.push(new Violation { message: "static harmony" })
            } else if previous.root >= step.root {
                continue
            } else {
                break
            }
        }
        return violations
    }
}

type Pair<A, B = int, const N: int = 4> where A: Clone {
    first: A,
    second: B,
}

type Beat = rational

enum Mode { Major, Minor, Dorian }
enum Option<T> {
    Some(T)
    None
}

// ---- user side ----
const KEY = key"Cb major"

const chords MAIN: FunctionalHarmony + new VoiceLeading { max_leap: 5 } + (strict(3)) = chords in KEY, 4/4 {
    | Cb | Cbdim7 | !Bbm7 Eb | Dm7:2. Gaug7:4 |
    | ? | % | C#m7(b9)/E | #IVmM9 bVII7 |
}

const chords SUB: FunctionalHarmony = chords in C# minor, 3/4 { | C#m | ? | }

const phrase MOTIF = phrase in C major, octave 5 {
    | 1:4 3 5 1' | b7, ?:2. |
}

const phrase MELODY: AvoidNote = phrase over MAIN {
    | @mf Eb5:4 Gb5:8 Ab5 Bb5:2^ten | (3 Cb6:8 Bb5 Ab5) Gb5:2. |
    | r:4 [Cb5 Eb5 Gb5]:2.~ | [Cb5 Eb5 Gb5]:4 { MOTIF.transpose(M2) } |
    | !Fb5:1^accent^stacc | @96 ?:1 |
}

function map<T, U>(xs: [T], f: function(T) -> U) -> [U] {
    let result = []
    for x in xs { result.push(f(x)) }
    result
}

function describe(mode: Mode) -> string {
    match mode {
        Mode.Major | Mode.Dorian => "bright",
        Mode.Minor => "dark"
        _ => "unknown"
    }
}

function main() {
    let piano = Instrument.soundfont("assets/piano.sf2", program: 0)
    let doubled = map(
        [1, 2, 3],
        |x: int| x * 2,
    )
    let total = 1 +
        2 * -3 / 4 % 5
    let ok = !(total < 10) || doubled.len() != 3 && count..4 == range
    var count = 0
    count += parse::<int>("1")
    while count < 4 { count = count + 1 }
    let tracks = [new Track { instrument: piano, phrase: MELODY }]
    play(new Song {
        tempo: 120,
        tracks: tracks,
    })
    play(|| none)
}
"#;

fn parse_ok(source: &str) -> TypedMusicAST {
    let ast = TypedMusicAST::parse(source);
    assert!(
        ast.errors().is_empty(),
        "unexpected errors: {:#?}",
        ast.errors()
            .iter()
            .map(|error| (
                error.kind,
                ast.text(&error.span).to_string(),
                error.span.clone()
            ))
            .collect::<Vec<_>>()
    );
    ast
}

fn error_kinds(source: &str) -> Vec<ParseErrorKind> {
    TypedMusicAST::parse(source)
        .errors()
        .iter()
        .map(|error| error.kind)
        .collect()
}

#[test]
fn sample_parses_without_errors() {
    let ast = parse_ok(SAMPLE);
    assert_eq!(ast.ast().items.len(), 20);
}

#[test]
fn every_prefix_terminates() {
    // Every prefix is broken input; the parser must still finish and keep spans in range.
    let mut end = 0;
    while end <= SAMPLE.len() {
        if SAMPLE.is_char_boundary(end) {
            let ast = TypedMusicAST::parse(&SAMPLE[..end]);
            for error in ast.errors() {
                assert!(error.span.start <= error.span.end && error.span.end <= end);
            }
        }
        end += 1;
    }
}

#[test]
fn every_single_deletion_terminates() {
    for (index, char) in SAMPLE.char_indices() {
        let mut source = String::with_capacity(SAMPLE.len());
        source.push_str(&SAMPLE[..index]);
        source.push_str(&SAMPLE[index + char.len_utf8()..]);
        TypedMusicAST::parse(source);
    }
}

fn binding<'a>(ast: &'a TypedMusicAST, name: &str) -> &'a crate::ast::Binding<'a, 'a> {
    ast.ast()
        .items
        .iter()
        .find_map(|item| match item {
            TopItem::Binding(binding) if binding.name.as_ref().unwrap().value == name => {
                Some(*binding)
            }
            _ => None,
        })
        .unwrap()
}

#[test]
fn chords_binding() {
    let ast = parse_ok(SAMPLE);
    let main = binding(&ast, "MAIN");

    assert_eq!(main.kind.value, BindingKind::Const);
    assert_eq!(main.music_kind.as_ref().unwrap().value, MusicKind::Chords);

    let Some(BindingAnnotation::Theories(theories)) = &main.annotation else {
        panic!("expected theories");
    };
    assert_eq!(theories.len(), 3);
    assert!(
        matches!(&theories[0], Theory::Type { path, .. } if path.segments[0].value == "FunctionalHarmony")
    );
    assert!(matches!(&theories[1], Theory::New(_)));
    assert!(matches!(&theories[2], Theory::Expression(_)));

    let Ok(Expression::Chords(chords)) = &main.value else {
        panic!("expected a chords literal");
    };
    let context = chords.context.as_ref().unwrap();
    assert!(matches!(
        &context.items[0],
        ContextItem::Key { key: Ok(KeySpec::Path(path)), .. } if path.segments[0].value == "KEY"
    ));
    assert!(matches!(&context.items[1], ContextItem::Meter(meter) if meter.numerator.value == "4"));

    let rows = chords.rows.as_ref().unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].measures.len(), 4);

    let ChordMeasure::Chords { items, .. } = &rows[0].measures[2] else {
        panic!("expected chords");
    };
    assert_eq!(items.len(), 2);
    assert!(items[0].unchecked.is_some());
    let Ok(ChordAtom::Symbol(symbol)) = &items[0].chord else {
        panic!("expected a chord symbol");
    };
    assert_eq!(symbol.text.value, "Bbm7");
    assert_eq!(symbol.body.value, "m7");

    let ChordMeasure::Chords { items, .. } = &rows[0].measures[3] else {
        panic!("expected chords");
    };
    let duration = items[0].duration.as_ref().unwrap();
    assert_eq!(duration.value.as_ref().unwrap().value, "2");
    assert_eq!(duration.dots, 1);

    assert!(
        matches!(&rows[1].measures[0], ChordMeasure::Chords { items, .. }
        if matches!(items[0].chord, Ok(ChordAtom::Placeholder(_))))
    );
    assert!(matches!(&rows[1].measures[1], ChordMeasure::Repeat(_)));

    let ChordMeasure::Chords { items, .. } = &rows[1].measures[2] else {
        panic!("expected chords");
    };
    let Ok(ChordAtom::Symbol(symbol)) = &items[0].chord else {
        panic!("expected a chord symbol");
    };
    assert_eq!(symbol.text.value, "C#m7(b9)/E");
    assert_eq!(symbol.tensions.as_ref().unwrap().value, "b9");
    assert!(symbol.slash.is_some());

    let ChordMeasure::Chords { items, .. } = &rows[1].measures[3] else {
        panic!("expected chords");
    };
    assert!(matches!(&items[0].chord, Ok(ChordAtom::Symbol(symbol))
        if matches!(symbol.root, ChordRoot::Degree(ref degree) if degree.degree == 4 && degree.accidental == 1)));
}

#[test]
fn literal_key() {
    let ast = parse_ok(SAMPLE);
    let sub = binding(&ast, "SUB");
    let Ok(Expression::Chords(chords)) = &sub.value else {
        panic!("expected a chords literal");
    };
    let ContextItem::Key {
        key: Ok(KeySpec::Literal { tonic, mode, .. }),
        ..
    } = &chords.context.as_ref().unwrap().items[0]
    else {
        panic!("expected a literal key");
    };
    assert_eq!(tonic.letter, Letter::C);
    assert_eq!(tonic.accidental, 1);
    assert_eq!(mode.value, "minor");
}

#[test]
fn phrase_binding() {
    let ast = parse_ok(SAMPLE);
    let melody = binding(&ast, "MELODY");
    let Ok(Expression::Phrase(phrase)) = &melody.value else {
        panic!("expected a phrase literal");
    };
    assert!(matches!(
        &phrase.context.as_ref().unwrap().items[0],
        ContextItem::Over { progression: Ok(path), .. } if path.segments[0].value == "MAIN"
    ));

    let rows = phrase.rows.as_ref().unwrap();
    assert_eq!(rows.len(), 3);

    let PhraseMeasure::Items { items, .. } = &rows[0].measures[0] else {
        panic!("expected items");
    };
    assert!(matches!(&items[0], PhraseItem::Dynamic(dynamic)
        if matches!(&dynamic.value, Ok(DynamicValue::Name(name)) if name.value == "mf")));
    assert_eq!(items.len(), 5);
    let PhraseItem::Note(last) = &items[4] else {
        panic!("expected a note");
    };
    assert_eq!(last.articulations.len(), 1);
    assert_eq!(last.articulations[0].as_ref().unwrap().value, "ten");

    let PhraseMeasure::Items { items, .. } = &rows[0].measures[1] else {
        panic!("expected items");
    };
    let PhraseItem::Tuplet(tuplet) = &items[0] else {
        panic!("expected a tuplet");
    };
    assert_eq!(tuplet.count.value, "3");
    assert_eq!(tuplet.items.len(), 3);

    let PhraseMeasure::Items { items, .. } = &rows[1].measures[0] else {
        panic!("expected items");
    };
    assert!(
        matches!(&items[0], PhraseItem::Note(note) if matches!(note.atom, Ok(PhraseAtom::Rest(_))))
    );
    let PhraseItem::Note(chord) = &items[1] else {
        panic!("expected a chord");
    };
    assert!(matches!(&chord.atom, Ok(PhraseAtom::Chord { tones, .. }) if tones.len() == 3));
    assert!(chord.tie.is_some());
    assert_eq!(chord.duration.as_ref().unwrap().dots, 1);

    let PhraseMeasure::Items { items, .. } = &rows[1].measures[1] else {
        panic!("expected items");
    };
    assert!(matches!(&items[1], PhraseItem::Embed(_)));

    let PhraseMeasure::Items { items, .. } = &rows[2].measures[0] else {
        panic!("expected items");
    };
    let PhraseItem::Note(note) = &items[0] else {
        panic!("expected a note");
    };
    assert!(note.unchecked.is_some());
    assert_eq!(note.articulations.len(), 2);

    let PhraseMeasure::Items { items, .. } = &rows[2].measures[1] else {
        panic!("expected items");
    };
    assert!(matches!(&items[0], PhraseItem::Dynamic(dynamic)
        if matches!(&dynamic.value, Ok(DynamicValue::Velocity(velocity)) if velocity.value == "96")));
    assert!(
        matches!(&items[1], PhraseItem::Note(note) if matches!(note.atom, Ok(PhraseAtom::Placeholder(_))))
    );
}

#[test]
fn degree_notes() {
    let ast = parse_ok(SAMPLE);
    let motif = binding(&ast, "MOTIF");
    let Ok(Expression::Phrase(phrase)) = &motif.value else {
        panic!("expected a phrase literal");
    };
    let context = phrase.context.as_ref().unwrap();
    assert!(
        matches!(&context.items[1], ContextItem::Octave { octave: Ok(octave), .. } if octave.value == "5")
    );

    let rows = phrase.rows.as_ref().unwrap();
    let PhraseMeasure::Items { items, .. } = &rows[0].measures[0] else {
        panic!("expected items");
    };
    let degrees: Vec<_> = items
        .iter()
        .map(|item| match item {
            PhraseItem::Note(note) => match &note.atom {
                Ok(PhraseAtom::Tone(Tone::Degree(degree))) => (degree.degree, degree.octave_shift),
                other => panic!("expected a degree, got {other:?}"),
            },
            other => panic!("expected a note, got {other:?}"),
        })
        .collect();
    assert_eq!(degrees, [(1, 0), (3, 0), (5, 0), (1, 1)]);

    let PhraseMeasure::Items { items, .. } = &rows[0].measures[1] else {
        panic!("expected items");
    };
    assert!(matches!(&items[0], PhraseItem::Note(note)
        if matches!(&note.atom, Ok(PhraseAtom::Tone(Tone::Degree(degree))) if degree.accidental == -1 && degree.octave_shift == -1)));
}

#[test]
fn interfaces_receivers_and_statics() {
    let ast = parse_ok(SAMPLE);
    let theory = ast
        .ast()
        .items
        .iter()
        .find_map(|item| match item {
            TopItem::Interface(interface) if interface.name.as_ref().unwrap().value == "Theory" => {
                Some(*interface)
            }
            _ => None,
        })
        .unwrap();
    assert!(theory.modifiers.const_keyword.is_some());

    let members = theory.members.as_ref().unwrap();
    assert_eq!(members.len(), 4);

    let InterfaceMember::Function(init) = &members[0] else {
        panic!("expected a function");
    };
    assert!(init.modifiers.const_keyword.is_some());
    assert!(init.modifiers.static_keyword.is_some());
    assert!(init.body.is_none());
    assert!(matches!(init.return_type, Some(Ok(TypeRef::This(_)))));
    assert!(init.params.as_ref().unwrap().receiver.is_none());

    let InterfaceMember::Function(check) = &members[1] else {
        panic!("expected a function");
    };
    let params = check.params.as_ref().unwrap();
    assert_eq!(
        params.receiver.as_ref().unwrap().mutability.value,
        Mutability::Immutable
    );
    assert_eq!(params.params.len(), 2);

    let InterfaceMember::Function(suggest) = &members[3] else {
        panic!("expected a function");
    };
    assert!(matches!(
        suggest.return_type,
        Some(Ok(TypeRef::Optional { .. }))
    ));

    let transposable = ast
        .ast()
        .items
        .iter()
        .find_map(|item| match item {
            TopItem::Interface(interface)
                if interface.name.as_ref().unwrap().value == "Transposable" =>
            {
                Some(*interface)
            }
            _ => None,
        })
        .unwrap();
    let members = transposable.members.as_ref().unwrap();
    assert!(matches!(&members[0], InterfaceMember::AssociatedType(_)));
    let InterfaceMember::Function(transpose) = &members[1] else {
        panic!("expected a function");
    };
    assert_eq!(
        transpose
            .params
            .as_ref()
            .unwrap()
            .receiver
            .as_ref()
            .unwrap()
            .mutability
            .value,
        Mutability::Mutable
    );
    let InterfaceMember::Function(best) = &members[2] else {
        panic!("expected a function");
    };
    assert_eq!(best.where_clause.unwrap().predicates.len(), 2);
}

#[test]
fn generic_types() {
    let ast = parse_ok(SAMPLE);
    let pair = ast
        .ast()
        .items
        .iter()
        .find_map(|item| match item {
            TopItem::Type(declaration) if declaration.name.as_ref().unwrap().value == "Pair" => {
                Some(*declaration)
            }
            _ => None,
        })
        .unwrap();

    let params = pair.generic_params.unwrap().params;
    assert_eq!(params.len(), 3);
    assert!(matches!(
        &params[1],
        GenericParam::Type {
            default: Some(Ok(_)),
            ..
        }
    ));
    assert!(matches!(
        &params[2],
        GenericParam::Const {
            default: Some(Ok(_)),
            ..
        }
    ));

    let TypeDefinition::Nominal {
        where_clause, body, ..
    } = &pair.definition
    else {
        panic!("expected a nominal type");
    };
    assert!(where_clause.is_some());
    assert_eq!(body.unwrap().members.len(), 2);
    assert!(matches!(body.unwrap().members[0], TypeMember::Field(_)));

    let harmony = ast
        .ast()
        .items
        .iter()
        .find_map(|item| match item {
            TopItem::Type(declaration)
                if declaration.name.as_ref().unwrap().value == "FunctionalHarmony" =>
            {
                Some(*declaration)
            }
            _ => None,
        })
        .unwrap();
    let TypeDefinition::Nominal {
        bounds: Some(Ok(_)),
        body: Some(body),
        ..
    } = &harmony.definition
    else {
        panic!("expected bounds and a body");
    };
    assert_eq!(body.members.len(), 3);
}

#[test]
fn const_generic_arguments() {
    let ast = parse_ok("const x: Grid<3, { N * 2 }, -1, int> = 0");
    let TopItem::Binding(binding) = &ast.ast().items[0] else {
        panic!("expected a binding");
    };
    let Some(BindingAnnotation::Type(Ok(TypeRef::Path {
        generic_args: Some(args),
        ..
    }))) = &binding.annotation
    else {
        panic!("expected generic arguments");
    };
    assert_eq!(args.args.len(), 4);
    assert!(matches!(args.args[0], GenericArg::Const(_)));
    assert!(matches!(
        args.args[1],
        GenericArg::Const(Expression::Block(_))
    ));
    assert!(matches!(
        args.args[2],
        GenericArg::Const(Expression::Unary(_))
    ));
    assert!(matches!(args.args[3], GenericArg::Type(_)));
}

fn main_statements(ast: &TypedMusicAST) -> &[Statement<'_, '_>] {
    ast.ast()
        .items
        .iter()
        .find_map(|item| match item {
            TopItem::Function(function) if function.name.as_ref().unwrap().value == "main" => {
                Some(function.body.unwrap().statements)
            }
            _ => None,
        })
        .unwrap()
}

#[test]
fn operator_precedence_and_line_breaks() {
    let ast = parse_ok("function main() {\n    let x = 1 +\n        2 * 3\n}");
    let Statement::Binding(binding) = &main_statements(&ast)[0] else {
        panic!("expected a binding");
    };
    let Ok(Expression::Binary(add)) = &binding.value else {
        panic!("expected a binary expression");
    };
    assert_eq!(add.operator.value, BinaryOperator::Add);
    assert!(
        matches!(&add.right, Ok(Expression::Binary(multiply)) if multiply.operator.value == BinaryOperator::Multiply)
    );
}

#[test]
fn greater_equal_is_rejoined() {
    let ast = parse_ok("function main() { a >= b; c > d }");
    let statements = main_statements(&ast);
    assert!(
        matches!(&statements[0], Statement::Expression(Expression::Binary(binary))
        if binary.operator.value == BinaryOperator::GreaterThanOrEqual)
    );
    assert!(
        matches!(&statements[1], Statement::Expression(Expression::Binary(binary))
        if binary.operator.value == BinaryOperator::GreaterThan)
    );

    // `>=` right after a generic argument list still closes it
    parse_ok("function main() { let x: List<int>= y }");
}

#[test]
fn line_feeds_end_statements() {
    let ast = parse_ok("function main() {\n    a\n    -b\n}");
    assert_eq!(main_statements(&ast).len(), 2);

    let ast = parse_ok("function main() { a; b; c }");
    assert_eq!(main_statements(&ast).len(), 3);

    assert_eq!(
        error_kinds("function main() { a b }"),
        [ParseErrorKind::MissingStatementSeparator]
    );
}

#[test]
fn else_must_follow_the_brace_on_the_same_line() {
    let ast = parse_ok("function main() { if a { b } else if c { d } else { e } }");
    let Statement::Expression(Expression::If(if_expression)) = &main_statements(&ast)[0] else {
        panic!("expected an if");
    };
    assert!(matches!(
        if_expression.else_branch,
        Some(Ok(ElseBranch::If(_)))
    ));

    assert!(!error_kinds("function main() {\n    if a { b }\n    else { c }\n}").is_empty());
}

#[test]
fn contextual_keywords() {
    let ast = parse_ok(
        "function main() {\n    let phrase = 1\n    let chords = phrase + 1\n    if phrase { x }\n    play(new Track { phrase: phrase, chords: chords })\n}",
    );
    let statements = main_statements(&ast);
    assert!(matches!(&statements[0], Statement::Binding(binding) if binding.music_kind.is_none()));
    assert!(matches!(
        &statements[2],
        Statement::Expression(Expression::If(_))
    ));

    // a phrase literal without context
    let ast = parse_ok("const p = phrase { | C4:1 | }");
    let TopItem::Binding(binding) = &ast.ast().items[0] else {
        panic!("expected a binding");
    };
    assert!(matches!(&binding.value, Ok(Expression::Phrase(phrase)) if phrase.context.is_none()));
}

#[test]
fn tagged_literals() {
    let ast = parse_ok(r#"const KEY = key"Cb major""#);
    let TopItem::Binding(binding) = &ast.ast().items[0] else {
        panic!("expected a binding");
    };
    let Ok(Expression::Literal(Literal::Tagged { tag, content, .. })) = &binding.value else {
        panic!("expected a tagged literal");
    };
    assert_eq!(tag.value, "key");
    assert_eq!(content.value, r#""Cb major""#);
}

#[test]
fn imports() {
    let ast = parse_ok(SAMPLE);
    let TopItem::Import(import) = &ast.ast().items[1] else {
        panic!("expected an import");
    };
    let Ok(crate::ast::ImportTarget::Names { names, .. }) = &import.target else {
        panic!("expected names");
    };
    assert_eq!(names.len(), 2);
    assert_eq!(
        names[1].alias.as_ref().unwrap().as_ref().unwrap().value,
        "Str"
    );
    assert_eq!(import.module.as_ref().unwrap().value, r#""std/instrument""#);
}

#[test]
fn music_errors() {
    assert_eq!(
        error_kinds("const c = chords in C major { | xm7 | }"),
        [ParseErrorKind::InvalidChordSymbol]
    );
    assert_eq!(
        error_kinds("const p = phrase { | E:4 | }"),
        [ParseErrorKind::MissingOctave]
    );
    assert_eq!(
        error_kinds("const p = phrase { | 9:4 | }"),
        [ParseErrorKind::InvalidDegree]
    );
    assert_eq!(
        error_kinds("const p = phrase { | C4:1 }"),
        [ParseErrorKind::UnclosedMeasure]
    );
    assert_eq!(
        error_kinds("const p = phrase in C major { C4:1 | }"),
        [ParseErrorKind::MissingBarLine]
    );
    assert_eq!(
        error_kinds("const c = chords { | C | }"),
        [ParseErrorKind::MissingMusicContext]
    );
    assert_eq!(
        error_kinds("const p = phrase { | (3 C4:8 D4 E4 | }"),
        [ParseErrorKind::UnclosedTuplet]
    );
}

#[test]
fn declaration_errors() {
    assert_eq!(
        error_kinds("function f(x: int, let this) {}"),
        [ParseErrorKind::MisplacedReceiver]
    );
    assert_eq!(
        error_kinds("function f()"),
        [ParseErrorKind::MissingFunctionBody]
    );
    assert_eq!(
        error_kinds("function main() { let x 1 }"),
        [
            ParseErrorKind::MissingEqualInBinding,
            ParseErrorKind::MissingStatementSeparator
        ]
    );
    assert_eq!(
        error_kinds("function main() { f(1, 2 }"),
        [ParseErrorKind::UnclosedArgumentList]
    );
    assert_eq!(
        error_kinds("let x = 1"),
        [ParseErrorKind::InvalidTopLevelItem]
    );
    assert_eq!(
        error_kinds("function main() {"),
        [ParseErrorKind::UnclosedBlock]
    );
    assert_eq!(error_kinds("}"), [ParseErrorKind::InvalidTopLevelItem]);
}

#[test]
fn trees_survive_errors() {
    // A broken item must not swallow the next one.
    for source in [
        "function f(x: ) {}\nfunction g() {}",
        "const x =\nfunction g() {}",
        "type T { a: }\nfunction g() {}",
        "function f() { let y = 1 +\n}\nfunction g() {}",
    ] {
        let ast = TypedMusicAST::parse(source);
        assert!(!ast.errors().is_empty(), "{source:?}");
        assert!(
            ast.ast().items.iter().any(|item| matches!(item,
                TopItem::Function(function) if function.name.as_ref().map(|name| name.value) == Ok("g"))),
            "{source:?}: {:?}",
            ast.errors()
        );
    }
}

#[test]
fn export_marks_top_level_items() {
    let source = "export const A = 1\nexport const type T { x: int }\nexport function f() {}\nconst B = 2\n";
    let ast = parse_ok(source);
    let exported: Vec<bool> = ast.ast().items.iter().map(|item| item.export_keyword().is_some()).collect();
    assert_eq!(exported, [true, true, true, false]);
    // the item's span starts at `export`, so its doc comment is found above it
    assert_eq!(ast.ast().items[0].span().start, 0);
    assert_eq!(binding(&ast, "A").span.start, 0);

    assert_eq!(error_kinds("export import * from \"x\""), [ParseErrorKind::ExportedImport]);
    assert_eq!(error_kinds("function f() { export let x = 1 }"), [ParseErrorKind::InvalidExport]);
}

#[test]
fn map_literals() {
    parse_ok("const A = [:]\nconst B = [\"ja\": \"x\", \"en\":\n    \"y\"]\nconst C = [1, 2]\n");
    assert_eq!(error_kinds("const A = [\"a\": 1, 2]"), [ParseErrorKind::MixedArrayAndMap]);
    assert_eq!(error_kinds("const A = [1, \"a\": 2]"), [ParseErrorKind::MixedArrayAndMap]);
    assert_eq!(error_kinds("const A = [\"a\": ]"), [ParseErrorKind::MissingMapValue]);
}
