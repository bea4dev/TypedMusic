//! Expressions.
//!
//! [`Checker::check_operand`] is the workhorse: it says what an expression *is*, which
//! is more than a value -- `Mode` is a type, `Mode.Major` a variant, `map` a function
//! whose generic arguments are not chosen yet. [`Checker::check_expression`] wants a
//! value, and turns the rest into one or reports it.

use std::ops::Range;

use typed_music_parser::ast::{
    ArrayExpression, MapExpression, BinaryExpression, BinaryOperator, ElseBranch, Expression, IfExpression,
    IndexExpression, LambdaExpression, MemberExpression, NewExpression, RangeExpression,
    UnaryExpression, UnaryOperator,
};

use super::{Checker, Expect, Resolution, ScopeEntry};
use crate::error::SemanticErrorKind;
use crate::semantics::lookup::Member;
use crate::semantics::resolve::closest_name;
use crate::semantics::scope::Lookup;
use crate::symbol::{SymbolId, SymbolKind};
use crate::types::{GenericValue, Substitution, Type};

/// What an expression is.
#[derive(Debug, Clone)]
pub(super) enum Operand {
    Value(Type),
    /// A type in expression position: `Mode`, `Instrument`, `This`, `T`.
    Type {
        ty: Type,
        /// Written without generic arguments: the uses infer them.
        inferred_args: bool,
    },
    /// A function not yet called.
    Function {
        symbol: SymbolId,
        /// The generic parameters of the type the function is in, and `This`.
        substitution: Substitution,
        /// `value.method`: the receiver's type.
        receiver: Option<Type>,
        /// Reached through a type: `Type.function`.
        through_type: bool,
        /// `f::<T>`
        explicit: Option<Vec<GenericValue>>,
    },
    /// `Mode.Major` / `Option.Some`
    Variant { symbol: SymbolId, enum_type: Type },
    /// Already reported.
    Error,
}

impl<'c, 'a, 'ast> Checker<'c, 'a, 'ast> {
    /// An expression that must be a value.
    pub(super) fn check_expression(
        &mut self,
        expression: &'ast Expression<'ast, 'ast>,
        expect: Expect,
    ) -> Type {
        let span = expression.span();
        let ty = match expression {
            // these take the expectation in, and convert to it themselves
            Expression::Block(block) => {
                let ty = self.check_block(block, expect);
                self.record_type(&span, &ty);
                return ty;
            }
            Expression::If(expression) => return self.check_if(expression, expect),
            Expression::Match(expression) => return self.check_match(expression, expect),
            Expression::Parenthesized(inner) => match &inner.inner {
                Ok(inner) => {
                    let ty = self.check_expression(inner, expect);
                    self.record_type(&span, &ty);
                    return ty;
                }
                Err(()) => Type::Error,
            },
            // these use the expectation to decide their type
            Expression::Literal(literal) => self.check_literal(literal, &expect),
            Expression::Array(array) => self.check_array(array, &expect),
            Expression::Map(map) => self.check_map(map, &expect),
            Expression::Lambda(lambda) => self.check_lambda(lambda, &expect),
            Expression::Call(call) => self.check_call(call, &expect),
            Expression::Chords(literal) => self.check_chords(literal),
            Expression::Phrase(literal) => self.check_phrase(literal),
            Expression::New(new) => self.check_new(new),
            Expression::Range(range) => self.check_range(range),
            Expression::Binary(binary) => self.check_binary(binary),
            Expression::Unary(unary) => self.check_unary(unary),
            Expression::Index(index) => self.check_index(index),
            Expression::Identifier(_)
            | Expression::This(_)
            | Expression::ThisType(_)
            | Expression::Member(_)
            | Expression::GenericArguments(_) => {
                let operand = self.check_operand(expression);
                self.operand_value(operand, &span)
            }
        };
        self.record_type(&span, &ty);
        match &expect {
            Expect::Type(expected) => self.coerce(&ty, expected, &span),
            _ => ty,
        }
    }

    /// The value of an operand: a function becomes a function value, a unit variant its
    /// enum value, a type an error.
    pub(super) fn operand_value(&mut self, operand: Operand, span: &Range<usize>) -> Type {
        match operand {
            Operand::Value(ty) => ty,
            Operand::Error => Type::Error,
            Operand::Type { ty, .. } => {
                self.error(
                    SemanticErrorKind::NotAValue {
                        name: self.display(&ty),
                        kind: "type",
                    },
                    span.clone(),
                );
                Type::Error
            }
            Operand::Function {
                symbol,
                substitution,
                receiver,
                through_type,
                explicit,
            } => {
                let Some(signature) = self.cx.signatures.functions.get(&symbol).cloned() else {
                    return Type::Error;
                };
                self.check_const_call(symbol, span);
                if receiver.is_some() && signature.is_static() {
                    self.error(
                        SemanticErrorKind::StaticCalledOnValue {
                            name: self.cx.table.symbol(symbol).name.to_string(),
                        },
                        span.clone(),
                    );
                }
                let _ = through_type;
                let substitution = self.instantiate(&signature.generics, substitution, explicit, span);
                self.require_bounds(&signature.predicates, &substitution, span);
                let params = signature
                    .params
                    .iter()
                    .map(|param| self.settle(&param.ty.substitute(&substitution)))
                    .collect();
                let ret = self.settle(&signature.ret.substitute(&substitution));
                // a method taken without its receiver: `Type.method` takes it first
                if receiver.is_none() && !signature.is_static() {
                    let this = substitution.this.clone().unwrap_or(Type::Error);
                    let mut all = vec![this];
                    all.extend::<Vec<Type>>(params);
                    return Type::function(all, ret);
                }
                Type::function(params, ret)
            }
            Operand::Variant { symbol, enum_type } => {
                let payload = self
                    .cx
                    .signatures
                    .variants
                    .get(&symbol)
                    .cloned()
                    .unwrap_or_default();
                if payload.is_empty() {
                    enum_type
                } else {
                    let substitution = self.cx.system().substitution_for(&enum_type);
                    Type::function(
                        payload
                            .iter()
                            .map(|ty| ty.substitute(&substitution))
                            .collect(),
                        enum_type,
                    )
                }
            }
        }
    }

    /// Adds the function's own generic parameters to `substitution`: the written
    /// arguments, or fresh variables.
    pub(super) fn instantiate(
        &mut self,
        generics: &[SymbolId],
        mut substitution: Substitution,
        explicit: Option<Vec<GenericValue>>,
        span: &Range<usize>,
    ) -> Substitution {
        match explicit {
            Some(values) => {
                if values.len() != generics.len() {
                    self.error(
                        SemanticErrorKind::WrongGenericArgumentCount {
                            name: "function".to_string(),
                            expected: generics.len(),
                            found: values.len(),
                        },
                        span.clone(),
                    );
                }
                let fresh = self.fresh_generics(generics);
                for (index, param) in generics.iter().enumerate() {
                    let value = values
                        .get(index)
                        .cloned()
                        .unwrap_or_else(|| fresh.params[param].clone());
                    substitution.params.insert(*param, value);
                }
            }
            None => {
                let fresh = self.fresh_generics(generics);
                substitution.params.extend(fresh.params);
            }
        }
        substitution
    }

    /// Reports a non-`const` function used at compile time.
    pub(super) fn check_const_call(&mut self, symbol: SymbolId, span: &Range<usize>) {
        if !self.is_const_context() {
            return;
        }
        let is_const = self
            .cx
            .signatures
            .functions
            .get(&symbol)
            .is_some_and(|signature| signature.is_const);
        if !is_const {
            self.error(
                SemanticErrorKind::NonConstCall {
                    name: self.cx.table.qualified_name(symbol),
                },
                span.clone(),
            );
        }
    }

    /// What an expression is, without requiring a value.
    pub(super) fn check_operand(&mut self, expression: &'ast Expression<'ast, 'ast>) -> Operand {
        let span = expression.span();
        let operand = match expression {
            Expression::Identifier(name) => self.check_identifier(name.value, &name.span),
            Expression::This(span) => match (self.receiver, &self.env.this_type) {
                (Some(_), Some(this)) => {
                    let this = this.clone();
                    Operand::Value(this)
                }
                _ => {
                    self.error(SemanticErrorKind::ThisOutsideMethod, span.clone());
                    Operand::Error
                }
            },
            Expression::ThisType(span) => match &self.env.this_type {
                Some(this) => Operand::Type {
                    ty: this.clone(),
                    inferred_args: false,
                },
                None => {
                    self.error(SemanticErrorKind::ThisTypeOutsideType, span.clone());
                    Operand::Error
                }
            },
            Expression::Parenthesized(inner) => match &inner.inner {
                Ok(inner) => self.check_operand(inner),
                Err(()) => Operand::Error,
            },
            Expression::Member(member) => self.check_member(member),
            Expression::GenericArguments(expression) => {
                let target = self.check_operand(&expression.target);
                let Ok(args) = expression.generic_args else {
                    return Operand::Error;
                };
                match target {
                    Operand::Function {
                        symbol,
                        substitution,
                        receiver,
                        through_type,
                        explicit: None,
                    } => {
                        let mut errors = Vec::new();
                        let values = self.type_resolver(&mut errors).generic_arguments(
                            &self.env.clone(),
                            symbol,
                            Some(args),
                            &args.span,
                            false,
                        );
                        self.cx.errors.borrow_mut().extend(errors);
                        Operand::Function {
                            symbol,
                            substitution,
                            receiver,
                            through_type,
                            explicit: Some(values),
                        }
                    }
                    Operand::Type {
                        ty: Type::Named { symbol, .. },
                        inferred_args: true,
                    } => {
                        let mut errors = Vec::new();
                        let values = self.type_resolver(&mut errors).generic_arguments(
                            &self.env.clone(),
                            symbol,
                            Some(args),
                            &args.span,
                            true,
                        );
                        self.cx.errors.borrow_mut().extend(errors);
                        Operand::Type {
                            ty: Type::named_with(symbol, values),
                            inferred_args: false,
                        }
                    }
                    Operand::Error => Operand::Error,
                    _ => {
                        self.error(
                            SemanticErrorKind::GenericArgumentsNotAllowed {
                                name: "_".to_string(),
                            },
                            args.span.clone(),
                        );
                        Operand::Error
                    }
                }
            }
            other => return Operand::Value(self.check_expression(other, Expect::None)),
        };
        if let Operand::Value(ty) = &operand
            && matches!(expression, Expression::Identifier(_) | Expression::This(_) | Expression::Member(_))
        {
            let ty = ty.clone();
            self.record_type(&span, &ty);
        }
        operand
    }

    pub(super) fn check_identifier(&mut self, name: &str, span: &Range<usize>) -> Operand {
        if let Some(entry) = self.lookup_local(name).cloned() {
            return match entry {
                ScopeEntry::Local(local) => {
                    self.record_resolution(span, Resolution::Local(local.id));
                    Operand::Value(local.ty)
                }
                ScopeEntry::Function(symbol) => {
                    self.record_resolution(span, Resolution::Symbol(symbol));
                    self.depend(symbol);
                    Operand::Function {
                        symbol,
                        substitution: Substitution::default(),
                        receiver: None,
                        through_type: false,
                        explicit: None,
                    }
                }
            };
        }

        if let Some(param) = self
            .env
            .generics
            .iter()
            .rev()
            .copied()
            .find(|param| self.cx.table.symbol(*param).name == name)
        {
            self.record_resolution(span, Resolution::Symbol(param));
            return match self.cx.table.symbol(param).kind {
                SymbolKind::ConstParameter => Operand::Value(
                    self.cx
                        .signatures
                        .generic_params
                        .get(&param)
                        .and_then(|signature| signature.const_type.clone())
                        .unwrap_or(Type::Error),
                ),
                _ => Operand::Type {
                    ty: Type::Param(param),
                    inferred_args: false,
                },
            };
        }

        let symbol = match self.cx.scopes.lookup(self.file, name) {
            Lookup::Found(symbol) => symbol,
            Lookup::Ambiguous => {
                self.error(
                    SemanticErrorKind::AmbiguousName {
                        name: name.to_string(),
                    },
                    span.clone(),
                );
                return Operand::Error;
            }
            Lookup::NotFound => {
                if let Some(module) = self.cx.scopes.hidden_in(self.file, name) {
                    let module = self.cx.table.symbol(self.cx.table.module(module)).name.to_string();
                    self.error(
                        SemanticErrorKind::NotExported {
                            name: name.to_string(),
                            module,
                        },
                        span.clone(),
                    );
                    return Operand::Error;
                }
                let mut candidates = self.local_names();
                candidates.extend(
                    self.cx
                        .scopes
                        .visible_names(self.file)
                        .into_iter()
                        .map(str::to_string),
                );
                let suggestion = closest_name(name, candidates.iter().map(String::as_str));
                self.error(
                    SemanticErrorKind::UnknownName {
                        name: name.to_string(),
                        suggestion,
                    },
                    span.clone(),
                );
                return Operand::Error;
            }
        };
        self.record_resolution(span, Resolution::Symbol(symbol));
        self.symbol_operand(symbol, span)
    }

    /// A module-level symbol used in an expression.
    fn symbol_operand(&mut self, symbol: SymbolId, span: &Range<usize>) -> Operand {
        let declaration = self.cx.table.symbol(symbol);
        match declaration.kind {
            SymbolKind::Const => {
                self.depend(symbol);
                let ty = self.cx.const_type(symbol, Some((self.file, span.clone())));
                Operand::Value(ty)
            }
            SymbolKind::Function => {
                self.depend(symbol);
                Operand::Function {
                    symbol,
                    substitution: Substitution::default(),
                    receiver: None,
                    through_type: false,
                    explicit: None,
                }
            }
            SymbolKind::Type | SymbolKind::Enum => {
                let inferred_args = !declaration.generics.is_empty();
                Operand::Type {
                    ty: Type::named(symbol),
                    inferred_args,
                }
            }
            SymbolKind::Alias => {
                let target = self
                    .cx
                    .signatures
                    .aliases
                    .get(&symbol)
                    .cloned()
                    .unwrap_or(Type::Error);
                let generics = declaration.generics.clone();
                let fresh = self.fresh_generics(&generics);
                Operand::Type {
                    ty: target.substitute(&fresh),
                    inferred_args: false,
                }
            }
            kind => {
                self.error(
                    SemanticErrorKind::NotAValue {
                        name: declaration.name.to_string(),
                        kind: kind.describe(),
                    },
                    span.clone(),
                );
                Operand::Error
            }
        }
    }

    /// A type operand with its generic arguments filled in: written ones, or fresh
    /// variables for the uses to decide.
    pub(super) fn complete_type_operand(&mut self, ty: Type, inferred_args: bool) -> Type {
        match (&ty, inferred_args) {
            (Type::Named { symbol, args }, true) if args.is_empty() => {
                let generics = self.cx.table.symbol(*symbol).generics.clone();
                let fresh = self.fresh_generics(&generics);
                let args = generics.iter().map(|param| fresh.params[param].clone()).collect();
                Type::named_with(*symbol, args)
            }
            _ => ty,
        }
    }

    fn check_member(&mut self, member: &'ast MemberExpression<'ast, 'ast>) -> Operand {
        let Ok(name) = &member.member else {
            self.check_operand(&member.target);
            return Operand::Error;
        };
        let target = self.check_operand(&member.target);
        match target {
            Operand::Error => Operand::Error,
            Operand::Type { ty, inferred_args } => {
                let ty = self.complete_type_operand(ty, inferred_args);
                self.static_member(ty, name.value, &name.span)
            }
            other => {
                let target_span = member.target.span();
                let ty = self.operand_value(other, &target_span);
                self.value_member(ty, name.value, &name.span)
            }
        }
    }

    /// `value.name`
    pub(super) fn value_member(&mut self, ty: Type, name: &str, span: &Range<usize>) -> Operand {
        let ty = self.infer.default_integral(&ty, self.cx.lang);
        let ty = self.settle(&ty);
        match &ty {
            Type::Error | Type::Never => return Operand::Error,
            Type::Var(_) => {
                self.error(
                    SemanticErrorKind::CannotInferType {
                        name: name.to_string(),
                    },
                    span.clone(),
                );
                return Operand::Error;
            }
            _ => {}
        }
        let system = self.cx.system();
        match system.find_member(&ty, name, &self.env.predicates) {
            Some(Member::Field { symbol, ty: field }) => {
                self.record_resolution(span, Resolution::Symbol(symbol));
                Operand::Value(field)
            }
            Some(Member::Function {
                symbol,
                substitution,
            }) => {
                self.record_resolution(span, Resolution::Symbol(symbol));
                self.depend(symbol);
                Operand::Function {
                    symbol,
                    substitution,
                    receiver: Some(ty),
                    through_type: false,
                    explicit: None,
                }
            }
            None => {
                let names = system.member_names(&ty, &self.env.predicates);
                self.error(
                    SemanticErrorKind::UnknownMember {
                        ty: self.display(&ty),
                        name: name.to_string(),
                        suggestion: closest_name(name, names.into_iter()),
                    },
                    span.clone(),
                );
                Operand::Error
            }
        }
    }

    /// `Type.name`: a variant, a static function, an associated type.
    fn static_member(&mut self, ty: Type, name: &str, span: &Range<usize>) -> Operand {
        let table = self.cx.table;
        if let Type::Named { symbol, .. } = &ty
            && table.symbol(*symbol).kind == SymbolKind::Enum
        {
            return match table.member(*symbol, name) {
                Some(variant) => {
                    self.record_resolution(span, Resolution::Symbol(variant));
                    Operand::Variant {
                        symbol: variant,
                        enum_type: ty,
                    }
                }
                None => {
                    let names = table
                        .symbol(*symbol)
                        .members
                        .iter()
                        .map(|member| table.symbol(*member).name);
                    self.error(
                        SemanticErrorKind::UnknownVariant {
                            ty: self.display(&ty),
                            name: name.to_string(),
                            suggestion: closest_name(name, names),
                        },
                        span.clone(),
                    );
                    Operand::Error
                }
            };
        }

        let system = self.cx.system();
        if let Some(associated) = system.find_associated(&ty, name, &self.env.predicates) {
            return Operand::Type {
                ty: associated,
                inferred_args: false,
            };
        }
        match system.find_member(&ty, name, &self.env.predicates) {
            Some(Member::Function {
                symbol,
                substitution,
            }) => {
                self.record_resolution(span, Resolution::Symbol(symbol));
                self.depend(symbol);
                Operand::Function {
                    symbol,
                    substitution,
                    receiver: None,
                    through_type: true,
                    explicit: None,
                }
            }
            Some(Member::Field { .. }) => {
                self.error(
                    SemanticErrorKind::NotAValue {
                        name: format!("{}.{}", self.display(&ty), name),
                        kind: "field",
                    },
                    span.clone(),
                );
                Operand::Error
            }
            None => {
                let names = system.member_names(&ty, &self.env.predicates);
                self.error(
                    SemanticErrorKind::UnknownMember {
                        ty: self.display(&ty),
                        name: name.to_string(),
                        suggestion: closest_name(name, names.into_iter()),
                    },
                    span.clone(),
                );
                Operand::Error
            }
        }
    }

    // ---- compound expressions --------------------------------------------------

    fn check_array(&mut self, array: &'ast ArrayExpression<'ast, 'ast>, expect: &Expect) -> Type {
        let expected_element = expect
            .ty()
            .map(|ty| self.infer.shallow(ty))
            .and_then(|ty| self.cx.lang.array_element(&ty).cloned());
        let element = expected_element.unwrap_or_else(|| self.infer.fresh());
        for value in array.elements {
            self.check_expression(value, Expect::Type(element.clone()));
        }
        self.cx.lang.array(element)
    }

    fn check_map(&mut self, map: &'ast MapExpression<'ast, 'ast>, expect: &Expect) -> Type {
        let expected = expect
            .ty()
            .map(|ty| self.infer.shallow(ty))
            .and_then(|ty| {
                self.cx
                    .lang
                    .map_types(&ty)
                    .map(|(key, value)| (key.clone(), value.clone()))
            });
        let (key, value) = expected.unwrap_or_else(|| (self.infer.fresh(), self.infer.fresh()));
        for entry in map.entries {
            self.check_expression(&entry.key, Expect::Type(key.clone()));
            if let Ok(entry_value) = &entry.value {
                self.check_expression(entry_value, Expect::Type(value.clone()));
            }
        }
        self.cx.lang.map(key, value)
    }

    pub(super) fn check_new(&mut self, new: &'ast NewExpression<'ast, 'ast>) -> Type {
        let Ok(path) = &new.type_path else {
            return Type::Error;
        };
        // `new Pair { ... }` infers the arguments; written ones are taken as they are
        let ty = match (path.segments, new.generic_args) {
            ([single], None) => match self.lookup_type_symbol(single.value, &single.span) {
                Some(symbol) => {
                    let declaration = self.cx.table.symbol(symbol);
                    match declaration.kind {
                        SymbolKind::Type | SymbolKind::Enum | SymbolKind::Interface => {
                            let generics = declaration.generics.clone();
                            let fresh = self.fresh_generics(&generics);
                            let args = generics
                                .iter()
                                .map(|param| fresh.params[param].clone())
                                .collect();
                            Type::named_with(symbol, args)
                        }
                        _ => self.resolve_type_path(path, None),
                    }
                }
                None => Type::Error,
            },
            _ => self.resolve_type_path(path, new.generic_args),
        };

        let Type::Named { symbol, .. } = &ty else {
            if !ty.is_error() {
                self.error(
                    SemanticErrorKind::CannotConstruct {
                        ty: self.display(&ty),
                    },
                    path.span.clone(),
                );
            }
            self.check_field_values_loosely(new);
            return Type::Error;
        };
        let symbol = *symbol;
        let declaration = self.cx.table.symbol(symbol);
        if declaration.kind != SymbolKind::Type || self.cx.lang.is_opaque(symbol) {
            self.error(
                SemanticErrorKind::CannotConstruct {
                    ty: self.display(&ty),
                },
                path.span.clone(),
            );
            self.check_field_values_loosely(new);
            return Type::Error;
        }
        if self.is_const_context() && !declaration.is_const {
            self.error(
                SemanticErrorKind::NotConstUsable {
                    ty: self.display(&ty),
                },
                path.span.clone(),
            );
        }

        if let Some(signature) = self.cx.signatures.types.get(&symbol) {
            let substitution = self.cx.system().substitution_for(&ty);
            let predicates = signature.predicates.clone();
            self.require_bounds(&predicates, &substitution, &path.span);
        }

        let fields: Vec<SymbolId> = declaration
            .members
            .iter()
            .copied()
            .filter(|member| self.cx.table.symbol(*member).kind == SymbolKind::Field)
            .collect();
        let mut given: Vec<SymbolId> = Vec::new();
        for init in new.fields.iter().flat_map(|fields| fields.iter()) {
            let field = fields
                .iter()
                .copied()
                .find(|field| self.cx.table.symbol(*field).name == init.name.value);
            let Some(field) = field else {
                self.error(
                    SemanticErrorKind::UnknownField {
                        ty: self.display(&ty),
                        name: init.name.value.to_string(),
                    },
                    init.name.span.clone(),
                );
                if let Ok(value) = &init.value {
                    self.check_expression(value, Expect::None);
                }
                continue;
            };
            if given.contains(&field) {
                self.error(
                    SemanticErrorKind::DuplicateField {
                        name: init.name.value.to_string(),
                    },
                    init.name.span.clone(),
                );
            }
            given.push(field);
            self.record_resolution(&init.name.span, Resolution::Symbol(field));
            let field_type = match self.cx.system().find_member(&ty, init.name.value, &[]) {
                Some(Member::Field { ty, .. }) => ty,
                _ => Type::Error,
            };
            if let Ok(value) = &init.value {
                self.check_expression(value, Expect::Type(field_type));
            }
        }

        if new.fields.is_ok() {
            let missing: Vec<String> = fields
                .iter()
                .filter(|field| {
                    !given.contains(field) && !self.cx.signatures.field_defaults.contains(field)
                })
                .map(|field| self.cx.table.symbol(*field).name.to_string())
                .collect();
            if !missing.is_empty() {
                self.error(
                    SemanticErrorKind::MissingFields {
                        ty: self.display(&ty),
                        fields: missing,
                    },
                    new.span.clone(),
                );
            }
        }
        ty
    }

    fn check_field_values_loosely(&mut self, new: &'ast NewExpression<'ast, 'ast>) {
        for init in new.fields.iter().flat_map(|fields| fields.iter()) {
            if let Ok(value) = &init.value {
                self.check_expression(value, Expect::None);
            }
        }
    }

    pub(super) fn lookup_type_symbol(&mut self, name: &str, span: &Range<usize>) -> Option<SymbolId> {
        let mut errors = Vec::new();
        let env = self.env.clone();
        let symbol = self.type_resolver(&mut errors).lookup_type_name(&env, name, span);
        self.cx.errors.borrow_mut().extend(errors);
        if let Some(symbol) = symbol {
            self.record_resolution(span, Resolution::Symbol(symbol));
        }
        symbol
    }

    pub(super) fn resolve_type_path(
        &mut self,
        path: &'ast typed_music_parser::ast::Path<'ast, 'ast>,
        generic_args: Option<&'ast typed_music_parser::ast::GenericArgs<'ast, 'ast>>,
    ) -> Type {
        let mut errors = Vec::new();
        let env = self.env.clone();
        let ty = self
            .type_resolver(&mut errors)
            .resolve_type_path(&env, path, generic_args);
        self.cx.errors.borrow_mut().extend(errors);
        ty
    }

    pub(super) fn check_if(&mut self, expression: &'ast IfExpression<'ast, 'ast>, expect: Expect) -> Type {
        let bool_type = self.cx.lang.bool();
        if let Ok(condition) = &expression.condition {
            self.check_expression(condition, Expect::Type(bool_type));
        }

        let ty = match &expression.else_branch {
            None | Some(Err(())) => {
                if let Ok(block) = expression.then_block {
                    self.check_block(block, Expect::Discard);
                }
                let unit = self.cx.lang.unit();
                if let Expect::Type(expected) = &expect {
                    self.coerce(&unit, expected, &expression.span);
                }
                unit
            }
            Some(Ok(branch)) => {
                let branch_expect = match &expect {
                    Expect::None => Expect::Type(self.infer.fresh()),
                    other => other.clone(),
                };
                let then_type = match expression.then_block {
                    Ok(block) => self.check_block(block, branch_expect.clone()),
                    Err(()) => Type::Error,
                };
                let else_type = match branch {
                    ElseBranch::Block(block) => self.check_block(block, branch_expect.clone()),
                    ElseBranch::If(next) => self.check_if(next, branch_expect.clone()),
                };
                match branch_expect {
                    Expect::Discard => {
                        let never = |ty: &Type| matches!(ty, Type::Never);
                        if never(&self.infer.shallow(&then_type)) && never(&self.infer.shallow(&else_type)) {
                            Type::Never
                        } else {
                            self.cx.lang.unit()
                        }
                    }
                    Expect::Type(ty) => {
                        let then_never = matches!(self.infer.shallow(&then_type), Type::Never);
                        let else_never = matches!(self.infer.shallow(&else_type), Type::Never);
                        if then_never && else_never { Type::Never } else { ty }
                    }
                    Expect::None => then_type,
                }
            }
        };
        self.record_type(&expression.span, &ty);
        ty
    }

    fn check_lambda(&mut self, lambda: &'ast LambdaExpression<'ast, 'ast>, expect: &Expect) -> Type {
        let expected = expect
            .ty()
            .map(|ty| self.infer.shallow(ty))
            .and_then(|ty| match ty {
                Type::Function { params, ret } if params.len() == lambda.params.len() => {
                    Some((params.to_vec(), (*ret).clone()))
                }
                _ => None,
            });

        let mut params = Vec::new();
        for (index, param) in lambda.params.iter().enumerate() {
            let ty = match &param.param_type {
                Some(Ok(written)) => {
                    let written = self.resolve_type(written);
                    if let Some((expected_params, _)) = &expected {
                        self.unify(&expected_params[index], &written, &param.span);
                    }
                    written
                }
                Some(Err(())) => Type::Error,
                None => match &expected {
                    Some((expected_params, _)) => expected_params[index].clone(),
                    None => self.infer.fresh(),
                },
            };
            params.push(ty);
        }
        let ret = match &expected {
            Some((_, ret)) => ret.clone(),
            None => self.infer.fresh(),
        };

        let is_const = self.is_const_context();
        self.frames.push(super::Frame {
            return_type: Some(ret.clone()),
            loops: 0,
            is_const,
        });
        self.scopes.push(Vec::new());
        for (param, ty) in lambda.params.iter().zip(&params) {
            self.declare_local(param.name.value, &param.name.span, false, ty.clone());
        }
        if let Ok(body) = &lambda.body {
            let unit = self.cx.lang.unit();
            let expect = if self.infer.shallow(&ret) == unit {
                Expect::Discard
            } else {
                Expect::Type(ret.clone())
            };
            self.check_expression(body, expect);
        }
        self.scopes.pop();
        self.frames.pop();
        Type::function(params, ret)
    }

    pub(super) fn check_range(&mut self, range: &'ast RangeExpression<'ast, 'ast>) -> Type {
        let int = self.cx.lang.int();
        self.check_expression(&range.start, Expect::Type(int.clone()));
        if let Ok(end) = &range.end {
            self.check_expression(end, Expect::Type(int));
        }
        Type::named(self.cx.lang.range)
    }

    pub(super) fn check_index(&mut self, index: &'ast IndexExpression<'ast, 'ast>) -> Type {
        let target = self.check_expression(&index.target, Expect::None);
        let target = self.settle(&target);
        let int = self.cx.lang.int();
        if let Ok(value) = &index.index {
            self.check_expression(value, Expect::Type(int));
        }
        match self.cx.lang.array_element(&target) {
            Some(element) => element.clone(),
            None => {
                if !matches!(target, Type::Error | Type::Never) {
                    self.error(
                        SemanticErrorKind::NotIndexable {
                            ty: self.display(&target),
                        },
                        index.target.span(),
                    );
                }
                Type::Error
            }
        }
    }

    pub(super) fn check_unary(&mut self, unary: &'ast UnaryExpression<'ast, 'ast>) -> Type {
        let Ok(operand) = &unary.operand else {
            return Type::Error;
        };
        match unary.operator.value {
            UnaryOperator::Not => {
                let bool_type = self.cx.lang.bool();
                self.check_expression(operand, Expect::Type(bool_type.clone()));
                bool_type
            }
            UnaryOperator::Negate => {
                let ty = self.check_expression(operand, Expect::None);
                let shallow = self.infer.shallow(&ty);
                if self.infer.is_integral(&shallow) || self.cx.lang.is_numeric(&shallow) {
                    return ty;
                }
                if !matches!(shallow, Type::Error | Type::Never) {
                    self.error(
                        SemanticErrorKind::InvalidOperand {
                            operator: "-",
                            ty: self.display(&ty),
                        },
                        unary.span.clone(),
                    );
                }
                Type::Error
            }
        }
    }

    pub(super) fn check_binary(&mut self, binary: &'ast BinaryExpression<'ast, 'ast>) -> Type {
        use BinaryOperator::*;
        let operator = binary.operator.value;
        let bool_type = self.cx.lang.bool();

        if matches!(operator, LogicalAnd | LogicalOr) {
            self.check_expression(&binary.left, Expect::Type(bool_type.clone()));
            if let Ok(right) = &binary.right {
                self.check_expression(right, Expect::Type(bool_type.clone()));
            }
            return bool_type;
        }

        let left = self.check_expression(&binary.left, Expect::None);
        let right = match &binary.right {
            Ok(right) => {
                // `x == none` and `xs == []` take their type from the left
                let left_known = !matches!(self.infer.shallow(&left), Type::Var(_));
                if matches!(operator, Equal | NotEqual) && left_known {
                    self.check_expression(right, Expect::Type(left.clone()))
                } else {
                    self.check_expression(right, Expect::None)
                }
            }
            Err(()) => return Type::Error,
        };
        self.binary_result(operator, &left, &right, &binary.span)
    }

    /// The type of `left op right`, with the numeric promotions: `int` and `rational`
    /// mix into `rational`, and `int / int` is a `rational`.
    pub(super) fn binary_result(
        &mut self,
        operator: BinaryOperator,
        left: &Type,
        right: &Type,
        span: &Range<usize>,
    ) -> Type {
        use BinaryOperator::*;
        let lang = self.cx.lang;
        let left_shallow = self.infer.shallow(left);
        let right_shallow = self.infer.shallow(right);
        if matches!(left_shallow, Type::Error | Type::Never)
            || matches!(right_shallow, Type::Error | Type::Never)
        {
            return match operator {
                Equal | NotEqual | LessThan | LessThanOrEqual | GreaterThan
                | GreaterThanOrEqual => lang.bool(),
                _ => Type::Error,
            };
        }

        let invalid = |checker: &mut Self| {
            checker.error(
                SemanticErrorKind::InvalidOperands {
                    operator: operator_text(operator),
                    left: checker.display(left),
                    right: checker.display(right),
                },
                span.clone(),
            );
        };

        match operator {
            Equal | NotEqual => {
                if self.infer.unify(left, right, lang).is_err()
                    || matches!(self.infer.shallow(left), Type::Function { .. })
                {
                    invalid(self);
                }
                lang.bool()
            }
            LessThan | LessThanOrEqual | GreaterThan | GreaterThanOrEqual => {
                let comparable_symbol = |ty: &Type| {
                    matches!(ty, Type::Named { symbol, .. } if *symbol == lang.string || *symbol == lang.note)
                };
                let numbers = self.numeric_pair(&left_shallow, &right_shallow, false).is_some();
                let same_ordered =
                    comparable_symbol(&left_shallow) && left_shallow == right_shallow;
                if !numbers && !same_ordered {
                    invalid(self);
                }
                lang.bool()
            }
            Add | Subtract | Multiply | Divide | Remainder => {
                if operator == Add
                    && matches!(&left_shallow, Type::Named { symbol, .. } if *symbol == lang.string)
                {
                    if self.infer.unify(right, left, lang).is_err() {
                        invalid(self);
                    }
                    return lang.string();
                }
                match self.numeric_pair(&left_shallow, &right_shallow, operator == Divide) {
                    Some(result) => result,
                    None => {
                        invalid(self);
                        Type::Error
                    }
                }
            }
            LogicalAnd | LogicalOr => lang.bool(),
        }
    }

    /// The result of arithmetic between two numbers, or `None` if they do not mix.
    fn numeric_pair(&mut self, left: &Type, right: &Type, divide: bool) -> Option<Type> {
        let lang = self.cx.lang;
        let left_integral = self.infer.is_integral(left);
        let right_integral = self.infer.is_integral(right);
        let kind = |ty: &Type| match ty {
            Type::Named { symbol, .. } if *symbol == lang.int => Some(0),
            Type::Named { symbol, .. } if *symbol == lang.rational => Some(1),
            Type::Named { symbol, .. } if *symbol == lang.real => Some(2),
            _ => None,
        };

        match (left_integral, right_integral) {
            (true, true) => {
                self.infer.unify(left, right, lang).ok()?;
                Some(if divide { lang.rational() } else { left.clone() })
            }
            (true, false) | (false, true) => {
                let (var, other) = if left_integral { (left, right) } else { (right, left) };
                let other_kind = kind(other)?;
                self.infer.unify(var, other, lang).ok()?;
                Some(if divide && other_kind == 0 {
                    lang.rational()
                } else {
                    other.clone()
                })
            }
            (false, false) => {
                let left_kind = kind(left)?;
                let right_kind = kind(right)?;
                match (left_kind, right_kind) {
                    (0, 0) => Some(if divide { lang.rational() } else { lang.int() }),
                    (0 | 1, 0 | 1) => Some(lang.rational()),
                    (2, 2) => Some(lang.real()),
                    _ => None,
                }
            }
        }
    }
}

pub(super) fn operator_text(operator: BinaryOperator) -> &'static str {
    use BinaryOperator::*;
    match operator {
        LogicalOr => "||",
        LogicalAnd => "&&",
        Equal => "==",
        NotEqual => "!=",
        LessThan => "<",
        LessThanOrEqual => "<=",
        GreaterThan => ">",
        GreaterThanOrEqual => ">=",
        Add => "+",
        Subtract => "-",
        Multiply => "*",
        Divide => "/",
        Remainder => "%",
    }
}
