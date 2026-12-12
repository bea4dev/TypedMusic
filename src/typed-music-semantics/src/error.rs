//! Semantic errors.
//!
//! Same shape as the parser's errors: a kind plus a span, with the wording left to the
//! message catalog (`messages/*.toml`, section `semantics`). Unlike a parse error, a
//! semantic error carries its file, and may point at a second place (`first declared
//! here`).

use std::ops::Range;

use typed_music_diagnostics::{Diagnostic, Message, Phase, Severity};
use typed_music_parser::error::ParseError;

use crate::symbol::FileId;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemanticError {
    pub kind: SemanticErrorKind,
    pub file: FileId,
    pub span: Range<usize>,
    pub labels: Vec<ErrorLabel>,
}

/// A second place an error points at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ErrorLabel {
    pub file: FileId,
    pub span: Range<usize>,
    /// A `ui.*` catalog key.
    pub key: &'static str,
}

impl SemanticError {
    pub fn new(kind: SemanticErrorKind, file: FileId, span: Range<usize>) -> Self {
        SemanticError {
            kind,
            file,
            span,
            labels: Vec::new(),
        }
    }

    pub fn with_label(mut self, file: FileId, span: Range<usize>, key: &'static str) -> Self {
        self.labels.push(ErrorLabel { file, span, key });
        self
    }

    pub fn severity(&self) -> Severity {
        self.kind.severity()
    }

    pub fn to_diagnostic(&self) -> Diagnostic {
        let mut diagnostic = Diagnostic::new(
            self.severity(),
            Phase::Semantics,
            self.file.0,
            self.span.clone(),
            self.kind.message(),
        );
        for label in &self.labels {
            diagnostic =
                diagnostic.pointing_at(label.file.0, label.span.clone(), Message::key(label.key));
        }
        if let Some(hint) = self.kind.hint() {
            diagnostic = diagnostic.with_hint(hint);
        }
        diagnostic
    }
}

/// A syntax error as a diagnostic.
pub fn parse_error_diagnostic(file: FileId, error: &ParseError) -> Diagnostic {
    let mut diagnostic = Diagnostic::new(
        Severity::Error,
        Phase::Syntax,
        file.0,
        error.span.clone(),
        Message::key(error.kind.message_key()),
    );
    if let Some(repair) = error.kind.repair() {
        diagnostic =
            diagnostic.with_hint(Message::key("semantics.hint_insert").arg("text", repair));
    }
    diagnostic
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SemanticErrorKind {
    // ---------- names ----------
    /// Two declarations of one name in one scope.
    DuplicateDefinition { name: String },
    /// `import ... from "x"` where there is no module `x`.
    ModuleNotFound { module: String },
    /// `import { A } from "x"` where `x` declares no `A`.
    ImportNameNotFound { name: String, module: String },
    /// An import of a declaration its module does not `export`.
    NotExported { name: String, module: String },
    /// An exported declaration whose signature names a declaration that is not exported.
    PrivateInPublic { name: String, item: String },
    /// `/// ---jp`: a doc comment section for a code that names no language.
    UnknownDocLanguage { language: String },
    /// Two sections of one doc comment in the same language.
    DuplicateDocLanguage { language: String },
    /// Two `import *` supply different items under one name.
    AmbiguousName { name: String },
    UnknownName { name: String, suggestion: Option<String> },
    UnknownType { name: String, suggestion: Option<String> },
    /// A value or function where a type is required.
    NotAType { name: String, kind: &'static str },
    /// A type where a value is required.
    NotAValue { name: String, kind: &'static str },
    /// A type where an interface (a bound) is required.
    NotAnInterface { name: String },
    /// An interface where the type of a value is required.
    InterfaceAsType { name: String },
    /// `A + B` outside a bound.
    BoundsAsType,
    WrongGenericArgumentCount { name: String, expected: usize, found: usize },
    GenericArgumentsNotAllowed { name: String },
    ExpectedTypeArgument,
    ExpectedConstArgument,
    /// A const generic argument that is not a literal or a constant.
    ConstArgumentTooComplex,
    AliasCycle { name: String },
    /// `T.Output` where `T` has no such associated type.
    UnknownAssociatedType { ty: String, name: String },
    // ---------- declarations ----------
    MissingParameterType { name: String },
    DuplicateParameter { name: String },
    ReceiverOutsideType,
    StaticWithReceiver,
    ThisTypeOutsideType,
    /// An associated type in a type needs `= Type`.
    MissingAssociatedTypeValue { name: String },
    MissingImplementation { ty: String, interface: String, member: String },
    ImplementationMismatch { member: String, expected: String, found: String },
    ReceiverMismatch { member: String, expected: String },
    ConstnessMismatch { member: String },
    ConstInterfaceMemberNotConst { member: String },
    ConstInterfaceNeedsConstType { ty: String, interface: String },
    /// A type that cannot be used at compile time, where it would have to be.
    NotConstUsable { ty: String },
    BoundNotSatisfied { ty: String, bound: String },
    // ---------- bodies ----------
    TypeMismatch { expected: String, found: String },
    /// A binding whose type nothing determines: `let xs = []`.
    CannotInferType { name: String },
    UnknownMember { ty: String, name: String, suggestion: Option<String> },
    UnknownField { ty: String, name: String },
    MissingFields { ty: String, fields: Vec<String> },
    DuplicateField { name: String },
    /// `new` of something that is not a type with fields.
    CannotConstruct { ty: String },
    NotCallable { ty: String },
    ArgumentCountMismatch { expected: usize, found: usize },
    UnknownArgumentName { name: String },
    DuplicateArgument { name: String },
    MissingArgument { name: String },
    PositionalAfterNamed,
    /// Named arguments to a function value, which has no parameter names.
    NamedArgumentsToValue,
    /// `value.f()` where `f` is static.
    StaticCalledOnValue { name: String },
    /// `Type.f()` where `f` takes a receiver.
    MethodCalledOnType { name: String },
    InvalidOperands { operator: &'static str, left: String, right: String },
    InvalidOperand { operator: &'static str, ty: String },
    NotIterable { ty: String },
    NotIndexable { ty: String },
    AssignToImmutable { name: String },
    InvalidAssignmentTarget,
    /// A `var this` method called on something that may not change.
    MutatingMethodOnImmutable { method: String },
    /// A lambda assigning to a variable of the function around it.
    MutateCapturedVariable { name: String },
    ThisOutsideMethod,
    ReturnOutsideFunction,
    BreakOutsideLoop,
    ContinueOutsideLoop,
    MissingReturnValue { expected: String },
    /// A function that is not `const` called (or referenced) at compile time.
    NonConstCall { name: String },
    InvalidIntegerLiteral,
    InvalidRealLiteral,
    InvalidEscape { escape: String },
    UnknownTag { tag: String },
    InvalidKey { text: String },
    UnknownMode { mode: String },
    InvalidChordLiteral { text: String },
    InvalidNoteLiteral { text: String },
    // ---------- patterns ----------
    UnknownVariant { ty: String, name: String, suggestion: Option<String> },
    NotAVariant { name: String },
    VariantFieldCountMismatch { expected: usize, found: usize },
    OrPatternBindingMismatch,
    DuplicateBinding { name: String },
    NonExhaustiveMatch { missing: Vec<String> },
    UnreachablePattern,
    // ---------- constants ----------
    /// A constant whose type depends on itself.
    ConstTypeCycle { name: String },
    /// A constant whose value depends on itself.
    ConstEvaluationCycle { name: String },
    // ---------- music ----------
    InvalidMeter,
    InvalidNoteValue { value: String },
    MeasureLengthMismatch { expected: String, found: String },
    /// Chords without a length in a bar the others already fill.
    NoRoomInMeasure,
    RepeatWithoutMeasure,
    DegreeWithoutKey,
    ContextItemNotAllowed { item: &'static str },
    DuplicateContextItem { item: &'static str },
    InvalidOctave,
    UnknownDynamic { name: String },
    InvalidVelocity,
    UnknownArticulation { name: String },
    InvalidTuplet,
    TieToDifferentPitch,
    TieWithoutNextNote,
    /// `C/V`: a degree after the slash of a chord with a pitch root.
    InvalidSlash,
    MeasureCountMismatch { phrase: usize, chords: usize },
    TheoryNotImplemented { ty: String, interface: String },
    TheoriesRequireConst,
}

fn suggestion(message: Message, suggestion: &Option<String>) -> Message {
    match suggestion {
        Some(suggestion) => message.arg("suggestion", suggestion),
        None => message,
    }
}

impl SemanticErrorKind {
    pub fn severity(&self) -> Severity {
        match self {
            SemanticErrorKind::UnreachablePattern
            | SemanticErrorKind::MeasureCountMismatch { .. }
            | SemanticErrorKind::UnknownDocLanguage { .. }
            | SemanticErrorKind::DuplicateDocLanguage { .. } => Severity::Warning,
            _ => Severity::Error,
        }
    }

    /// The catalog key.
    pub fn message_key(&self) -> &'static str {
        use SemanticErrorKind::*;
        match self {
            DuplicateDefinition { .. } => "semantics.duplicate_definition",
            ModuleNotFound { .. } => "semantics.module_not_found",
            ImportNameNotFound { .. } => "semantics.import_name_not_found",
            NotExported { .. } => "semantics.not_exported",
            UnknownDocLanguage { .. } => "semantics.unknown_doc_language",
            DuplicateDocLanguage { .. } => "semantics.duplicate_doc_language",
            PrivateInPublic { .. } => "semantics.private_in_public",
            AmbiguousName { .. } => "semantics.ambiguous_name",
            UnknownName { .. } => "semantics.unknown_name",
            UnknownType { .. } => "semantics.unknown_type",
            NotAType { .. } => "semantics.not_a_type",
            NotAValue { .. } => "semantics.not_a_value",
            NotAnInterface { .. } => "semantics.not_an_interface",
            InterfaceAsType { .. } => "semantics.interface_as_type",
            BoundsAsType => "semantics.bounds_as_type",
            WrongGenericArgumentCount { .. } => "semantics.wrong_generic_argument_count",
            GenericArgumentsNotAllowed { .. } => "semantics.generic_arguments_not_allowed",
            ExpectedTypeArgument => "semantics.expected_type_argument",
            ExpectedConstArgument => "semantics.expected_const_argument",
            ConstArgumentTooComplex => "semantics.const_argument_too_complex",
            AliasCycle { .. } => "semantics.alias_cycle",
            UnknownAssociatedType { .. } => "semantics.unknown_associated_type",
            MissingParameterType { .. } => "semantics.missing_parameter_type",
            DuplicateParameter { .. } => "semantics.duplicate_parameter",
            ReceiverOutsideType => "semantics.receiver_outside_type",
            StaticWithReceiver => "semantics.static_with_receiver",
            ThisTypeOutsideType => "semantics.this_type_outside_type",
            MissingAssociatedTypeValue { .. } => "semantics.missing_associated_type_value",
            MissingImplementation { .. } => "semantics.missing_implementation",
            ImplementationMismatch { .. } => "semantics.implementation_mismatch",
            ReceiverMismatch { .. } => "semantics.receiver_mismatch",
            ConstnessMismatch { .. } => "semantics.constness_mismatch",
            ConstInterfaceMemberNotConst { .. } => "semantics.const_interface_member_not_const",
            ConstInterfaceNeedsConstType { .. } => "semantics.const_interface_needs_const_type",
            NotConstUsable { .. } => "semantics.not_const_usable",
            BoundNotSatisfied { .. } => "semantics.bound_not_satisfied",
            TypeMismatch { .. } => "semantics.type_mismatch",
            CannotInferType { .. } => "semantics.cannot_infer_type",
            UnknownMember { .. } => "semantics.unknown_member",
            UnknownField { .. } => "semantics.unknown_field",
            MissingFields { .. } => "semantics.missing_fields",
            DuplicateField { .. } => "semantics.duplicate_field",
            CannotConstruct { .. } => "semantics.cannot_construct",
            NotCallable { .. } => "semantics.not_callable",
            ArgumentCountMismatch { .. } => "semantics.argument_count_mismatch",
            UnknownArgumentName { .. } => "semantics.unknown_argument_name",
            DuplicateArgument { .. } => "semantics.duplicate_argument",
            MissingArgument { .. } => "semantics.missing_argument",
            PositionalAfterNamed => "semantics.positional_after_named",
            NamedArgumentsToValue => "semantics.named_arguments_to_value",
            StaticCalledOnValue { .. } => "semantics.static_called_on_value",
            MethodCalledOnType { .. } => "semantics.method_called_on_type",
            InvalidOperands { .. } => "semantics.invalid_operands",
            InvalidOperand { .. } => "semantics.invalid_operand",
            NotIterable { .. } => "semantics.not_iterable",
            NotIndexable { .. } => "semantics.not_indexable",
            AssignToImmutable { .. } => "semantics.assign_to_immutable",
            InvalidAssignmentTarget => "semantics.invalid_assignment_target",
            MutatingMethodOnImmutable { .. } => "semantics.mutating_method_on_immutable",
            MutateCapturedVariable { .. } => "semantics.mutate_captured_variable",
            ThisOutsideMethod => "semantics.this_outside_method",
            ReturnOutsideFunction => "semantics.return_outside_function",
            BreakOutsideLoop => "semantics.break_outside_loop",
            ContinueOutsideLoop => "semantics.continue_outside_loop",
            MissingReturnValue { .. } => "semantics.missing_return_value",
            NonConstCall { .. } => "semantics.non_const_call",
            InvalidIntegerLiteral => "semantics.invalid_integer_literal",
            InvalidRealLiteral => "semantics.invalid_real_literal",
            InvalidEscape { .. } => "semantics.invalid_escape",
            UnknownTag { .. } => "semantics.unknown_tag",
            InvalidKey { .. } => "semantics.invalid_key",
            UnknownMode { .. } => "semantics.unknown_mode",
            InvalidChordLiteral { .. } => "semantics.invalid_chord_literal",
            InvalidNoteLiteral { .. } => "semantics.invalid_note_literal",
            UnknownVariant { .. } => "semantics.unknown_variant",
            NotAVariant { .. } => "semantics.not_a_variant",
            VariantFieldCountMismatch { .. } => "semantics.variant_field_count_mismatch",
            OrPatternBindingMismatch => "semantics.or_pattern_binding_mismatch",
            DuplicateBinding { .. } => "semantics.duplicate_binding",
            NonExhaustiveMatch { .. } => "semantics.non_exhaustive_match",
            UnreachablePattern => "semantics.unreachable_pattern",
            ConstTypeCycle { .. } => "semantics.const_type_cycle",
            ConstEvaluationCycle { .. } => "semantics.const_evaluation_cycle",
            InvalidMeter => "semantics.invalid_meter",
            InvalidNoteValue { .. } => "semantics.invalid_note_value",
            MeasureLengthMismatch { .. } => "semantics.measure_length_mismatch",
            NoRoomInMeasure => "semantics.no_room_in_measure",
            RepeatWithoutMeasure => "semantics.repeat_without_measure",
            DegreeWithoutKey => "semantics.degree_without_key",
            ContextItemNotAllowed { .. } => "semantics.context_item_not_allowed",
            DuplicateContextItem { .. } => "semantics.duplicate_context_item",
            InvalidOctave => "semantics.invalid_octave",
            UnknownDynamic { .. } => "semantics.unknown_dynamic",
            InvalidVelocity => "semantics.invalid_velocity",
            UnknownArticulation { .. } => "semantics.unknown_articulation",
            InvalidTuplet => "semantics.invalid_tuplet",
            TieToDifferentPitch => "semantics.tie_to_different_pitch",
            TieWithoutNextNote => "semantics.tie_without_next_note",
            InvalidSlash => "semantics.invalid_slash",
            MeasureCountMismatch { .. } => "semantics.measure_count_mismatch",
            TheoryNotImplemented { .. } => "semantics.theory_not_implemented",
            TheoriesRequireConst => "semantics.theories_require_const",
        }
    }

    pub fn message(&self) -> Message {
        use SemanticErrorKind::*;
        let message = Message::key(self.message_key());
        match self {
            DuplicateDefinition { name }
            | AmbiguousName { name }
            | AliasCycle { name }
            | MissingParameterType { name }
            | DuplicateParameter { name }
            | MissingAssociatedTypeValue { name }
            | CannotInferType { name }
            | DuplicateField { name }
            | UnknownArgumentName { name }
            | DuplicateArgument { name }
            | MissingArgument { name }
            | StaticCalledOnValue { name }
            | MethodCalledOnType { name }
            | AssignToImmutable { name }
            | MutateCapturedVariable { name }
            | NonConstCall { name }
            | NotAVariant { name }
            | DuplicateBinding { name }
            | ConstTypeCycle { name }
            | ConstEvaluationCycle { name }
            | NotAnInterface { name }
            | InterfaceAsType { name }
            | GenericArgumentsNotAllowed { name }
            | UnknownDynamic { name }
            | UnknownArticulation { name } => message.arg("name", name),
            ModuleNotFound { module } => message.arg("module", module),
            ImportNameNotFound { name, module } | NotExported { name, module } => {
                message.arg("name", name).arg("module", module)
            }
            PrivateInPublic { name, item } => message.arg("name", name).arg("item", item),
            UnknownDocLanguage { language } | DuplicateDocLanguage { language } => {
                message.arg("language", language)
            }
            UnknownName { name, suggestion: s } | UnknownType { name, suggestion: s } => {
                suggestion(message.arg("name", name), s)
            }
            NotAType { name, kind } | NotAValue { name, kind } => {
                message.arg("name", name).arg("kind", kind)
            }
            WrongGenericArgumentCount {
                name,
                expected,
                found,
            } => message
                .arg("name", name)
                .arg("expected", expected)
                .arg("found", found),
            UnknownAssociatedType { ty, name } | UnknownField { ty, name } => {
                message.arg("ty", ty).arg("name", name)
            }
            MissingImplementation {
                ty,
                interface,
                member,
            } => message
                .arg("ty", ty)
                .arg("interface", interface)
                .arg("member", member),
            ImplementationMismatch {
                member,
                expected,
                found,
            } => message
                .arg("member", member)
                .arg("expected", expected)
                .arg("found", found),
            ReceiverMismatch { member, expected } => {
                message.arg("member", member).arg("expected", expected)
            }
            ConstnessMismatch { member } | ConstInterfaceMemberNotConst { member } => {
                message.arg("member", member)
            }
            ConstInterfaceNeedsConstType { ty, interface }
            | TheoryNotImplemented { ty, interface } => {
                message.arg("ty", ty).arg("interface", interface)
            }
            NotConstUsable { ty }
            | CannotConstruct { ty }
            | NotCallable { ty }
            | NotIterable { ty }
            | NotIndexable { ty } => message.arg("ty", ty),
            BoundNotSatisfied { ty, bound } => message.arg("ty", ty).arg("bound", bound),
            TypeMismatch { expected, found }
            | MeasureLengthMismatch { expected, found } => {
                message.arg("expected", expected).arg("found", found)
            }
            UnknownMember {
                ty,
                name,
                suggestion: s,
            } => suggestion(message.arg("ty", ty).arg("name", name), s),
            UnknownVariant {
                ty,
                name,
                suggestion: s,
            } => suggestion(message.arg("ty", ty).arg("name", name), s),
            MissingFields { ty, fields } => message.arg("ty", ty).list("fields", fields),
            ArgumentCountMismatch { expected, found }
            | VariantFieldCountMismatch { expected, found } => {
                message.arg("expected", expected).arg("found", found)
            }
            InvalidOperands {
                operator,
                left,
                right,
            } => message
                .arg("operator", operator)
                .arg("left", left)
                .arg("right", right),
            InvalidOperand { operator, ty } => message.arg("operator", operator).arg("ty", ty),
            MutatingMethodOnImmutable { method } => message.arg("method", method),
            MissingReturnValue { expected } => message.arg("expected", expected),
            InvalidEscape { escape } => message.arg("escape", escape),
            UnknownTag { tag } => message.arg("tag", tag),
            InvalidKey { text } | InvalidChordLiteral { text } | InvalidNoteLiteral { text } => {
                message.arg("text", text)
            }
            UnknownMode { mode } => message.arg("mode", mode),
            NonExhaustiveMatch { missing } => message.list("missing", missing),
            InvalidNoteValue { value } => message.arg("value", value),
            ContextItemNotAllowed { item } | DuplicateContextItem { item } => {
                message.arg("item", item)
            }
            MeasureCountMismatch { phrase, chords } => {
                message.arg("phrase", phrase).arg("chords", chords)
            }
            BoundsAsType
            | ExpectedTypeArgument
            | ExpectedConstArgument
            | ConstArgumentTooComplex
            | ReceiverOutsideType
            | StaticWithReceiver
            | ThisTypeOutsideType
            | PositionalAfterNamed
            | NamedArgumentsToValue
            | InvalidAssignmentTarget
            | ThisOutsideMethod
            | ReturnOutsideFunction
            | BreakOutsideLoop
            | ContinueOutsideLoop
            | InvalidIntegerLiteral
            | InvalidRealLiteral
            | OrPatternBindingMismatch
            | UnreachablePattern
            | InvalidMeter
            | NoRoomInMeasure
            | RepeatWithoutMeasure
            | DegreeWithoutKey
            | InvalidOctave
            | InvalidVelocity
            | InvalidTuplet
            | TieToDifferentPitch
            | TieWithoutNextNote
            | InvalidSlash
            | TheoriesRequireConst => message,
        }
    }

    /// A suggestion to show after the excerpt.
    pub fn hint(&self) -> Option<Message> {
        use SemanticErrorKind::*;
        match self {
            UnknownName {
                suggestion: Some(suggestion),
                ..
            }
            | UnknownType {
                suggestion: Some(suggestion),
                ..
            }
            | UnknownMember {
                suggestion: Some(suggestion),
                ..
            }
            | UnknownVariant {
                suggestion: Some(suggestion),
                ..
            } => Some(Message::key("semantics.hint_did_you_mean").arg("suggestion", suggestion)),
            CannotInferType { .. } => Some(Message::key("semantics.hint_annotate_type")),
            AssignToImmutable { .. } | MutatingMethodOnImmutable { .. } => {
                Some(Message::key("semantics.hint_use_var"))
            }
            NonExhaustiveMatch { .. } => Some(Message::key("semantics.hint_add_wildcard")),
            NotExported { name, .. } | PrivateInPublic { name, .. } => {
                Some(Message::key("semantics.hint_export").arg("name", name))
            }
            ModuleNotFound { module } if module.starts_with('@') => {
                let package = module[1..].split('/').next().unwrap_or_default();
                Some(Message::key("semantics.hint_package_module").arg("package", package))
            }
            _ => None,
        }
    }
}
