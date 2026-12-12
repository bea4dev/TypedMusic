//! Calls: what is called, and the arguments matched to its parameters.
//!
//! Arguments are positional first, then named (`program: 0`). A parameter with a default
//! may be left out. The callee's generic parameters get fresh variables, which the
//! expected result type and then the arguments decide, in that order -- so a lambda
//! argument sees parameter types the earlier arguments already fixed.

use std::ops::Range;

use typed_music_parser::ast::{Argument, CallExpression, Expression, Mutability};

use super::expressions::Operand;
use super::{CallTarget, Checker, Expect, NodeKey, ResolvedCall, ScopeEntry};
use crate::error::SemanticErrorKind;
use crate::types::{ParameterSignature, Type};

/// What a place expression allows.
pub(super) enum Place {
    /// Not a place at all: a temporary.
    Temporary,
    Mutable,
    /// May not change; the name is for the message.
    Immutable(String),
    /// A local of the function around a lambda.
    Captured(String),
}

impl<'c, 'a, 'ast> Checker<'c, 'a, 'ast> {
    pub(super) fn check_call(&mut self, call: &'ast CallExpression<'ast, 'ast>, expect: &Expect) -> Type {
        let callee = self.check_operand(&call.callee);
        let key = NodeKey::new(self.file, &call.span);
        match callee {
            Operand::Error => {
                self.check_arguments_loosely(call.arguments);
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
                    self.check_arguments_loosely(call.arguments);
                    return Type::Error;
                };
                let name = self.cx.table.symbol(symbol).name.to_string();
                self.check_const_call(symbol, &call.callee.span());
                if receiver.is_some() && signature.is_static() {
                    self.error(
                        SemanticErrorKind::StaticCalledOnValue { name: name.clone() },
                        call.callee.span(),
                    );
                }
                if through_type && !signature.is_static() {
                    self.error(
                        SemanticErrorKind::MethodCalledOnType { name: name.clone() },
                        call.callee.span(),
                    );
                }
                if receiver.is_some() && signature.receiver == Some(Mutability::Mutable) {
                    self.check_mutating_receiver(&call.callee, &name);
                }

                let substitution =
                    self.instantiate(&signature.generics, substitution, explicit, &call.span);
                self.require_bounds(&signature.predicates, &substitution, &call.span);
                let params: Vec<ParameterSignature> = signature
                    .params
                    .iter()
                    .map(|param| ParameterSignature {
                        name: param.name.clone(),
                        ty: self.settle(&param.ty.substitute(&substitution)),
                        has_default: param.has_default,
                    })
                    .collect();
                let ret = self.settle(&signature.ret.substitute(&substitution));
                self.hint_result(&ret, expect);
                let argument_order = self.check_arguments(call.arguments, &params, true, &call.span);
                self.recorded_calls.push((
                    key,
                    ResolvedCall {
                        target: CallTarget::Function {
                            symbol,
                            substitution,
                        },
                        argument_order,
                    },
                ));
                ret
            }
            Operand::Variant { symbol, enum_type } => {
                let substitution = self.cx.system().substitution_for(&enum_type);
                let params: Vec<ParameterSignature> = self
                    .cx
                    .signatures
                    .variants
                    .get(&symbol)
                    .cloned()
                    .unwrap_or_default()
                    .iter()
                    .enumerate()
                    .map(|(index, ty)| ParameterSignature {
                        name: index.to_string(),
                        ty: ty.substitute(&substitution),
                        has_default: false,
                    })
                    .collect();
                if params.is_empty() {
                    self.error(
                        SemanticErrorKind::NotCallable {
                            ty: self.display(&enum_type),
                        },
                        call.callee.span(),
                    );
                    self.check_arguments_loosely(call.arguments);
                    return enum_type;
                }
                self.hint_result(&enum_type, expect);
                let argument_order = self.check_arguments(call.arguments, &params, false, &call.span);
                self.recorded_calls.push((
                    key,
                    ResolvedCall {
                        target: CallTarget::Variant(symbol),
                        argument_order,
                    },
                ));
                enum_type
            }
            Operand::Type { ty, .. } => {
                self.error(
                    SemanticErrorKind::NotCallable {
                        ty: self.display(&ty),
                    },
                    call.callee.span(),
                );
                self.check_arguments_loosely(call.arguments);
                Type::Error
            }
            Operand::Value(ty) => {
                let ty = self.settle(&ty);
                match ty {
                    Type::Function { params, ret } => {
                        let params: Vec<ParameterSignature> = params
                            .iter()
                            .enumerate()
                            .map(|(index, ty)| ParameterSignature {
                                name: index.to_string(),
                                ty: ty.clone(),
                                has_default: false,
                            })
                            .collect();
                        let ret = (*ret).clone();
                        self.hint_result(&ret, expect);
                        let argument_order =
                            self.check_arguments(call.arguments, &params, false, &call.span);
                        self.recorded_calls.push((
                            key,
                            ResolvedCall {
                                target: CallTarget::Value,
                                argument_order,
                            },
                        ));
                        ret
                    }
                    Type::Error | Type::Never => {
                        self.check_arguments_loosely(call.arguments);
                        Type::Error
                    }
                    other => {
                        self.error(
                            SemanticErrorKind::NotCallable {
                                ty: self.display(&other),
                            },
                            call.callee.span(),
                        );
                        self.check_arguments_loosely(call.arguments);
                        Type::Error
                    }
                }
            }
        }
    }

    /// Lets the expected type decide generic arguments before the arguments do, when it
    /// fits; when it does not, the mismatch is reported later, at the call.
    fn hint_result(&mut self, ret: &Type, expect: &Expect) {
        if let Expect::Type(expected) = expect
            && ret.has_holes()
        {
            let snapshot = self.infer.snapshot();
            if self.infer.unify(ret, expected, self.cx.lang).is_err() {
                self.infer.rollback(snapshot);
            }
        }
    }

    /// Matches the arguments to the parameters and checks each against its type.
    /// Returns, for each parameter, the index of its argument.
    fn check_arguments(
        &mut self,
        arguments: &'ast [Argument<'ast, 'ast>],
        params: &[ParameterSignature],
        named_allowed: bool,
        span: &Range<usize>,
    ) -> Vec<Option<usize>> {
        let mut order: Vec<Option<usize>> = vec![None; params.len()];
        let mut seen_named = false;
        let mut positional = 0usize;

        for (index, argument) in arguments.iter().enumerate() {
            let slot = match &argument.name {
                Some(name) => {
                    seen_named = true;
                    if !named_allowed {
                        self.error(SemanticErrorKind::NamedArgumentsToValue, name.span.clone());
                        None
                    } else {
                        match params.iter().position(|param| param.name == name.value) {
                            Some(slot) if order[slot].is_some() => {
                                self.error(
                                    SemanticErrorKind::DuplicateArgument {
                                        name: name.value.to_string(),
                                    },
                                    name.span.clone(),
                                );
                                None
                            }
                            Some(slot) => Some(slot),
                            None => {
                                self.error(
                                    SemanticErrorKind::UnknownArgumentName {
                                        name: name.value.to_string(),
                                    },
                                    name.span.clone(),
                                );
                                None
                            }
                        }
                    }
                }
                None => {
                    if seen_named {
                        self.error(SemanticErrorKind::PositionalAfterNamed, argument.span.clone());
                    }
                    let slot = positional;
                    positional += 1;
                    if slot < params.len() { Some(slot) } else { None }
                }
            };

            let expect = match slot {
                Some(slot) => {
                    order[slot] = Some(index);
                    Expect::Type(self.settle(&params[slot].ty))
                }
                None => Expect::None,
            };
            if let Ok(value) = &argument.value {
                self.check_expression(value, expect);
            }
        }

        if positional > params.len() {
            self.error(
                SemanticErrorKind::ArgumentCountMismatch {
                    expected: params.len(),
                    found: positional,
                },
                span.clone(),
            );
        }
        for (slot, param) in params.iter().enumerate() {
            if order[slot].is_none() && !param.has_default {
                if named_allowed {
                    self.error(
                        SemanticErrorKind::MissingArgument {
                            name: param.name.clone(),
                        },
                        span.clone(),
                    );
                } else {
                    self.error(
                        SemanticErrorKind::ArgumentCountMismatch {
                            expected: params.len(),
                            found: arguments.len(),
                        },
                        span.clone(),
                    );
                    break;
                }
            }
        }
        order
    }

    fn check_arguments_loosely(&mut self, arguments: &'ast [Argument<'ast, 'ast>]) {
        for argument in arguments {
            if let Ok(value) = &argument.value {
                self.check_expression(value, Expect::None);
            }
        }
    }

    /// A `var this` method needs a receiver that may change.
    fn check_mutating_receiver(&mut self, callee: &'ast Expression<'ast, 'ast>, method: &str) {
        let Expression::Member(member) = callee else {
            return;
        };
        match self.place(&member.target) {
            Place::Temporary | Place::Mutable => {}
            Place::Immutable(_) => self.error(
                SemanticErrorKind::MutatingMethodOnImmutable {
                    method: method.to_string(),
                },
                member.target.span(),
            ),
            Place::Captured(name) => self.error(
                SemanticErrorKind::MutateCapturedVariable { name },
                member.target.span(),
            ),
        }
    }

    /// Whether `expression` names something that may be assigned to or mutated.
    pub(super) fn place(&self, expression: &'ast Expression<'ast, 'ast>) -> Place {
        match expression {
            Expression::Identifier(name) => match self.lookup_local(name.value) {
                Some(ScopeEntry::Local(local)) => {
                    if local.frame + 1 < self.frames.len() {
                        Place::Captured(local.name.clone())
                    } else if local.mutable {
                        Place::Mutable
                    } else {
                        Place::Immutable(local.name.clone())
                    }
                }
                _ => Place::Immutable(name.value.to_string()),
            },
            Expression::This(_) => {
                if self.frames.len() > 1 {
                    Place::Captured("this".to_string())
                } else if self.receiver == Some(Mutability::Mutable) {
                    Place::Mutable
                } else {
                    Place::Immutable("this".to_string())
                }
            }
            Expression::Member(member) => match self.place(&member.target) {
                Place::Temporary => Place::Temporary,
                other => other,
            },
            Expression::Index(index) => self.place(&index.target),
            Expression::Parenthesized(inner) => match &inner.inner {
                Ok(inner) => self.place(inner),
                Err(()) => Place::Temporary,
            },
            _ => Place::Temporary,
        }
    }
}
