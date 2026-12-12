//! Recursive descent parser for TypedMusic.
//!
//! The grammar this follows is `typed-music-grammar`, which is verified to be LR(1).
//!
//! # Shape
//!
//! Every rule is a free function with the same signature:
//!
//! ```ignore
//! fn parse_x<'input, 'allocator>(
//!     lexer: &mut Lexer<'input>,
//!     errors: &mut Errors,
//!     allocator: &'allocator Bump,
//! ) -> Option<X<'input, 'allocator>>
//! ```
//!
//! `None` means *this rule does not apply here*; the lexer is left where it started so the
//! caller can try something else. A rule that has committed never returns `None`: it fills
//! the hole with `Err(())`, records a [`ParseError`], and keeps going. That is what lets the
//! parser return a usable tree for broken input instead of stopping at the first mistake.
//!
//! Backtracking is free: [`Lexer::cast_anchor`] / [`Lexer::back_to_anchor`] just move an
//! index into the token vector.
//!
//! # Line feeds
//!
//! TypedMusic is line sensitive, so the lexer hands line feeds to the parser. Each rule
//! skips them exactly where the grammar allows a line break: after an opening bracket,
//! around list separators, after a binary operator or `=`. Everywhere else a line feed
//! ends the construct, which is how a statement ends without a `;`.

use std::ops::Range;

use allocator_api2::vec::Vec;
use bumpalo::Bump;

use crate::{
    ast::{Ident, LiteralText, SourceFile, Spanned},
    error::{ParseError, ParseErrorKind, recover_until_balanced},
    lexer::{GetKind, Lexer, Token, TokenKind},
    parser::declaration::parse_top_item,
};

pub(crate) mod declaration;
pub(crate) mod expression;
pub(crate) mod music;
pub(crate) mod statement;
pub(crate) mod types;

/// Errors are collected in a plain `std` vec: they outlive the arena, so the caller can keep
/// them after the tree is dropped.
pub type Errors = std::vec::Vec<ParseError>;

pub(crate) type BumpVec<'allocator, T> = Vec<T, &'allocator Bump>;

pub fn parse_source_file<'input, 'allocator>(
    lexer: &mut Lexer<'input>,
    errors: &mut Errors,
    allocator: &'allocator Bump,
) -> &'allocator SourceFile<'input, 'allocator> {
    let anchor = lexer.cast_anchor();
    let mut items = Vec::new_in(allocator);

    loop {
        let more = parse_list(
            lexer,
            errors,
            ListShape {
                separator: Separator::SemicolonOrLineFeed,
                close: TokenKind::None,
                invalid: ParseErrorKind::InvalidTopLevelItem,
                missing_separator: ParseErrorKind::MissingItemSeparator,
            },
            |lexer, errors| parse_top_item(lexer, errors, allocator),
        );
        items.extend(more);

        // `parse_list` stops at a closing bracket that nothing opened. Nothing else
        // will look at it, so report it here and carry on after it.
        if lexer.current().is_none() {
            break;
        }
        let span = lexer.take_span();
        errors.push(ParseError {
            kind: ParseErrorKind::InvalidTopLevelItem,
            span,
        });
    }

    allocator.alloc(SourceFile {
        items: alloc_slice(allocator, items),
        span: anchor.elapsed(lexer),
    })
}

/// Moves a bump `Vec` into the arena and hands back a slice of it.
///
/// The `Vec`'s buffer already lives in the arena; this only parks the three-word header
/// there too, so the resulting `&'allocator [T]` outlives the local. An empty vec costs
/// nothing at all.
pub(crate) fn alloc_slice<'allocator, T>(
    allocator: &'allocator Bump,
    vec: BumpVec<'allocator, T>,
) -> &'allocator [T] {
    if vec.is_empty() {
        &[]
    } else {
        allocator.alloc(vec).as_slice()
    }
}

/// Small conveniences on top of the lexer, shared by every rule.
pub(crate) trait ParserLexer<'input> {
    /// The kind of the token at the cursor, or [`TokenKind::None`] at end of input.
    fn kind(&mut self) -> TokenKind;

    /// The kind `offset` tokens after the cursor, without moving it.
    fn lookahead(&mut self, offset: usize) -> TokenKind;

    /// The kind of the first token after the cursor that is not a line feed.
    fn kind_after_line_feeds(&mut self) -> TokenKind;

    /// Consumes the token at the cursor and returns its span.
    fn take_span(&mut self) -> Range<usize>;

    /// Consumes the token at the cursor if it has `kind`, and returns its span.
    fn eat(&mut self, kind: TokenKind) -> Option<Range<usize>>;

    /// Consumes an identifier, including contextual keywords used as names.
    fn eat_ident(&mut self) -> Option<Ident<'input>>;

    /// The text and span of the token at the cursor, consumed.
    fn take_text(&mut self) -> LiteralText<'input>;

    /// Whether the token at the cursor starts exactly where `previous` ended.
    fn is_adjacent_to_previous(&mut self, previous: &Token<'_>) -> bool;
}

impl<'input> ParserLexer<'input> for Lexer<'input> {
    fn kind(&mut self) -> TokenKind {
        self.current().get_kind()
    }

    fn lookahead(&mut self, offset: usize) -> TokenKind {
        let anchor = self.cast_anchor();

        let mut kind = TokenKind::None;
        for _ in 0..=offset {
            kind = self.current().get_kind();
            if kind == TokenKind::None {
                break;
            }
            self.next();
        }

        self.back_to_anchor(anchor);
        kind
    }

    fn kind_after_line_feeds(&mut self) -> TokenKind {
        let anchor = self.cast_anchor();
        self.skip_line_feed();
        let kind = self.kind();
        self.back_to_anchor(anchor);
        kind
    }

    fn take_span(&mut self) -> Range<usize> {
        self.next().map(|token| token.span).unwrap_or_default()
    }

    fn eat(&mut self, kind: TokenKind) -> Option<Range<usize>> {
        (self.kind() == kind).then(|| self.take_span())
    }

    fn eat_ident(&mut self) -> Option<Ident<'input>> {
        if !self.kind().can_be_identifier() {
            return None;
        }

        let token = self.next().unwrap();
        Some(Spanned::new(token.text, token.span))
    }

    fn take_text(&mut self) -> LiteralText<'input> {
        match self.next() {
            Some(token) => Spanned::new(token.text, token.span),
            None => Spanned::new("", 0..0),
        }
    }

    fn is_adjacent_to_previous(&mut self, previous: &Token<'_>) -> bool {
        self.current()
            .map(|token| previous.is_adjacent_to(&token))
            .unwrap_or(false)
    }
}

/// What separates the entries of a list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Separator {
    /// `,` or a line feed: lists inside brackets, and the `{ }` of declarations and
    /// literals.
    CommaOrLineFeed,
    /// `;` or a line feed: statements, top level items and interface members.
    SemicolonOrLineFeed,
}

impl Separator {
    fn token(self) -> TokenKind {
        match self {
            Separator::CommaOrLineFeed => TokenKind::Comma,
            Separator::SemicolonOrLineFeed => TokenKind::Semicolon,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct ListShape {
    pub separator: Separator,
    /// The token that ends the list, not consumed. [`TokenKind::None`] for the end of
    /// input.
    pub close: TokenKind,
    /// Reported when an entry cannot be parsed at all.
    pub invalid: ParseErrorKind,
    /// Reported when two entries are not separated.
    pub missing_separator: ParseErrorKind,
}

fn is_closing_bracket(kind: TokenKind) -> bool {
    matches!(
        kind,
        TokenKind::BraceRight | TokenKind::ParenthesisRight | TokenKind::BracketRight
    )
}

/// Parses `[ lf ] [ x [ sep [ lf ] x ]... ] [ sep ] [ lf ]` up to, but not including,
/// `shape.close`: the shape every separated list of the grammar has.
///
/// It also stops, without consuming it, at any closing bracket that is not
/// `shape.close`, so a list never runs past the construct that encloses it; the caller
/// reports the missing `shape.close`.
pub(crate) fn parse_list<'input, T>(
    lexer: &mut Lexer<'input>,
    errors: &mut Errors,
    shape: ListShape,
    mut entry: impl FnMut(&mut Lexer<'input>, &mut Errors) -> Option<T>,
) -> std::vec::Vec<T> {
    let separator = shape.separator.token();
    let recovery = [separator, TokenKind::LineFeed, shape.close];
    let mut entries = std::vec::Vec::new();

    lexer.skip_line_feed();

    loop {
        let kind = lexer.kind();
        if kind == shape.close || kind == TokenKind::None || is_closing_bracket(kind) {
            break;
        }

        match entry(lexer, errors) {
            Some(value) => entries.push(value),
            // In `function f( {`, the `{` is far more likely the body than part of the
            // list. Leave it to the caller, which reports the missing close.
            None if kind == TokenKind::BraceLeft && shape.close != TokenKind::BraceRight => break,
            None => {
                // Stops at a separator, a line feed, the close, or a closing bracket:
                // each of which the code below or the next iteration consumes or stops at.
                errors.push(recover_or_report_here(lexer, &recovery, shape.invalid));
            }
        }

        let kind = lexer.kind();
        if kind == separator {
            lexer.next();
            lexer.skip_line_feed();
        } else if kind == TokenKind::LineFeed {
            lexer.skip_line_feed();
        } else if kind == shape.close || kind == TokenKind::None || is_closing_bracket(kind) {
            break;
        } else {
            errors.push(recover_or_report_here(
                lexer,
                &recovery,
                shape.missing_separator,
            ));
        }
    }

    entries
}

/// [`recover_until_balanced`], but when there is nothing to skip the error covers the
/// token at the cursor instead of an empty range.
pub(crate) fn recover_or_report_here(
    lexer: &mut Lexer<'_>,
    until: &[TokenKind],
    kind: ParseErrorKind,
) -> ParseError {
    let before = lexer.previous_end();
    let error = recover_until_balanced(lexer, until, kind);
    if lexer.previous_end() == before {
        crate::error::error_here(lexer, kind)
    } else {
        error
    }
}

/// Moves a `std` vec into the arena as a slice.
pub(crate) fn into_slice<T>(allocator: &Bump, entries: std::vec::Vec<T>) -> &[T] {
    if entries.is_empty() {
        &[]
    } else {
        let mut vec = Vec::with_capacity_in(entries.len(), allocator);
        vec.extend(entries);
        alloc_slice(allocator, vec)
    }
}

/// Consumes the closing token of a bracketed construct, or reports `unclosed` at the
/// cursor. Returns whether it was there.
pub(crate) fn expect_close(
    lexer: &mut Lexer<'_>,
    errors: &mut Errors,
    close: TokenKind,
    unclosed: ParseErrorKind,
) -> bool {
    if lexer.eat(close).is_some() {
        return true;
    }

    errors.push(crate::error::error_here(lexer, unclosed));
    false
}
