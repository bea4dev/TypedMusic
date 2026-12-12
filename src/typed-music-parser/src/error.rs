use std::ops::Range;

use crate::lexer::{Lexer, TokenKind};

/// A parse error is deliberately just a kind plus the source range it covers.
/// Rendering (line/column, snippets, labels) is the diagnostic layer's job.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseError {
    pub kind: ParseErrorKind,
    pub span: Range<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ParseErrorKind {
    // ---------- source file ----------
    InvalidTopLevelItem,
    MissingItemSeparator,
    // ---------- import ----------
    MissingImportTarget,
    UnclosedImportNames,
    MissingImportName,
    MissingImportAlias,
    MissingFromInImport,
    MissingImportModule,
    // ---------- bindings ----------
    MissingBindingName,
    MissingBindingType,
    MissingTheory,
    MissingEqualInBinding,
    MissingBindingValue,
    // ---------- functions ----------
    MissingFunctionName,
    MissingParameterList,
    UnclosedParameterList,
    MissingParameterName,
    MissingParameterType,
    MissingDefaultValue,
    MissingThisInReceiver,
    /// `let this` / `var this` anywhere but first.
    MisplacedReceiver,
    MissingReturnType,
    MissingFunctionBody,
    /// `static` in front of something that is not a member function.
    InvalidStaticModifier,
    /// `export` somewhere other than in front of a top-level declaration.
    InvalidExport,
    /// `export import ...`: re-exporting is not supported.
    ExportedImport,
    // ---------- types / interfaces / enums ----------
    MissingTypeName,
    MissingTypeBody,
    UnclosedTypeBody,
    InvalidTypeMember,
    MissingFieldType,
    MissingAliasTarget,
    MissingBound,
    MissingInterfaceName,
    MissingInterfaceBody,
    UnclosedInterfaceBody,
    InvalidInterfaceMember,
    MissingEnumName,
    MissingEnumBody,
    UnclosedEnumBody,
    InvalidEnumVariant,
    UnclosedVariantFields,
    MissingAssociatedTypeName,
    // ---------- generics ----------
    MissingGenericParameterName,
    UnclosedGenericParams,
    MissingGenericArgument,
    UnclosedGenericArgs,
    MissingWherePredicate,
    MissingColonInWherePredicate,
    // ---------- types ----------
    MissingType,
    UnclosedArrayType,
    UnclosedParenthesizedType,
    UnclosedFunctionTypeParams,
    MissingArrowInFunctionType,
    MissingPathSegment,
    // ---------- statements ----------
    InvalidStatement,
    MissingStatementSeparator,
    MissingBlock,
    UnclosedBlock,
    MissingCondition,
    MissingLoopVariable,
    MissingInInFor,
    MissingIterable,
    MissingAssignedValue,
    // ---------- expressions ----------
    MissingExpression,
    MissingRightOperand,
    MissingOperand,
    UnclosedParenthesis,
    UnclosedArgumentList,
    UnclosedIndex,
    UnclosedArray,
    /// `[a: 1, b]` / `[a, b: 1]`: array elements and map entries mixed.
    MixedArrayAndMap,
    /// `[a: ]`: an entry without its value.
    MissingMapValue,
    MissingMemberName,
    MissingLambdaBody,
    UnclosedLambdaParams,
    MissingTypeInNewExpression,
    MissingNewBody,
    UnclosedNewBody,
    MissingFieldName,
    MissingColonInField,
    MissingFieldValue,
    MissingElseBranch,
    MissingMatchBody,
    UnclosedMatchBody,
    MissingFatArrowInMatchArm,
    MissingMatchArmValue,
    MissingPattern,
    UnclosedPatternFields,
    MissingSeparator,
    // ---------- music notation ----------
    MissingMusicContext,
    MissingKey,
    MissingProgression,
    MissingMeterDenominator,
    MissingOctaveValue,
    InvalidContextItem,
    MissingMusicBody,
    UnclosedMusicBody,
    /// A row of bars that does not start with `|`.
    MissingBarLine,
    /// A bar that is not closed by `|`.
    UnclosedMeasure,
    MissingNoteValue,
    InvalidChordSymbol,
    InvalidNote,
    MissingOctave,
    InvalidDegree,
    InvalidMeasureItem,
    UnclosedChordNotes,
    UnclosedTuplet,
    MissingTupletItems,
    MissingTupletRatio,
    MissingDynamicValue,
    MissingArticulationName,
    UnclosedPhraseEmbed,
}

impl ParseErrorKind {
    /// The message catalog key.
    pub fn message_key(self) -> &'static str {
        match self {
            ParseErrorKind::InvalidTopLevelItem => "syntax.invalid_top_level_item",
            ParseErrorKind::MissingItemSeparator => "syntax.missing_item_separator",
            ParseErrorKind::MissingImportTarget => "syntax.missing_import_target",
            ParseErrorKind::UnclosedImportNames => "syntax.unclosed_import_names",
            ParseErrorKind::MissingImportName => "syntax.missing_import_name",
            ParseErrorKind::MissingImportAlias => "syntax.missing_import_alias",
            ParseErrorKind::MissingFromInImport => "syntax.missing_from_in_import",
            ParseErrorKind::MissingImportModule => "syntax.missing_import_module",
            ParseErrorKind::MissingBindingName => "syntax.missing_binding_name",
            ParseErrorKind::MissingBindingType => "syntax.missing_binding_type",
            ParseErrorKind::MissingTheory => "syntax.missing_theory",
            ParseErrorKind::MissingEqualInBinding => "syntax.missing_equal_in_binding",
            ParseErrorKind::MissingBindingValue => "syntax.missing_binding_value",
            ParseErrorKind::MissingFunctionName => "syntax.missing_function_name",
            ParseErrorKind::MissingParameterList => "syntax.missing_parameter_list",
            ParseErrorKind::UnclosedParameterList => "syntax.unclosed_parameter_list",
            ParseErrorKind::MissingParameterName => "syntax.missing_parameter_name",
            ParseErrorKind::MissingParameterType => "syntax.missing_parameter_type",
            ParseErrorKind::MissingDefaultValue => "syntax.missing_default_value",
            ParseErrorKind::MissingThisInReceiver => "syntax.missing_this_in_receiver",
            ParseErrorKind::MisplacedReceiver => "syntax.misplaced_receiver",
            ParseErrorKind::MissingReturnType => "syntax.missing_return_type",
            ParseErrorKind::MissingFunctionBody => "syntax.missing_function_body",
            ParseErrorKind::InvalidStaticModifier => "syntax.invalid_static_modifier",
            ParseErrorKind::InvalidExport => "syntax.invalid_export",
            ParseErrorKind::ExportedImport => "syntax.exported_import",
            ParseErrorKind::MissingTypeName => "syntax.missing_type_name",
            ParseErrorKind::MissingTypeBody => "syntax.missing_type_body",
            ParseErrorKind::UnclosedTypeBody => "syntax.unclosed_type_body",
            ParseErrorKind::InvalidTypeMember => "syntax.invalid_type_member",
            ParseErrorKind::MissingFieldType => "syntax.missing_field_type",
            ParseErrorKind::MissingAliasTarget => "syntax.missing_alias_target",
            ParseErrorKind::MissingBound => "syntax.missing_bound",
            ParseErrorKind::MissingInterfaceName => "syntax.missing_interface_name",
            ParseErrorKind::MissingInterfaceBody => "syntax.missing_interface_body",
            ParseErrorKind::UnclosedInterfaceBody => "syntax.unclosed_interface_body",
            ParseErrorKind::InvalidInterfaceMember => "syntax.invalid_interface_member",
            ParseErrorKind::MissingEnumName => "syntax.missing_enum_name",
            ParseErrorKind::MissingEnumBody => "syntax.missing_enum_body",
            ParseErrorKind::UnclosedEnumBody => "syntax.unclosed_enum_body",
            ParseErrorKind::InvalidEnumVariant => "syntax.invalid_enum_variant",
            ParseErrorKind::UnclosedVariantFields => "syntax.unclosed_variant_fields",
            ParseErrorKind::MissingAssociatedTypeName => "syntax.missing_associated_type_name",
            ParseErrorKind::MissingGenericParameterName => "syntax.missing_generic_parameter_name",
            ParseErrorKind::UnclosedGenericParams => "syntax.unclosed_generic_params",
            ParseErrorKind::MissingGenericArgument => "syntax.missing_generic_argument",
            ParseErrorKind::UnclosedGenericArgs => "syntax.unclosed_generic_args",
            ParseErrorKind::MissingWherePredicate => "syntax.missing_where_predicate",
            ParseErrorKind::MissingColonInWherePredicate => {
                "syntax.missing_colon_in_where_predicate"
            }
            ParseErrorKind::MissingType => "syntax.missing_type",
            ParseErrorKind::UnclosedArrayType => "syntax.unclosed_array_type",
            ParseErrorKind::UnclosedParenthesizedType => "syntax.unclosed_parenthesized_type",
            ParseErrorKind::UnclosedFunctionTypeParams => "syntax.unclosed_function_type_params",
            ParseErrorKind::MissingArrowInFunctionType => "syntax.missing_arrow_in_function_type",
            ParseErrorKind::MissingPathSegment => "syntax.missing_path_segment",
            ParseErrorKind::InvalidStatement => "syntax.invalid_statement",
            ParseErrorKind::MissingStatementSeparator => "syntax.missing_statement_separator",
            ParseErrorKind::MissingBlock => "syntax.missing_block",
            ParseErrorKind::UnclosedBlock => "syntax.unclosed_block",
            ParseErrorKind::MissingCondition => "syntax.missing_condition",
            ParseErrorKind::MissingLoopVariable => "syntax.missing_loop_variable",
            ParseErrorKind::MissingInInFor => "syntax.missing_in_in_for",
            ParseErrorKind::MissingIterable => "syntax.missing_iterable",
            ParseErrorKind::MissingAssignedValue => "syntax.missing_assigned_value",
            ParseErrorKind::MissingExpression => "syntax.missing_expression",
            ParseErrorKind::MissingRightOperand => "syntax.missing_right_operand",
            ParseErrorKind::MissingOperand => "syntax.missing_operand",
            ParseErrorKind::UnclosedParenthesis => "syntax.unclosed_parenthesis",
            ParseErrorKind::UnclosedArgumentList => "syntax.unclosed_argument_list",
            ParseErrorKind::UnclosedIndex => "syntax.unclosed_index",
            ParseErrorKind::UnclosedArray => "syntax.unclosed_array",
            ParseErrorKind::MixedArrayAndMap => "syntax.mixed_array_and_map",
            ParseErrorKind::MissingMapValue => "syntax.missing_map_value",
            ParseErrorKind::MissingMemberName => "syntax.missing_member_name",
            ParseErrorKind::MissingLambdaBody => "syntax.missing_lambda_body",
            ParseErrorKind::UnclosedLambdaParams => "syntax.unclosed_lambda_params",
            ParseErrorKind::MissingTypeInNewExpression => "syntax.missing_type_in_new_expression",
            ParseErrorKind::MissingNewBody => "syntax.missing_new_body",
            ParseErrorKind::UnclosedNewBody => "syntax.unclosed_new_body",
            ParseErrorKind::MissingFieldName => "syntax.missing_field_name",
            ParseErrorKind::MissingColonInField => "syntax.missing_colon_in_field",
            ParseErrorKind::MissingFieldValue => "syntax.missing_field_value",
            ParseErrorKind::MissingElseBranch => "syntax.missing_else_branch",
            ParseErrorKind::MissingMatchBody => "syntax.missing_match_body",
            ParseErrorKind::UnclosedMatchBody => "syntax.unclosed_match_body",
            ParseErrorKind::MissingFatArrowInMatchArm => "syntax.missing_fat_arrow_in_match_arm",
            ParseErrorKind::MissingMatchArmValue => "syntax.missing_match_arm_value",
            ParseErrorKind::MissingPattern => "syntax.missing_pattern",
            ParseErrorKind::UnclosedPatternFields => "syntax.unclosed_pattern_fields",
            ParseErrorKind::MissingSeparator => "syntax.missing_separator",
            ParseErrorKind::MissingMusicContext => "syntax.missing_music_context",
            ParseErrorKind::MissingKey => "syntax.missing_key",
            ParseErrorKind::MissingProgression => "syntax.missing_progression",
            ParseErrorKind::MissingMeterDenominator => "syntax.missing_meter_denominator",
            ParseErrorKind::MissingOctaveValue => "syntax.missing_octave_value",
            ParseErrorKind::InvalidContextItem => "syntax.invalid_context_item",
            ParseErrorKind::MissingMusicBody => "syntax.missing_music_body",
            ParseErrorKind::UnclosedMusicBody => "syntax.unclosed_music_body",
            ParseErrorKind::MissingBarLine => "syntax.missing_bar_line",
            ParseErrorKind::UnclosedMeasure => "syntax.unclosed_measure",
            ParseErrorKind::MissingNoteValue => "syntax.missing_note_value",
            ParseErrorKind::InvalidChordSymbol => "syntax.invalid_chord_symbol",
            ParseErrorKind::InvalidNote => "syntax.invalid_note",
            ParseErrorKind::MissingOctave => "syntax.missing_octave",
            ParseErrorKind::InvalidDegree => "syntax.invalid_degree",
            ParseErrorKind::InvalidMeasureItem => "syntax.invalid_measure_item",
            ParseErrorKind::UnclosedChordNotes => "syntax.unclosed_chord_notes",
            ParseErrorKind::UnclosedTuplet => "syntax.unclosed_tuplet",
            ParseErrorKind::MissingTupletItems => "syntax.missing_tuplet_items",
            ParseErrorKind::MissingTupletRatio => "syntax.missing_tuplet_ratio",
            ParseErrorKind::MissingDynamicValue => "syntax.missing_dynamic_value",
            ParseErrorKind::MissingArticulationName => "syntax.missing_articulation_name",
            ParseErrorKind::UnclosedPhraseEmbed => "syntax.unclosed_phrase_embed",
        }
    }

    /// The token whose insertion would repair the error, when the kind says exactly
    /// which one.
    pub fn repair(self) -> Option<&'static str> {
        Some(match self {
            ParseErrorKind::UnclosedImportNames
            | ParseErrorKind::UnclosedTypeBody
            | ParseErrorKind::UnclosedInterfaceBody
            | ParseErrorKind::UnclosedEnumBody
            | ParseErrorKind::UnclosedBlock
            | ParseErrorKind::UnclosedNewBody
            | ParseErrorKind::UnclosedMatchBody
            | ParseErrorKind::UnclosedMusicBody
            | ParseErrorKind::UnclosedPhraseEmbed => "}",
            ParseErrorKind::UnclosedParameterList
            | ParseErrorKind::UnclosedVariantFields
            | ParseErrorKind::UnclosedParenthesizedType
            | ParseErrorKind::UnclosedFunctionTypeParams
            | ParseErrorKind::UnclosedParenthesis
            | ParseErrorKind::UnclosedArgumentList
            | ParseErrorKind::UnclosedPatternFields
            | ParseErrorKind::UnclosedTuplet => ")",
            ParseErrorKind::UnclosedArrayType
            | ParseErrorKind::UnclosedIndex
            | ParseErrorKind::UnclosedArray
            | ParseErrorKind::UnclosedChordNotes => "]",
            ParseErrorKind::UnclosedGenericParams | ParseErrorKind::UnclosedGenericArgs => ">",
            ParseErrorKind::UnclosedLambdaParams
            | ParseErrorKind::MissingBarLine
            | ParseErrorKind::UnclosedMeasure => "|",
            ParseErrorKind::MissingEqualInBinding => "=",
            ParseErrorKind::MissingFromInImport => "from",
            ParseErrorKind::MissingInInFor => "in",
            ParseErrorKind::MissingFatArrowInMatchArm => "=>",
            ParseErrorKind::MissingArrowInFunctionType => "->",
            ParseErrorKind::MissingColonInField | ParseErrorKind::MissingColonInWherePredicate => {
                ":"
            }
            ParseErrorKind::MissingThisInReceiver => "this",
            _ => return None,
        })
    }
}

/// Reports an error at the cursor without consuming anything.
///
/// Used where skipping would do more harm than good -- a missing `=` is best reported
/// where it should have been, leaving what follows intact.
pub(crate) fn error_here(lexer: &mut Lexer, kind: ParseErrorKind) -> ParseError {
    let span = match lexer.current() {
        Some(token) => token.span,
        None => {
            let end = lexer.source().len();
            end..end
        }
    };

    ParseError { kind, span }
}

/// Like [`recover_until`], but never stops inside brackets opened while skipping, and
/// never steps over a closing bracket it did not open. Used where recovery must not
/// escape the construct it started in.
pub(crate) fn recover_until_balanced(
    lexer: &mut Lexer,
    until: &[TokenKind],
    kind: ParseErrorKind,
) -> ParseError {
    let anchor = lexer.cast_anchor();
    let mut depth = 0usize;

    while let Some(token) = lexer.current() {
        if depth == 0 && until.contains(&token.kind) {
            break;
        }

        match token.kind {
            TokenKind::BraceLeft | TokenKind::ParenthesisLeft | TokenKind::BracketLeft => {
                depth += 1;
            }
            TokenKind::BraceRight | TokenKind::ParenthesisRight | TokenKind::BracketRight => {
                if depth == 0 {
                    break;
                }
                depth -= 1;
            }
            _ => {}
        }

        lexer.next();
    }

    ParseError {
        kind,
        span: anchor.elapsed(lexer),
    }
}
