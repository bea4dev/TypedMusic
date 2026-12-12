use typed_music_ide::{CompletionKind, HintKind, HintOptions, Ide, LensKind, OutlineKind, Target, TokenType, completion_source};
use typed_music_semantics::{FileId, MemoryLoader, Program, analyze};

const SONG: &str = r#"import { InKey } from "std/theory"

/// The tempo of the whole song.
const TEMPO = 96

const chords MAIN: InKey = chords in C major, 4/4 {
    | C | Am7 | Dm7:2 G7:2 | C |
}

const phrase TUNE = phrase over MAIN {
    | E5:4 D5 C5 D5 | E5:2 B4 | @mf F5:2 A5^ten | E5:1 |
}

/// Doubles a number.
function twice(x: int) -> int {
    let doubled = x * 2
    doubled
}

function main() {
    var count = twice(TEMPO)
    count += 1
    play(new Song { tempo: TEMPO, tracks: [new Track { instrument: Instrument.sine(), phrase: TUNE }] })
}
"#;

/// Runs `f` with an IDE over `source` as module `main`, on a thread with a deep stack.
fn with_ide<T: Send>(source: &str, f: impl FnOnce(&Ide, FileId, &str) -> T + Send) -> T {
    let source = source.to_string();
    typed_music_eval::with_stack(move || {
        let mut loader = MemoryLoader::new([("main", source.as_str())]);
        let program = Program::load("main", &mut loader);
        let analysis = analyze(&program);
        let ide = Ide::new(&analysis, "en");
        f(&ide, program.entry().unwrap(), &source)
    })
}

fn at(source: &str, needle: &str) -> usize {
    source.find(needle).unwrap_or_else(|| panic!("`{needle}` is not in the source"))
}

fn nth(source: &str, needle: &str, n: usize) -> usize {
    source.match_indices(needle).nth(n).unwrap().0
}

#[test]
fn definitions_and_references() {
    with_ide(SONG, |ide, file, source| {
        let use_site = nth(source, "TEMPO", 1);
        let definition = ide.definition(file, use_site).unwrap();
        assert_eq!(definition.span.start, at(source, "TEMPO"));

        let references = ide.references(file, use_site, true);
        assert_eq!(references.len(), 3);
        assert_eq!(ide.references(file, use_site, false).len(), 2);

        // a local
        let doubled = nth(source, "doubled", 1);
        assert_eq!(ide.definition(file, doubled).unwrap().span.start, at(source, "doubled"));

        // `over MAIN` and the type in `new Song`
        let over = at(source, "over MAIN") + 5;
        assert_eq!(ide.definition(file, over).unwrap().span.start, at(source, "MAIN"));
        let song = at(source, "Song {");
        let declaration = ide.definition(file, song).unwrap();
        assert!(ide.analysis.program.unit(declaration.file).is_std);

        // the imported name, and the module path
        let in_key = at(source, "InKey");
        assert!(ide.analysis.program.unit(ide.definition(file, in_key).unwrap().file).module == "std/theory");
        let module = at(source, "\"std/theory\"") + 2;
        assert!(matches!(ide.index.at(file, module).unwrap().target, Target::Module(_)));
    });
}

#[test]
fn highlights_tell_writes_from_reads() {
    with_ide(SONG, |ide, file, source| {
        let highlights = ide.highlights(file, at(source, "count"));
        assert_eq!(highlights.len(), 2);
        assert!(highlights.iter().any(|(_, kind)| *kind == typed_music_ide::HighlightKind::Write));
    });
}

#[test]
fn rename_everywhere_but_not_std() {
    with_ide(SONG, |ide, file, source| {
        let edits = ide.rename(file, at(source, "twice"), "double").unwrap();
        assert_eq!(edits.len(), 2);
        assert!(edits.iter().all(|edit| &source[edit.span.clone()] == "twice"));
        assert!(ide.rename(file, at(source, "Song {"), "Tune").is_err());
        assert!(ide.rename(file, at(source, "twice"), "not a name").is_err());
    });
}

#[test]
fn hovers_show_signatures_and_docs() {
    with_ide(SONG, |ide, file, source| {
        let hover = ide.hover(file, nth(source, "twice", 1)).unwrap();
        assert!(hover.markdown.contains("function twice(x: int) -> int"), "{}", hover.markdown);
        assert!(hover.markdown.contains("Doubles a number."), "{}", hover.markdown);

        let hover = ide.hover(file, nth(source, "TEMPO", 1)).unwrap();
        assert!(hover.markdown.contains("const TEMPO: int = 96"), "{}", hover.markdown);
        assert!(hover.markdown.contains("The tempo of the whole song."));

        let hover = ide.hover(file, at(source, "count")).unwrap();
        assert!(hover.markdown.contains("var count: int"), "{}", hover.markdown);

        let hover = ide.hover(file, at(source, "tempo:")).unwrap();
        assert!(hover.markdown.contains("tempo: int"), "{}", hover.markdown);
    });
}

#[test]
fn hovers_on_music() {
    with_ide(SONG, |ide, file, source| {
        let chord = ide.hover(file, at(source, "Am7")).unwrap();
        assert!(chord.markdown.contains("A C E G"), "{}", chord.markdown);
        assert!(chord.markdown.contains("**vi7**"), "{}", chord.markdown);
        assert!(chord.markdown.contains("Bar 2, beat 1"), "{}", chord.markdown);

        let g7 = ide.hover(file, at(source, "G7")).unwrap();
        assert!(g7.markdown.contains("G B D F"), "{}", g7.markdown);
        assert!(g7.markdown.contains("Bar 3, beat 3"), "{}", g7.markdown);
        assert!(g7.markdown.contains("1/2 (half note)"), "{}", g7.markdown);

        // B4 in bar 2 sounds over Am7: not a chord tone; E5 over C is its 3rd
        let b4 = ide.hover(file, at(source, "B4")).unwrap();
        assert!(b4.markdown.contains("MIDI 71"), "{}", b4.markdown);
        assert!(b4.markdown.contains("not a chord tone"), "{}", b4.markdown);
        let e5 = ide.hover(file, at(source, "E5:4")).unwrap();
        assert!(e5.markdown.contains("E5 is the 3rd"), "{}", e5.markdown);

        let dynamic = ide.hover(file, at(source, "@mf") + 1).unwrap();
        assert!(dynamic.markdown.contains("velocity 80"), "{}", dynamic.markdown);
    });
}

#[test]
fn completion_after_a_dot() {
    let source = "function main() {\n    let xs = [1, 2]\n    xs.\n}\n";
    let offset = at(source, "xs.") + 3;
    let patched = completion_source(source, offset).unwrap();
    with_ide(&patched, |ide, file, _| {
        let found = ide.completions(file, offset);
        assert!(found.iter().any(|item| item.label == "len" && item.kind == CompletionKind::Method));
        assert!(found.iter().all(|item| item.replace == (offset..offset)));
    });

    let source = "function main() { let i = Instrument.s }";
    let offset = at(source, ".s") + 2;
    with_ide(source, |ide, file, _| {
        let found = ide.completions(file, offset);
        assert!(found.iter().any(|item| item.label == "sine"), "{found:?}");
    });
}

#[test]
fn completion_of_fields_imports_and_scope() {
    with_ide(SONG, |ide, file, source| {
        let offset = at(source, "instrument: Instrument");
        let found = ide.completions(file, offset);
        assert!(found.iter().any(|item| item.label == "volume" && item.insert == "volume: "), "{found:?}");
        assert!(!found.iter().any(|item| item.label == "phrase"));

        let offset = at(source, "InKey") + 2;
        let found = ide.completions(file, offset);
        assert!(found.iter().any(|item| item.label == "MaxLeap"), "{found:?}");

        let offset = at(source, "twice(TEMPO)");
        let found = ide.completions(file, offset);
        for name in ["twice", "TEMPO", "MAIN", "count", "play", "function"] {
            assert!(found.iter().any(|item| item.label == name), "{name} missing");
        }
        assert!(!found.iter().any(|item| item.label == "doubled"));
    });
}

#[test]
fn completion_in_music() {
    let source = "const chords A = chords in C major { | Dm | }\nconst phrase P = phrase { | C4:4^st @m | }\n";
    with_ide(source, |ide, file, _| {
        let found = ide.completions(file, at(source, "Dm |") + 2);
        assert!(found.iter().any(|item| item.label == "Dm7"), "{found:?}");
        assert!(found.iter().all(|item| item.label.starts_with("Dm")));

        let found = ide.completions(file, at(source, "^st") + 3);
        assert!(found.iter().any(|item| item.label == "staccato"));
        let found = ide.completions(file, at(source, "@m") + 2);
        assert!(found.iter().any(|item| item.label == "mf"));
    });
}

#[test]
fn signature_help_tracks_the_argument() {
    let source = "function f(a: int, b: string) -> int { a }\nfunction main() { f(1, \"x\") }\n";
    with_ide(source, |ide, file, _| {
        let help = ide.signature_help(file, at(source, "\"x\"")).unwrap();
        assert_eq!(help.label, "f(a: int, b: string) -> int");
        assert_eq!(help.active, Some(1));
        assert_eq!(&help.label[help.parameters[1].clone()], "b: string");
    });
}

#[test]
fn hints_for_types_and_degrees() {
    with_ide(SONG, |ide, file, source| {
        let hints = ide.inlay_hints(file, 0..source.len(), HintOptions::default());
        let labels: Vec<&str> = hints.iter().map(|hint| hint.label.as_str()).collect();
        assert!(labels.contains(&": int"), "{labels:?}");
        for degree in ["I", "vi7", "ii7", "V7"] {
            assert!(hints.iter().any(|hint| hint.kind == HintKind::Music && hint.label == degree), "{degree}: {labels:?}");
        }
        let none = ide.inlay_hints(
            file,
            0..source.len(),
            HintOptions {
                types: false,
                chord_degrees: false,
            },
        );
        assert!(none.is_empty());
    });
}

#[test]
fn outline_and_lenses() {
    with_ide(SONG, |ide, file, _| {
        let outline = ide.outline(file);
        let kinds: Vec<(String, OutlineKind)> = outline.iter().map(|entry| (entry.name.clone(), entry.kind)).collect();
        assert!(kinds.contains(&("MAIN".to_string(), OutlineKind::Progression)));
        assert!(kinds.contains(&("TUNE".to_string(), OutlineKind::Phrase)));
        assert!(kinds.contains(&("main".to_string(), OutlineKind::Function)));

        let lenses = ide.lenses(file);
        assert!(lenses.iter().any(|lens| lens.kind == LensKind::Run));
        assert!(lenses.iter().any(|lens| lens.kind == LensKind::Play("TUNE".to_string())));
        assert_eq!(ide.workspace_symbols("tun").len(), 1);
    });
}

#[test]
fn semantic_tokens_cover_music() {
    with_ide(SONG, |ide, file, source| {
        let tokens = ide.semantic_tokens(file);
        let kind_of = |needle: &str| {
            let start = at(source, needle);
            tokens.iter().find(|token| token.span.start == start).map(|token| token.ty)
        };
        assert_eq!(kind_of("Am7"), Some(TokenType::Class));
        assert_eq!(kind_of("Dm7:2"), Some(TokenType::Class));
        assert_eq!(kind_of(":2 G7"), Some(TokenType::Number));
        assert_eq!(kind_of("@mf"), Some(TokenType::Decorator));
        assert_eq!(kind_of("^ten"), Some(TokenType::Decorator));
        assert_eq!(kind_of("twice(x"), Some(TokenType::Function));
        assert_eq!(kind_of("// "), None);
        assert_eq!(kind_of("/// The tempo"), Some(TokenType::Comment));
        assert_eq!(kind_of("function main"), Some(TokenType::Keyword));
        for pair in tokens.windows(2) {
            assert!(pair[0].span.end <= pair[1].span.start, "{pair:?}");
        }
    });
}

#[test]
fn implementations_of_an_interface() {
    let source = "interface Shape { function area(let this) -> int }\n\
                  type Square: Shape { side: int\n function area(let this) -> int { this.side } }\n";
    with_ide(source, |ide, file, _| {
        let found = ide.implementations(file, at(source, "Shape"));
        assert_eq!(found.len(), 1);
        assert_eq!(&source[found[0].span.clone()], "Square");
        let found = ide.implementations(file, at(source, "area"));
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].span.start, nth(source, "area", 1));
    });
}

#[test]
fn doc_comments_speak_the_reader_s_language() {
    let source = "/// The tempo.\n///\n/// In beats a minute.\n/// ---ja\n/// テンポ\n///\n/// 1 分あたりの拍数。\nconst TEMPO = 96\nconst B = TEMPO\n";
    let hover = |language: &str| {
        let source = source.to_string();
        let language = language.to_string();
        typed_music_eval::with_stack(move || {
            let mut loader = MemoryLoader::new([("main", source.as_str())]);
            let program = Program::load("main", &mut loader);
            let analysis = analyze(&program);
            let ide = Ide::new(&analysis, &language);
            let file = program.entry().unwrap();
            ide.hover(file, source.rfind("TEMPO").unwrap()).unwrap().markdown
        })
    };
    let japanese = hover("ja");
    assert!(japanese.contains("テンポ\n\n1 分あたりの拍数。"), "{japanese}");
    assert!(!japanese.contains("---ja") && !japanese.contains("beats"), "{japanese}");
    let english = hover("en");
    assert!(english.contains("The tempo.") && !english.contains("テンポ"), "{english}");
}

#[test]
fn a_doc_language_that_is_no_language_is_a_warning() {
    let source = "/// x\n/// ---jp\n/// y\n/// ---ja\n/// z\n/// ---ja\n/// w\nconst A = 1\n";
    let mut loader = MemoryLoader::new([("main", source)]);
    let program = Program::load("main", &mut loader);
    let analysis = analyze(&program);
    let keys: Vec<&str> = analysis.errors.iter().map(|error| error.kind.message_key()).collect();
    assert_eq!(keys, ["semantics.unknown_doc_language", "semantics.duplicate_doc_language"]);
}

#[test]
fn chord_bodies_complete_well_known_progressions() {
    let source = "const chords MAIN = chords in D major, 4/4 {\n    | GM7 | A7 | \n}\n";
    let library = typed_music_ide::PatternLibrary::read(
        &typed_music_semantics::program::STD_MODULES
            .iter()
            .map(|(name, source)| (name.to_string(), source.to_string()))
            .collect::<Vec<_>>(),
        typed_music_semantics::program::STD_MODULES,
    );
    let source_text = source.to_string();
    let (labels, royal) = typed_music_eval::with_stack(move || {
        let mut loader = MemoryLoader::new([("main", source_text.as_str())]);
        let program = Program::load("main", &mut loader);
        let analysis = analyze(&program);
        let ide = Ide::new(&analysis, "ja").with_patterns(&library);
        let file = program.entry().unwrap();
        let at = source_text.find("A7 | ").unwrap() + "A7 | ".len();
        let found = ide.completions(file, at);
        let progressions: Vec<_> = found.iter().filter(|item| item.kind == CompletionKind::Progression).cloned().collect();
        let royal = progressions.first().cloned().unwrap();
        (progressions.iter().map(|item| item.label.clone()).collect::<Vec<_>>(), royal)
    });
    // IV–V in D major: the royal road goes on with iii–vi, in D
    assert_eq!(royal.insert, "F#m7 | Bm7 |", "{labels:?}");
    assert_eq!(royal.detail, "王道進行 (IV–V–iii–vi)");
    assert!(royal.documentation.contains("`GM7 | A7 | F#m7 | Bm7 |`"), "{}", royal.documentation);
}
