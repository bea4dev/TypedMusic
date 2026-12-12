//! Declarations: imports, bindings, functions, types, interfaces, enums, and the
//! generic parameters and `where` clauses they share.

use std::ops::Range;

use allocator_api2::vec::Vec;
use bumpalo::Bump;

use crate::{
    ast::{
        AssociatedType, Binding, BindingAnnotation, BindingKind, EnumDeclaration, FieldDeclaration,
        FunctionDeclaration, GenericParam, GenericParams, ImportDeclaration, ImportName,
        ImportTarget, InterfaceDeclaration, InterfaceMember, Modifiers, MusicKind, Mutability,
        Param, ParamList, Receiver, Spanned, Theory, TopItem, TypeBody, TypeDeclaration,
        TypeDefinition, TypeMember, Variant, WhereClause, WherePredicate,
    },
    error::{ParseError, ParseErrorKind, error_here},
    lexer::{Anchor, Lexer, TokenKind},
    parser::{
        Errors, ListShape, ParserLexer, Separator, alloc_slice, expect_close,
        expression::{
            expect_expression, expect_expression_after_line_feeds, parse_new_expression,
            parse_parenthesized,
        },
        into_slice, parse_list,
        statement::parse_block,
        types::{
            expect_type, parse_const_arg, parse_generic_args, parse_path, parse_type,
            parse_type_list,
        },
    },
};

// ============================================================================
// top level
// ============================================================================

/// `top_item ::= import_decl | exportable | "export" exportable`
pub(crate) fn parse_top_item<'input, 'allocator>(
    lexer: &mut Lexer<'input>,
    errors: &mut Errors,
    allocator: &'allocator Bump,
) -> Option<TopItem<'input, 'allocator>> {
    let anchor = lexer.cast_anchor();
    let export_keyword = lexer.eat(TokenKind::Export);
    let item = parse_exportable(lexer, errors, allocator, anchor, export_keyword.clone());
    if item.is_none() && export_keyword.is_some() {
        lexer.back_to_anchor(anchor);
    }
    item
}

/// `exportable ::= item | const_binding` (or an import, after a stray `export`), with
/// `anchor` where the item began, its `export` included.
fn parse_exportable<'input, 'allocator>(
    lexer: &mut Lexer<'input>,
    errors: &mut Errors,
    allocator: &'allocator Bump,
    anchor: Anchor,
    export_keyword: Option<Range<usize>>,
) -> Option<TopItem<'input, 'allocator>> {
    match lexer.kind() {
        TokenKind::Import => {
            if let Some(span) = export_keyword {
                errors.push(ParseError {
                    kind: ParseErrorKind::ExportedImport,
                    span,
                });
            }
            Some(TopItem::Import(parse_import(lexer, errors, allocator)))
        }
        TokenKind::Const if starts_binding(lexer) => Some(TopItem::Binding(parse_binding(
            lexer,
            errors,
            allocator,
            export_keyword,
        ))),
        // `let` / `var` are statements, but parsing them anyway keeps the rest of the line
        // from turning into noise.
        TokenKind::Let | TokenKind::Var => {
            errors.push(error_here(lexer, ParseErrorKind::InvalidTopLevelItem));
            Some(TopItem::Binding(parse_binding(
                lexer,
                errors,
                allocator,
                export_keyword,
            )))
        }
        TokenKind::Static => {
            errors.push(error_here(lexer, ParseErrorKind::InvalidStaticModifier));
            lexer.next();
            parse_exportable(lexer, errors, allocator, anchor, export_keyword)
        }
        _ => {
            let modifiers = Modifiers {
                export_keyword,
                const_keyword: lexer.eat(TokenKind::Const),
                static_keyword: None,
            };
            let item = parse_item_body(lexer, errors, allocator, modifiers.clone(), anchor);
            if item.is_none() && modifiers.const_keyword.is_some() {
                lexer.back_to_anchor(anchor);
            }
            item
        }
    }
}

/// `item_body ::= function_def | type_decl | interface_decl | enum_decl`, after its
/// modifiers. `anchor` is where the modifiers began.
fn parse_item_body<'input, 'allocator>(
    lexer: &mut Lexer<'input>,
    errors: &mut Errors,
    allocator: &'allocator Bump,
    modifiers: Modifiers,
    anchor: Anchor,
) -> Option<TopItem<'input, 'allocator>> {
    Some(match lexer.kind() {
        TokenKind::Function => TopItem::Function(parse_function(
            lexer, errors, allocator, modifiers, true, anchor,
        )),
        TokenKind::Type => TopItem::Type(parse_type_declaration(
            lexer, errors, allocator, modifiers, anchor,
        )),
        TokenKind::Interface => {
            TopItem::Interface(parse_interface(lexer, errors, allocator, modifiers, anchor))
        }
        TokenKind::Enum => TopItem::Enum(parse_enum(lexer, errors, allocator, modifiers, anchor)),
        _ => return None,
    })
}

// ============================================================================
// import
// ============================================================================

/// `import * from "std/interval"`, with the cursor at `import`.
fn parse_import<'input, 'allocator>(
    lexer: &mut Lexer<'input>,
    errors: &mut Errors,
    allocator: &'allocator Bump,
) -> &'allocator ImportDeclaration<'input, 'allocator> {
    let anchor = lexer.cast_anchor();
    let import_keyword = lexer.take_span();

    let target = match lexer.kind() {
        TokenKind::Asterisk => Ok(ImportTarget::All(lexer.take_span())),
        TokenKind::BraceLeft => {
            let names_anchor = lexer.cast_anchor();
            lexer.next();
            let names = parse_list(
                lexer,
                errors,
                ListShape {
                    separator: Separator::CommaOrLineFeed,
                    close: TokenKind::BraceRight,
                    invalid: ParseErrorKind::MissingImportName,
                    missing_separator: ParseErrorKind::UnclosedImportNames,
                },
                |lexer, errors| {
                    let anchor = lexer.cast_anchor();
                    let name = lexer.eat_ident()?;
                    let alias = lexer.eat(TokenKind::As).map(|_| match lexer.eat_ident() {
                        Some(alias) => Ok(alias),
                        None => {
                            errors.push(error_here(lexer, ParseErrorKind::MissingImportAlias));
                            Err(())
                        }
                    });
                    Some(ImportName {
                        name,
                        alias,
                        span: anchor.elapsed(lexer),
                    })
                },
            );
            expect_close(
                lexer,
                errors,
                TokenKind::BraceRight,
                ParseErrorKind::UnclosedImportNames,
            );
            Ok(ImportTarget::Names {
                names: into_slice(allocator, names),
                span: names_anchor.elapsed(lexer),
            })
        }
        _ => {
            errors.push(error_here(lexer, ParseErrorKind::MissingImportTarget));
            Err(())
        }
    };

    let from_keyword = lexer.eat(TokenKind::From);
    if from_keyword.is_none() {
        errors.push(error_here(lexer, ParseErrorKind::MissingFromInImport));
    }

    let module = if lexer.kind() == TokenKind::StringLiteral {
        Ok(lexer.take_text())
    } else {
        errors.push(error_here(lexer, ParseErrorKind::MissingImportModule));
        Err(())
    };

    allocator.alloc(ImportDeclaration {
        import_keyword,
        target,
        from_keyword,
        module,
        span: anchor.elapsed(lexer),
    })
}

// ============================================================================
// bindings
// ============================================================================

/// Whether the `const` / `let` / `var` at the cursor starts a binding rather than, for
/// `const`, a compile time function or type.
pub(crate) fn starts_binding(lexer: &mut Lexer<'_>) -> bool {
    match lexer.kind() {
        TokenKind::Let | TokenKind::Var => true,
        TokenKind::Const => lexer.lookahead(1).can_be_identifier(),
        _ => false,
    }
}

/// `( "const" | "let" | "var" ) [ music_kind ] identifier [ ":" annotation ] "=" [ lf ] expr`
///
/// `export_keyword` is the `export` already read in front of it, if any.
pub(crate) fn parse_binding<'input, 'allocator>(
    lexer: &mut Lexer<'input>,
    errors: &mut Errors,
    allocator: &'allocator Bump,
    export_keyword: Option<Range<usize>>,
) -> &'allocator Binding<'input, 'allocator> {
    let anchor = lexer.cast_anchor();

    let kind = match lexer.kind() {
        TokenKind::Const => BindingKind::Const,
        TokenKind::Let => BindingKind::Let,
        _ => BindingKind::Var,
    };
    let kind = Spanned::new(kind, lexer.take_span());

    // `const chords MAIN` -- but `let phrase = ...` names a variable `phrase`
    let music_kind = match lexer.kind() {
        TokenKind::Chords | TokenKind::Phrase if lexer.lookahead(1).can_be_identifier() => {
            let music_kind = if lexer.kind() == TokenKind::Chords {
                MusicKind::Chords
            } else {
                MusicKind::Phrase
            };
            Some(Spanned::new(music_kind, lexer.take_span()))
        }
        _ => None,
    };

    let name = match lexer.eat_ident() {
        Some(name) => Ok(name),
        None => {
            errors.push(error_here(lexer, ParseErrorKind::MissingBindingName));
            Err(())
        }
    };

    let annotation = lexer.eat(TokenKind::Colon).map(|_| match music_kind {
        Some(_) => BindingAnnotation::Theories(parse_theories(lexer, errors, allocator)),
        None => BindingAnnotation::Type(expect_type(
            lexer,
            errors,
            allocator,
            ParseErrorKind::MissingBindingType,
        )),
    });

    let value = if lexer.eat(TokenKind::Equal).is_some() {
        expect_expression_after_line_feeds(
            lexer,
            errors,
            allocator,
            ParseErrorKind::MissingBindingValue,
        )
    } else {
        errors.push(error_here(lexer, ParseErrorKind::MissingEqualInBinding));
        Err(())
    };

    let mut span = anchor.elapsed(lexer);
    if let Some(export) = &export_keyword {
        span.start = export.start;
    }
    allocator.alloc(Binding {
        export_keyword,
        kind,
        music_kind,
        name,
        annotation,
        value,
        span,
    })
}

/// `theories ::= theory { "+" [ lf ] theory }`
fn parse_theories<'input, 'allocator>(
    lexer: &mut Lexer<'input>,
    errors: &mut Errors,
    allocator: &'allocator Bump,
) -> &'allocator [Theory<'input, 'allocator>] {
    let mut theories = Vec::new_in(allocator);

    loop {
        match parse_theory(lexer, errors, allocator) {
            Some(theory) => theories.push(theory),
            None => {
                errors.push(error_here(lexer, ParseErrorKind::MissingTheory));
                break;
            }
        }

        if lexer.eat(TokenKind::Plus).is_none() {
            break;
        }
        // a line may break after `+`, as long as a theory follows
        let anchor = lexer.cast_anchor();
        lexer.skip_line_feed();
        if !starts_theory(lexer.kind()) {
            lexer.back_to_anchor(anchor);
        }
    }

    alloc_slice(allocator, theories)
}

fn starts_theory(kind: TokenKind) -> bool {
    kind == TokenKind::New || kind == TokenKind::ParenthesisLeft || kind.can_be_identifier()
}

/// `theory ::= path [ generic_args ] | new_expr | "(" [ lf ] expr [ lf ] ")"`
fn parse_theory<'input, 'allocator>(
    lexer: &mut Lexer<'input>,
    errors: &mut Errors,
    allocator: &'allocator Bump,
) -> Option<Theory<'input, 'allocator>> {
    match lexer.kind() {
        TokenKind::New => parse_new_expression(lexer, errors, allocator).map(Theory::New),
        TokenKind::ParenthesisLeft => {
            parse_parenthesized(lexer, errors, allocator).map(Theory::Expression)
        }
        _ => {
            let anchor = lexer.cast_anchor();
            let path = parse_path(lexer, errors, allocator)?;
            let generic_args =
                parse_generic_args(lexer, errors, allocator).map(|args| &*allocator.alloc(args));
            Some(Theory::Type {
                path,
                generic_args,
                span: anchor.elapsed(lexer),
            })
        }
    }
}

// ============================================================================
// functions
// ============================================================================

/// `const` [ `static` ] | `static`, in front of a member function.
fn parse_function_modifiers(lexer: &mut Lexer<'_>) -> Modifiers {
    let const_keyword = lexer.eat(TokenKind::Const);
    let static_keyword = lexer.eat(TokenKind::Static);
    Modifiers {
        export_keyword: None,
        const_keyword,
        static_keyword,
    }
}

/// `function name<T>(params) -> T where ... { ... }`, with the cursor at `function` and
/// `anchor` where its modifiers began.
///
/// `require_body` is false only for interface members, which may leave the body out.
pub(crate) fn parse_function<'input, 'allocator>(
    lexer: &mut Lexer<'input>,
    errors: &mut Errors,
    allocator: &'allocator Bump,
    modifiers: Modifiers,
    require_body: bool,
    anchor: Anchor,
) -> &'allocator FunctionDeclaration<'input, 'allocator> {
    let function_keyword = lexer.take_span();

    let name = match lexer.eat_ident() {
        Some(name) => Ok(name),
        None => {
            errors.push(error_here(lexer, ParseErrorKind::MissingFunctionName));
            Err(())
        }
    };

    let generic_params = parse_generic_params(lexer, errors, allocator);

    let params = if lexer.kind() == TokenKind::ParenthesisLeft {
        Ok(parse_param_list(lexer, errors, allocator))
    } else {
        errors.push(error_here(lexer, ParseErrorKind::MissingParameterList));
        Err(())
    };

    let return_type = lexer
        .eat(TokenKind::Arrow)
        .map(|_| expect_type(lexer, errors, allocator, ParseErrorKind::MissingReturnType));

    let where_clause = parse_where_clause(lexer, errors, allocator);

    let body = parse_block(lexer, errors, allocator);
    if body.is_none() && require_body {
        errors.push(error_here(lexer, ParseErrorKind::MissingFunctionBody));
    }

    allocator.alloc(FunctionDeclaration {
        modifiers,
        function_keyword,
        name,
        generic_params,
        params,
        return_type,
        where_clause,
        body,
        span: anchor.elapsed(lexer),
    })
}

enum ParamEntry<'input, 'allocator> {
    Receiver(Receiver),
    Param(Param<'input, 'allocator>),
}

/// `( [ receiver [ list_sep params ] | params ] )`, with the cursor at `(`.
fn parse_param_list<'input, 'allocator>(
    lexer: &mut Lexer<'input>,
    errors: &mut Errors,
    allocator: &'allocator Bump,
) -> ParamList<'input, 'allocator> {
    let anchor = lexer.cast_anchor();
    lexer.next();

    let entries = parse_list(
        lexer,
        errors,
        ListShape {
            separator: Separator::CommaOrLineFeed,
            close: TokenKind::ParenthesisRight,
            invalid: ParseErrorKind::MissingParameterName,
            missing_separator: ParseErrorKind::UnclosedParameterList,
        },
        |lexer, errors| match lexer.kind() {
            TokenKind::Let | TokenKind::Var => {
                Some(ParamEntry::Receiver(parse_receiver(lexer, errors)))
            }
            _ => parse_param(lexer, errors, allocator).map(ParamEntry::Param),
        },
    );
    expect_close(
        lexer,
        errors,
        TokenKind::ParenthesisRight,
        ParseErrorKind::UnclosedParameterList,
    );

    let mut receiver = None;
    let mut params = Vec::new_in(allocator);
    for (index, entry) in entries.into_iter().enumerate() {
        match entry {
            ParamEntry::Receiver(entry) if index == 0 => receiver = Some(entry),
            ParamEntry::Receiver(entry) => errors.push(ParseError {
                kind: ParseErrorKind::MisplacedReceiver,
                span: entry.span,
            }),
            ParamEntry::Param(param) => params.push(param),
        }
    }

    ParamList {
        receiver,
        params: alloc_slice(allocator, params),
        span: anchor.elapsed(lexer),
    }
}

/// `let this` / `var this`, with the cursor at `let` or `var`.
fn parse_receiver(lexer: &mut Lexer<'_>, errors: &mut Errors) -> Receiver {
    let anchor = lexer.cast_anchor();

    let mutability = if lexer.kind() == TokenKind::Let {
        Mutability::Immutable
    } else {
        Mutability::Mutable
    };
    let mutability = Spanned::new(mutability, lexer.take_span());

    let this_keyword = match lexer.eat(TokenKind::This) {
        Some(this_keyword) => Ok(this_keyword),
        None => {
            errors.push(error_here(lexer, ParseErrorKind::MissingThisInReceiver));
            Err(())
        }
    };

    Receiver {
        mutability,
        this_keyword,
        span: anchor.elapsed(lexer),
    }
}

/// `param ::= identifier [ ":" type ] [ "=" expr ]`. `None` unless the cursor is at an
/// identifier.
pub(crate) fn parse_param<'input, 'allocator>(
    lexer: &mut Lexer<'input>,
    errors: &mut Errors,
    allocator: &'allocator Bump,
) -> Option<Param<'input, 'allocator>> {
    let anchor = lexer.cast_anchor();
    let name = lexer.eat_ident()?;

    let param_type = lexer.eat(TokenKind::Colon).map(|_| {
        expect_type(
            lexer,
            errors,
            allocator,
            ParseErrorKind::MissingParameterType,
        )
    });

    let default_value = lexer.eat(TokenKind::Equal).map(|_| {
        expect_expression(
            lexer,
            errors,
            allocator,
            ParseErrorKind::MissingDefaultValue,
        )
    });

    Some(Param {
        name,
        param_type,
        default_value,
        span: anchor.elapsed(lexer),
    })
}

// ============================================================================
// types
// ============================================================================

/// `type Name<T>: Bounds where ... { members }` / `type Name = Target`, with the cursor
/// at `type`.
fn parse_type_declaration<'input, 'allocator>(
    lexer: &mut Lexer<'input>,
    errors: &mut Errors,
    allocator: &'allocator Bump,
    modifiers: Modifiers,
    anchor: Anchor,
) -> &'allocator TypeDeclaration<'input, 'allocator> {
    let type_keyword = lexer.take_span();

    let name = match lexer.eat_ident() {
        Some(name) => Ok(name),
        None => {
            errors.push(error_here(lexer, ParseErrorKind::MissingTypeName));
            Err(())
        }
    };

    let generic_params = parse_generic_params(lexer, errors, allocator);

    let definition = if lexer.eat(TokenKind::Equal).is_some() {
        TypeDefinition::Alias(expect_type(
            lexer,
            errors,
            allocator,
            ParseErrorKind::MissingAliasTarget,
        ))
    } else {
        let bounds = lexer
            .eat(TokenKind::Colon)
            .map(|_| expect_type(lexer, errors, allocator, ParseErrorKind::MissingBound));
        let where_clause = parse_where_clause(lexer, errors, allocator);
        let body = parse_type_body(lexer, errors, allocator);
        TypeDefinition::Nominal {
            bounds,
            where_clause,
            body,
        }
    };

    allocator.alloc(TypeDeclaration {
        modifiers,
        type_keyword,
        name,
        generic_params,
        definition,
        span: anchor.elapsed(lexer),
    })
}

/// `{ member [ list_sep member ]... }`. `None` unless the cursor is at `{`.
fn parse_type_body<'input, 'allocator>(
    lexer: &mut Lexer<'input>,
    errors: &mut Errors,
    allocator: &'allocator Bump,
) -> Option<&'allocator TypeBody<'input, 'allocator>> {
    let anchor = lexer.cast_anchor();
    lexer.eat(TokenKind::BraceLeft)?;

    let members = parse_list(
        lexer,
        errors,
        ListShape {
            separator: Separator::CommaOrLineFeed,
            close: TokenKind::BraceRight,
            invalid: ParseErrorKind::InvalidTypeMember,
            missing_separator: ParseErrorKind::MissingSeparator,
        },
        |lexer, errors| parse_type_member(lexer, errors, allocator),
    );
    expect_close(
        lexer,
        errors,
        TokenKind::BraceRight,
        ParseErrorKind::UnclosedTypeBody,
    );

    Some(allocator.alloc(TypeBody {
        members: into_slice(allocator, members),
        span: anchor.elapsed(lexer),
    }))
}

/// `member ::= field_decl | [ fn_modifiers ] function_def | assoc_type`
fn parse_type_member<'input, 'allocator>(
    lexer: &mut Lexer<'input>,
    errors: &mut Errors,
    allocator: &'allocator Bump,
) -> Option<TypeMember<'input, 'allocator>> {
    let anchor = lexer.cast_anchor();

    match lexer.kind() {
        TokenKind::Type => Some(TypeMember::AssociatedType(parse_associated_type(
            lexer, errors, allocator,
        ))),
        TokenKind::Const | TokenKind::Static | TokenKind::Function => {
            let modifiers = parse_function_modifiers(lexer);
            if lexer.kind() != TokenKind::Function {
                lexer.back_to_anchor(anchor);
                return None;
            }
            Some(TypeMember::Function(parse_function(
                lexer, errors, allocator, modifiers, true, anchor,
            )))
        }
        kind if kind.can_be_identifier() => {
            let name = lexer.eat_ident().unwrap();
            let field_type = if lexer.eat(TokenKind::Colon).is_some() {
                expect_type(lexer, errors, allocator, ParseErrorKind::MissingFieldType)
            } else {
                errors.push(error_here(lexer, ParseErrorKind::MissingFieldType));
                Err(())
            };
            let default_value = lexer.eat(TokenKind::Equal).map(|_| {
                expect_expression(
                    lexer,
                    errors,
                    allocator,
                    ParseErrorKind::MissingDefaultValue,
                )
            });
            Some(TypeMember::Field(allocator.alloc(FieldDeclaration {
                name,
                field_type,
                default_value,
                span: anchor.elapsed(lexer),
            })))
        }
        _ => None,
    }
}

/// `type Name<T>: Bound = Default`, with the cursor at `type`.
fn parse_associated_type<'input, 'allocator>(
    lexer: &mut Lexer<'input>,
    errors: &mut Errors,
    allocator: &'allocator Bump,
) -> &'allocator AssociatedType<'input, 'allocator> {
    let anchor = lexer.cast_anchor();
    let type_keyword = lexer.take_span();

    let name = match lexer.eat_ident() {
        Some(name) => Ok(name),
        None => {
            errors.push(error_here(lexer, ParseErrorKind::MissingAssociatedTypeName));
            Err(())
        }
    };

    let generic_params = parse_generic_params(lexer, errors, allocator);
    let bound = lexer
        .eat(TokenKind::Colon)
        .map(|_| expect_type(lexer, errors, allocator, ParseErrorKind::MissingBound));
    let default = lexer
        .eat(TokenKind::Equal)
        .map(|_| expect_type(lexer, errors, allocator, ParseErrorKind::MissingType));

    allocator.alloc(AssociatedType {
        type_keyword,
        name,
        generic_params,
        bound,
        default,
        span: anchor.elapsed(lexer),
    })
}

// ============================================================================
// interfaces
// ============================================================================

/// `interface Name<T>: Super where ... { members }`, with the cursor at `interface`.
///
/// Members are separated by `;` or a line feed, not `,`: a member without a body may end
/// in a `where` clause, whose predicates are separated by `,`.
fn parse_interface<'input, 'allocator>(
    lexer: &mut Lexer<'input>,
    errors: &mut Errors,
    allocator: &'allocator Bump,
    modifiers: Modifiers,
    anchor: Anchor,
) -> &'allocator InterfaceDeclaration<'input, 'allocator> {
    let interface_keyword = lexer.take_span();

    let name = match lexer.eat_ident() {
        Some(name) => Ok(name),
        None => {
            errors.push(error_here(lexer, ParseErrorKind::MissingInterfaceName));
            Err(())
        }
    };

    let generic_params = parse_generic_params(lexer, errors, allocator);
    let bounds = lexer
        .eat(TokenKind::Colon)
        .map(|_| expect_type(lexer, errors, allocator, ParseErrorKind::MissingBound));
    let where_clause = parse_where_clause(lexer, errors, allocator);

    let members = if lexer.eat(TokenKind::BraceLeft).is_some() {
        let members = parse_list(
            lexer,
            errors,
            ListShape {
                separator: Separator::SemicolonOrLineFeed,
                close: TokenKind::BraceRight,
                invalid: ParseErrorKind::InvalidInterfaceMember,
                missing_separator: ParseErrorKind::MissingSeparator,
            },
            |lexer, errors| parse_interface_member(lexer, errors, allocator),
        );
        expect_close(
            lexer,
            errors,
            TokenKind::BraceRight,
            ParseErrorKind::UnclosedInterfaceBody,
        );
        Ok(into_slice(allocator, members))
    } else {
        errors.push(error_here(lexer, ParseErrorKind::MissingInterfaceBody));
        Err(())
    };

    allocator.alloc(InterfaceDeclaration {
        modifiers,
        interface_keyword,
        name,
        generic_params,
        bounds,
        where_clause,
        members,
        span: anchor.elapsed(lexer),
    })
}

/// `interface_member ::= [ fn_modifiers ] function_sig | assoc_type`
fn parse_interface_member<'input, 'allocator>(
    lexer: &mut Lexer<'input>,
    errors: &mut Errors,
    allocator: &'allocator Bump,
) -> Option<InterfaceMember<'input, 'allocator>> {
    let anchor = lexer.cast_anchor();

    match lexer.kind() {
        TokenKind::Type => Some(InterfaceMember::AssociatedType(parse_associated_type(
            lexer, errors, allocator,
        ))),
        TokenKind::Const | TokenKind::Static | TokenKind::Function => {
            let modifiers = parse_function_modifiers(lexer);
            if lexer.kind() != TokenKind::Function {
                lexer.back_to_anchor(anchor);
                return None;
            }
            Some(InterfaceMember::Function(parse_function(
                lexer, errors, allocator, modifiers, false, anchor,
            )))
        }
        _ => None,
    }
}

// ============================================================================
// enums
// ============================================================================

/// `enum Name<T> where ... { Variant, Variant(T) }`, with the cursor at `enum`.
fn parse_enum<'input, 'allocator>(
    lexer: &mut Lexer<'input>,
    errors: &mut Errors,
    allocator: &'allocator Bump,
    modifiers: Modifiers,
    anchor: Anchor,
) -> &'allocator EnumDeclaration<'input, 'allocator> {
    let enum_keyword = lexer.take_span();

    let name = match lexer.eat_ident() {
        Some(name) => Ok(name),
        None => {
            errors.push(error_here(lexer, ParseErrorKind::MissingEnumName));
            Err(())
        }
    };

    let generic_params = parse_generic_params(lexer, errors, allocator);
    let where_clause = parse_where_clause(lexer, errors, allocator);

    let variants = if lexer.eat(TokenKind::BraceLeft).is_some() {
        let variants = parse_list(
            lexer,
            errors,
            ListShape {
                separator: Separator::CommaOrLineFeed,
                close: TokenKind::BraceRight,
                invalid: ParseErrorKind::InvalidEnumVariant,
                missing_separator: ParseErrorKind::MissingSeparator,
            },
            |lexer, errors| {
                let anchor = lexer.cast_anchor();
                let name = lexer.eat_ident()?;
                let fields = lexer.eat(TokenKind::ParenthesisLeft).map(|_| {
                    let fields = parse_type_list(
                        lexer,
                        errors,
                        allocator,
                        TokenKind::ParenthesisRight,
                        ParseErrorKind::UnclosedVariantFields,
                    );
                    expect_close(
                        lexer,
                        errors,
                        TokenKind::ParenthesisRight,
                        ParseErrorKind::UnclosedVariantFields,
                    );
                    fields
                });
                Some(Variant {
                    name,
                    fields,
                    span: anchor.elapsed(lexer),
                })
            },
        );
        expect_close(
            lexer,
            errors,
            TokenKind::BraceRight,
            ParseErrorKind::UnclosedEnumBody,
        );
        Ok(into_slice(allocator, variants))
    } else {
        errors.push(error_here(lexer, ParseErrorKind::MissingEnumBody));
        Err(())
    };

    allocator.alloc(EnumDeclaration {
        modifiers,
        enum_keyword,
        name,
        generic_params,
        where_clause,
        variants,
        span: anchor.elapsed(lexer),
    })
}

// ============================================================================
// generics
// ============================================================================

/// `<T, U: Theory + Scored, V = int, const N: int = 4>`. `None` unless the cursor is at `<`.
fn parse_generic_params<'input, 'allocator>(
    lexer: &mut Lexer<'input>,
    errors: &mut Errors,
    allocator: &'allocator Bump,
) -> Option<&'allocator GenericParams<'input, 'allocator>> {
    let anchor = lexer.cast_anchor();
    lexer.eat(TokenKind::LessThan)?;

    let params = parse_list(
        lexer,
        errors,
        ListShape {
            separator: Separator::CommaOrLineFeed,
            close: TokenKind::GreaterThan,
            invalid: ParseErrorKind::MissingGenericParameterName,
            missing_separator: ParseErrorKind::UnclosedGenericParams,
        },
        |lexer, errors| parse_generic_param(lexer, errors, allocator),
    );
    expect_close(
        lexer,
        errors,
        TokenKind::GreaterThan,
        ParseErrorKind::UnclosedGenericParams,
    );

    Some(allocator.alloc(GenericParams {
        params: into_slice(allocator, params),
        span: anchor.elapsed(lexer),
    }))
}

fn parse_generic_param<'input, 'allocator>(
    lexer: &mut Lexer<'input>,
    errors: &mut Errors,
    allocator: &'allocator Bump,
) -> Option<GenericParam<'input, 'allocator>> {
    let anchor = lexer.cast_anchor();

    if let Some(const_keyword) = lexer.eat(TokenKind::Const) {
        let name = match lexer.eat_ident() {
            Some(name) => Ok(name),
            None => {
                errors.push(error_here(
                    lexer,
                    ParseErrorKind::MissingGenericParameterName,
                ));
                Err(())
            }
        };
        let param_type = if lexer.eat(TokenKind::Colon).is_some() {
            expect_type(lexer, errors, allocator, ParseErrorKind::MissingType)
        } else {
            errors.push(error_here(lexer, ParseErrorKind::MissingType));
            Err(())
        };
        let default =
            lexer
                .eat(TokenKind::Equal)
                .map(|_| match parse_const_arg(lexer, errors, allocator) {
                    Some(value) => Ok(value),
                    None => {
                        errors.push(error_here(lexer, ParseErrorKind::MissingGenericArgument));
                        Err(())
                    }
                });
        return Some(GenericParam::Const {
            const_keyword,
            name,
            param_type,
            default,
            span: anchor.elapsed(lexer),
        });
    }

    let name = lexer.eat_ident()?;
    let bound = lexer
        .eat(TokenKind::Colon)
        .map(|_| expect_type(lexer, errors, allocator, ParseErrorKind::MissingBound));
    let default = lexer
        .eat(TokenKind::Equal)
        .map(|_| expect_type(lexer, errors, allocator, ParseErrorKind::MissingType));

    Some(GenericParam::Type {
        name,
        bound,
        default,
        span: anchor.elapsed(lexer),
    })
}

/// `where T: Theory, T.Output: Scored`. `None` unless the cursor is at `where`.
fn parse_where_clause<'input, 'allocator>(
    lexer: &mut Lexer<'input>,
    errors: &mut Errors,
    allocator: &'allocator Bump,
) -> Option<&'allocator WhereClause<'input, 'allocator>> {
    let anchor = lexer.cast_anchor();
    let where_keyword = lexer.eat(TokenKind::Where)?;

    let mut predicates = Vec::new_in(allocator);

    loop {
        let predicate_anchor = lexer.cast_anchor();
        let Some(target) = parse_type(lexer, errors, allocator) else {
            errors.push(error_here(lexer, ParseErrorKind::MissingWherePredicate));
            break;
        };

        let bound = if lexer.eat(TokenKind::Colon).is_some() {
            expect_type(lexer, errors, allocator, ParseErrorKind::MissingBound)
        } else {
            errors.push(error_here(
                lexer,
                ParseErrorKind::MissingColonInWherePredicate,
            ));
            Err(())
        };

        predicates.push(WherePredicate {
            target,
            bound,
            span: predicate_anchor.elapsed(lexer),
        });

        if lexer.eat(TokenKind::Comma).is_none() {
            break;
        }
        lexer.skip_line_feed();
    }

    Some(allocator.alloc(WhereClause {
        where_keyword,
        predicates: alloc_slice(allocator, predicates),
        span: anchor.elapsed(lexer),
    }))
}
