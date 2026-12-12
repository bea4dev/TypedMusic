use typed_music_format::{FormatError, FormatOptions, format, format_with};

fn check(source: &str, expected: &str) {
    let formatted = format(source).unwrap_or_else(|error| panic!("{error}\n{source}"));
    assert_eq!(formatted, expected, "\n--- got ---\n{formatted}\n--- expected ---\n{expected}");
    let again = format(&formatted).unwrap();
    assert_eq!(again, formatted, "not idempotent");
}

#[test]
fn spacing_in_code() {
    check(
        "function  add<T:Scored>( a :int,b:int )->int{a+b*-c}\n",
        "function add<T: Scored>(a: int, b: int) -> int { a + b * -c }\n",
    );
    check(
        "function main(){\nlet xs:[int?]=[1,2 ,3]\nlet y=xs [0]\nlet f=|x:int|x+1\nlet g=||play( SONG )\n}\n",
        "function main() {\n    let xs: [int?] = [1, 2, 3]\n    let y = xs[0]\n    let f = |x: int| x + 1\n    let g = || play(SONG)\n}\n",
    );
    check(
        "const S=new Song{tempo:120,tracks:[]}\nconst E=new Song{}\n",
        "const S = new Song { tempo: 120, tracks: [] }\nconst E = new Song {}\n",
    );
    check(
        "function f(){if !a&&b>=c{return}else if a<b{x+=1}\nfor i in 0..4{print(i.to_string())}}\n",
        "function f() { if !a && b >= c { return } else if a < b { x += 1 }\n    for i in 0..4 { print(i.to_string()) } }\n",
    );
    check(
        "import {InKey,MaxLeap as Leap} from \"std/theory\"\nimport * from \"std/interval\"\n",
        "import { InKey, MaxLeap as Leap } from \"std/theory\"\nimport * from \"std/interval\"\n",
    );
    check("const K=key\"C major\"\nconst N = f::<int>(1)\n", "const K = key\"C major\"\nconst N = f::<int>(1)\n");
}

#[test]
fn match_and_patterns() {
    check(
        "function f(x:int)->int{\nmatch x{\n-1=>0\n1|2=>  1\n_=>{\nx\n}\n}\n}\n",
        "function f(x: int) -> int {\n    match x {\n        -1 => 0\n        1 | 2 => 1\n        _ => {\n            x\n        }\n    }\n}\n",
    );
}

#[test]
fn indentation_and_blank_lines() {
    check(
        "\n\nfunction main() {\n\n\n  let x = 1\n\n\n\n      let y = x +\n  2\n\n}\n\n\n\nconst A = 1\n\n\n",
        "function main() {\n    let x = 1\n\n    let y = x +\n        2\n}\n\nconst A = 1\n",
    );
    check(
        "function main() {\nplay(new Song {\ntempo: 100,\ntracks: [\nnew Track { phrase: A },\n],\n})\n}\n",
        "function main() {\n    play(new Song {\n        tempo: 100,\n        tracks: [\n            new Track { phrase: A },\n        ],\n    })\n}\n",
    );
}

#[test]
fn a_block_head_over_lines_keeps_its_body_at_the_statement() {
    // the condition goes on, one step in; the body and the closing brace do not
    check(
        "function f() {\nif a &&\nb {\nreturn 1\n} else if a ||\nb {\nreturn 2\n}\nwhile a &&\nb {\nx\n}\n}\n",
        "function f() {\n    if a &&\n        b {\n        return 1\n    } else if a ||\n        b {\n        return 2\n    }\n    while a &&\n        b {\n        x\n    }\n}\n",
    );
    // other brackets at the end of a line that goes on still indent from that line
    check(
        "function f() {\nlet x = a ||\nfoo(\nb,\n)\nlet s = a ||\nnew Foo {\nf: 1,\n}\n}\n",
        "function f() {\n    let x = a ||\n        foo(\n            b,\n        )\n    let s = a ||\n        new Foo {\n            f: 1,\n        }\n}\n",
    );
}

#[test]
fn comments_stay() {
    check(
        "// head   \nfunction main() {   // trailing\n/* block */ let x = 1\n    // inside\n}\n",
        "// head\nfunction main() { // trailing\n    /* block */ let x = 1\n    // inside\n}\n",
    );
}

#[test]
fn music_keeps_touching_tokens_together() {
    check(
        "const phrase M = phrase over MAIN,octave 5{|@mf Eb5:4  Gb5:8 Ab5 Bb5:2^ten|(3 Cb6:8 Bb5 Ab5) Gb5:2.~|}\n",
        "const phrase M = phrase over MAIN, octave 5 { | @mf Eb5:4 Gb5:8 Ab5 Bb5:2^ten | (3 Cb6:8 Bb5 Ab5) Gb5:2.~ | }\n",
    );
    check(
        "const chords C = chords in C# minor,3/4{|C#m7(b9)/E|!Bbm7:2. Eb|%|?|}\n",
        "const chords C = chords in C# minor, 3/4 { | C#m7(b9)/E | !Bbm7:2. Eb | % | ? | }\n",
    );
}

#[test]
fn bars_line_up() {
    check(
        "const chords A = chords in C major, 4/4 {\n  | C | Am7 | Dm7 G7 | C |\n|F|G|C|%|\n\n| Dm7:2 G7:2 | Cmaj7 |\n}\n",
        "const chords A = chords in C major, 4/4 {\n    | C | Am7 | Dm7 G7 | C |\n    | F | G   | C      | % |\n\n    | Dm7:2 G7:2 | Cmaj7 |\n}\n",
    );
    // a comment ends a row, and a shorter row is padded only as far as it goes
    check(
        "const phrase P = phrase {\n| C4:4 D4 E4 F4 | G4:1 | // verse\n| C5:1 |\n}\n",
        "const phrase P = phrase {\n    | C4:4 D4 E4 F4 | G4:1 | // verse\n    | C5:1          |\n}\n",
    );
}

#[test]
fn rows_too_wide_are_not_aligned() {
    let options = FormatOptions {
        max_width: 30,
        ..FormatOptions::default()
    };
    let source = "const chords A = chords in C major {\n| C | Am7 | Dm7 G7 | C |\n| Fmaj7#11 | G | C | % |\n}\n";
    assert_eq!(
        format_with(source, &options).unwrap(),
        "const chords A = chords in C major {\n    | C | Am7 | Dm7 G7 | C |\n    | Fmaj7#11 | G | C | % |\n}\n"
    );
}

#[test]
fn syntax_errors_are_left_alone() {
    assert!(matches!(format("function main( {"), Err(FormatError::Syntax(_))));
}

#[test]
fn tokens_that_would_merge_stay_apart() {
    // `|` `|` must not become `||`, and `>` `=` keeps meaning what it meant
    check("function f(x: bool) -> bool { x >= 1 }\n", "function f(x: bool) -> bool { x >= 1 }\n");
    check("function f() { let x: Array<int>= y }\n", "function f() { let x: Array<int> = y }\n");
}

#[test]
fn crlf_is_kept() {
    check("function main() {\r\nlet x=1\r\n}\r\n", "function main() {\r\n    let x = 1\r\n}\r\n");
}

/// The std library is formatted already; scrambling its whitespace and formatting it
/// again must give it back exactly.
#[test]
fn std_library_round_trips() {
    for (name, source) in typed_music_semantics_std() {
        assert_eq!(format(source).unwrap(), source, "{name} is not formatted");
        let scrambled = scramble(source);
        let formatted = format(&scrambled).unwrap_or_else(|error| panic!("{name}: {error}"));
        if formatted != source {
            let line = formatted
                .lines()
                .zip(source.lines())
                .position(|(a, b)| a != b)
                .unwrap_or(0);
            panic!(
                "{name} line {}: `{}` should be `{}`",
                line + 1,
                formatted.lines().nth(line).unwrap_or(""),
                source.lines().nth(line).unwrap_or("")
            );
        }
    }
}

fn typed_music_semantics_std() -> Vec<(&'static str, &'static str)> {
    vec![
        ("std/core", include_str!("../../typed-music-semantics/std/core.tm")),
        ("std/interval", include_str!("../../typed-music-semantics/std/interval.tm")),
        ("std/chord", include_str!("../../typed-music-semantics/std/chord.tm")),
        ("std/harmony", include_str!("../../typed-music-semantics/std/harmony.tm")),
        ("std/theory", include_str!("../../typed-music-semantics/std/theory.tm")),
        ("std/texture", include_str!("../../typed-music-semantics/std/texture.tm")),
        ("std/futurebass", include_str!("../../typed-music-semantics/std/futurebass.tm")),
    ]
}

/// Changes every run of blanks between tokens (but not inside comments or strings, and
/// never to nothing), and every indentation.
fn scramble(source: &str) -> String {
    let mut out = String::new();
    let mut seed = 7u32;
    let mut next = || {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        (seed >> 16) % 4
    };
    for line in source.lines() {
        let code = line.trim_start();
        // comments are left as they are, apart from the indentation
        let (body, comment) = match code.find("//") {
            Some(at) if !code[..at].contains('"') => code.split_at(at),
            _ => (code, ""),
        };
        out.extend(std::iter::repeat_n(' ', next() as usize * 3));
        let mut in_string = false;
        for character in body.chars() {
            if character == '"' {
                in_string = !in_string;
            }
            if character == ' ' && !in_string {
                out.extend(std::iter::repeat_n(' ', 1 + next() as usize));
                if next() == 0 {
                    out.push('\t');
                }
            } else {
                out.push(character);
            }
        }
        out.push_str(comment);
        if next() == 0 {
            out.push_str("   ");
        }
        out.push('\n');
        if next() == 0 && code.is_empty() {
            out.push('\n');
        }
    }
    out
}
