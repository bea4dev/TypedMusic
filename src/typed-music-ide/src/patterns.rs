//! Well-known chord progressions, offered as completions in a progression.
//!
//! A progression is a pattern when it is an exported `const chords` with a key: std's
//! `std/progressions`, and those of the packages a project depends on. The library is
//! read off the syntax trees of those modules without evaluating them, whether or not
//! the program imports them; what a pattern is called and what it is for come from its
//! doc comment, in the reader's language.
//!
//! Patterns are compared by scale step and distance from the tonic, so they match in any
//! key: the chords written before the cursor are found in a pattern, and the rest of it
//! is offered, spelled in the progression's key. When chords follow the cursor too, the
//! pattern must lead into them, and only the chords in between are offered. A pattern in
//! a major key is read in the relative major of a minor progression, and the other way
//! round.

use std::collections::HashMap;

use typed_music_parser::TypedMusicAST;
use typed_music_parser::ast::{
    ChordAtom, ChordMeasure, ChordRoot, ChordSymbol, ChordsLiteral, ContextItem, Expression, KeySpec, Literal,
    MusicContext, SourceFile, TopItem,
};

use crate::music::{Key, Quality, Spelled, Theory};

/// What kind of triad a chord is built on: what the matching compares besides the root.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Triad {
    Major,
    Minor,
    Diminished,
    Augmented,
    Suspended,
    Other,
}

impl Triad {
    fn of(quality: Option<&Quality>) -> Triad {
        let Some(quality) = quality else { return Triad::Other };
        let has = |semitones: i32| quality.intervals.iter().any(|(_, s)| *s == semitones);
        match (has(3), has(4), has(6), has(7), has(8)) {
            (true, false, true, false, _) => Triad::Diminished,
            (true, false, _, _, _) => Triad::Minor,
            (false, true, _, false, true) => Triad::Augmented,
            (false, true, _, _, _) => Triad::Major,
            (false, false, _, true, _) if has(2) || has(5) => Triad::Suspended,
            _ => Triad::Other,
        }
    }
}

/// A chord of a pattern, relative to the pattern's tonic.
#[derive(Debug, Clone, PartialEq)]
pub struct PatternChord {
    /// The bar it is in, from 0.
    pub bar: usize,
    /// Letter steps above the tonic (0 to 6) and semitones above it (0 to 11).
    pub root: (i32, i32),
    pub body: String,
    /// Without the parentheses.
    pub tensions: Option<String>,
    pub bass: Option<(i32, i32)>,
    /// `:2.`, as written; empty when it has none.
    pub duration: String,
    pub triad: Triad,
    /// The semitones of its quality, as bits: chords with the same are the same kind.
    pub tones: u16,
}

/// One pattern: an exported `const chords` with a key.
#[derive(Debug, Clone)]
pub struct Pattern {
    pub name: String,
    pub module: String,
    /// Every language of its doc comment, as written.
    pub doc: String,
    pub major: bool,
    pub chords: Vec<PatternChord>,
}

/// The patterns completion offers.
#[derive(Debug, Clone, Default)]
pub struct PatternLibrary {
    pub patterns: Vec<Pattern>,
}

/// A chord written in the progression being completed, relative to its key. Two chords
/// match when their roots and triads do; the full quality (`tones`) only ranks.
#[derive(Debug, Clone, Copy)]
pub struct Written {
    pub root: (i32, i32),
    pub triad: Triad,
    pub tones: u16,
}

impl PartialEq for Written {
    fn eq(&self, other: &Self) -> bool {
        self.root == other.root && self.triad == other.triad
    }
}

/// The semitones above the root a quality has, as bits.
fn tones(quality: Option<&Quality>) -> u16 {
    quality
        .map(|quality| quality.intervals.iter().fold(0, |bits, (_, semitones)| bits | 1 << semitones.rem_euclid(12)))
        .unwrap_or(0)
}

/// What completing with a pattern would insert.
#[derive(Debug, Clone)]
pub struct Offer<'l> {
    pub pattern: &'l Pattern,
    /// The chords offered: `pattern.chords[range]`.
    pub range: std::ops::Range<usize>,
    /// How many chords on either side it agrees with: more is a better fit.
    pub matched: usize,
    /// How many of those have the very same quality: the next thing that counts.
    pub exact: usize,
}

impl PatternLibrary {
    /// Reads the patterns of `modules` (name and source). The chord qualities are those of
    /// `std` (`std_sources`) and of the module itself.
    pub fn read(modules: &[(String, String)], std_sources: &[(&str, &str)]) -> PatternLibrary {
        let std_trees: Vec<TypedMusicAST> = std_sources
            .iter()
            .filter(|(name, _)| matches!(*name, "std/interval" | "std/chord"))
            .map(|(_, source)| TypedMusicAST::parse(*source))
            .collect();
        let mut patterns = Vec::new();
        for (module, source) in modules {
            let tree = TypedMusicAST::parse(source.as_str());
            let theory = Theory::from_files(std_trees.iter().map(TypedMusicAST::ast).chain([tree.ast()]));
            read_module(module, source, tree.ast(), &tree, &theory, &mut patterns);
        }
        PatternLibrary { patterns }
    }

    /// The patterns that continue `before` (and lead into `after`), best first. With
    /// nothing written before, whole patterns; with chords before that no pattern
    /// continues, nothing. When some pattern agrees on two chords or more, those that
    /// agree on only one are left out.
    pub fn offers(&self, before: &[Written], after: &[Written], major: bool) -> Vec<Offer<'_>> {
        let mut offers = Vec::new();
        for pattern in &self.patterns {
            // the pattern in the progression's frame: its relative key when the modes differ
            let shift = match (pattern.major, major) {
                (true, false) => Some((2, 3)),
                (false, true) => Some((5, 9)),
                _ => None,
            };
            let chords: Vec<Written> = pattern
                .chords
                .iter()
                .map(|chord| Written {
                    root: match shift {
                        Some((steps, semitones)) => (
                            (chord.root.0 + steps).rem_euclid(7),
                            (chord.root.1 + semitones).rem_euclid(12),
                        ),
                        None => chord.root,
                    },
                    triad: chord.triad,
                    tones: chord.tones,
                })
                .collect();
            let n = chords.len();
            if n == 0 {
                continue;
            }
            // the longest end of `before` the pattern has, and where it stops
            let mut best: Option<(usize, usize)> = None;
            for k in (1..=before.len().min(n - 1)).rev() {
                let tail = &before[before.len() - k..];
                if let Some(end) = (k..n).find(|end| chords[end - k..*end] == *tail) {
                    best = Some((k, end));
                    break;
                }
            }
            let (matched, start) = match best {
                Some(found) => found,
                None if before.is_empty() => (0, 0),
                None => continue,
            };
            // up to where the chords after the cursor take over
            let (end, led) = if after.is_empty() {
                (n, 0)
            } else {
                let mut found = (n, 0);
                for end in start + 1..n {
                    let l = (n - end).min(after.len());
                    let agree = (0..l).take_while(|i| chords[end + i] == after[*i]).count();
                    if agree > found.1 {
                        found = (end, agree);
                    }
                }
                found
            };
            if end <= start {
                continue;
            }
            let same = |pattern: &Written, written: &Written| usize::from(pattern.tones == written.tones);
            let exact = (0..matched).map(|i| same(&chords[start - matched + i], &before[before.len() - matched + i])).sum::<usize>()
                + (0..led).map(|i| same(&chords[end + i], &after[i])).sum::<usize>();
            offers.push(Offer {
                pattern,
                range: start..end,
                matched: matched + led,
                exact,
            });
        }
        // once two chords agree, one chord in common is chance
        let best = offers.iter().map(|offer| offer.matched).max().unwrap_or(0);
        offers.retain(|offer| offer.matched >= best.min(2));
        offers.sort_by(|a, b| {
            b.matched
                .cmp(&a.matched)
                .then(b.exact.cmp(&a.exact))
                .then(a.pattern.name.cmp(&b.pattern.name))
        });
        offers
    }
}

impl Pattern {
    /// The chords of `range`, spelled in `key` (in degrees, `IVM7`, when `degrees`), bars
    /// separated by `|`. `opens` is whether a bar must be opened first, `closes` whether
    /// the last bar is closed.
    pub fn text(&self, range: std::ops::Range<usize>, key: &Key, degrees: bool, opens: bool, closes: bool) -> String {
        let reference = self.reference(key);
        let mut out = String::new();
        let mut previous_bar: Option<usize> = None;
        if opens && range.start > 0 && self.chords[range.start - 1].bar == self.chords[range.start].bar {
            // continuing a bar the progression has not closed: nothing to open
        } else if opens {
            out.push_str("| ");
        }
        for chord in &self.chords[range.clone()] {
            if let Some(bar) = previous_bar {
                out.push_str(if bar == chord.bar { " " } else { " | " });
            }
            previous_bar = Some(chord.bar);
            out.push_str(&self.chord_text(chord, &reference, key, degrees));
        }
        let ends_bar = range.end == self.chords.len() || self.chords[range.end].bar != self.chords[range.end - 1].bar;
        if closes && ends_bar {
            out.push_str(" |");
        }
        out
    }

    /// The tonic the pattern's steps count from, in the progression's key.
    fn reference(&self, key: &Key) -> Spelled {
        match (self.major, key.is_major) {
            (true, false) => key.tonic.up(3, 3),
            (false, true) => key.tonic.up(6, 9),
            _ => key.tonic,
        }
    }

    fn chord_text(&self, chord: &PatternChord, reference: &Spelled, key: &Key, degrees: bool) -> String {
        let spell = |(steps, semitones): (i32, i32)| -> String {
            let pitch = reference.up(steps + 1, semitones);
            if !degrees {
                return pitch.name();
            }
            let (degree, difference) = key.degree_of(pitch);
            let mark = if difference < 0 { "b" } else { "#" };
            format!(
                "{}{}",
                mark.repeat(difference.unsigned_abs() as usize),
                ["I", "II", "III", "IV", "V", "VI", "VII"][(degree - 1) as usize]
            )
        };
        let mut text = spell(chord.root);
        text.push_str(&chord.body);
        if let Some(tensions) = &chord.tensions {
            text.push('(');
            text.push_str(tensions);
            text.push(')');
        }
        if let Some(bass) = chord.bass {
            text.push('/');
            text.push_str(&spell(bass));
        }
        text.push_str(&chord.duration);
        text
    }
}

fn read_module(
    module: &str,
    source: &str,
    ast: &SourceFile,
    tree: &TypedMusicAST,
    theory: &Theory,
    patterns: &mut Vec<Pattern>,
) {
    // `const KEY = key"C major"` in the same module
    let mut keys: HashMap<&str, Key> = HashMap::new();
    for item in ast.items.iter() {
        let TopItem::Binding(binding) = item else { continue };
        if let (Ok(name), Ok(Expression::Literal(Literal::Tagged { tag, content, .. }))) = (&binding.name, &binding.value)
            && tag.value == "key"
            && let Some(key) = key_from_text(content.value.trim_matches('"'))
        {
            keys.insert(name.value, key);
        }
    }
    for item in ast.items.iter() {
        let TopItem::Binding(binding) = item else { continue };
        if binding.export_keyword.is_none() || binding.music_kind.is_none() {
            continue;
        }
        let (Ok(name), Ok(Expression::Chords(literal))) = (&binding.name, &binding.value) else { continue };
        let Some(key) = literal.context.as_ref().ok().and_then(|context| context_key(context, &keys)) else {
            continue;
        };
        let Some(chords) = pattern_chords(literal, &key, theory, source) else { continue };
        patterns.push(Pattern {
            name: name.value.to_string(),
            module: module.to_string(),
            doc: doc_above(tree, binding.span.start),
            major: key.is_major,
            chords,
        });
    }
}

fn key_from_text(text: &str) -> Option<Key> {
    let (tonic, mode) = text.split_once(' ')?;
    let pitch = typed_music_parser::music::parse_pitch_class(tonic, 0)?;
    Key::new(Spelled::of(&pitch), mode.trim())
}

fn context_key(context: &MusicContext, keys: &HashMap<&str, Key>) -> Option<Key> {
    context.items.iter().find_map(|item| match item {
        ContextItem::Key { key: Ok(KeySpec::Literal { tonic, mode, .. }), .. } => Key::new(Spelled::of(tonic), mode.value),
        ContextItem::Key { key: Ok(KeySpec::Path(path)), .. } => {
            path.segments.last().and_then(|segment| keys.get(segment.value).copied())
        }
        _ => None,
    })
}

/// The chords of a literal, relative to its key; `None` when one cannot be read (a `?`,
/// an unknown quality).
fn pattern_chords(literal: &ChordsLiteral, key: &Key, theory: &Theory, source: &str) -> Option<Vec<PatternChord>> {
    let rows = literal.rows.as_ref().ok()?;
    let mut chords: Vec<PatternChord> = Vec::new();
    let mut bar = 0;
    let mut previous: Vec<PatternChord> = Vec::new();
    for row in rows.iter() {
        for measure in row.measures.iter() {
            let mut this_bar = Vec::new();
            match measure {
                ChordMeasure::Chords { items, .. } => {
                    for item in items.iter() {
                        let ChordAtom::Symbol(symbol) = item.chord.as_ref().ok()? else { return None };
                        let duration = item.duration.as_ref().map(|duration| source[duration.span.clone()].to_string());
                        this_bar.push(pattern_chord(symbol, key, theory, bar, duration.unwrap_or_default())?);
                    }
                }
                ChordMeasure::Repeat(_) => {
                    this_bar = previous.iter().cloned().map(|chord| PatternChord { bar, ..chord }).collect();
                }
            }
            if this_bar.is_empty() {
                continue;
            }
            previous = this_bar.clone();
            chords.extend(this_bar);
            bar += 1;
        }
    }
    Some(chords)
}

fn pattern_chord(symbol: &ChordSymbol, key: &Key, theory: &Theory, bar: usize, duration: String) -> Option<PatternChord> {
    let quality = theory.quality(symbol.body.value);
    quality?;
    // `V7/V`: the chord is read in the key of the degree after the slash
    let (root_key, bass) = match &symbol.slash {
        Some(ChordRoot::Degree(of)) if matches!(symbol.root, ChordRoot::Degree(_)) => {
            (Key::new(key.degree(of.degree, of.accidental), "major")?, None)
        }
        Some(slash) => (*key, Some(relative(key, pitch_of(slash, key)?))),
        None => (*key, None),
    };
    let root = relative(key, pitch_of(&symbol.root, &root_key)?);
    Some(PatternChord {
        bar,
        root,
        body: symbol.body.value.to_string(),
        tensions: symbol.tensions.as_ref().map(|tensions| tensions.value.to_string()),
        bass,
        duration,
        triad: Triad::of(quality),
        tones: tones(quality),
    })
}

fn pitch_of(root: &ChordRoot, key: &Key) -> Option<Spelled> {
    crate::music::chord_root(root, Some(key))
}

/// Letter steps and semitones from the key's tonic up to a pitch.
fn relative(key: &Key, pitch: Spelled) -> (i32, i32) {
    (
        (pitch.letter as i32 - key.tonic.letter as i32).rem_euclid(7),
        (pitch.pitch_class() - key.tonic.pitch_class()).rem_euclid(12),
    )
}

/// The written chord as the matching sees it.
pub fn written(key: &Key, root: Spelled, quality: Option<&Quality>) -> Written {
    Written {
        root: relative(key, root),
        triad: Triad::of(quality),
        tones: tones(quality),
    }
}

/// The `///` lines right above `start`, without the slashes.
fn doc_above(tree: &TypedMusicAST, start: usize) -> String {
    let source = tree.source();
    let mut lines: Vec<&str> = Vec::new();
    let mut boundary = source[..start].rfind('\n').map(|at| at + 1).unwrap_or(0);
    for comment in tree.comments().iter().rev() {
        if comment.span.end > boundary {
            continue;
        }
        let between = &source[comment.span.end..boundary];
        let line_start = source[..comment.span.start].rfind('\n').map(|at| at + 1).unwrap_or(0);
        if !source[line_start..comment.span.start].trim().is_empty()
            || !between.trim().is_empty()
            || between.matches('\n').count() > 1
            || !comment.text.starts_with("///")
        {
            break;
        }
        let text = &comment.text[3..];
        lines.push(text.strip_prefix(' ').unwrap_or(text).trim_end());
        boundary = line_start;
    }
    lines.reverse();
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIBRARY: &str = r#"
/// Royal road
/// ---ja
/// 王道進行
export const chords ROYAL_ROAD = chords in C major, 4/4 { | FM7 | G7 | Em7 | Am7 | }

/// ii-V-I
export const chords TWO_FIVE_ONE = chords in C major { | Dm7 G7 | CM7 | }

/// a song of the library's own: not a pattern
const chords SONG = chords in C major { | C | F | }

/// in A minor, by degrees
export const chords LAMENT = chords in A minor { | Im | VIIm | VI | V7 | }
"#;

    fn library() -> PatternLibrary {
        PatternLibrary::read(
            &[("@pop/progressions".to_string(), LIBRARY.to_string())],
            typed_music_semantics::program::STD_MODULES,
        )
    }

    fn key(text: &str) -> Key {
        key_from_text(text).unwrap()
    }

    fn chord(key_text: &str, root: &str, body: &str) -> Written {
        let theory = Theory::from_files(
            typed_music_semantics::program::STD_MODULES
                .iter()
                .map(|(_, source)| TypedMusicAST::parse(*source))
                .collect::<Vec<_>>()
                .iter()
                .map(TypedMusicAST::ast),
        );
        let pitch = typed_music_parser::music::parse_pitch_class(root, 0).unwrap();
        written(&key(key_text), Spelled::of(&pitch), theory.quality(body))
    }

    #[test]
    fn reads_exported_progressions_with_a_key() {
        let library = library();
        let names: Vec<&str> = library.patterns.iter().map(|pattern| pattern.name.as_str()).collect();
        assert_eq!(names, ["ROYAL_ROAD", "TWO_FIVE_ONE", "LAMENT"]);
        assert!(library.patterns[0].doc.contains("---ja"));
        assert_eq!(library.patterns[1].chords[1].bar, 0);
        assert_eq!(library.patterns[1].chords[2].bar, 1);
    }

    #[test]
    fn continues_what_is_written_in_any_key() {
        let library = library();
        // `| BbM7 | C7 |` in F major is IV V: the royal road goes on with iii vi
        let before = [chord("F major", "Bb", "M7"), chord("F major", "C", "7")];
        let offers = library.offers(&before, &[], true);
        assert_eq!(offers[0].pattern.name, "ROYAL_ROAD");
        assert_eq!(offers[0].range, 2..4);
        let f = key("F major");
        assert_eq!(offers[0].pattern.text(offers[0].range.clone(), &f, false, true, true), "| Am7 | Dm7 |");
        assert_eq!(offers[0].pattern.text(offers[0].range.clone(), &f, true, true, true), "| IIIm7 | VIm7 |");

        // half a bar of ii-V: the V finishes the bar
        let offers = library.offers(&[chord("G major", "A", "m7")], &[], true);
        let two_five = offers.iter().find(|offer| offer.pattern.name == "TWO_FIVE_ONE").unwrap();
        assert_eq!(two_five.pattern.text(two_five.range.clone(), &key("G major"), false, true, true), "D7 | GM7 |");

        // nothing written: every pattern, whole
        assert_eq!(library.offers(&[], &[], true).len(), 3);
        // a minor pattern in a major key is read from the relative minor
        let lament = library.patterns.iter().find(|pattern| pattern.name == "LAMENT").unwrap();
        assert_eq!(lament.text(0..4, &key("C major"), false, false, true), "Am | Gm | F | E7 |");
    }

    #[test]
    fn fills_the_gap_before_what_follows() {
        let library = library();
        let c = "C major";
        let offers = library.offers(&[chord(c, "F", "M7")], &[chord(c, "A", "m7")], true);
        assert_eq!(offers[0].pattern.name, "ROYAL_ROAD");
        assert_eq!(offers[0].range, 1..3);
        assert_eq!(offers[0].matched, 2);
    }
}
