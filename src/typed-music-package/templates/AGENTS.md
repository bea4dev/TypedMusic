<!-- Written by typed-music {{TOOLCHAIN}}. `typed-music init --agents` writes it again for the
toolchain and std of the time, so keep notes of your own in CLAUDE.md or another file. -->

# Composing in TypedMusic

This project ({{PROJECT}}) is music written in **TypedMusic**: a typed programming language
in which chord progressions and melodies are values, and music theory is code that checks
them. You compose by writing `.tm` files, checking them with `typed-music check`, rendering
them with `typed-music export`, and listening.

- Toolchain: typed-music {{TOOLCHAIN}}. std: {{STD_VERSION}} ({{STD_ORIGIN}}).
- Entry: `typed-music.toml` is the project; any `.tm` with a `function main()` can be checked,
  run and exported. Modules are imported by path from the project root (`lib/x.tm` is
  `"lib/x"`), dependencies as `@name/module`, std as `std/module`.

## What TypedMusic is

- `chords` literals are progressions, `phrase` literals are melodies and parts. They are
  constants evaluated when the program is checked, so mistakes show up as diagnostics, with
  a place in the source, before anything is played.
- A **theory** is a type that implements `ChordTheory` or `PhraseTheory`. Theories are
  attached to a progression or a phrase after `:` (`const chords SONG: InKey + Parsimony = ...`)
  and see it step by step:
  - `check` returns violations: errors, or warnings (`Severity.Warning`). It applies to
    everything, written or chosen.
  - `score` returns `Reason`s (points with a message). It is **only** used to rank the
    candidates for a `?`; music written by hand is never scored.
  - `suggest` proposes candidates for a `?`.
- **`?` is a question.** Write `?` where a chord or a note should go, and `check` reports it
  as an error that carries the candidates, ranked by the theories in scope, each with its
  points and the reasons for them.
- Theories come in two layers: chord theories see pitch classes (which chord, how far from
  the key, how it moves on), phrase theories see the notes that sound (a melody, or a voiced
  chord part). Whether an unusual chord blends in depends on both: what it is, and how it is
  voiced, sung and placed in the bar.

## How to compose: the loop

1. **Sketch the form** in a `chords` literal and the main melody in a `phrase` over it.
   Leave `?` where you want the theories to propose something.
2. **Ask.** Run `typed-music check main.tm --format json`. Each `?` is a diagnostic with code
   `evaluation.chord_placeholder` (`evaluation.note_placeholder` in a phrase) whose `fixes`
   are the candidates, best first; `hints` show the points and the reason each theory gave.
   Pick the one that serves the song (not always the first: read the reasons), write it in
   place of the `?`, check again.
3. **Read the warnings.** A warning is a theory objecting to something written. Change the
   music, or, when it is intended, exempt the step with `!` (`!Bbm7`, `!F#5:4`) and say why
   in a comment.
4. **Render.** `typed-music export main.tm -o main.wav` (and `-o main.mid` for the notes).
   `typed-music run` plays through the speakers; it is for a person at the machine, not
   for you.
5. **Listen.**
   - If you can take in audio, listen to the render yourself before handing it over. Check
     what you meant against what you hear: does the hook arrive when it should, does the
     unusual chord blend or stick out, are the parts balanced, does anything clip or get lost
     under the bass. Say where, by bar and by time.
   - If you cannot hear audio, say so plainly and do not describe the sound as if you had
     heard it. Reason from the score and the `.mid`, measure the `.wav` if you have tools for
     it (levels, clipping, spectrum), and ask the person to listen.
   - Either way the person's ear decides. Your listening is a first pass that catches the
     obvious before they spend their time on it.
   - To compare with a reference track the person gives you, note its tempo and key, and
     line up sections by time.
6. **Turn what was heard into theory.** When feedback says "this chord floats", "the whole
   thing is flat" or "it sounds unnatural there", look for the musical reason (where it falls
   in the bar, how it is voiced, which tensions it carries, how the voices move into and out
   of it) and explain it before changing much. Then put it in code, not only in the notes:
   - a rule for all music, written or chosen: a warning from `check`;
   - a preference among candidates: points from `score`.
   The theory then answers the next `?` the better for it.
7. Repeat from 2. Run `typed-music fmt` on the files you changed before you stop.

Times and bars: in 4/4 a bar lasts `240 / tempo` seconds (1.714 s at 140 BPM), so 0:37 at
140 BPM is in bar 22. People count bars from 1; in code `ChordEvent.measure` and
`NoteEvent.measure` count from 0, and `start` and `length` are in whole notes (a quarter
note is `1/4`).

## The CLI

| command | what it does |
| --- | --- |
| `typed-music check song.tm [--format json] [--lang ja]` | syntax, types, constants and theories; nothing is played |
| `typed-music run song.tm [--no-audio]` | runs `main` and plays what it plays |
| `typed-music export song.tm -o song.wav\|song.mid [--rate 48000]` | runs `main` and writes the audio or the MIDI |
| `typed-music fmt [--check] [file.tm ...]` | formats in place (`--check` only reports) |
| `typed-music init [dir]` | a new project: `typed-music.toml`, this file and `CLAUDE.md` |
| `typed-music init --agents [dir]` | writes this file again for the current toolchain and std |
| `typed-music add <git-url> [--name n] [--version v] [--path dir]` | adds a package from git |
| `typed-music fetch` | fetches what `typed-music.toml` asks for and writes `typed-music.lock` |
| `typed-music update [name ...]` | moves packages to their newest compatible versions |
| `typed-music lsp` | the language server, for editors |

- Exit status: 0 when nothing is an error, 1 when something is (an open `?` is an error),
  2 for a bad command line or a file that cannot be read or written.
- `--format json` prints one JSON object: `diagnostics`, each with `severity`, `code`,
  `message`, `location` (file, line, column), `hints` and `fixes` (`edits` to apply).
- `--lang` picks the language of messages (`en`, `ja`); the default comes from `LANG`.
  Theories write their messages as `Text` with translations, so they follow it too.
- Only `add`, `fetch` and `update` use the network.

## The language in brief

A complete program:

```tm
import * from "std/interval"
import * from "std/theory"
import * from "std/texture"

const chords SONG: InKey + Placement = chords in C major, 4/4 {
    | Cmaj7 | Am7 | Dm7 G7 | C |
}

const phrase MELODY: MaxLeap + TendencyTones = phrase over SONG {
    | @mf E5:4 G5:8 A5 B5:2 | C6:4. B5:8 A5:2 | F5:4 A5 D5 B4 | C5:1 |
}

// struck on beats 1 and 3, each chord voiced to move least from the one before
const phrase PAD: VoiceLeading = stabs(SONG, [0, 8], length: 8, velocity: 72)

function main() {
    play(new Song {
        tempo: 100,
        tracks: [
            new Track { name: "melody", instrument: Instrument.sine(), phrase: MELODY },
            new Track { name: "pad", instrument: Instrument.sine(), phrase: PAD, volume: 0.4 },
        ],
    })
}
```

Notation inside `chords { }` and `phrase { }`:

- Context: `chords in E major, 4/4 { ... }`, `phrase over SONG { ... }` (key and meter
  come from the progression), `octave 5` (the octave of degree notation).
- `|` is a bar line. Chords in a bar share it evenly unless they have note values:
  `| C#m7:2 D#7#9:4 D#7b13:4 |`. `%` repeats the bar before.
- Chord symbols: a root (a pitch class, or a degree such as `IV`, `#IVmM9`, `bVII7`), a
  quality matched against the `symbols` of the `ChordQuality` constants in scope (`m7`,
  `M9`, `9sus4`, `mM9`, `7#9`, `add9`, ...), optional `(tensions)` and `/bass`.
- Notes: `Eb5` (C4 is middle C), degrees `1 b3 #4 5'` (`'` an octave up, `,` down), `r`
  a rest, `[C5 E5 G5]` notes together, `~` a tie into the next note.
- Note values: `:4` a quarter, `:8.` a dotted eighth, `:1` a whole note. Leaving it out
  repeats the one before. `(3 C5:8 D5 E5)` is a triplet, `(5:4 ...)` five in the time of four.
- `@mf`, `@f`, `@96`: dynamics for the notes that follow. `^stacc`, `^ten`: articulations
  for one note. `{ MOTIF.transpose(M2) }` embeds another phrase.
- `!` before a chord or a note exempts it from the theories; `?` asks them.

The rest of the language:

- `const` is evaluated when the program is checked; theories and everything they use are
  `const`. `let` binds, `var` is mutable. Functions: `function f(x: int) -> int { x + 1 }`;
  the last expression is the value. Closures: `|x| x + 1`.
- Types: `int`, `rational`, `real`, `bool`, `string`, `unit` (lower case), `[T]` an array,
  `T?` an optional (`none`, `.is_some()`, `.unwrap()`, `.unwrap_or(x)`), `Map<K, V>` with
  literals `["ja": "..."]` and `[:]`. `int / int` is a `rational`; `.to_real()` converts.
- Types are declared with `type Name { field: T = default }` and built with
  `new Name { field: value }`. A method takes its receiver first: `let this` or `var this`.
  `Type: Interface` implements an interface; `This` is the type itself.
- Music values: `key"E major"`, `chord"C#m7"`, `note"Eb5"`. A `Key` has `.degree(n)` and
  `.contains(pitch)`; a `Chord` has `root`, `quality`, `tensions`, `bass`, `.tones()`; a
  `Phrase` has `.then(p)`, `.repeat(n)`, `.transpose(interval)`; intervals are `P1` to `M13`
  from `std/interval`.
- `export` makes a declaration visible to other modules; nothing else is. `///` is a doc
  comment, and a `///---ja` line starts its Japanese part.
- Statements end at a line feed. A line may break after a binary operator (`&&`, `+`, ...),
  `=`, the `+` between theories, or an opening bracket, but **not before** `.method()` or
  `&&`: write a long chain on one line, or bind parts of it with `let`. `else` goes on the
  line of the `}` before it.
- Arrays have `map`, `filter`, `any`, `all`, `first`, `last`, `get`, `push`, `concat`; a
  `Range` (`0..n`) has only `len` and `contains`, so loop with `for i in 0..n { ... }`.

A theory of your own:

```tm
import * from "std/harmony"

/// Asks for the progression to end on the tonic.
/// ---ja
/// 進行が主和音で終わることを求めます。
const type EndsHome: ChordTheory {
    const static function init() -> This { new EndsHome {} }

    const function check(let this, ctx: ChordContext, step: ChordEvent) -> [Violation] {
        if !ctx.upcoming.is_empty() || ctx.key.is_none() || step.chord.is_none() {
            return []
        }
        if step.chord.unwrap().root == ctx.key.unwrap().tonic() {
            return []
        }
        [new Violation {
            message: new Text {
                en: "the progression does not end on the tonic",
                translations: ["ja": "進行が主和音で終わっていません"],
            },
            severity: Severity.Warning,
        }]
    }

    const function score(let this, ctx: ChordContext, step: ChordEvent) -> [Reason] {
        if step.chord.is_some() && step.chord.unwrap().tensions.is_empty() {
            return [new Reason { points: 0.5, message: new Text { en: "plain and clear" } }]
        }
        []
    }
}

const chords TUNE: EndsHome = chords in C major, 4/4 { | C | F G | C | }
```

Before writing a theory, read std: the helpers in `std/harmony` (whether a tone is in the
key, how tense a chord is, how far voices travel between two chords, what a set of tones is
called) and the theories in `std/theory` probably answer most of what yours needs.

## std

{{STD_FILES}}

{{STD_MODULES}}

Every std module is imported by name (`import * from "std/theory"`,
`import { Lush } from "std/futurebass"`); `std/core` is imported into every module.
`std/progressions` and the exported `const chords` of the packages are also offered by the
editor as completions.

## The compiler

The source is at {{REPO}} (std is at the tag `{{STD_TAG}}`:
{{STD_URL}}). The crates under `src/`:

- `typed-music-grammar`: the grammar, with a commented overview of the syntax.
- `typed-music-parser`: lexer and parser. `typed-music-semantics`: names, types, the module
  loader, and std itself (`std/*.tm`, compiled in).
- `typed-music-eval`: evaluates constants, runs the theories, ranks `?` candidates, runs `main`.
- `typed-music-render`: audio (SoundFonts through rustysynth, sine), WAV and MIDI.
- `typed-music-format`: the formatter. `typed-music-lsp`, `typed-music-ide`: the editor side.
- `typed-music-package`: projects, git packages, the lock. `typed-music`: the CLI.
- `messages/en.toml`, `messages/ja.toml`: every message the toolchain prints.

When the behaviour of the language is in doubt, the tests of each crate show it.

## Sound

- `Instrument.soundfont("path.sf2", program: 81)` plays a preset of a SoundFont;
  `Instrument.sine()` is a plain sine wave, for sub bass and for sketches. Paths are
  relative to the project root.
- SoundFonts must be **SF2** (SF3 is refused). Only bank 0 is reached, by its program
  number (General MIDI numbers in a GM font, counted from 0). When the program is not in the
  font, its first preset plays, so a font that holds one instrument or one drum kit can be
  used whatever its bank.
- Every track is its own synthesizer on its own channel: there is no General MIDI drum
  channel. Drums need a drum kit SoundFont, or stand-ins.
- `Track` has `instrument`, `phrase`, `volume` (default 1.0) and `name`; `Song` has `tempo`
  and `tracks`. There is no master bus or limiter: the mix is clipped at full scale, so keep
  the track volumes moderate and check the loudest part of the render.
- Ask the person which SoundFonts they have, and where; do not assume a path.
