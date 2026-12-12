//! `chords` and `phrase` literals.
//!
//! ```text
//! chords_literal ::= "chords" music_context "{" [ lf ] [ chord_rows ] "}"
//! phrase_literal ::= "phrase" [ music_context ] "{" [ lf ] [ phrase_rows ] "}"
//! music_context  ::= context_item { "," context_item }
//! context_item   ::= "in" key_spec | "over" path | meter | "octave" integer
//! ```
//!
//! Chord symbols and notes are not tokens: the lexer splits `C#m7(b9)/E` into
//! `C` `#` `m7` `(` `b9` `)` `/` `E`. Each is read back as a run of adjacent tokens
//! (see [`Lexer::take_adjacent_run`]) and its text scanned by [`crate::music`].

use allocator_api2::vec::Vec;
use bumpalo::Bump;

use crate::{
    ast::{
        ChordAtom, ChordItem, ChordMeasure, ChordRow, ChordsLiteral, ContextItem, Duration,
        Dynamic, DynamicValue, KeySpec, Meter, MusicContext, NoteItem, PhraseAtom, PhraseEmbed,
        PhraseItem, PhraseLiteral, PhraseMeasure, PhraseRow, Tuplet,
    },
    error::{ParseError, ParseErrorKind, error_here, recover_until_balanced},
    lexer::{Lexer, TokenKind},
    music::{NoteError, NoteText, parse_chord_symbol, parse_note, parse_pitch_class},
    parser::{
        Errors, ParserLexer, alloc_slice, expect_close,
        expression::{eat_integer, expect_expression},
        types::parse_path,
    },
};

// ============================================================================
// context
// ============================================================================

/// `music_context ::= context_item { "," context_item }`. `None` unless the cursor is at
/// a context item.
fn parse_music_context<'input, 'allocator>(
    lexer: &mut Lexer<'input>,
    errors: &mut Errors,
    allocator: &'allocator Bump,
) -> Option<MusicContext<'input, 'allocator>> {
    let anchor = lexer.cast_anchor();
    let first = parse_context_item(lexer, errors, allocator)?;

    let mut items = Vec::new_in(allocator);
    items.push(first);

    while lexer.eat(TokenKind::Comma).is_some() {
        match parse_context_item(lexer, errors, allocator) {
            Some(item) => items.push(item),
            None => {
                errors.push(error_here(lexer, ParseErrorKind::InvalidContextItem));
                break;
            }
        }
    }

    Some(MusicContext {
        items: alloc_slice(allocator, items),
        span: anchor.elapsed(lexer),
    })
}

fn parse_context_item<'input, 'allocator>(
    lexer: &mut Lexer<'input>,
    errors: &mut Errors,
    allocator: &'allocator Bump,
) -> Option<ContextItem<'input, 'allocator>> {
    let anchor = lexer.cast_anchor();

    match lexer.kind() {
        TokenKind::In => {
            let in_keyword = lexer.take_span();
            let key = match parse_key_spec(lexer, errors, allocator) {
                Some(key) => Ok(key),
                None => {
                    errors.push(error_here(lexer, ParseErrorKind::MissingKey));
                    Err(())
                }
            };
            Some(ContextItem::Key {
                in_keyword,
                key,
                span: anchor.elapsed(lexer),
            })
        }
        TokenKind::Over => {
            let over_keyword = lexer.take_span();
            let progression = match parse_path(lexer, errors, allocator) {
                Some(path) => Ok(path),
                None => {
                    errors.push(error_here(lexer, ParseErrorKind::MissingProgression));
                    Err(())
                }
            };
            Some(ContextItem::Over {
                over_keyword,
                progression,
                span: anchor.elapsed(lexer),
            })
        }
        TokenKind::Octave => {
            let octave_keyword = lexer.take_span();
            let octave = match eat_integer(lexer) {
                Some(octave) => Ok(octave),
                None => {
                    errors.push(error_here(lexer, ParseErrorKind::MissingOctaveValue));
                    Err(())
                }
            };
            Some(ContextItem::Octave {
                octave_keyword,
                octave,
                span: anchor.elapsed(lexer),
            })
        }
        TokenKind::IntegerLiteral => {
            let numerator = lexer.take_text();
            let denominator = match lexer.eat(TokenKind::Slash).and_then(|_| eat_integer(lexer)) {
                Some(denominator) => Ok(denominator),
                None => {
                    errors.push(error_here(lexer, ParseErrorKind::MissingMeterDenominator));
                    Err(())
                }
            };
            Some(ContextItem::Meter(Meter {
                numerator,
                denominator,
                span: anchor.elapsed(lexer),
            }))
        }
        _ => None,
    }
}

/// `key_spec ::= pitch_class identifier | path`
///
/// `C# minor` is a literal key: a run that reads as a pitch class, then a mode. Anything
/// else (`KEY`, `Keys.CMajor`) is a path to a constant.
fn parse_key_spec<'input, 'allocator>(
    lexer: &mut Lexer<'input>,
    errors: &mut Errors,
    allocator: &'allocator Bump,
) -> Option<KeySpec<'input, 'allocator>> {
    let anchor = lexer.cast_anchor();

    if let Some(run) = lexer.take_adjacent_run(|kind| {
        matches!(
            kind,
            TokenKind::Comma | TokenKind::BraceLeft | TokenKind::Dot
        )
    }) && let Some(tonic) = parse_pitch_class(run.value, run.span.start)
        && lexer.kind().can_be_identifier()
    {
        let mode = lexer.eat_ident().unwrap();
        return Some(KeySpec::Literal {
            tonic,
            mode,
            span: anchor.elapsed(lexer),
        });
    }

    lexer.back_to_anchor(anchor);
    parse_path(lexer, errors, allocator).map(KeySpec::Path)
}

// ============================================================================
// shared pieces
// ============================================================================

/// Whether the token at the cursor starts exactly where the last consumed one ended.
fn at_adjacent_token(lexer: &mut Lexer<'_>) -> bool {
    let end = lexer.previous_end();
    lexer
        .current()
        .map(|token| token.span.start == end)
        .unwrap_or(false)
}

/// `duration ::= ":" integer { "." }`. `None` unless the cursor is at `:`.
///
/// The dots have to touch the number: `:2.` is a dotted half note. The lexer reads `..`
/// as one token, which counts as two dots.
fn parse_duration<'input>(
    lexer: &mut Lexer<'input>,
    errors: &mut Errors,
) -> Option<Duration<'input>> {
    let anchor = lexer.cast_anchor();
    lexer.eat(TokenKind::Colon)?;

    let value = match eat_integer(lexer) {
        Some(value) => Ok(value),
        None => {
            errors.push(error_here(lexer, ParseErrorKind::MissingNoteValue));
            Err(())
        }
    };

    let mut dots: u8 = 0;
    if value.is_ok() {
        loop {
            let added = match lexer.kind() {
                TokenKind::Dot => 1,
                TokenKind::DotDot => 2,
                _ => break,
            };
            if !at_adjacent_token(lexer) {
                break;
            }
            lexer.next();
            dots = dots.saturating_add(added);
        }
    }

    Some(Duration {
        value,
        dots,
        span: anchor.elapsed(lexer),
    })
}

/// Tokens that end a measure: its bar line, the end of the row, or the end of the body.
fn ends_measure(kind: TokenKind) -> bool {
    matches!(
        kind,
        TokenKind::VerticalLine
            | TokenKind::LineFeed
            | TokenKind::BraceRight
            | TokenKind::ParenthesisRight
            | TokenKind::BracketRight
            | TokenKind::None
    )
}

/// Parses `[ lf ] [ row [ lf [ rows ] ] ] "}"` after the `{` of a music literal.
///
/// `row` is called with the cursor at the `|` that opens a row.
fn parse_rows<'input, 'allocator, Row>(
    lexer: &mut Lexer<'input>,
    errors: &mut Errors,
    allocator: &'allocator Bump,
    mut row: impl FnMut(&mut Lexer<'input>, &mut Errors) -> Row,
) -> &'allocator [Row] {
    let mut rows = Vec::new_in(allocator);

    lexer.skip_line_feed();

    loop {
        match lexer.kind() {
            TokenKind::BraceRight
            | TokenKind::ParenthesisRight
            | TokenKind::BracketRight
            | TokenKind::None => break,
            TokenKind::VerticalLine => rows.push(row(lexer, errors)),
            _ => {
                errors.push(recover_until_balanced(
                    lexer,
                    &[TokenKind::LineFeed, TokenKind::BraceRight],
                    ParseErrorKind::MissingBarLine,
                ));
            }
        }

        // a row ends at a line feed; anything else left on its line is not a bar
        match lexer.kind() {
            TokenKind::LineFeed => lexer.skip_line_feed(),
            TokenKind::BraceRight
            | TokenKind::ParenthesisRight
            | TokenKind::BracketRight
            | TokenKind::None => break,
            _ => errors.push(recover_until_balanced(
                lexer,
                &[TokenKind::LineFeed, TokenKind::BraceRight],
                ParseErrorKind::UnclosedMeasure,
            )),
        }
    }

    expect_close(
        lexer,
        errors,
        TokenKind::BraceRight,
        ParseErrorKind::UnclosedMusicBody,
    );

    alloc_slice(allocator, rows)
}

/// The measures of one row, with the cursor at its opening `|`:
/// `"|" { measure "|" }`, ending at a line feed or the end of the body.
fn parse_measures<'input, 'allocator, Measure>(
    lexer: &mut Lexer<'input>,
    errors: &mut Errors,
    allocator: &'allocator Bump,
    mut measure: impl FnMut(&mut Lexer<'input>, &mut Errors) -> Measure,
) -> &'allocator [Measure] {
    let mut measures = Vec::new_in(allocator);
    lexer.next();

    loop {
        if ends_measure(lexer.kind()) {
            break;
        }

        measures.push(measure(lexer, errors));

        if lexer.eat(TokenKind::VerticalLine).is_none() {
            errors.push(error_here(lexer, ParseErrorKind::UnclosedMeasure));
            break;
        }
    }

    alloc_slice(allocator, measures)
}

/// Collects `entry` until the end of a measure. An entry that cannot even start is
/// reported and skipped one token at a time.
fn parse_measure_items<'input, 'allocator, Item>(
    lexer: &mut Lexer<'input>,
    errors: &mut Errors,
    allocator: &'allocator Bump,
    mut entry: impl FnMut(&mut Lexer<'input>, &mut Errors) -> Option<Item>,
) -> &'allocator [Item] {
    let mut items = Vec::new_in(allocator);

    while !ends_measure(lexer.kind()) {
        match entry(lexer, errors) {
            Some(item) => items.push(item),
            None => {
                let span = lexer.take_span();
                errors.push(ParseError {
                    kind: ParseErrorKind::InvalidMeasureItem,
                    span,
                });
            }
        }
    }

    alloc_slice(allocator, items)
}

// ============================================================================
// chord progressions
// ============================================================================

/// `chords in Cb major, 4/4 { | Cb | Cbdim7 | }`, with the cursor at `chords`.
pub(crate) fn parse_chords_literal<'input, 'allocator>(
    lexer: &mut Lexer<'input>,
    errors: &mut Errors,
    allocator: &'allocator Bump,
) -> ChordsLiteral<'input, 'allocator> {
    let anchor = lexer.cast_anchor();
    let chords_keyword = lexer.take_span();

    let context = match parse_music_context(lexer, errors, allocator) {
        Some(context) => Ok(context),
        None => {
            errors.push(error_here(lexer, ParseErrorKind::MissingMusicContext));
            Err(())
        }
    };

    let rows = if lexer.eat(TokenKind::BraceLeft).is_some() {
        Ok(parse_rows(lexer, errors, allocator, |lexer, errors| {
            let row_anchor = lexer.cast_anchor();
            let measures = parse_measures(lexer, errors, allocator, |lexer, errors| {
                parse_chord_measure(lexer, errors, allocator)
            });
            ChordRow {
                measures,
                span: row_anchor.elapsed(lexer),
            }
        }))
    } else {
        errors.push(error_here(lexer, ParseErrorKind::MissingMusicBody));
        Err(())
    };

    ChordsLiteral {
        chords_keyword,
        context,
        rows,
        span: anchor.elapsed(lexer),
    }
}

fn parse_chord_measure<'input, 'allocator>(
    lexer: &mut Lexer<'input>,
    errors: &mut Errors,
    allocator: &'allocator Bump,
) -> ChordMeasure<'input, 'allocator> {
    let anchor = lexer.cast_anchor();

    if let Some(repeat) = lexer.eat(TokenKind::Percent) {
        return ChordMeasure::Repeat(repeat);
    }

    let items = parse_measure_items(lexer, errors, allocator, parse_chord_item);
    ChordMeasure::Chords {
        items,
        span: anchor.elapsed(lexer),
    }
}

/// Tokens that end a chord symbol. `(` and `)` do not: they hold its tensions.
fn ends_chord_symbol(kind: TokenKind) -> bool {
    matches!(
        kind,
        TokenKind::VerticalLine
            | TokenKind::DoubleVerticalLine
            | TokenKind::Colon
            | TokenKind::BraceLeft
            | TokenKind::BraceRight
            | TokenKind::BracketRight
            | TokenKind::Exclamation
            | TokenKind::QuestionMark
            | TokenKind::Percent
    )
}

/// `chord_item ::= [ "!" ] chord_atom [ duration ]`
fn parse_chord_item<'input>(
    lexer: &mut Lexer<'input>,
    errors: &mut Errors,
) -> Option<ChordItem<'input>> {
    let anchor = lexer.cast_anchor();
    let unchecked = lexer.eat(TokenKind::Exclamation);

    let chord = if let Some(placeholder) = lexer.eat(TokenKind::QuestionMark) {
        Ok(ChordAtom::Placeholder(placeholder))
    } else if let Some(run) = lexer.take_adjacent_run(ends_chord_symbol) {
        match parse_chord_symbol(run.value, run.span.start) {
            Ok(symbol) => Ok(ChordAtom::Symbol(symbol)),
            Err(_) => {
                errors.push(ParseError {
                    kind: ParseErrorKind::InvalidChordSymbol,
                    span: run.span,
                });
                Err(())
            }
        }
    } else if unchecked.is_some() {
        errors.push(error_here(lexer, ParseErrorKind::InvalidChordSymbol));
        Err(())
    } else {
        return None;
    };

    let duration = parse_duration(lexer, errors);

    Some(ChordItem {
        unchecked,
        chord,
        duration,
        span: anchor.elapsed(lexer),
    })
}

// ============================================================================
// phrases
// ============================================================================

/// `phrase over MAIN { | Eb5:4 Gb5:8 | }`, with the cursor at `phrase`.
pub(crate) fn parse_phrase_literal<'input, 'allocator>(
    lexer: &mut Lexer<'input>,
    errors: &mut Errors,
    allocator: &'allocator Bump,
) -> PhraseLiteral<'input, 'allocator> {
    let anchor = lexer.cast_anchor();
    let phrase_keyword = lexer.take_span();

    let context = parse_music_context(lexer, errors, allocator);

    let rows = if lexer.eat(TokenKind::BraceLeft).is_some() {
        Ok(parse_rows(lexer, errors, allocator, |lexer, errors| {
            let row_anchor = lexer.cast_anchor();
            let measures = parse_measures(lexer, errors, allocator, |lexer, errors| {
                parse_phrase_measure(lexer, errors, allocator)
            });
            PhraseRow {
                measures,
                span: row_anchor.elapsed(lexer),
            }
        }))
    } else {
        errors.push(error_here(lexer, ParseErrorKind::MissingMusicBody));
        Err(())
    };

    PhraseLiteral {
        phrase_keyword,
        context,
        rows,
        span: anchor.elapsed(lexer),
    }
}

fn parse_phrase_measure<'input, 'allocator>(
    lexer: &mut Lexer<'input>,
    errors: &mut Errors,
    allocator: &'allocator Bump,
) -> PhraseMeasure<'input, 'allocator> {
    let anchor = lexer.cast_anchor();

    if let Some(repeat) = lexer.eat(TokenKind::Percent) {
        return PhraseMeasure::Repeat(repeat);
    }

    let items = parse_measure_items(lexer, errors, allocator, |lexer, errors| {
        parse_phrase_item(lexer, errors, allocator)
    });
    PhraseMeasure::Items {
        items,
        span: anchor.elapsed(lexer),
    }
}

/// `phrase_item ::= note_item | tuplet | dynamic | phrase_embed`
fn parse_phrase_item<'input, 'allocator>(
    lexer: &mut Lexer<'input>,
    errors: &mut Errors,
    allocator: &'allocator Bump,
) -> Option<PhraseItem<'input, 'allocator>> {
    let anchor = lexer.cast_anchor();

    match lexer.kind() {
        TokenKind::ParenthesisLeft => {
            Some(PhraseItem::Tuplet(parse_tuplet(lexer, errors, allocator)))
        }
        TokenKind::At => {
            lexer.next();
            let value = if let Some(name) = lexer.eat_ident() {
                Ok(DynamicValue::Name(name))
            } else if let Some(velocity) = eat_integer(lexer) {
                Ok(DynamicValue::Velocity(velocity))
            } else {
                errors.push(error_here(lexer, ParseErrorKind::MissingDynamicValue));
                Err(())
            };
            Some(PhraseItem::Dynamic(Dynamic {
                value,
                span: anchor.elapsed(lexer),
            }))
        }
        TokenKind::BraceLeft => {
            lexer.next();
            lexer.skip_line_feed();
            let expression =
                expect_expression(lexer, errors, allocator, ParseErrorKind::MissingExpression);
            lexer.skip_line_feed();
            expect_close(
                lexer,
                errors,
                TokenKind::BraceRight,
                ParseErrorKind::UnclosedPhraseEmbed,
            );
            Some(PhraseItem::Embed(allocator.alloc(PhraseEmbed {
                expression,
                span: anchor.elapsed(lexer),
            })))
        }
        _ => parse_note_item(lexer, errors, allocator)
            .map(|note| PhraseItem::Note(allocator.alloc(note))),
    }
}

/// `(3 E5:8 F5 G5)` / `(5:4 ...)`, with the cursor at `(`.
fn parse_tuplet<'input, 'allocator>(
    lexer: &mut Lexer<'input>,
    errors: &mut Errors,
    allocator: &'allocator Bump,
) -> &'allocator Tuplet<'input, 'allocator> {
    let anchor = lexer.cast_anchor();
    lexer.next();

    let count = match eat_integer(lexer) {
        Some(count) => count,
        None => {
            errors.push(error_here(lexer, ParseErrorKind::MissingTupletRatio));
            crate::ast::Spanned::new("", lexer.previous_end()..lexer.previous_end())
        }
    };

    let in_time_of = lexer
        .eat(TokenKind::Colon)
        .map(|_| match eat_integer(lexer) {
            Some(value) => Ok(value),
            None => {
                errors.push(error_here(lexer, ParseErrorKind::MissingTupletRatio));
                Err(())
            }
        });

    let items = parse_measure_items(lexer, errors, allocator, |lexer, errors| {
        parse_phrase_item(lexer, errors, allocator)
    });
    if items.is_empty() {
        errors.push(error_here(lexer, ParseErrorKind::MissingTupletItems));
    }

    expect_close(
        lexer,
        errors,
        TokenKind::ParenthesisRight,
        ParseErrorKind::UnclosedTuplet,
    );

    allocator.alloc(Tuplet {
        count,
        in_time_of,
        items,
        span: anchor.elapsed(lexer),
    })
}

/// Tokens that end a note.
fn ends_note(kind: TokenKind) -> bool {
    matches!(
        kind,
        TokenKind::VerticalLine
            | TokenKind::DoubleVerticalLine
            | TokenKind::Colon
            | TokenKind::Tilde
            | TokenKind::Circumflex
            | TokenKind::BracketLeft
            | TokenKind::BracketRight
            | TokenKind::ParenthesisLeft
            | TokenKind::ParenthesisRight
            | TokenKind::BraceLeft
            | TokenKind::BraceRight
            | TokenKind::At
            | TokenKind::Exclamation
            | TokenKind::QuestionMark
            | TokenKind::Percent
    )
}

fn note_error_kind(error: NoteError) -> ParseErrorKind {
    match error {
        NoteError::Invalid => ParseErrorKind::InvalidNote,
        NoteError::MissingOctave => ParseErrorKind::MissingOctave,
        NoteError::InvalidDegree => ParseErrorKind::InvalidDegree,
    }
}

/// `note_item ::= [ "!" ] phrase_atom [ duration ] { articulation } [ "~" ]`
fn parse_note_item<'input, 'allocator>(
    lexer: &mut Lexer<'input>,
    errors: &mut Errors,
    allocator: &'allocator Bump,
) -> Option<NoteItem<'input, 'allocator>> {
    let anchor = lexer.cast_anchor();
    let unchecked = lexer.eat(TokenKind::Exclamation);

    let atom = match lexer.kind() {
        TokenKind::QuestionMark => Ok(PhraseAtom::Placeholder(lexer.take_span())),
        TokenKind::BracketLeft => Ok(parse_chord_tones(lexer, errors, allocator)),
        _ => match lexer.take_adjacent_run(ends_note) {
            Some(run) => match parse_note(run.value, run.span.start) {
                Ok(NoteText::Tone(tone)) => Ok(PhraseAtom::Tone(tone)),
                Ok(NoteText::Rest) => Ok(PhraseAtom::Rest(run.span)),
                Err(error) => {
                    errors.push(ParseError {
                        kind: note_error_kind(error),
                        span: run.span,
                    });
                    Err(())
                }
            },
            None if unchecked.is_some() => {
                errors.push(error_here(lexer, ParseErrorKind::InvalidNote));
                Err(())
            }
            None => return None,
        },
    };

    let duration = parse_duration(lexer, errors);

    let mut articulations = Vec::new_in(allocator);
    while lexer.eat(TokenKind::Circumflex).is_some() {
        match lexer.eat_ident() {
            Some(name) => articulations.push(Ok(name)),
            None => {
                errors.push(error_here(lexer, ParseErrorKind::MissingArticulationName));
                articulations.push(Err(()));
            }
        }
    }

    let tie = lexer.eat(TokenKind::Tilde);

    Some(NoteItem {
        unchecked,
        atom,
        duration,
        articulations: alloc_slice(allocator, articulations),
        tie,
        span: anchor.elapsed(lexer),
    })
}

/// `[C4 E4 G4]`, with the cursor at `[`.
fn parse_chord_tones<'allocator>(
    lexer: &mut Lexer<'_>,
    errors: &mut Errors,
    allocator: &'allocator Bump,
) -> PhraseAtom<'allocator> {
    let anchor = lexer.cast_anchor();
    lexer.next();

    let mut tones = Vec::new_in(allocator);
    loop {
        let kind = lexer.kind();
        if kind == TokenKind::BracketRight || ends_measure(kind) {
            break;
        }

        match lexer.take_adjacent_run(ends_note) {
            Some(run) => match parse_note(run.value, run.span.start) {
                Ok(NoteText::Tone(tone)) => tones.push(tone),
                Ok(NoteText::Rest) => errors.push(ParseError {
                    kind: ParseErrorKind::InvalidNote,
                    span: run.span,
                }),
                Err(error) => errors.push(ParseError {
                    kind: note_error_kind(error),
                    span: run.span,
                }),
            },
            None => {
                let span = lexer.take_span();
                errors.push(ParseError {
                    kind: ParseErrorKind::InvalidNote,
                    span,
                });
            }
        }
    }

    expect_close(
        lexer,
        errors,
        TokenKind::BracketRight,
        ParseErrorKind::UnclosedChordNotes,
    );

    PhraseAtom::Chord {
        tones: alloc_slice(allocator, tones),
        span: anchor.elapsed(lexer),
    }
}
