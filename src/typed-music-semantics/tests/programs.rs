//! Whole programs that must analyse without a single diagnostic.

mod common;

use typed_music_semantics::{CallTarget, Resolution, SymbolKind, analyze};

use common::song::SONG;

#[test]
fn the_song_is_clean() {
    common::assert_clean(SONG);
}

#[test]
fn results_are_recorded() {
    let program = common::program(SONG, &[]);
    let analysis = analyze(&program);
    let main = program.file_of("main").unwrap();

    // `doubled` is an `[int]`, `names` a `[string]`
    let local_type = |name: &str| {
        analysis
            .bodies
            .locals
            .iter()
            .find(|local| local.name == name && local.file == main)
            .map(|local| analysis.display(&local.ty))
    };
    assert_eq!(local_type("doubled").as_deref(), Some("[int]"));
    assert_eq!(local_type("names").as_deref(), Some("[string]"));
    assert_eq!(local_type("total").as_deref(), Some("real"));
    assert_eq!(local_type("half").as_deref(), Some("rational"));
    assert_eq!(local_type("top").as_deref(), Some("Counter?"));
    assert_eq!(local_type("pair").as_deref(), Some("Pair<int, string>"));
    assert_eq!(local_type("result").as_deref(), Some("[U]"));

    // the theories of MAIN
    let theories: Vec<_> = analysis
        .bodies
        .theories
        .values()
        .filter(|theories| theories.len() == 3)
        .collect();
    assert_eq!(theories.len(), 1);
    assert!(theories[0][0].by_init && !theories[0][2].by_init);

    // `counter.bump()` is a call of `Counter.bump`
    let bump = analysis
        .table
        .ids()
        .find(|id| analysis.table.qualified_name(*id) == "Counter.bump")
        .unwrap();
    assert!(analysis.bodies.calls.values().any(
        |call| matches!(&call.target, CallTarget::Function { symbol, .. } if *symbol == bump)
    ));

    // the identifier `KEY` in `in KEY` resolves to the constant
    let key = analysis
        .table
        .ids()
        .find(|id| {
            analysis.table.symbol(*id).name == "KEY"
                && analysis.table.symbol(*id).kind == SymbolKind::Const
        })
        .unwrap();
    assert!(
        analysis
            .bodies
            .resolutions
            .values()
            .any(|resolution| *resolution == Resolution::Symbol(key))
    );

    // constants come after what they need
    let position = |name: &str| {
        analysis
            .const_order
            .iter()
            .position(|id| analysis.table.symbol(*id).name == name && analysis.table.symbol(*id).file == main)
            .unwrap()
    };
    assert!(position("KEY") < position("MAIN"));
    assert!(position("MAIN") < position("MELODY"));
    assert!(position("MOTIF") < position("MELODY"));
}

#[test]
fn layouts_place_every_item() {
    let program = common::program(SONG, &[]);
    let analysis = analyze(&program);
    let main_layout = analysis
        .bodies
        .music
        .values()
        .find(|layout| layout.measures == 8 && layout.slots.len() == 11)
        .expect("the layout of MAIN");
    // `| !Bbm7 Eb |` shares the bar
    let third_bar: Vec<_> = main_layout.slots.iter().filter(|slot| slot.measure == 2).collect();
    assert_eq!(third_bar.len(), 2);
    assert_eq!(third_bar[1].start.to_string(), "5/2");
    assert_eq!(third_bar[1].length.to_string(), "1/2");

    // the pickup of PICKUP starts the second bar at 1/4
    let pickup = analysis
        .bodies
        .music
        .values()
        .find(|layout| layout.measures == 3 && layout.meter == (4, 4) && layout.slots.len() == 6)
        .expect("the layout of PICKUP");
    assert_eq!(pickup.slots[2].start.to_string(), "1/4");
}

#[test]
fn modules_import_each_other() {
    let lib = r#"
import * from "./shared"
export const type Tempo { bpm: int }
export const DEFAULT = new Tempo { bpm: BASE }
"#;
    let shared = "export const BASE = 120";
    let main = r#"
import { DEFAULT as START, Tempo } from "./songs/lib"
const SLOW: Tempo = new Tempo { bpm: START.bpm / 2 * 2 }
"#;
    let program = common::program(main, &[("songs/lib", lib), ("songs/shared", shared)]);
    let analysis = analyze(&program);
    let kinds: Vec<_> = analysis.errors.iter().map(|error| &error.kind).collect();
    // `START.bpm / 2` is a rational, and `* 2` keeps it one
    assert_eq!(kinds.len(), 1, "{}", common::report(&analysis));
    assert!(matches!(kinds[0], typed_music_semantics::SemanticErrorKind::TypeMismatch { .. }));
}

#[test]
fn only_exported_declarations_leave_their_module() {
    use typed_music_semantics::SemanticErrorKind;

    let lib = r#"
const type Hidden { x: int }
export const type Shown { x: int }
const SECRET = 1
export const OPEN = SECRET + 1
export function make(x: int) -> Hidden { new Hidden { x: x } }
export const function fine(x: int) -> Shown { new Shown { x: x } }
"#;
    let main = r#"
import * from "./lib"
import { SECRET as S } from "./lib"
const A = OPEN + SECRET + S
const B: Shown = fine(1)
"#;
    let program = common::program(main, &[("lib", lib)]);
    let analysis = analyze(&program);
    let mut kinds: Vec<String> = analysis
        .errors
        .iter()
        .map(|error| match &error.kind {
            SemanticErrorKind::NotExported { name, .. } => format!("not exported: {name}"),
            SemanticErrorKind::PrivateInPublic { name, item } => format!("{item} uses {name}"),
            other => format!("{other:?}"),
        })
        .collect();
    kinds.sort();
    assert_eq!(kinds, ["make uses Hidden", "not exported: SECRET", "not exported: SECRET"], "{}", common::report(&analysis));
}
