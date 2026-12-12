//! What the syntax tree says about tokens that look alike: a `-` that negates, a `<` that
//! opens generic arguments, the `|`s around lambda parameters, the extent of a music
//! literal and its bar lines.

use std::collections::HashSet;
use std::ops::Range;

use typed_music_parser::TypedMusicAST;
use typed_music_parser::ast::{Expression, GenericArg, Pattern};
use typed_music_parser::lexer::TokenKind;
use typed_music_parser::walk::{Node, walk};

use crate::print::Tok;

/// A `chords` or `phrase` literal.
#[derive(Debug, Clone)]
pub struct MusicRegion {
    pub span: Range<usize>,
    /// Where the `{` of the body is, when there is one.
    pub body_open: Option<usize>,
    /// Where the closing `}` is.
    pub body_close: Option<usize>,
}

#[derive(Debug, Default)]
pub struct Roles {
    /// Token starts of prefix operators.
    pub unary: HashSet<usize>,
    pub generic_open: HashSet<usize>,
    pub generic_close: HashSet<usize>,
    pub lambda_open: HashSet<usize>,
    pub lambda_close: HashSet<usize>,
    /// Bar lines of music bodies (not ones nested in brackets).
    pub bars: HashSet<usize>,
    /// Innermost last.
    pub music: Vec<MusicRegion>,
}

impl Roles {
    pub fn collect(ast: &TypedMusicAST, tokens: &[Tok]) -> Roles {
        let mut roles = Roles::default();
        // a lambda's closing `|` is the first one after its last parameter
        let mut lambda_params_end: Vec<usize> = Vec::new();
        // music literals: span and where their header ends
        let mut literals: Vec<(Range<usize>, usize)> = Vec::new();

        walk(ast.ast(), &mut |node| match node {
            Node::Expression(Expression::Unary(unary)) => {
                roles.unary.insert(unary.operator.span.start);
            }
            Node::Pattern(Pattern::Literal {
                minus: Some(minus), ..
            }) => {
                roles.unary.insert(minus.start);
            }
            Node::GenericArgs(args) => {
                roles.generic_open.insert(args.span.start);
                roles.generic_close.insert(args.span.end.saturating_sub(1));
                for arg in args.args.iter() {
                    if let GenericArg::Const(Expression::Unary(unary)) = arg {
                        roles.unary.insert(unary.operator.span.start);
                    }
                }
            }
            Node::GenericParams(params) => {
                roles.generic_open.insert(params.span.start);
                roles.generic_close.insert(params.span.end.saturating_sub(1));
            }
            Node::Expression(Expression::Lambda(lambda)) => {
                roles.lambda_open.insert(lambda.span.start);
                if let Some(last) = lambda.params.last() {
                    lambda_params_end.push(last.span.end);
                }
            }
            Node::Expression(Expression::Chords(literal)) => {
                let header_end = literal
                    .context
                    .as_ref()
                    .map(|context| context.span.end)
                    .unwrap_or(literal.chords_keyword.end);
                literals.push((literal.span.clone(), header_end));
            }
            Node::Expression(Expression::Phrase(literal)) => {
                let header_end = literal
                    .context
                    .as_ref()
                    .map(|context| context.span.end)
                    .unwrap_or(literal.phrase_keyword.end);
                literals.push((literal.span.clone(), header_end));
            }
            _ => {}
        });

        for end in lambda_params_end {
            if let Some(token) = tokens
                .iter()
                .find(|token| token.span.start >= end && token.kind == TokenKind::VerticalLine)
            {
                roles.lambda_close.insert(token.span.start);
            }
        }

        // outer literals first, so the innermost one containing a token is found last
        literals.sort_by_key(|(span, _)| (span.start, std::cmp::Reverse(span.end)));
        for (span, header_end) in literals {
            let body_open = tokens
                .iter()
                .find(|token| {
                    token.span.start >= header_end
                        && token.span.end <= span.end
                        && token.kind == TokenKind::BraceLeft
                })
                .map(|token| token.span.start);
            let body_close = tokens
                .iter()
                .rev()
                .find(|token| token.span.end == span.end && token.kind == TokenKind::BraceRight)
                .map(|token| token.span.start)
                .filter(|close| body_open.is_some_and(|open| *close > open));

            if let (Some(open), Some(close)) = (body_open, body_close) {
                let mut depth = 0usize;
                for token in tokens
                    .iter()
                    .filter(|token| token.span.start > open && token.span.start < close)
                {
                    match token.kind {
                        TokenKind::ParenthesisLeft | TokenKind::BracketLeft | TokenKind::BraceLeft => {
                            depth += 1
                        }
                        TokenKind::ParenthesisRight
                        | TokenKind::BracketRight
                        | TokenKind::BraceRight => depth = depth.saturating_sub(1),
                        TokenKind::VerticalLine | TokenKind::DoubleVerticalLine if depth == 0 => {
                            roles.bars.insert(token.span.start);
                        }
                        _ => {}
                    }
                }
            }
            roles.music.push(MusicRegion {
                span,
                body_open,
                body_close,
            });
        }
        roles
    }

    /// The innermost music literal a token is in.
    pub fn region(&self, token: &Tok) -> Option<usize> {
        self.music
            .iter()
            .rposition(|region| region.span.start <= token.span.start && token.span.end <= region.span.end)
    }
}
