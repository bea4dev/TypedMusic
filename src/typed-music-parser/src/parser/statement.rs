//! Blocks and statements.
//!
//! ```text
//! block      ::= "{" [ lf ] [ statements ] "}"
//! statements ::= statement [ stmt_sep [ statements ] ]
//! statement  ::= local_binding | [ "const" ] function_def | return_stmt | "break"
//!              | "continue" | while_stmt | for_stmt | expr_stmt
//! expr_stmt  ::= expr [ assign_op [ lf ] expr ]
//! ```

use bumpalo::Bump;

use crate::{
    ast::{
        AssignmentOperator, AssignmentStatement, Block, ForStatement, Modifiers, ReturnStatement,
        Spanned, Statement, WhileStatement,
    },
    error::{ParseErrorKind, error_here},
    lexer::{Lexer, TokenKind},
    parser::{
        Errors, ListShape, ParserLexer, Separator,
        declaration::{parse_binding, parse_function, starts_binding},
        expect_close,
        expression::{
            expect_block, expect_expression, expect_expression_after_line_feeds, parse_expression,
        },
        into_slice, parse_list,
    },
};

/// `{ statements }`. `None` unless the cursor is at `{`.
pub(crate) fn parse_block<'input, 'allocator>(
    lexer: &mut Lexer<'input>,
    errors: &mut Errors,
    allocator: &'allocator Bump,
) -> Option<&'allocator Block<'input, 'allocator>> {
    let anchor = lexer.cast_anchor();
    lexer.eat(TokenKind::BraceLeft)?;

    let statements = parse_list(
        lexer,
        errors,
        ListShape {
            separator: Separator::SemicolonOrLineFeed,
            close: TokenKind::BraceRight,
            invalid: ParseErrorKind::InvalidStatement,
            missing_separator: ParseErrorKind::MissingStatementSeparator,
        },
        |lexer, errors| parse_statement(lexer, errors, allocator),
    );
    expect_close(
        lexer,
        errors,
        TokenKind::BraceRight,
        ParseErrorKind::UnclosedBlock,
    );

    Some(allocator.alloc(Block {
        statements: into_slice(allocator, statements),
        span: anchor.elapsed(lexer),
    }))
}

pub(crate) fn parse_statement<'input, 'allocator>(
    lexer: &mut Lexer<'input>,
    errors: &mut Errors,
    allocator: &'allocator Bump,
) -> Option<Statement<'input, 'allocator>> {
    let anchor = lexer.cast_anchor();

    if lexer.kind() == TokenKind::Export {
        errors.push(error_here(lexer, ParseErrorKind::InvalidExport));
        lexer.next();
        return parse_statement(lexer, errors, allocator);
    }

    match lexer.kind() {
        TokenKind::Const | TokenKind::Let | TokenKind::Var if starts_binding(lexer) => {
            Some(Statement::Binding(parse_binding(lexer, errors, allocator, None)))
        }
        TokenKind::Const if lexer.lookahead(1) == TokenKind::Function => {
            let modifiers = Modifiers {
                export_keyword: None,
                const_keyword: Some(lexer.take_span()),
                static_keyword: None,
            };
            Some(Statement::Function(parse_function(
                lexer, errors, allocator, modifiers, true, anchor,
            )))
        }
        TokenKind::Function => Some(Statement::Function(parse_function(
            lexer,
            errors,
            allocator,
            Modifiers::default(),
            true,
            anchor,
        ))),
        TokenKind::Return => {
            let return_keyword = lexer.take_span();
            let value = parse_expression(lexer, errors, allocator);
            Some(Statement::Return(allocator.alloc(ReturnStatement {
                return_keyword,
                value,
                span: anchor.elapsed(lexer),
            })))
        }
        TokenKind::Break => Some(Statement::Break(lexer.take_span())),
        TokenKind::Continue => Some(Statement::Continue(lexer.take_span())),
        TokenKind::While => {
            let while_keyword = lexer.take_span();
            let condition =
                expect_expression(lexer, errors, allocator, ParseErrorKind::MissingCondition);
            let body = expect_block(lexer, errors, allocator);
            Some(Statement::While(allocator.alloc(WhileStatement {
                while_keyword,
                condition,
                body,
                span: anchor.elapsed(lexer),
            })))
        }
        TokenKind::For => Some(parse_for(lexer, errors, allocator)),
        _ => parse_expression_statement(lexer, errors, allocator),
    }
}

/// `for x in xs { ... }`, with the cursor at `for`.
fn parse_for<'input, 'allocator>(
    lexer: &mut Lexer<'input>,
    errors: &mut Errors,
    allocator: &'allocator Bump,
) -> Statement<'input, 'allocator> {
    let anchor = lexer.cast_anchor();
    let for_keyword = lexer.take_span();

    let variable = match lexer.eat_ident() {
        Some(variable) => Ok(variable),
        None => {
            errors.push(error_here(lexer, ParseErrorKind::MissingLoopVariable));
            Err(())
        }
    };

    let in_keyword = lexer.eat(TokenKind::In);
    let iterable = if in_keyword.is_some() {
        expect_expression(lexer, errors, allocator, ParseErrorKind::MissingIterable)
    } else {
        errors.push(error_here(lexer, ParseErrorKind::MissingInInFor));
        Err(())
    };

    let body = expect_block(lexer, errors, allocator);

    Statement::For(allocator.alloc(ForStatement {
        for_keyword,
        variable,
        in_keyword,
        iterable,
        body,
        span: anchor.elapsed(lexer),
    }))
}

fn eat_assignment_operator(lexer: &mut Lexer<'_>) -> Option<Spanned<AssignmentOperator>> {
    let operator = match lexer.kind() {
        TokenKind::Equal => AssignmentOperator::Assign,
        TokenKind::PlusEqual => AssignmentOperator::AddAssign,
        TokenKind::MinusEqual => AssignmentOperator::SubtractAssign,
        TokenKind::AsteriskEqual => AssignmentOperator::MultiplyAssign,
        TokenKind::SlashEqual => AssignmentOperator::DivideAssign,
        _ => return None,
    };
    Some(Spanned::new(operator, lexer.take_span()))
}

/// `expr [ assign_op [ lf ] expr ]`
fn parse_expression_statement<'input, 'allocator>(
    lexer: &mut Lexer<'input>,
    errors: &mut Errors,
    allocator: &'allocator Bump,
) -> Option<Statement<'input, 'allocator>> {
    let anchor = lexer.cast_anchor();
    let target = parse_expression(lexer, errors, allocator)?;

    let Some(operator) = eat_assignment_operator(lexer) else {
        return Some(Statement::Expression(target));
    };
    let value = expect_expression_after_line_feeds(
        lexer,
        errors,
        allocator,
        ParseErrorKind::MissingAssignedValue,
    );

    Some(Statement::Assignment(allocator.alloc(
        AssignmentStatement {
            target,
            operator,
            value,
            span: anchor.elapsed(lexer),
        },
    )))
}
