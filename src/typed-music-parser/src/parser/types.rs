//! Types, paths and generic arguments.
//!
//! ```text
//! type          ::= type_postfix { "+" [ lf ] type_postfix }
//! type_postfix  ::= type_atom [ "?" ] | function_type
//! type_atom     ::= path [ generic_args ] | "This" | "[" type "]" | "(" type ")"
//! function_type ::= "function" "(" [ lf ] [ types ] ")" "->" type_postfix
//! generic_args  ::= "<" [ lf ] generic_arg { "," [ lf ] generic_arg } [ lf ] ">"
//! ```

use allocator_api2::vec::Vec;
use bumpalo::Bump;

use crate::{
    ast::{Expression, GenericArg, GenericArgs, Path, TypeRef},
    error::{ParseErrorKind, error_here},
    lexer::{Lexer, TokenKind},
    parser::{
        Errors, ListShape, ParserLexer, Separator, alloc_slice, expect_close,
        expression::{parse_block_expression, parse_literal},
        into_slice, parse_list,
    },
};

/// `a.b.c`. `None` unless the cursor is at an identifier.
pub(crate) fn parse_path<'input, 'allocator>(
    lexer: &mut Lexer<'input>,
    errors: &mut Errors,
    allocator: &'allocator Bump,
) -> Option<Path<'input, 'allocator>> {
    let anchor = lexer.cast_anchor();
    let first = lexer.eat_ident()?;

    let mut segments = Vec::new_in(allocator);
    segments.push(first);

    while lexer.kind() == TokenKind::Dot {
        lexer.next();
        match lexer.eat_ident() {
            Some(segment) => segments.push(segment),
            None => {
                errors.push(error_here(lexer, ParseErrorKind::MissingPathSegment));
                break;
            }
        }
    }

    Some(Path {
        segments: alloc_slice(allocator, segments),
        span: anchor.elapsed(lexer),
    })
}

/// A type, or `None` if the cursor cannot start one.
pub(crate) fn parse_type<'input, 'allocator>(
    lexer: &mut Lexer<'input>,
    errors: &mut Errors,
    allocator: &'allocator Bump,
) -> Option<TypeRef<'input, 'allocator>> {
    let anchor = lexer.cast_anchor();
    let first = parse_type_postfix(lexer, errors, allocator)?;

    if lexer.kind() != TokenKind::Plus {
        return Some(first);
    }

    let mut bounds = Vec::new_in(allocator);
    bounds.push(first);

    while lexer.eat(TokenKind::Plus).is_some() {
        lexer.skip_line_feed();
        match parse_type_postfix(lexer, errors, allocator) {
            Some(bound) => bounds.push(bound),
            None => {
                errors.push(error_here(lexer, ParseErrorKind::MissingBound));
                break;
            }
        }
    }

    Some(TypeRef::Bounds {
        bounds: alloc_slice(allocator, bounds),
        span: anchor.elapsed(lexer),
    })
}

/// A required type: reports [`ParseErrorKind::MissingType`] (or `kind`) when absent.
pub(crate) fn expect_type<'input, 'allocator>(
    lexer: &mut Lexer<'input>,
    errors: &mut Errors,
    allocator: &'allocator Bump,
    kind: ParseErrorKind,
) -> Result<TypeRef<'input, 'allocator>, ()> {
    match parse_type(lexer, errors, allocator) {
        Some(type_ref) => Ok(type_ref),
        None => {
            errors.push(error_here(lexer, kind));
            Err(())
        }
    }
}

fn parse_type_postfix<'input, 'allocator>(
    lexer: &mut Lexer<'input>,
    errors: &mut Errors,
    allocator: &'allocator Bump,
) -> Option<TypeRef<'input, 'allocator>> {
    if lexer.kind() == TokenKind::Function {
        return Some(parse_function_type(lexer, errors, allocator));
    }

    let anchor = lexer.cast_anchor();
    let atom = parse_type_atom(lexer, errors, allocator)?;

    if lexer.eat(TokenKind::QuestionMark).is_some() {
        return Some(TypeRef::Optional {
            inner: allocator.alloc(atom),
            span: anchor.elapsed(lexer),
        });
    }

    Some(atom)
}

fn parse_type_atom<'input, 'allocator>(
    lexer: &mut Lexer<'input>,
    errors: &mut Errors,
    allocator: &'allocator Bump,
) -> Option<TypeRef<'input, 'allocator>> {
    let anchor = lexer.cast_anchor();

    match lexer.kind() {
        TokenKind::ThisType => Some(TypeRef::This(lexer.take_span())),
        TokenKind::BracketLeft => {
            lexer.next();
            lexer.skip_line_feed();
            let element = expect_type(lexer, errors, allocator, ParseErrorKind::MissingType)
                .map(|element| &*allocator.alloc(element));
            lexer.skip_line_feed();
            expect_close(
                lexer,
                errors,
                TokenKind::BracketRight,
                ParseErrorKind::UnclosedArrayType,
            );
            Some(TypeRef::Array {
                element,
                span: anchor.elapsed(lexer),
            })
        }
        TokenKind::ParenthesisLeft => {
            lexer.next();
            lexer.skip_line_feed();
            let inner = expect_type(lexer, errors, allocator, ParseErrorKind::MissingType)
                .map(|inner| &*allocator.alloc(inner));
            lexer.skip_line_feed();
            expect_close(
                lexer,
                errors,
                TokenKind::ParenthesisRight,
                ParseErrorKind::UnclosedParenthesizedType,
            );
            Some(TypeRef::Parenthesized {
                inner,
                span: anchor.elapsed(lexer),
            })
        }
        _ => {
            let path = parse_path(lexer, errors, allocator)?;
            let generic_args =
                parse_generic_args(lexer, errors, allocator).map(|args| &*allocator.alloc(args));
            Some(TypeRef::Path {
                path,
                generic_args,
                span: anchor.elapsed(lexer),
            })
        }
    }
}

/// `function(A, B) -> C`, with the cursor at `function`.
fn parse_function_type<'input, 'allocator>(
    lexer: &mut Lexer<'input>,
    errors: &mut Errors,
    allocator: &'allocator Bump,
) -> TypeRef<'input, 'allocator> {
    let anchor = lexer.cast_anchor();
    lexer.next();

    let params = if lexer.eat(TokenKind::ParenthesisLeft).is_some() {
        let params = parse_type_list(
            lexer,
            errors,
            allocator,
            TokenKind::ParenthesisRight,
            ParseErrorKind::UnclosedFunctionTypeParams,
        );
        expect_close(
            lexer,
            errors,
            TokenKind::ParenthesisRight,
            ParseErrorKind::UnclosedFunctionTypeParams,
        );
        params
    } else {
        errors.push(error_here(
            lexer,
            ParseErrorKind::UnclosedFunctionTypeParams,
        ));
        &[]
    };

    let return_type = if lexer.eat(TokenKind::Arrow).is_some() {
        match parse_type_postfix(lexer, errors, allocator) {
            Some(return_type) => Ok(&*allocator.alloc(return_type)),
            None => {
                errors.push(error_here(lexer, ParseErrorKind::MissingReturnType));
                Err(())
            }
        }
    } else {
        errors.push(error_here(
            lexer,
            ParseErrorKind::MissingArrowInFunctionType,
        ));
        Err(())
    };

    TypeRef::Function {
        params,
        return_type,
        span: anchor.elapsed(lexer),
    }
}

/// `type [ list_sep type ]...` up to `close`, which is not consumed.
pub(crate) fn parse_type_list<'input, 'allocator>(
    lexer: &mut Lexer<'input>,
    errors: &mut Errors,
    allocator: &'allocator Bump,
    close: TokenKind,
    missing_separator: ParseErrorKind,
) -> &'allocator [TypeRef<'input, 'allocator>] {
    let types = parse_list(
        lexer,
        errors,
        ListShape {
            separator: Separator::CommaOrLineFeed,
            close,
            invalid: ParseErrorKind::MissingType,
            missing_separator,
        },
        |lexer, errors| parse_type(lexer, errors, allocator),
    );
    into_slice(allocator, types)
}

/// `<K, V>` / `<3>` / `<{ N * 2 }>`. `None` unless the cursor is at `<`.
pub(crate) fn parse_generic_args<'input, 'allocator>(
    lexer: &mut Lexer<'input>,
    errors: &mut Errors,
    allocator: &'allocator Bump,
) -> Option<GenericArgs<'input, 'allocator>> {
    let anchor = lexer.cast_anchor();
    lexer.eat(TokenKind::LessThan)?;

    let args = parse_list(
        lexer,
        errors,
        ListShape {
            separator: Separator::CommaOrLineFeed,
            close: TokenKind::GreaterThan,
            invalid: ParseErrorKind::MissingGenericArgument,
            missing_separator: ParseErrorKind::UnclosedGenericArgs,
        },
        |lexer, errors| parse_generic_arg(lexer, errors, allocator),
    );
    expect_close(
        lexer,
        errors,
        TokenKind::GreaterThan,
        ParseErrorKind::UnclosedGenericArgs,
    );

    Some(GenericArgs {
        args: into_slice(allocator, args),
        span: anchor.elapsed(lexer),
    })
}

fn parse_generic_arg<'input, 'allocator>(
    lexer: &mut Lexer<'input>,
    errors: &mut Errors,
    allocator: &'allocator Bump,
) -> Option<GenericArg<'input, 'allocator>> {
    if let Some(value) = parse_const_arg(lexer, errors, allocator) {
        return Some(GenericArg::Const(value));
    }

    parse_type(lexer, errors, allocator).map(GenericArg::Type)
}

/// `const_arg ::= literal | "-" integer | block`
pub(crate) fn parse_const_arg<'input, 'allocator>(
    lexer: &mut Lexer<'input>,
    errors: &mut Errors,
    allocator: &'allocator Bump,
) -> Option<Expression<'input, 'allocator>> {
    match lexer.kind() {
        TokenKind::BraceLeft => parse_block_expression(lexer, errors, allocator),
        TokenKind::Minus if lexer.lookahead(1) == TokenKind::IntegerLiteral => {
            let anchor = lexer.cast_anchor();
            let minus = lexer.take_span();
            let operand = parse_literal(lexer).map(Expression::Literal).ok_or(());
            Some(Expression::Unary(allocator.alloc(
                crate::ast::UnaryExpression {
                    operator: crate::ast::Spanned::new(crate::ast::UnaryOperator::Negate, minus),
                    operand,
                    span: anchor.elapsed(lexer),
                },
            )))
        }
        kind if kind.is_literal() => parse_literal(lexer).map(Expression::Literal),
        _ => None,
    }
}
