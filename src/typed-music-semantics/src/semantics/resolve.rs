//! Phase 3: every declaration gets its signature.
//!
//! The written types of fields, parameters, bounds and so on are resolved to [`Type`]s:
//! names are looked up through the module scopes, generic arguments are counted and
//! checked, aliases are expanded, and `T.Output` becomes a projection. The order matters
//! only where one signature reads another:
//! 1. aliases, in dependency order (so expanding one never meets an unresolved one);
//! 2. generic parameters: their bounds, defaults and const types;
//! 3. the bounds and predicates of types, interfaces and enums;
//! 4. associated types;
//! 5. fields, variants, functions and constants.

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use typed_music_parser::ast::{
    BindingAnnotation, Expression, FunctionDeclaration, GenericArg, GenericArgs, GenericParam,
    Literal, MusicKind, Path, TypeDefinition, TypeRef, UnaryOperator,
    WhereClause,
};

use crate::error::{SemanticError, SemanticErrorKind};
use crate::semantics::lookup::TypeSystem;
use crate::semantics::scope::{Lookup, Scopes};
use crate::symbol::{FileId, SymbolId, SymbolKind, SymbolTable, SyntaxRef};
use crate::types::{
    AssociatedSignature, ConstValue, FunctionSignature, GenericParamSignature, GenericValue,
    InterfaceRef, LangItems, ParameterSignature, Predicate, Substitution, Type, TypeDisplay,
    TypeSignature,
};

/// Every resolved declaration signature, by symbol.
#[derive(Debug, Default)]
pub struct Signatures {
    pub functions: HashMap<SymbolId, FunctionSignature>,
    /// Types, interfaces and enums.
    pub types: HashMap<SymbolId, TypeSignature>,
    pub fields: HashMap<SymbolId, Type>,
    /// Fields declared with a default value.
    pub field_defaults: HashSet<SymbolId>,
    /// The payload types of each enum variant.
    pub variants: HashMap<SymbolId, Vec<Type>>,
    /// Alias targets, in terms of the alias's own generic parameters.
    pub aliases: HashMap<SymbolId, Type>,
    pub associated: HashMap<SymbolId, AssociatedSignature>,
    pub generic_params: HashMap<SymbolId, GenericParamSignature>,
    /// The annotated type of each top-level constant, if it has one.
    pub consts: HashMap<SymbolId, Option<Type>>,
}

/// The declarations a type names.
fn type_symbols(ty: &Type, used: &mut Vec<SymbolId>) {
    match ty {
        Type::Named { symbol, args } => {
            used.push(*symbol);
            for arg in args.iter() {
                if let GenericValue::Type(ty) = arg {
                    type_symbols(ty, used);
                }
            }
        }
        Type::Function { params, ret } => {
            for param in params.iter() {
                type_symbols(param, used);
            }
            type_symbols(ret, used);
        }
        Type::Projection { base, .. } => type_symbols(base, used),
        Type::Param(_) | Type::This | Type::Var(_) | Type::Never | Type::Error => {}
    }
}

/// What a type written in some place may refer to besides the module's top level.
#[derive(Debug, Clone)]
pub struct TypeEnv {
    pub file: FileId,
    /// Generic parameters in scope.
    pub generics: Vec<SymbolId>,
    /// What `This` means here, if anything.
    pub this_type: Option<Type>,
    /// Bounds the code here may assume.
    pub predicates: Vec<Predicate>,
    /// The type or interface the code is in: its associated types may be named bare.
    pub owner_type: Option<SymbolId>,
}

impl TypeEnv {
    pub fn module(file: FileId) -> TypeEnv {
        TypeEnv {
            file,
            generics: Vec::new(),
            this_type: None,
            predicates: Vec::new(),
            owner_type: None,
        }
    }
}

/// Resolves written types. Read-only over the signatures; reports into `errors`.
pub struct TypeResolver<'r, 'ast> {
    pub table: &'r SymbolTable<'ast>,
    pub scopes: &'r Scopes<'ast>,
    pub lang: &'r LangItems,
    pub signatures: &'r Signatures,
    pub errors: &'r mut Vec<SemanticError>,
}

/// What a path in a type position named.
enum TypePath {
    Type(Type),
    Interface(InterfaceRef),
    Error,
}

impl<'r, 'ast> TypeResolver<'r, 'ast> {
    fn system(&self) -> TypeSystem<'_, 'ast> {
        TypeSystem {
            table: self.table,
            signatures: self.signatures,
            lang: self.lang,
        }
    }

    fn error(&mut self, kind: SemanticErrorKind, file: FileId, span: Range<usize>) {
        self.errors.push(SemanticError::new(kind, file, span));
    }

    fn display(&self, ty: &Type) -> String {
        TypeDisplay {
            table: self.table,
            lang: Some(self.lang),
        }
        .show(ty)
    }

    /// A type in a position where a value's type is required.
    pub fn resolve_type(&mut self, env: &TypeEnv, written: &TypeRef) -> Type {
        match written {
            TypeRef::Path {
                path,
                generic_args,
                span,
            } => match self.resolve_path(env, path, *generic_args) {
                TypePath::Type(ty) => ty,
                TypePath::Interface(interface) => {
                    self.error(
                        SemanticErrorKind::InterfaceAsType {
                            name: self.table.symbol(interface.symbol).name.to_string(),
                        },
                        env.file,
                        span.clone(),
                    );
                    Type::Error
                }
                TypePath::Error => Type::Error,
            },
            TypeRef::This(span) => match &env.this_type {
                Some(this) => this.clone(),
                None => {
                    self.error(SemanticErrorKind::ThisTypeOutsideType, env.file, span.clone());
                    Type::Error
                }
            },
            TypeRef::Array { element, .. } => {
                let element = match element {
                    Ok(element) => self.resolve_type(env, element),
                    Err(()) => Type::Error,
                };
                self.lang.array(element)
            }
            TypeRef::Parenthesized { inner, .. } => match inner {
                Ok(inner) => self.resolve_type(env, inner),
                Err(()) => Type::Error,
            },
            TypeRef::Optional { inner, .. } => {
                let inner = self.resolve_type(env, inner);
                self.lang.optional(inner)
            }
            TypeRef::Function {
                params,
                return_type,
                ..
            } => {
                let params = params
                    .iter()
                    .map(|param| self.resolve_type(env, param))
                    .collect();
                let ret = match return_type {
                    Ok(ret) => self.resolve_type(env, ret),
                    Err(()) => Type::Error,
                };
                Type::function(params, ret)
            }
            TypeRef::Bounds { span, .. } => {
                self.error(SemanticErrorKind::BoundsAsType, env.file, span.clone());
                Type::Error
            }
        }
    }

    /// A bound: one interface, or several joined with `+`.
    pub fn resolve_bounds(&mut self, env: &TypeEnv, written: &TypeRef) -> Vec<InterfaceRef> {
        match written {
            TypeRef::Bounds { bounds, .. } => bounds
                .iter()
                .flat_map(|bound| self.resolve_bounds(env, bound))
                .collect(),
            TypeRef::Parenthesized { inner: Ok(inner), .. } => self.resolve_bounds(env, inner),
            TypeRef::Path {
                path,
                generic_args,
                span,
            } => match self.resolve_path(env, path, *generic_args) {
                TypePath::Interface(interface) => vec![interface],
                TypePath::Type(ty) => {
                    if !ty.is_error() {
                        self.error(
                            SemanticErrorKind::NotAnInterface {
                                name: self.display(&ty),
                            },
                            env.file,
                            span.clone(),
                        );
                    }
                    Vec::new()
                }
                TypePath::Error => Vec::new(),
            },
            other => {
                self.error(
                    SemanticErrorKind::NotAnInterface {
                        name: "_".to_string(),
                    },
                    env.file,
                    other.span(),
                );
                Vec::new()
            }
        }
    }

    /// The type named by a path that must name a type (a theory, a `new`).
    pub fn resolve_type_path(
        &mut self,
        env: &TypeEnv,
        path: &Path,
        generic_args: Option<&GenericArgs>,
    ) -> Type {
        match self.resolve_path(env, path, generic_args) {
            TypePath::Type(ty) => ty,
            TypePath::Interface(interface) => {
                self.error(
                    SemanticErrorKind::InterfaceAsType {
                        name: self.table.symbol(interface.symbol).name.to_string(),
                    },
                    env.file,
                    path.span.clone(),
                );
                Type::Error
            }
            TypePath::Error => Type::Error,
        }
    }

    /// The symbol a name refers to in a type position.
    pub fn lookup_type_name(
        &mut self,
        env: &TypeEnv,
        name: &str,
        span: &Range<usize>,
    ) -> Option<SymbolId> {
        if let Some(param) = env
            .generics
            .iter()
            .rev()
            .copied()
            .find(|param| self.table.symbol(*param).name == name)
        {
            return Some(param);
        }
        match self.scopes.lookup(env.file, name) {
            Lookup::Found(symbol) => Some(symbol),
            Lookup::Ambiguous => {
                self.error(
                    SemanticErrorKind::AmbiguousName {
                        name: name.to_string(),
                    },
                    env.file,
                    span.clone(),
                );
                None
            }
            Lookup::NotFound => {
                if let Some(module) = self.scopes.hidden_in(env.file, name) {
                    self.error(
                        SemanticErrorKind::NotExported {
                            name: name.to_string(),
                            module: self.table.symbol(self.table.module(module)).name.to_string(),
                        },
                        env.file,
                        span.clone(),
                    );
                    return None;
                }
                let mut candidates: Vec<&str> = self.scopes.visible_names(env.file);
                candidates.extend(env.generics.iter().map(|param| self.table.symbol(*param).name));
                let suggestion = closest_name(name, candidates.iter().copied());
                self.error(
                    SemanticErrorKind::UnknownType {
                        name: name.to_string(),
                        suggestion,
                    },
                    env.file,
                    span.clone(),
                );
                None
            }
        }
    }

    fn resolve_path(
        &mut self,
        env: &TypeEnv,
        path: &Path,
        generic_args: Option<&GenericArgs>,
    ) -> TypePath {
        let Some((first, rest)) = path.segments.split_first() else {
            return TypePath::Error;
        };

        // `Item` inside the type or interface that declares it
        let is_generic = env
            .generics
            .iter()
            .any(|param| self.table.symbol(*param).name == first.value);
        let own_associated = env
            .owner_type
            .and_then(|owner| self.table.member(owner, first.value))
            .filter(|member| self.table.symbol(*member).kind == SymbolKind::AssociatedType);
        let associated_head = match (&env.this_type, own_associated, is_generic) {
            (Some(this), Some(_), false) => {
                self.system()
                    .find_associated(this, first.value, &env.predicates)
            }
            _ => None,
        };

        // only the last segment takes the generic arguments
        let head_args = if rest.is_empty() { generic_args } else { None };
        let head = match associated_head {
            Some(ty) => TypePath::Type(ty),
            None => {
                let Some(symbol) = self.lookup_type_name(env, first.value, &first.span) else {
                    return TypePath::Error;
                };
                self.named_type(env, symbol, head_args, &first.span)
            }
        };
        let mut current = match head {
            TypePath::Type(ty) => ty,
            other => {
                if !rest.is_empty() && !matches!(other, TypePath::Error) {
                    self.error(
                        SemanticErrorKind::NotAType {
                            name: first.value.to_string(),
                            kind: "interface",
                        },
                        env.file,
                        first.span.clone(),
                    );
                    return TypePath::Error;
                }
                return other;
            }
        };

        for (index, segment) in rest.iter().enumerate() {
            if current.is_error() {
                return TypePath::Error;
            }
            let system = self.system();
            let Some(associated) = system.find_associated(&current, segment.value, &env.predicates)
            else {
                self.error(
                    SemanticErrorKind::UnknownAssociatedType {
                        ty: self.display(&current),
                        name: segment.value.to_string(),
                    },
                    env.file,
                    segment.span.clone(),
                );
                return TypePath::Error;
            };
            current = associated;
            if index + 1 == rest.len()
                && let Some(args) = generic_args
            {
                self.error(
                    SemanticErrorKind::GenericArgumentsNotAllowed {
                        name: segment.value.to_string(),
                    },
                    env.file,
                    args.span.clone(),
                );
            }
        }
        TypePath::Type(current)
    }

    /// `Name<args>` for a symbol found in a type position.
    fn named_type(
        &mut self,
        env: &TypeEnv,
        symbol: SymbolId,
        generic_args: Option<&GenericArgs>,
        span: &Range<usize>,
    ) -> TypePath {
        let declaration = self.table.symbol(symbol);
        match declaration.kind {
            SymbolKind::TypeParameter => {
                if let Some(args) = generic_args {
                    self.error(
                        SemanticErrorKind::GenericArgumentsNotAllowed {
                            name: declaration.name.to_string(),
                        },
                        env.file,
                        args.span.clone(),
                    );
                }
                TypePath::Type(Type::Param(symbol))
            }
            SymbolKind::Type | SymbolKind::Enum => {
                let args = self.generic_arguments(env, symbol, generic_args, span, true);
                TypePath::Type(Type::named_with(symbol, args))
            }
            SymbolKind::Interface => {
                let args = self.generic_arguments(env, symbol, generic_args, span, true);
                TypePath::Interface(InterfaceRef {
                    symbol,
                    args: args.into(),
                })
            }
            SymbolKind::Alias => {
                let args = self.generic_arguments(env, symbol, generic_args, span, true);
                let target = self
                    .signatures
                    .aliases
                    .get(&symbol)
                    .cloned()
                    .unwrap_or(Type::Error);
                let substitution = Substitution::from_pairs(&declaration.generics, &args);
                TypePath::Type(target.substitute(&substitution))
            }
            kind => {
                self.error(
                    SemanticErrorKind::NotAType {
                        name: declaration.name.to_string(),
                        kind: kind.describe(),
                    },
                    env.file,
                    span.clone(),
                );
                TypePath::Error
            }
        }
    }

    /// The generic arguments for `symbol`'s parameters. Missing trailing arguments take
    /// their defaults when `use_defaults`; otherwise the count must match.
    pub fn generic_arguments(
        &mut self,
        env: &TypeEnv,
        symbol: SymbolId,
        generic_args: Option<&GenericArgs>,
        span: &Range<usize>,
        use_defaults: bool,
    ) -> Vec<GenericValue> {
        let params = self.table.symbol(symbol).generics.clone();
        let written: &[GenericArg] = generic_args.map(|args| args.args).unwrap_or(&[]);

        let required = params
            .iter()
            .take_while(|param| {
                self.signatures
                    .generic_params
                    .get(param)
                    .is_none_or(|signature| signature.default.is_none())
            })
            .count();
        let count_ok = if use_defaults {
            written.len() >= required && written.len() <= params.len()
        } else {
            written.len() == params.len()
        };
        // `Pair` with no arguments at all, in a position that infers them, is left to the
        // caller: it gets no arguments and fills them in itself.
        if !count_ok && !(written.is_empty() && !use_defaults) {
            self.error(
                SemanticErrorKind::WrongGenericArgumentCount {
                    name: self.table.symbol(symbol).name.to_string(),
                    expected: params.len(),
                    found: written.len(),
                },
                env.file,
                generic_args
                    .map(|args| args.span.clone())
                    .unwrap_or_else(|| span.clone()),
            );
        }
        if written.is_empty() && !use_defaults {
            return Vec::new();
        }

        let mut out = Vec::with_capacity(params.len());
        for (index, param) in params.iter().enumerate() {
            let is_const = self.table.symbol(*param).kind == SymbolKind::ConstParameter;
            let value = match written.get(index) {
                Some(arg) => self.generic_argument(env, arg, is_const),
                None => match self
                    .signatures
                    .generic_params
                    .get(param)
                    .and_then(|signature| signature.default.clone())
                {
                    Some(default) => default.substitute(&Substitution::from_pairs(&params, &out)),
                    None if is_const => GenericValue::Const(ConstValue::Error),
                    None => GenericValue::Type(Type::Error),
                },
            };
            out.push(value);
        }
        out
    }

    fn generic_argument(&mut self, env: &TypeEnv, arg: &GenericArg, is_const: bool) -> GenericValue {
        match (arg, is_const) {
            (GenericArg::Type(written), false) => GenericValue::Type(self.resolve_type(env, written)),
            (GenericArg::Const(expression), true) => {
                GenericValue::Const(self.const_argument(env, expression))
            }
            // `N` and `KEY` are written like types
            (
                GenericArg::Type(TypeRef::Path {
                    path,
                    generic_args: None,
                    ..
                }),
                true,
            ) if path.segments.len() == 1 => {
                GenericValue::Const(self.const_name(env, path.segments[0].value, &path.span))
            }
            (GenericArg::Type(written), true) => {
                self.error(SemanticErrorKind::ExpectedConstArgument, env.file, written.span());
                GenericValue::Const(ConstValue::Error)
            }
            (GenericArg::Const(expression), false) => {
                self.error(SemanticErrorKind::ExpectedTypeArgument, env.file, expression.span());
                GenericValue::Type(Type::Error)
            }
        }
    }

    fn const_argument(&mut self, env: &TypeEnv, expression: &Expression) -> ConstValue {
        match expression {
            Expression::Literal(Literal::Integer(text)) => match parse_integer(text.value) {
                Some(value) => ConstValue::Int(value),
                None => {
                    self.error(SemanticErrorKind::InvalidIntegerLiteral, env.file, text.span.clone());
                    ConstValue::Error
                }
            },
            Expression::Literal(Literal::Bool(value)) => ConstValue::Bool(value.value),
            Expression::Literal(Literal::String(text)) => {
                ConstValue::String(crate::program::unquote(text.value).into())
            }
            Expression::Unary(unary) if unary.operator.value == UnaryOperator::Negate => {
                match &unary.operand {
                    Ok(Expression::Literal(Literal::Integer(text))) => {
                        match parse_integer(text.value) {
                            Some(value) => ConstValue::Int(-value),
                            None => ConstValue::Error,
                        }
                    }
                    _ => {
                        self.error(SemanticErrorKind::ConstArgumentTooComplex, env.file, unary.span.clone());
                        ConstValue::Error
                    }
                }
            }
            Expression::Block(block) => match block.statements {
                [typed_music_parser::ast::Statement::Expression(Expression::Identifier(name))] => {
                    self.const_name(env, name.value, &name.span)
                }
                [typed_music_parser::ast::Statement::Expression(inner)] => {
                    self.const_argument(env, inner)
                }
                _ => {
                    self.error(SemanticErrorKind::ConstArgumentTooComplex, env.file, block.span.clone());
                    ConstValue::Error
                }
            },
            other => {
                self.error(SemanticErrorKind::ConstArgumentTooComplex, env.file, other.span());
                ConstValue::Error
            }
        }
    }

    fn const_name(&mut self, env: &TypeEnv, name: &str, span: &Range<usize>) -> ConstValue {
        if let Some(param) = env
            .generics
            .iter()
            .copied()
            .find(|param| self.table.symbol(*param).name == name)
        {
            if self.table.symbol(param).kind == SymbolKind::ConstParameter {
                return ConstValue::Param(param);
            }
            self.error(SemanticErrorKind::ExpectedConstArgument, env.file, span.clone());
            return ConstValue::Error;
        }
        match self.scopes.lookup(env.file, name) {
            Lookup::Found(symbol) if self.table.symbol(symbol).kind == SymbolKind::Const => {
                ConstValue::Constant(symbol)
            }
            Lookup::Found(_) => {
                self.error(SemanticErrorKind::ExpectedConstArgument, env.file, span.clone());
                ConstValue::Error
            }
            _ => {
                self.error(
                    SemanticErrorKind::UnknownName {
                        name: name.to_string(),
                        suggestion: None,
                    },
                    env.file,
                    span.clone(),
                );
                ConstValue::Error
            }
        }
    }

    /// `where T: A, T.Output: B`, appended to `env.predicates` one by one, so that a
    /// later predicate may project through an earlier one.
    pub fn resolve_where_clause(&mut self, env: &mut TypeEnv, clause: Option<&WhereClause>) {
        let Some(clause) = clause else { return };
        for predicate in clause.predicates {
            let target = self.resolve_type(env, &predicate.target);
            let Ok(bound) = &predicate.bound else { continue };
            for bound in self.resolve_bounds(env, bound) {
                env.predicates.push(Predicate {
                    target: target.clone(),
                    bound,
                });
            }
        }
    }
}

pub fn parse_integer(text: &str) -> Option<i64> {
    let digits: String = text.chars().filter(|c| *c != '_').collect();
    digits.parse().ok()
}

/// The candidate closest to `name` by edit distance, if any is close enough to be a typo.
pub fn closest_name<'n>(name: &str, candidates: impl Iterator<Item = &'n str>) -> Option<String> {
    let limit = (name.chars().count() / 3).max(1);
    candidates
        .filter(|candidate| *candidate != name)
        .map(|candidate| (edit_distance(name, candidate), candidate))
        .filter(|(distance, _)| *distance <= limit)
        .min()
        .map(|(_, candidate)| candidate.to_string())
}

fn edit_distance(left: &str, right: &str) -> usize {
    let left: Vec<char> = left.chars().collect();
    let right: Vec<char> = right.chars().collect();
    let mut previous: Vec<usize> = (0..=right.len()).collect();
    for (i, l) in left.iter().enumerate() {
        let mut current = vec![i + 1];
        for (j, r) in right.iter().enumerate() {
            let cost = if l.eq_ignore_ascii_case(r) { 0 } else { 1 };
            current.push((previous[j] + cost).min(previous[j + 1] + 1).min(current[j] + 1));
        }
        previous = current;
    }
    previous[right.len()]
}

// ============================================================================
// the phase
// ============================================================================

pub(crate) struct Resolve<'r, 'ast> {
    pub table: &'r SymbolTable<'ast>,
    pub scopes: &'r Scopes<'ast>,
    pub lang: &'r LangItems,
    pub signatures: Signatures,
    pub errors: Vec<SemanticError>,
}

impl<'r, 'ast> Resolve<'r, 'ast> {
    fn resolver(&mut self) -> TypeResolver<'_, 'ast> {
        TypeResolver {
            table: self.table,
            scopes: self.scopes,
            lang: self.lang,
            signatures: &self.signatures,
            errors: &mut self.errors,
        }
    }

    pub fn run(mut self) -> (Signatures, Vec<SemanticError>) {
        self.resolve_aliases();
        let ids: Vec<SymbolId> = self.table.ids().collect();
        for id in &ids {
            if !self.table.symbol(*id).generics.is_empty() {
                self.resolve_generic_params(*id);
            }
        }
        for id in &ids {
            if matches!(
                self.table.symbol(*id).kind,
                SymbolKind::Type | SymbolKind::Interface | SymbolKind::Enum
            ) {
                self.resolve_type_signature(*id);
            }
        }
        for id in &ids {
            if self.table.symbol(*id).kind == SymbolKind::AssociatedType {
                self.resolve_associated(*id);
            }
        }
        for id in &ids {
            match self.table.symbol(*id).kind {
                SymbolKind::Field => self.resolve_field(*id),
                SymbolKind::Variant => self.resolve_variant(*id),
                SymbolKind::Function => self.resolve_function(*id),
                SymbolKind::Const => self.resolve_const(*id),
                _ => {}
            }
        }
        self.check_private_in_public();
        (self.signatures, self.errors)
    }

    // ---- visibility --------------------------------------------------------------

    /// An exported declaration may only name, in its signature, declarations that the
    /// modules importing it can name too: otherwise they would hold a value of a type
    /// they cannot write.
    fn check_private_in_public(&mut self) {
        let exported: Vec<SymbolId> = self
            .table
            .ids()
            .filter(|id| self.table.symbol(*id).is_exported)
            .collect();
        for item in exported {
            let mut used: Vec<SymbolId> = Vec::new();
            self.signature_symbols(item, &mut used);
            let symbol = self.table.symbol(item);
            for member in &symbol.members {
                self.signature_symbols(*member, &mut used);
            }
            let mut reported: HashSet<SymbolId> = HashSet::new();
            for named in used {
                let target = self.table.symbol(named);
                let is_top_level = target
                    .parent
                    .is_some_and(|parent| self.table.symbol(parent).kind == SymbolKind::Module);
                if is_top_level
                    && target.file == symbol.file
                    && !target.is_exported
                    && named != item
                    && reported.insert(named)
                {
                    self.errors.push(
                        SemanticError::new(
                            SemanticErrorKind::PrivateInPublic {
                                name: target.name.to_string(),
                                item: symbol.name.to_string(),
                            },
                            symbol.file,
                            symbol.span.clone(),
                        )
                        .with_label(target.file, target.span.clone(), "ui.declared_here"),
                    );
                }
            }
        }
    }

    /// The declarations the signature of `id` names.
    fn signature_symbols(&self, id: SymbolId, used: &mut Vec<SymbolId>) {
        let signatures = &self.signatures;
        let mut types: Vec<&Type> = Vec::new();
        let mut interfaces: Vec<&InterfaceRef> = Vec::new();
        if let Some(function) = signatures.functions.get(&id) {
            types.extend(function.params.iter().map(|param| &param.ty));
            types.push(&function.ret);
            for predicate in &function.predicates {
                types.push(&predicate.target);
                interfaces.push(&predicate.bound);
            }
        }
        if let Some(signature) = signatures.types.get(&id) {
            interfaces.extend(signature.bounds.iter());
            for predicate in &signature.predicates {
                types.push(&predicate.target);
                interfaces.push(&predicate.bound);
            }
        }
        if let Some(ty) = signatures.fields.get(&id) {
            types.push(ty);
        }
        if let Some(payload) = signatures.variants.get(&id) {
            types.extend(payload.iter());
        }
        if let Some(ty) = signatures.aliases.get(&id) {
            types.push(ty);
        }
        if let Some(associated) = signatures.associated.get(&id) {
            interfaces.extend(associated.bounds.iter());
            types.extend(associated.value.iter());
        }
        if let Some(Some(ty)) = signatures.consts.get(&id) {
            types.push(ty);
        }
        for interface in interfaces {
            used.push(interface.symbol);
            for arg in interface.args.iter() {
                if let GenericValue::Type(ty) = arg {
                    type_symbols(ty, used);
                }
            }
        }
        for ty in types {
            type_symbols(ty, used);
        }
    }

    pub fn env_for(&self, symbol: SymbolId) -> TypeEnv {
        env_for(self.table, &self.signatures, self.lang, symbol)
    }

    // ---- aliases ---------------------------------------------------------------

    fn resolve_aliases(&mut self) {
        let aliases: Vec<SymbolId> = self
            .table
            .ids()
            .filter(|id| self.table.symbol(*id).kind == SymbolKind::Alias)
            .collect();
        let mut state: HashMap<SymbolId, bool> = HashMap::new(); // false: in progress
        for alias in aliases {
            self.resolve_alias(alias, &mut state);
        }
    }

    fn resolve_alias(&mut self, alias: SymbolId, state: &mut HashMap<SymbolId, bool>) {
        match state.get(&alias) {
            Some(true) => return,
            Some(false) => {
                let symbol = self.table.symbol(alias);
                self.errors.push(SemanticError::new(
                    SemanticErrorKind::AliasCycle {
                        name: symbol.name.to_string(),
                    },
                    symbol.file,
                    symbol.span.clone(),
                ));
                self.signatures.aliases.insert(alias, Type::Error);
                state.insert(alias, true);
                return;
            }
            None => {}
        }
        state.insert(alias, false);

        let SyntaxRef::Type(declaration) = self.table.symbol(alias).syntax else {
            return;
        };
        let TypeDefinition::Alias(Ok(target)) = &declaration.definition else {
            self.signatures.aliases.insert(alias, Type::Error);
            state.insert(alias, true);
            return;
        };

        // resolve the aliases this one mentions first
        let file = self.table.symbol(alias).file;
        let mut mentioned = Vec::new();
        collect_path_heads(target, &mut mentioned);
        for name in mentioned {
            if let Lookup::Found(symbol) = self.scopes.lookup(file, name)
                && self.table.symbol(symbol).kind == SymbolKind::Alias
            {
                self.resolve_alias(symbol, state);
            }
        }

        if state.get(&alias) == Some(&true) {
            return; // a cycle through this alias was reported while resolving the others
        }
        let env = TypeEnv {
            file,
            generics: self.table.symbol(alias).generics.clone(),
            this_type: None,
            predicates: Vec::new(),
            owner_type: None,
        };
        let ty = self.resolver().resolve_type(&env, target);
        self.signatures.aliases.insert(alias, ty);
        state.insert(alias, true);
    }

    // ---- generic parameters ----------------------------------------------------

    fn resolve_generic_params(&mut self, owner: SymbolId) {
        let env = self.env_for(owner);
        for param in self.table.symbol(owner).generics.clone() {
            let SyntaxRef::GenericParam(syntax) = self.table.symbol(param).syntax else {
                continue;
            };
            let signature = match syntax {
                GenericParam::Type { bound, default, .. } => GenericParamSignature {
                    bounds: match bound {
                        Some(Ok(bound)) => self.resolver().resolve_bounds(&env, bound),
                        _ => Vec::new(),
                    },
                    default: match default {
                        Some(Ok(default)) => {
                            Some(GenericValue::Type(self.resolver().resolve_type(&env, default)))
                        }
                        _ => None,
                    },
                    const_type: None,
                },
                GenericParam::Const {
                    param_type,
                    default,
                    ..
                } => GenericParamSignature {
                    bounds: Vec::new(),
                    default: match default {
                        Some(Ok(default)) => Some(GenericValue::Const(
                            self.resolver().const_argument(&env, default),
                        )),
                        _ => None,
                    },
                    const_type: Some(match param_type {
                        Ok(param_type) => self.resolver().resolve_type(&env, param_type),
                        Err(()) => Type::Error,
                    }),
                },
            };
            self.signatures.generic_params.insert(param, signature);
        }
    }

    /// `T: Bound` for each generic parameter of `owner`.
    fn param_predicates(&self, owner: SymbolId) -> Vec<Predicate> {
        self.table
            .symbol(owner)
            .generics
            .iter()
            .flat_map(|param| {
                self.signatures
                    .generic_params
                    .get(param)
                    .map(|signature| signature.bounds.clone())
                    .unwrap_or_default()
                    .into_iter()
                    .map(|bound| Predicate {
                        target: Type::Param(*param),
                        bound,
                    })
            })
            .collect()
    }

    // ---- types, interfaces, enums ----------------------------------------------

    fn resolve_type_signature(&mut self, id: SymbolId) {
        let env = self.env_for(id);

        let (bounds, where_clause) = match self.table.symbol(id).syntax {
            SyntaxRef::Type(declaration) => match &declaration.definition {
                TypeDefinition::Nominal {
                    bounds,
                    where_clause,
                    ..
                } => (bounds.as_ref(), *where_clause),
                TypeDefinition::Alias(_) => (None, None),
            },
            SyntaxRef::Interface(declaration) => {
                (declaration.bounds.as_ref(), declaration.where_clause)
            }
            SyntaxRef::Enum(declaration) => (None, declaration.where_clause),
            _ => (None, None),
        };

        let mut where_env = env.clone();
        self.resolver().resolve_where_clause(&mut where_env, where_clause);
        let bounds = match bounds {
            Some(Ok(bounds)) => self.resolver().resolve_bounds(&where_env, bounds),
            _ => Vec::new(),
        };

        let mut predicates = self.param_predicates(id);
        predicates.extend(where_env.predicates[env.predicates.len()..].iter().cloned());
        self.signatures
            .types
            .insert(id, TypeSignature { bounds, predicates });
    }

    fn resolve_associated(&mut self, id: SymbolId) {
        let SyntaxRef::AssociatedType(syntax) = self.table.symbol(id).syntax else {
            return;
        };
        let env = self.env_for(id);
        let owner = self.table.symbol(id).parent.expect("an associated type has an owner");
        let in_interface = self.table.symbol(owner).kind == SymbolKind::Interface;

        let bounds = match &syntax.bound {
            Some(Ok(bound)) => self.resolver().resolve_bounds(&env, bound),
            _ => Vec::new(),
        };
        let value = match &syntax.default {
            Some(Ok(value)) => Some(self.resolver().resolve_type(&env, value)),
            Some(Err(())) => Some(Type::Error),
            None => None,
        };
        if !in_interface && value.is_none() {
            let symbol = self.table.symbol(id);
            self.errors.push(SemanticError::new(
                SemanticErrorKind::MissingAssociatedTypeValue {
                    name: symbol.name.to_string(),
                },
                symbol.file,
                syntax.span.clone(),
            ));
        }
        self.signatures
            .associated
            .insert(id, AssociatedSignature { bounds, value });
    }

    // ---- members ---------------------------------------------------------------

    fn resolve_field(&mut self, id: SymbolId) {
        let SyntaxRef::Field(field) = self.table.symbol(id).syntax else {
            return;
        };
        let env = self.env_for(id);
        let ty = match &field.field_type {
            Ok(written) => self.resolver().resolve_type(&env, written),
            Err(()) => Type::Error,
        };
        self.signatures.fields.insert(id, ty);
        if field.default_value.is_some() {
            self.signatures.field_defaults.insert(id);
        }
    }

    fn resolve_variant(&mut self, id: SymbolId) {
        let SyntaxRef::Variant(variant) = self.table.symbol(id).syntax else {
            return;
        };
        let env = self.env_for(id);
        let payload = variant
            .fields
            .unwrap_or(&[])
            .iter()
            .map(|written| self.resolver().resolve_type(&env, written))
            .collect();
        self.signatures.variants.insert(id, payload);
    }

    fn resolve_function(&mut self, id: SymbolId) {
        let SyntaxRef::Function(function) = self.table.symbol(id).syntax else {
            return;
        };
        let signature = self.function_signature(id, function);
        self.signatures.functions.insert(id, signature);
    }

    fn function_signature(
        &mut self,
        id: SymbolId,
        function: &FunctionDeclaration,
    ) -> FunctionSignature {
        let file = self.table.symbol(id).file;
        let owner = self.table.symbol(id).parent;
        let owner_kind = owner.map(|owner| self.table.symbol(owner).kind);
        let in_type = matches!(
            owner_kind,
            Some(SymbolKind::Type | SymbolKind::Interface | SymbolKind::Enum)
        );

        // not in `signatures.functions` yet, so `env_for` adds the parameter bounds itself
        let mut env = self.env_for(id);
        let before = env.predicates.len();
        self.resolver().resolve_where_clause(&mut env, function.where_clause);
        let mut predicates = self.param_predicates(id);
        predicates.extend(env.predicates[before..].iter().cloned());

        let mut receiver = None;
        let mut params = Vec::new();
        if let Ok(list) = &function.params {
            if let Some(written) = &list.receiver {
                if !in_type {
                    self.errors.push(SemanticError::new(
                        SemanticErrorKind::ReceiverOutsideType,
                        file,
                        written.span.clone(),
                    ));
                } else if let Some(static_keyword) = &function.modifiers.static_keyword {
                    self.errors.push(SemanticError::new(
                        SemanticErrorKind::StaticWithReceiver,
                        file,
                        static_keyword.clone(),
                    ));
                } else {
                    receiver = Some(written.mutability.value);
                }
            }

            let mut seen: HashMap<&str, Range<usize>> = HashMap::new();
            for param in list.params {
                if let Some(first) = seen.get(param.name.value) {
                    self.errors.push(
                        SemanticError::new(
                            SemanticErrorKind::DuplicateParameter {
                                name: param.name.value.to_string(),
                            },
                            file,
                            param.name.span.clone(),
                        )
                        .with_label(file, first.clone(), "ui.first_declared_here"),
                    );
                }
                seen.insert(param.name.value, param.name.span.clone());

                let ty = match &param.param_type {
                    Some(Ok(written)) => self.resolver().resolve_type(&env, written),
                    Some(Err(())) => Type::Error,
                    None => {
                        self.errors.push(SemanticError::new(
                            SemanticErrorKind::MissingParameterType {
                                name: param.name.value.to_string(),
                            },
                            file,
                            param.span.clone(),
                        ));
                        Type::Error
                    }
                };
                params.push(ParameterSignature {
                    name: param.name.value.to_string(),
                    ty,
                    has_default: param.default_value.is_some(),
                });
            }
        }

        let ret = match &function.return_type {
            Some(Ok(written)) => self.resolver().resolve_type(&env, written),
            Some(Err(())) => Type::Error,
            None => self.lang.unit(),
        };

        let is_const = function.modifiers.const_keyword.is_some();
        FunctionSignature {
            generics: self.table.symbol(id).generics.clone(),
            receiver,
            params,
            ret,
            is_const,
            predicates,
            has_body: function.body.is_some(),
        }
    }

    fn resolve_const(&mut self, id: SymbolId) {
        let SyntaxRef::Const(binding) = self.table.symbol(id).syntax else {
            return;
        };
        let env = self.env_for(id);
        let ty = match (&binding.music_kind, &binding.annotation) {
            (Some(kind), _) => Some(match kind.value {
                MusicKind::Chords => Type::named(self.lang.chords),
                MusicKind::Phrase => Type::named(self.lang.phrase),
            }),
            (None, Some(BindingAnnotation::Type(Ok(written)))) => {
                Some(self.resolver().resolve_type(&env, written))
            }
            (None, Some(BindingAnnotation::Type(Err(())))) => Some(Type::Error),
            _ => None,
        };
        self.signatures.consts.insert(id, ty);
    }
}

/// The environment a declaration's signature (or body) is written in: its own generic
/// parameters and those of the type or interface around it, what `This` means, and the
/// predicates those declarations bring.
pub(crate) fn env_for(
    table: &SymbolTable,
    signatures: &Signatures,
    lang: &LangItems,
    symbol: SymbolId,
) -> TypeEnv {
    let system = TypeSystem {
        table,
        signatures,
        lang,
    };
    let mut env = TypeEnv::module(table.symbol(symbol).file);

    // the chain of declarations whose generics are in scope, outermost last
    let mut chain = vec![symbol];
    let mut current = symbol;
    while let Some(parent) = table.symbol(current).parent {
        let parent_kind = table.symbol(parent).kind;
        let current_kind = table.symbol(current).kind;
        // a function in a block sees none of the generics around it
        let local = current_kind == SymbolKind::Function
            && matches!(
                parent_kind,
                SymbolKind::Function | SymbolKind::Const | SymbolKind::Field
            );
        if local || parent_kind == SymbolKind::Module {
            break;
        }
        chain.push(parent);
        current = parent;
    }

    for owner in chain.iter().rev() {
        let declaration = table.symbol(*owner);
        env.generics.extend(declaration.generics.iter().copied());
        match declaration.kind {
            SymbolKind::Type | SymbolKind::Enum => {
                env.this_type = Some(system.self_type(*owner));
                env.owner_type = Some(*owner);
            }
            SymbolKind::Interface => {
                env.this_type = Some(Type::This);
                env.owner_type = Some(*owner);
                env.predicates.push(Predicate {
                    target: Type::This,
                    bound: InterfaceRef {
                        symbol: *owner,
                        args: system.generic_values(*owner).into(),
                    },
                });
            }
            _ => {}
        }
        if let Some(signature) = signatures.types.get(owner) {
            env.predicates.extend(signature.predicates.iter().cloned());
        }
        if let Some(signature) = signatures.functions.get(owner) {
            env.predicates.extend(signature.predicates.iter().cloned());
        }
        if !signatures.types.contains_key(owner) && !signatures.functions.contains_key(owner) {
            // not resolved yet: at least the parameter bounds
            for param in &declaration.generics {
                if let Some(param_signature) = signatures.generic_params.get(param) {
                    for bound in &param_signature.bounds {
                        env.predicates.push(Predicate {
                            target: Type::Param(*param),
                            bound: bound.clone(),
                        });
                    }
                }
            }
        }
    }
    env
}

/// The first segment of every path in a written type: what an alias depends on.
fn collect_path_heads<'ast>(written: &TypeRef<'ast, '_>, out: &mut Vec<&'ast str>) {
    match written {
        TypeRef::Path {
            path, generic_args, ..
        } => {
            if let Some(first) = path.segments.first() {
                out.push(first.value);
            }
            for arg in generic_args.iter().flat_map(|args| args.args.iter()) {
                if let GenericArg::Type(arg) = arg {
                    collect_path_heads(arg, out);
                }
            }
        }
        TypeRef::This(_) => {}
        TypeRef::Array { element, .. } => {
            if let Ok(element) = element {
                collect_path_heads(element, out);
            }
        }
        TypeRef::Parenthesized { inner, .. } => {
            if let Ok(inner) = inner {
                collect_path_heads(inner, out);
            }
        }
        TypeRef::Optional { inner, .. } => collect_path_heads(inner, out),
        TypeRef::Function {
            params,
            return_type,
            ..
        } => {
            for param in params.iter() {
                collect_path_heads(param, out);
            }
            if let Ok(ret) = return_type {
                collect_path_heads(ret, out);
            }
        }
        TypeRef::Bounds { bounds, .. } => {
            for bound in bounds.iter() {
                collect_path_heads(bound, out);
            }
        }
    }
}

/// The interface members a symbol table entry is about, for conformance checks.
pub(crate) fn interface_functions(table: &SymbolTable, interface: SymbolId) -> Vec<SymbolId> {
    table
        .symbol(interface)
        .members
        .iter()
        .copied()
        .filter(|member| table.symbol(*member).kind == SymbolKind::Function)
        .collect()
}
