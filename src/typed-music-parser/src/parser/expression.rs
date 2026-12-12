//! Expressions, binding tighter further down:
//!
//! ```text
//! expr           ::= lambda | range
//! lambda         ::= "|" [ lambda_params ] "|" expr | "||" expr
//! range          ::= or_expr [ ".." or_expr ]
//! or_expr        ::= and_expr { "||" [ lf ] and_expr }
//! and_expr       ::= equality { "&&" [ lf ] equality }
//! equality       ::= relational [ ( "==" | "!=" ) [ lf ] relational ]
//! relational     ::= additive [ ( "<" | "<=" | ">" | ">=" ) [ lf ] additive ]
//! additive       ::= multiplicative { ( "+" | "-" ) [ lf ] multiplicative }
//! multiplicative ::= unary { ( "*" | "/" | "%" ) [ lf ] unary }
//! unary          ::= ( "-" | "!" ) unary | postfix
//! postfix        ::= primary { call | "." identifier | index | "::" generic_args }
//! ```

use allocator_api2::vec::Vec;
use bumpalo::Bump;

use crate::{
    ast::{
        Argument, ArrayExpression, BinaryExpression, BinaryOperator, CallExpression, ElseBranch,
        Expression, FieldInit, GenericArgumentsExpression, IfExpression, IndexExpression,
        LambdaExpression, Literal, LiteralText, MapEntry, MapExpression, MatchArm,
        MatchExpression, MemberExpression,
        NewExpression, ParenthesizedExpression, Pattern, RangeExpression, Spanned, UnaryExpression,
        UnaryOperator,
    },
    error::{ParseError, ParseErrorKind, error_here},
    lexer::{Lexer, TokenKind},
    parser::{
        Errors, ListShape, ParserLexer, Separator, alloc_slice,
        declaration::parse_param,
        expect_close, into_slice,
        music::{parse_chords_literal, parse_phrase_literal},
        parse_list,
        statement::parse_block,
        types::{parse_generic_args, parse_path},
    },
};

/// An expression, or `None` if the cursor cannot start one.
pub(crate) fn parse_expression<'input, 'allocator>(
    lexer: &mut Lexer<'input>,
    errors: &mut Errors,
    allocator: &'allocator Bump,
) -> Option<Expression<'input, 'allocator>> {
    match lexer.kind() {
        TokenKind::VerticalLine | TokenKind::DoubleVerticalLine => {
            Some(parse_lambda(lexer, errors, allocator))
        }
        _ => parse_range(lexer, errors, allocator),
    }
}

/// A required expression: reports `kind` at the cursor when absent.
pub(crate) fn expect_expression<'input, 'allocator>(
    lexer: &mut Lexer<'input>,
    errors: &mut Errors,
    allocator: &'allocator Bump,
    kind: ParseErrorKind,
) -> Result<Expression<'input, 'allocator>, ()> {
    match parse_expression(lexer, errors, allocator) {
        Some(expression) => Ok(expression),
        None => {
            errors.push(error_here(lexer, kind));
            Err(())
        }
    }
}

/// An expression that may start on the next line: after `=`, `:` or a binary operator.
///
/// The line feeds are only skipped if an expression follows them. Otherwise the cursor
/// stays in front of them, so the line feed still ends the broken statement instead of
/// the next line being read as its missing operand.
pub(crate) fn parse_expression_after_line_feeds<'input, 'allocator>(
    lexer: &mut Lexer<'input>,
    errors: &mut Errors,
    allocator: &'allocator Bump,
) -> Option<Expression<'input, 'allocator>> {
    parse_after_line_feeds(lexer, |lexer| parse_expression(lexer, errors, allocator))
}

/// [`parse_expression_after_line_feeds`] for a required expression.
pub(crate) fn expect_expression_after_line_feeds<'input, 'allocator>(
    lexer: &mut Lexer<'input>,
    errors: &mut Errors,
    allocator: &'allocator Bump,
    kind: ParseErrorKind,
) -> Result<Expression<'input, 'allocator>, ()> {
    match parse_expression_after_line_feeds(lexer, errors, allocator) {
        Some(expression) => Ok(expression),
        None => {
            errors.push(error_here(lexer, kind));
            Err(())
        }
    }
}

/// Runs `rule` after the line feeds at the cursor, and puts them back if it does not apply.
pub(crate) fn parse_after_line_feeds<'input, T>(
    lexer: &mut Lexer<'input>,
    rule: impl FnOnce(&mut Lexer<'input>) -> Option<T>,
) -> Option<T> {
    let anchor = lexer.cast_anchor();
    lexer.skip_line_feed();
    let result = rule(lexer);
    if result.is_none() {
        lexer.back_to_anchor(anchor);
    }
    result
}

/// `|x: int, y| x + y` / `|| play(SONG)`, with the cursor at `|` or `||`.
fn parse_lambda<'input, 'allocator>(
    lexer: &mut Lexer<'input>,
    errors: &mut Errors,
    allocator: &'allocator Bump,
) -> Expression<'input, 'allocator> {
    let anchor = lexer.cast_anchor();

    let mut params = Vec::new_in(allocator);
    if lexer.eat(TokenKind::DoubleVerticalLine).is_none() {
        lexer.next();

        if lexer.kind() != TokenKind::VerticalLine {
            loop {
                match parse_param(lexer, errors, allocator) {
                    Some(param) => params.push(param),
                    None => {
                        errors.push(error_here(lexer, ParseErrorKind::MissingParameterName));
                        break;
                    }
                }
                if lexer.eat(TokenKind::Comma).is_none() {
                    break;
                }
            }
        }

        expect_close(
            lexer,
            errors,
            TokenKind::VerticalLine,
            ParseErrorKind::UnclosedLambdaParams,
        );
    }

    let body = expect_expression(lexer, errors, allocator, ParseErrorKind::MissingLambdaBody);

    Expression::Lambda(allocator.alloc(LambdaExpression {
        params: alloc_slice(allocator, params),
        body,
        span: anchor.elapsed(lexer),
    }))
}

fn parse_range<'input, 'allocator>(
    lexer: &mut Lexer<'input>,
    errors: &mut Errors,
    allocator: &'allocator Bump,
) -> Option<Expression<'input, 'allocator>> {
    let anchor = lexer.cast_anchor();
    let start = parse_logical_or(lexer, errors, allocator)?;

    if lexer.eat(TokenKind::DotDot).is_none() {
        return Some(start);
    }

    let end = match parse_logical_or(lexer, errors, allocator) {
        Some(end) => Ok(end),
        None => {
            errors.push(error_here(lexer, ParseErrorKind::MissingRightOperand));
            Err(())
        }
    };

    Some(Expression::Range(allocator.alloc(RangeExpression {
        start,
        end,
        span: anchor.elapsed(lexer),
    })))
}

type Level<'input, 'allocator> =
    fn(&mut Lexer<'input>, &mut Errors, &'allocator Bump) -> Option<Expression<'input, 'allocator>>;

/// Shared driver for the binary levels. `repeat` is false for the non associative
/// levels (equality and relational), which take at most one operator.
fn parse_binary_level<'input, 'allocator>(
    lexer: &mut Lexer<'input>,
    errors: &mut Errors,
    allocator: &'allocator Bump,
    operator: fn(&mut Lexer<'input>) -> Option<Spanned<BinaryOperator>>,
    repeat: bool,
    next: Level<'input, 'allocator>,
) -> Option<Expression<'input, 'allocator>> {
    let anchor = lexer.cast_anchor();
    let mut left = next(lexer, errors, allocator)?;

    while let Some(operator) = operator(lexer) {
        // a line may break after a binary operator
        let right = match parse_after_line_feeds(lexer, |lexer| next(lexer, errors, allocator)) {
            Some(right) => Ok(right),
            None => {
                errors.push(error_here(lexer, ParseErrorKind::MissingRightOperand));
                Err(())
            }
        };
        let failed = right.is_err();

        left = Expression::Binary(allocator.alloc(BinaryExpression {
            left,
            operator,
            right,
            span: anchor.elapsed(lexer),
        }));

        if failed || !repeat {
            break;
        }
    }

    Some(left)
}

/// Consumes the operator at the cursor if `table` has it.
fn eat_operator(
    lexer: &mut Lexer<'_>,
    table: &[(TokenKind, BinaryOperator)],
) -> Option<Spanned<BinaryOperator>> {
    let kind = lexer.kind();
    let (_, operator) = table.iter().find(|(token, _)| *token == kind)?;
    Some(Spanned::new(*operator, lexer.take_span()))
}

fn parse_logical_or<'input, 'allocator>(
    lexer: &mut Lexer<'input>,
    errors: &mut Errors,
    allocator: &'allocator Bump,
) -> Option<Expression<'input, 'allocator>> {
    parse_binary_level(
        lexer,
        errors,
        allocator,
        |lexer| {
            eat_operator(
                lexer,
                &[(TokenKind::DoubleVerticalLine, BinaryOperator::LogicalOr)],
            )
        },
        true,
        parse_logical_and,
    )
}

fn parse_logical_and<'input, 'allocator>(
    lexer: &mut Lexer<'input>,
    errors: &mut Errors,
    allocator: &'allocator Bump,
) -> Option<Expression<'input, 'allocator>> {
    parse_binary_level(
        lexer,
        errors,
        allocator,
        |lexer| {
            eat_operator(
                lexer,
                &[(TokenKind::DoubleAmpersand, BinaryOperator::LogicalAnd)],
            )
        },
        true,
        parse_equality,
    )
}

fn parse_equality<'input, 'allocator>(
    lexer: &mut Lexer<'input>,
    errors: &mut Errors,
    allocator: &'allocator Bump,
) -> Option<Expression<'input, 'allocator>> {
    parse_binary_level(
        lexer,
        errors,
        allocator,
        |lexer| {
            eat_operator(
                lexer,
                &[
                    (TokenKind::DoubleEqual, BinaryOperator::Equal),
                    (TokenKind::ExclamationEqual, BinaryOperator::NotEqual),
                ],
            )
        },
        false,
        parse_relational,
    )
}

/// `<`, `<=`, `>`, and `>=`, which the lexer leaves as an adjacent `>` `=`.
fn eat_relational_operator(lexer: &mut Lexer<'_>) -> Option<Spanned<BinaryOperator>> {
    match lexer.kind() {
        TokenKind::LessThan => Some(Spanned::new(BinaryOperator::LessThan, lexer.take_span())),
        TokenKind::LessThanEqual => Some(Spanned::new(
            BinaryOperator::LessThanOrEqual,
            lexer.take_span(),
        )),
        TokenKind::GreaterThan => {
            let greater = lexer.next().unwrap();
            if lexer.kind() == TokenKind::Equal && lexer.is_adjacent_to_previous(&greater) {
                let equal = lexer.take_span();
                Some(Spanned::new(
                    BinaryOperator::GreaterThanOrEqual,
                    greater.span.start..equal.end,
                ))
            } else {
                Some(Spanned::new(BinaryOperator::GreaterThan, greater.span))
            }
        }
        _ => None,
    }
}

fn parse_relational<'input, 'allocator>(
    lexer: &mut Lexer<'input>,
    errors: &mut Errors,
    allocator: &'allocator Bump,
) -> Option<Expression<'input, 'allocator>> {
    parse_binary_level(
        lexer,
        errors,
        allocator,
        eat_relational_operator,
        false,
        parse_additive,
    )
}

fn parse_additive<'input, 'allocator>(
    lexer: &mut Lexer<'input>,
    errors: &mut Errors,
    allocator: &'allocator Bump,
) -> Option<Expression<'input, 'allocator>> {
    parse_binary_level(
        lexer,
        errors,
        allocator,
        |lexer| {
            eat_operator(
                lexer,
                &[
                    (TokenKind::Plus, BinaryOperator::Add),
                    (TokenKind::Minus, BinaryOperator::Subtract),
                ],
            )
        },
        true,
        parse_multiplicative,
    )
}

fn parse_multiplicative<'input, 'allocator>(
    lexer: &mut Lexer<'input>,
    errors: &mut Errors,
    allocator: &'allocator Bump,
) -> Option<Expression<'input, 'allocator>> {
    parse_binary_level(
        lexer,
        errors,
        allocator,
        |lexer| {
            eat_operator(
                lexer,
                &[
                    (TokenKind::Asterisk, BinaryOperator::Multiply),
                    (TokenKind::Slash, BinaryOperator::Divide),
                    (TokenKind::Percent, BinaryOperator::Remainder),
                ],
            )
        },
        true,
        parse_unary,
    )
}

fn parse_unary<'input, 'allocator>(
    lexer: &mut Lexer<'input>,
    errors: &mut Errors,
    allocator: &'allocator Bump,
) -> Option<Expression<'input, 'allocator>> {
    let operator = match lexer.kind() {
        TokenKind::Minus => UnaryOperator::Negate,
        TokenKind::Exclamation => UnaryOperator::Not,
        _ => return parse_postfix(lexer, errors, allocator),
    };

    let anchor = lexer.cast_anchor();
    let operator = Spanned::new(operator, lexer.take_span());

    let operand = match parse_unary(lexer, errors, allocator) {
        Some(operand) => Ok(operand),
        None => {
            errors.push(error_here(lexer, ParseErrorKind::MissingOperand));
            Err(())
        }
    };

    Some(Expression::Unary(allocator.alloc(UnaryExpression {
        operator,
        operand,
        span: anchor.elapsed(lexer),
    })))
}

fn parse_postfix<'input, 'allocator>(
    lexer: &mut Lexer<'input>,
    errors: &mut Errors,
    allocator: &'allocator Bump,
) -> Option<Expression<'input, 'allocator>> {
    let anchor = lexer.cast_anchor();
    let mut expression = parse_primary(lexer, errors, allocator)?;

    loop {
        match lexer.kind() {
            TokenKind::ParenthesisLeft => {
                lexer.next();
                let arguments = parse_arguments(lexer, errors, allocator);
                expect_close(
                    lexer,
                    errors,
                    TokenKind::ParenthesisRight,
                    ParseErrorKind::UnclosedArgumentList,
                );
                expression = Expression::Call(allocator.alloc(CallExpression {
                    callee: expression,
                    arguments,
                    span: anchor.elapsed(lexer),
                }));
            }
            TokenKind::Dot => {
                lexer.next();
                let member = match lexer.eat_ident() {
                    Some(member) => Ok(member),
                    None => {
                        errors.push(error_here(lexer, ParseErrorKind::MissingMemberName));
                        Err(())
                    }
                };
                expression = Expression::Member(allocator.alloc(MemberExpression {
                    target: expression,
                    member,
                    span: anchor.elapsed(lexer),
                }));
            }
            TokenKind::BracketLeft => {
                lexer.next();
                lexer.skip_line_feed();
                let index =
                    expect_expression(lexer, errors, allocator, ParseErrorKind::MissingExpression);
                lexer.skip_line_feed();
                expect_close(
                    lexer,
                    errors,
                    TokenKind::BracketRight,
                    ParseErrorKind::UnclosedIndex,
                );
                expression = Expression::Index(allocator.alloc(IndexExpression {
                    target: expression,
                    index,
                    span: anchor.elapsed(lexer),
                }));
            }
            TokenKind::DoubleColon => {
                lexer.next();
                let generic_args = match parse_generic_args(lexer, errors, allocator) {
                    Some(args) => Ok(&*allocator.alloc(args)),
                    None => {
                        errors.push(error_here(lexer, ParseErrorKind::MissingGenericArgument));
                        Err(())
                    }
                };
                expression =
                    Expression::GenericArguments(allocator.alloc(GenericArgumentsExpression {
                        target: expression,
                        generic_args,
                        span: anchor.elapsed(lexer),
                    }));
            }
            _ => break,
        }
    }

    Some(expression)
}

/// `argument [ list_sep argument ]...` up to `)`, which is not consumed.
fn parse_arguments<'input, 'allocator>(
    lexer: &mut Lexer<'input>,
    errors: &mut Errors,
    allocator: &'allocator Bump,
) -> &'allocator [Argument<'input, 'allocator>] {
    let arguments = parse_list(
        lexer,
        errors,
        ListShape {
            separator: Separator::CommaOrLineFeed,
            close: TokenKind::ParenthesisRight,
            invalid: ParseErrorKind::MissingExpression,
            missing_separator: ParseErrorKind::UnclosedArgumentList,
        },
        |lexer, errors| {
            let anchor = lexer.cast_anchor();

            // `name: value`
            if lexer.kind().can_be_identifier() && lexer.lookahead(1) == TokenKind::Colon {
                let name = lexer.eat_ident();
                lexer.next();
                let value = expect_expression_after_line_feeds(
                    lexer,
                    errors,
                    allocator,
                    ParseErrorKind::MissingExpression,
                );
                return Some(Argument {
                    name,
                    value,
                    span: anchor.elapsed(lexer),
                });
            }

            let value = parse_expression(lexer, errors, allocator)?;
            Some(Argument {
                name: None,
                value: Ok(value),
                span: anchor.elapsed(lexer),
            })
        },
    );
    into_slice(allocator, arguments)
}

/// Whether the contextual keyword `chords` / `phrase` at the cursor starts a music
/// literal rather than naming a variable.
fn starts_music_literal(lexer: &mut Lexer<'_>) -> bool {
    match lexer.lookahead(1) {
        TokenKind::In | TokenKind::Over | TokenKind::Octave | TokenKind::IntegerLiteral => true,
        // `phrase { | ... | }` has no context (and `chords { | ... | }` forgot its own).
        // `if phrase { x }` is a condition and a block, told apart by what the braces
        // hold: a music body starts with `|`.
        TokenKind::BraceLeft => {
            let anchor = lexer.cast_anchor();
            lexer.next();
            lexer.next();
            let inside = lexer.kind_after_line_feeds();
            lexer.back_to_anchor(anchor);
            matches!(inside, TokenKind::VerticalLine | TokenKind::BraceRight)
        }
        _ => false,
    }
}

fn parse_primary<'input, 'allocator>(
    lexer: &mut Lexer<'input>,
    errors: &mut Errors,
    allocator: &'allocator Bump,
) -> Option<Expression<'input, 'allocator>> {
    match lexer.kind() {
        kind if kind.is_literal() => parse_literal(lexer).map(Expression::Literal),
        TokenKind::Chords if starts_music_literal(lexer) => Some(Expression::Chords(
            allocator.alloc(parse_chords_literal(lexer, errors, allocator)),
        )),
        TokenKind::Phrase if starts_music_literal(lexer) => Some(Expression::Phrase(
            allocator.alloc(parse_phrase_literal(lexer, errors, allocator)),
        )),
        kind if kind.can_be_identifier() => lexer.eat_ident().map(Expression::Identifier),
        TokenKind::This => Some(Expression::This(lexer.take_span())),
        TokenKind::ThisType => Some(Expression::ThisType(lexer.take_span())),
        TokenKind::ParenthesisLeft => Some(Expression::Parenthesized(parse_parenthesized(
            lexer, errors, allocator,
        )?)),
        TokenKind::BracketLeft => Some(parse_array(lexer, errors, allocator)),
        TokenKind::New => Some(Expression::New(parse_new_expression(
            lexer, errors, allocator,
        )?)),
        TokenKind::BraceLeft => parse_block_expression(lexer, errors, allocator),
        TokenKind::If => Some(Expression::If(parse_if(lexer, errors, allocator)?)),
        TokenKind::Match => Some(parse_match(lexer, errors, allocator)),
        _ => None,
    }
}

/// A literal token, or `None` if the cursor is not at one.
pub(crate) fn parse_literal<'input>(lexer: &mut Lexer<'input>) -> Option<Literal<'input>> {
    let kind = lexer.kind();
    if !kind.is_literal() {
        return None;
    }

    let text = lexer.take_text();
    Some(match kind {
        TokenKind::IntegerLiteral => Literal::Integer(text),
        TokenKind::RealLiteral => Literal::Real(text),
        TokenKind::StringLiteral => Literal::String(text),
        TokenKind::TaggedLiteral => {
            let quote = text.value.find('"').unwrap_or(text.value.len());
            let start = text.span.start;
            Literal::Tagged {
                tag: Spanned::new(&text.value[..quote], start..start + quote),
                content: Spanned::new(&text.value[quote..], start + quote..text.span.end),
                span: text.span,
            }
        }
        TokenKind::True => Literal::Bool(Spanned::new(true, text.span)),
        TokenKind::False => Literal::Bool(Spanned::new(false, text.span)),
        TokenKind::NoneValue => Literal::None(text.span),
        _ => unreachable!("is_literal covers exactly these"),
    })
}

/// `( expr )`. `None` unless the cursor is at `(`.
pub(crate) fn parse_parenthesized<'input, 'allocator>(
    lexer: &mut Lexer<'input>,
    errors: &mut Errors,
    allocator: &'allocator Bump,
) -> Option<&'allocator ParenthesizedExpression<'input, 'allocator>> {
    let anchor = lexer.cast_anchor();
    lexer.eat(TokenKind::ParenthesisLeft)?;
    lexer.skip_line_feed();

    let inner = expect_expression(lexer, errors, allocator, ParseErrorKind::MissingExpression);

    lexer.skip_line_feed();
    expect_close(
        lexer,
        errors,
        TokenKind::ParenthesisRight,
        ParseErrorKind::UnclosedParenthesis,
    );

    Some(allocator.alloc(ParenthesizedExpression {
        inner,
        span: anchor.elapsed(lexer),
    }))
}

/// `[a, b, c]`, or the map `[k: v, ...]` / `[:]`, with the cursor at `[`. The first
/// element decides which one it is.
fn parse_array<'input, 'allocator>(
    lexer: &mut Lexer<'input>,
    errors: &mut Errors,
    allocator: &'allocator Bump,
) -> Expression<'input, 'allocator> {
    let anchor = lexer.cast_anchor();
    lexer.next();

    // `[:]`
    let empty_map = {
        let colon_anchor = lexer.cast_anchor();
        lexer.skip_line_feed();
        if lexer.kind() == TokenKind::Colon && lexer.lookahead(1) == TokenKind::BracketRight {
            lexer.next();
            lexer.next();
            true
        } else {
            lexer.back_to_anchor(colon_anchor);
            false
        }
    };
    if empty_map {
        return Expression::Map(allocator.alloc(MapExpression {
            entries: &[],
            span: anchor.elapsed(lexer),
        }));
    }

    enum Element<'input, 'allocator> {
        Value(Expression<'input, 'allocator>),
        Entry(MapEntry<'input, 'allocator>),
    }

    let elements = parse_list(
        lexer,
        errors,
        ListShape {
            separator: Separator::CommaOrLineFeed,
            close: TokenKind::BracketRight,
            invalid: ParseErrorKind::MissingExpression,
            missing_separator: ParseErrorKind::UnclosedArray,
        },
        |lexer, errors| {
            let element_anchor = lexer.cast_anchor();
            let key = parse_expression(lexer, errors, allocator)?;
            if lexer.eat(TokenKind::Colon).is_none() {
                return Some(Element::Value(key));
            }
            let value = expect_expression_after_line_feeds(
                lexer,
                errors,
                allocator,
                ParseErrorKind::MissingMapValue,
            );
            Some(Element::Entry(MapEntry {
                key,
                value,
                span: element_anchor.elapsed(lexer),
            }))
        },
    );
    expect_close(
        lexer,
        errors,
        TokenKind::BracketRight,
        ParseErrorKind::UnclosedArray,
    );
    let span = anchor.elapsed(lexer);

    let is_map = matches!(elements.first(), Some(Element::Entry(_)));
    let mut values = Vec::new_in(allocator);
    let mut entries = Vec::new_in(allocator);
    for element in elements {
        match (element, is_map) {
            (Element::Value(value), false) => values.push(value),
            (Element::Entry(entry), true) => entries.push(entry),
            (Element::Value(value), true) => errors.push(ParseError {
                kind: ParseErrorKind::MixedArrayAndMap,
                span: value.span(),
            }),
            (Element::Entry(entry), false) => errors.push(ParseError {
                kind: ParseErrorKind::MixedArrayAndMap,
                span: entry.span,
            }),
        }
    }

    if is_map {
        Expression::Map(allocator.alloc(MapExpression {
            entries: alloc_slice(allocator, entries),
            span,
        }))
    } else {
        Expression::Array(allocator.alloc(ArrayExpression {
            elements: alloc_slice(allocator, values),
            span,
        }))
    }
}

/// A block used as an expression. `None` unless the cursor is at `{`.
pub(crate) fn parse_block_expression<'input, 'allocator>(
    lexer: &mut Lexer<'input>,
    errors: &mut Errors,
    allocator: &'allocator Bump,
) -> Option<Expression<'input, 'allocator>> {
    parse_block(lexer, errors, allocator).map(Expression::Block)
}

/// `new Song { tempo: 120 }`. `None` unless the cursor is at `new`.
pub(crate) fn parse_new_expression<'input, 'allocator>(
    lexer: &mut Lexer<'input>,
    errors: &mut Errors,
    allocator: &'allocator Bump,
) -> Option<&'allocator NewExpression<'input, 'allocator>> {
    let anchor = lexer.cast_anchor();
    let new_keyword = lexer.eat(TokenKind::New)?;

    let type_path = match parse_path(lexer, errors, allocator) {
        Some(path) => Ok(path),
        None => {
            errors.push(error_here(
                lexer,
                ParseErrorKind::MissingTypeInNewExpression,
            ));
            Err(())
        }
    };
    let generic_args = match type_path {
        Ok(_) => parse_generic_args(lexer, errors, allocator).map(|args| &*allocator.alloc(args)),
        Err(()) => None,
    };

    let fields = if lexer.eat(TokenKind::BraceLeft).is_some() {
        let fields = parse_list(
            lexer,
            errors,
            ListShape {
                separator: Separator::CommaOrLineFeed,
                close: TokenKind::BraceRight,
                invalid: ParseErrorKind::MissingFieldName,
                missing_separator: ParseErrorKind::MissingSeparator,
            },
            |lexer, errors| parse_field_init(lexer, errors, allocator),
        );
        expect_close(
            lexer,
            errors,
            TokenKind::BraceRight,
            ParseErrorKind::UnclosedNewBody,
        );
        Ok(into_slice(allocator, fields))
    } else {
        errors.push(error_here(lexer, ParseErrorKind::MissingNewBody));
        Err(())
    };

    Some(allocator.alloc(NewExpression {
        new_keyword,
        type_path,
        generic_args,
        fields,
        span: anchor.elapsed(lexer),
    }))
}

/// `name: value`
fn parse_field_init<'input, 'allocator>(
    lexer: &mut Lexer<'input>,
    errors: &mut Errors,
    allocator: &'allocator Bump,
) -> Option<FieldInit<'input, 'allocator>> {
    let anchor = lexer.cast_anchor();
    let name = lexer.eat_ident()?;

    let value = if lexer.eat(TokenKind::Colon).is_some() {
        expect_expression_after_line_feeds(
            lexer,
            errors,
            allocator,
            ParseErrorKind::MissingFieldValue,
        )
    } else {
        errors.push(error_here(lexer, ParseErrorKind::MissingColonInField));
        Err(())
    };

    Some(FieldInit {
        name,
        value,
        span: anchor.elapsed(lexer),
    })
}

/// `if cond { } else if cond { } else { }`. `None` unless the cursor is at `if`.
///
/// `else` has to be on the line of the `}` before it: a line feed ends the `if`.
fn parse_if<'input, 'allocator>(
    lexer: &mut Lexer<'input>,
    errors: &mut Errors,
    allocator: &'allocator Bump,
) -> Option<&'allocator IfExpression<'input, 'allocator>> {
    let anchor = lexer.cast_anchor();
    let if_keyword = lexer.eat(TokenKind::If)?;

    let condition = expect_expression(lexer, errors, allocator, ParseErrorKind::MissingCondition);
    let then_block = expect_block(lexer, errors, allocator);

    let else_branch = lexer.eat(TokenKind::Else).map(|_| match lexer.kind() {
        TokenKind::If => Ok(ElseBranch::If(parse_if(lexer, errors, allocator).unwrap())),
        TokenKind::BraceLeft => Ok(ElseBranch::Block(
            parse_block(lexer, errors, allocator).unwrap(),
        )),
        _ => {
            errors.push(error_here(lexer, ParseErrorKind::MissingElseBranch));
            Err(())
        }
    });

    Some(allocator.alloc(IfExpression {
        if_keyword,
        condition,
        then_block,
        else_branch,
        span: anchor.elapsed(lexer),
    }))
}

/// A required block: reports [`ParseErrorKind::MissingBlock`] when absent.
pub(crate) fn expect_block<'input, 'allocator>(
    lexer: &mut Lexer<'input>,
    errors: &mut Errors,
    allocator: &'allocator Bump,
) -> Result<&'allocator crate::ast::Block<'input, 'allocator>, ()> {
    match parse_block(lexer, errors, allocator) {
        Some(block) => Ok(block),
        None => {
            errors.push(error_here(lexer, ParseErrorKind::MissingBlock));
            Err(())
        }
    }
}

/// `match x { pattern => value, ... }`, with the cursor at `match`.
fn parse_match<'input, 'allocator>(
    lexer: &mut Lexer<'input>,
    errors: &mut Errors,
    allocator: &'allocator Bump,
) -> Expression<'input, 'allocator> {
    let anchor = lexer.cast_anchor();
    let match_keyword = lexer.take_span();

    let scrutinee = expect_expression(lexer, errors, allocator, ParseErrorKind::MissingExpression);

    let arms = if lexer.eat(TokenKind::BraceLeft).is_some() {
        let arms = parse_list(
            lexer,
            errors,
            ListShape {
                separator: Separator::CommaOrLineFeed,
                close: TokenKind::BraceRight,
                invalid: ParseErrorKind::MissingPattern,
                missing_separator: ParseErrorKind::MissingSeparator,
            },
            |lexer, errors| parse_match_arm(lexer, errors, allocator),
        );
        expect_close(
            lexer,
            errors,
            TokenKind::BraceRight,
            ParseErrorKind::UnclosedMatchBody,
        );
        Ok(into_slice(allocator, arms))
    } else {
        errors.push(error_here(lexer, ParseErrorKind::MissingMatchBody));
        Err(())
    };

    Expression::Match(allocator.alloc(MatchExpression {
        match_keyword,
        scrutinee,
        arms,
        span: anchor.elapsed(lexer),
    }))
}

fn parse_match_arm<'input, 'allocator>(
    lexer: &mut Lexer<'input>,
    errors: &mut Errors,
    allocator: &'allocator Bump,
) -> Option<MatchArm<'input, 'allocator>> {
    let anchor = lexer.cast_anchor();
    let pattern = parse_pattern(lexer, errors, allocator)?;

    let value = if lexer.eat(TokenKind::FatArrow).is_some() {
        expect_expression(
            lexer,
            errors,
            allocator,
            ParseErrorKind::MissingMatchArmValue,
        )
    } else {
        errors.push(error_here(lexer, ParseErrorKind::MissingFatArrowInMatchArm));
        Err(())
    };

    Some(MatchArm {
        pattern,
        value,
        span: anchor.elapsed(lexer),
    })
}

/// `pattern ::= pattern_atom { "|" pattern_atom }`
fn parse_pattern<'input, 'allocator>(
    lexer: &mut Lexer<'input>,
    errors: &mut Errors,
    allocator: &'allocator Bump,
) -> Option<Pattern<'input, 'allocator>> {
    let anchor = lexer.cast_anchor();
    let first = parse_pattern_atom(lexer, errors, allocator)?;

    if lexer.kind() != TokenKind::VerticalLine {
        return Some(first);
    }

    let mut alternatives = Vec::new_in(allocator);
    alternatives.push(first);

    while lexer.eat(TokenKind::VerticalLine).is_some() {
        match parse_pattern_atom(lexer, errors, allocator) {
            Some(alternative) => alternatives.push(alternative),
            None => {
                errors.push(error_here(lexer, ParseErrorKind::MissingPattern));
                break;
            }
        }
    }

    Some(Pattern::Or {
        alternatives: alloc_slice(allocator, alternatives),
        span: anchor.elapsed(lexer),
    })
}

/// `pattern_atom ::= literal | "-" integer | path [ "(" patterns ")" ]`
fn parse_pattern_atom<'input, 'allocator>(
    lexer: &mut Lexer<'input>,
    errors: &mut Errors,
    allocator: &'allocator Bump,
) -> Option<Pattern<'input, 'allocator>> {
    let anchor = lexer.cast_anchor();

    if lexer.kind() == TokenKind::Minus && lexer.lookahead(1) == TokenKind::IntegerLiteral {
        let minus = lexer.take_span();
        let literal = parse_literal(lexer).unwrap();
        return Some(Pattern::Literal {
            minus: Some(minus),
            literal,
            span: anchor.elapsed(lexer),
        });
    }

    if let Some(literal) = parse_literal(lexer) {
        return Some(Pattern::Literal {
            minus: None,
            literal,
            span: anchor.elapsed(lexer),
        });
    }

    let path = parse_path(lexer, errors, allocator)?;

    let fields = if lexer.eat(TokenKind::ParenthesisLeft).is_some() {
        let fields = parse_list(
            lexer,
            errors,
            ListShape {
                separator: Separator::CommaOrLineFeed,
                close: TokenKind::ParenthesisRight,
                invalid: ParseErrorKind::MissingPattern,
                missing_separator: ParseErrorKind::UnclosedPatternFields,
            },
            |lexer, errors| parse_pattern(lexer, errors, allocator),
        );
        expect_close(
            lexer,
            errors,
            TokenKind::ParenthesisRight,
            ParseErrorKind::UnclosedPatternFields,
        );
        Some(into_slice(allocator, fields))
    } else {
        None
    };

    Some(Pattern::Path {
        path,
        fields,
        span: anchor.elapsed(lexer),
    })
}

/// The text of the token at the cursor, if it is an integer.
pub(crate) fn eat_integer<'input>(lexer: &mut Lexer<'input>) -> Option<LiteralText<'input>> {
    (lexer.kind() == TokenKind::IntegerLiteral).then(|| lexer.take_text())
}
