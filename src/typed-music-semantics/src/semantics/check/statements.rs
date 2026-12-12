//! Blocks and statements, bindings and theories.

use typed_music_parser::ast::{
    AssignmentOperator, AssignmentStatement, BinaryOperator, Binding, BindingAnnotation,
    BindingKind, Block, ForStatement, MusicKind, Statement, Theory,
};

use super::calls::Place;
use super::{Checker, Expect, NodeKey, ResolvedTheory, ScopeEntry};
use crate::error::SemanticErrorKind;
use crate::types::{InterfaceRef, Type};

impl<'c, 'a, 'ast> Checker<'c, 'a, 'ast> {
    /// A block's value is its last statement, when that is an expression.
    pub(super) fn check_block(&mut self, block: &'ast Block<'ast, 'ast>, expect: Expect) -> Type {
        self.scopes.push(Vec::new());
        // the block's functions are visible throughout it
        for statement in block.statements {
            if let Statement::Function(function) = statement
                && let (Some(symbol), Ok(name)) =
                    (self.cx.table.local_function(function), &function.name)
            {
                self.scopes
                    .last_mut()
                    .expect("a scope")
                    .push((name.value.to_string(), ScopeEntry::Function(symbol)));
            }
        }

        let mut ty = self.cx.lang.unit();
        let mut tail_checked = false;
        let mut diverges = false;
        for (index, statement) in block.statements.iter().enumerate() {
            let last = index + 1 == block.statements.len();
            match statement {
                Statement::Expression(expression) if last => {
                    ty = self.check_expression(expression, expect.clone());
                    tail_checked = true;
                }
                statement => {
                    if self.check_statement(statement) {
                        diverges = true;
                    }
                }
            }
        }
        self.scopes.pop();

        if tail_checked {
            return ty;
        }
        if diverges {
            return Type::Never;
        }
        if let Expect::Type(expected) = &expect {
            let span = block.span.end.saturating_sub(1)..block.span.end;
            return self.coerce(&ty, expected, &span);
        }
        ty
    }

    /// Returns whether the statement never completes (`return`, `break`, `continue`).
    fn check_statement(&mut self, statement: &'ast Statement<'ast, 'ast>) -> bool {
        match statement {
            Statement::Binding(binding) => {
                self.check_local_binding(binding);
                false
            }
            Statement::Function(_) => false, // a body of its own, checked separately
            Statement::Return(statement) => {
                let return_type = self.frame().return_type.clone();
                match return_type {
                    None => {
                        self.error(
                            SemanticErrorKind::ReturnOutsideFunction,
                            statement.return_keyword.clone(),
                        );
                        if let Some(value) = &statement.value {
                            self.check_expression(value, Expect::None);
                        }
                    }
                    Some(return_type) => match &statement.value {
                        Some(value) => {
                            self.check_expression(value, Expect::Type(return_type));
                        }
                        None => {
                            let unit = self.cx.lang.unit();
                            if self.infer.unify(&return_type, &unit, self.cx.lang).is_err() {
                                self.error(
                                    SemanticErrorKind::MissingReturnValue {
                                        expected: self.display(&return_type),
                                    },
                                    statement.span.clone(),
                                );
                            }
                        }
                    },
                }
                true
            }
            Statement::Break(span) => {
                if self.frame().loops == 0 {
                    self.error(SemanticErrorKind::BreakOutsideLoop, span.clone());
                }
                true
            }
            Statement::Continue(span) => {
                if self.frame().loops == 0 {
                    self.error(SemanticErrorKind::ContinueOutsideLoop, span.clone());
                }
                true
            }
            Statement::While(statement) => {
                let bool_type = self.cx.lang.bool();
                if let Ok(condition) = &statement.condition {
                    self.check_expression(condition, Expect::Type(bool_type));
                }
                if let Ok(body) = statement.body {
                    self.frame().loops += 1;
                    self.check_block(body, Expect::Discard);
                    self.frame().loops -= 1;
                }
                false
            }
            Statement::For(statement) => {
                self.check_for(statement);
                false
            }
            Statement::Assignment(statement) => {
                self.check_assignment(statement);
                false
            }
            Statement::Expression(expression) => {
                let ty = self.check_expression(expression, Expect::Discard);
                matches!(self.infer.shallow(&ty), Type::Never)
            }
        }
    }

    fn check_for(&mut self, statement: &'ast ForStatement<'ast, 'ast>) {
        let element = match &statement.iterable {
            Ok(iterable) => {
                let ty = self.check_expression(iterable, Expect::None);
                let ty = self.settle(&ty);
                let lang = self.cx.lang;
                match &ty {
                    Type::Named { symbol, .. } if *symbol == lang.range => lang.int(),
                    Type::Error | Type::Never => Type::Error,
                    _ => match lang.array_element(&ty) {
                        Some(element) => element.clone(),
                        None => {
                            self.error(
                                SemanticErrorKind::NotIterable {
                                    ty: self.display(&ty),
                                },
                                iterable.span(),
                            );
                            Type::Error
                        }
                    },
                }
            }
            Err(()) => Type::Error,
        };

        self.scopes.push(Vec::new());
        if let Ok(variable) = &statement.variable {
            self.declare_local(variable.value, &variable.span, false, element);
        }
        if let Ok(body) = statement.body {
            self.frame().loops += 1;
            self.check_block(body, Expect::Discard);
            self.frame().loops -= 1;
        }
        self.scopes.pop();
    }

    fn check_assignment(&mut self, statement: &'ast AssignmentStatement<'ast, 'ast>) {
        let target_type = self.check_expression(&statement.target, Expect::None);
        match self.place(&statement.target) {
            Place::Mutable => {}
            Place::Temporary => self.error(
                SemanticErrorKind::InvalidAssignmentTarget,
                statement.target.span(),
            ),
            Place::Immutable(name) => self.error(
                SemanticErrorKind::AssignToImmutable { name },
                statement.target.span(),
            ),
            Place::Captured(name) => self.error(
                SemanticErrorKind::MutateCapturedVariable { name },
                statement.target.span(),
            ),
        }

        let Ok(value) = &statement.value else { return };
        let operator = match statement.operator.value {
            AssignmentOperator::Assign => {
                self.check_expression(value, Expect::Type(target_type));
                return;
            }
            AssignmentOperator::AddAssign => BinaryOperator::Add,
            AssignmentOperator::SubtractAssign => BinaryOperator::Subtract,
            AssignmentOperator::MultiplyAssign => BinaryOperator::Multiply,
            AssignmentOperator::DivideAssign => BinaryOperator::Divide,
        };
        let value_type = self.check_expression(value, Expect::None);
        let result = self.binary_result(operator, &target_type, &value_type, &statement.span);
        self.coerce(&result, &target_type, &statement.span);
    }

    fn check_local_binding(&mut self, binding: &'ast Binding<'ast, 'ast>) {
        let is_const = binding.kind.value == BindingKind::Const;
        let ty = self.check_binding_value(binding, is_const, false);
        if let Ok(name) = &binding.name {
            let annotated = binding.annotation.is_some() || binding.music_kind.is_some();
            let local = self.declare_local(
                name.value,
                &name.span,
                binding.kind.value == BindingKind::Var,
                ty,
            );
            if !annotated {
                self.unannotated.push((local, name.span.clone()));
            }
        }
    }

    /// The value of a binding against its annotation, and its theories. Returns the
    /// binding's type.
    pub(super) fn check_binding_value(
        &mut self,
        binding: &'ast Binding<'ast, 'ast>,
        is_const: bool,
        top_level: bool,
    ) -> Type {
        let lang = self.cx.lang;
        // a top-level constant's annotation was resolved with the signatures
        let resolved = if top_level {
            self.cx.signatures.consts.get(&self.owner).cloned()
        } else {
            None
        };
        let declared = match (&binding.music_kind, &binding.annotation, resolved) {
            (_, _, Some(resolved)) => resolved,
            (Some(kind), _, None) => Some(match kind.value {
                MusicKind::Chords => Type::named(lang.chords),
                MusicKind::Phrase => Type::named(lang.phrase),
            }),
            (None, Some(BindingAnnotation::Type(Ok(written))), None) => Some(self.resolve_type(written)),
            (None, Some(BindingAnnotation::Type(Err(()))), None) => Some(Type::Error),
            _ => None,
        };

        if let (Some(kind), Some(BindingAnnotation::Theories(theories))) =
            (&binding.music_kind, &binding.annotation)
        {
            if !is_const {
                self.error(SemanticErrorKind::TheoriesRequireConst, binding.kind.span.clone());
            }
            let interface = match kind.value {
                MusicKind::Chords => lang.chord_theory,
                MusicKind::Phrase => lang.phrase_theory,
            };
            self.check_theories(binding, theories, interface);
        }

        if is_const {
            self.const_depth += 1;
        }
        let errors_before = self.cx.errors.borrow().len();
        let ty = match &binding.value {
            Ok(value) => match &declared {
                Some(declared) => {
                    self.check_expression(value, Expect::Type(declared.clone()));
                    declared.clone()
                }
                None => self.check_expression(value, Expect::None),
            },
            Err(()) => declared.clone().unwrap_or(Type::Error),
        };
        if is_const {
            self.const_depth -= 1;
            let settled = self.settle(&ty);
            // an error in the value has usually said it already
            let quiet = self.cx.errors.borrow().len() > errors_before;
            if !quiet && !settled.has_holes() && !self.cx.system().is_const_usable(&settled) {
                let span = binding
                    .name
                    .as_ref()
                    .map(|name| name.span.clone())
                    .unwrap_or_else(|_| binding.span.clone());
                self.error(
                    SemanticErrorKind::NotConstUsable {
                        ty: self.display(&settled),
                    },
                    span,
                );
            }
        }
        ty
    }

    /// `FunctionalHarmony + new VoiceLeading { max_leap: 5 } + (strict(3))`: each must be
    /// a value of a type implementing the binding's theory interface, made at compile
    /// time. A bare type stands for `T.init()`.
    fn check_theories(
        &mut self,
        binding: &'ast Binding<'ast, 'ast>,
        theories: &'ast [Theory<'ast, 'ast>],
        interface: crate::symbol::SymbolId,
    ) {
        let bound = InterfaceRef {
            symbol: interface,
            args: std::sync::Arc::from([]),
        };
        let mut resolved = Vec::new();
        self.const_depth += 1;
        for theory in theories {
            let span = theory.span();
            let (ty, by_init) = match theory {
                Theory::Type {
                    path, generic_args, ..
                } => (self.resolve_type_path(path, *generic_args), true),
                Theory::New(new) => {
                    let ty = self.check_new(new);
                    self.record_type(&new.span, &ty);
                    (ty, false)
                }
                Theory::Expression(expression) => match &expression.inner {
                    Ok(inner) => (self.check_expression(inner, Expect::None), false),
                    Err(()) => (Type::Error, false),
                },
            };
            let ty = self.settle(&ty);
            if !ty.is_error() && !self.cx.system().implements(&ty, &bound, &self.env.predicates) {
                self.error(
                    SemanticErrorKind::TheoryNotImplemented {
                        ty: self.display(&ty),
                        interface: self.cx.table.symbol(interface).name.to_string(),
                    },
                    span.clone(),
                );
            }
            resolved.push(ResolvedTheory {
                ty,
                interface,
                by_init,
                span,
            });
        }
        self.const_depth -= 1;
        self.cx
            .output
            .borrow_mut()
            .theories
            .insert(NodeKey::new(self.file, &binding.span), resolved);
    }

}
