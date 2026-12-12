//! Calls, and writing to places: assignments and `var this` receivers.

use std::sync::Arc;

use typed_music_parser::ast::{CallExpression, Expression, Mutability};
use typed_music_semantics::{CallTarget, Resolution, SymbolKind};

use super::{Frame, Interp, R};
use crate::error::EvalErrorKind;
use crate::value::{EnumValue, Value};

impl<'a, 'ast> Interp<'a, 'ast> {
    pub(crate) fn call_expression(
        &mut self,
        frame: &mut Frame<'ast>,
        call: &'ast CallExpression<'ast, 'ast>,
    ) -> R<'ast, Value<'ast>> {
        let Some(resolved) = self.call(frame.file, &call.span) else {
            return self.fail(EvalErrorKind::NotEvaluable, frame.file, &call.span);
        };
        let site = (frame.file, call.span.clone());

        match &resolved.target {
            CallTarget::Function {
                symbol,
                substitution,
            } => {
                let symbol = *symbol;
                let substitution = self.concrete(frame, substitution);
                let signature = self.a.signatures.functions.get(&symbol);
                let receiver_mutability = signature.and_then(|signature| signature.receiver);

                // the receiver, when the function is a method called on a value
                let receiver_expression = match receiver_mutability {
                    Some(_) => method_target(&call.callee).filter(|target| self.type_operand(frame, target).is_none()),
                    None => None,
                };
                let this = match receiver_expression {
                    Some(target) => Some(self.expression(frame, target)?),
                    None => None,
                };

                let mut given = Vec::with_capacity(call.arguments.len());
                for argument in call.arguments {
                    let Ok(value) = &argument.value else {
                        return self.fail(EvalErrorKind::NotEvaluable, frame.file, &argument.span);
                    };
                    given.push(Some(self.expression(frame, value)?));
                }
                let args =
                    self.complete_arguments(symbol, &substitution, &resolved.argument_order, given, &site)?;

                let (value, after) = self.invoke(symbol, substitution, this, args, site)?;
                if receiver_mutability == Some(Mutability::Mutable)
                    && let (Some(target), Some(after)) = (receiver_expression, after)
                    && is_place(target)
                {
                    self.write_place(frame, target, after)?;
                }
                Ok(value)
            }
            CallTarget::Variant(variant) => {
                let mut payload = Vec::with_capacity(call.arguments.len());
                let mut values = Vec::with_capacity(call.arguments.len());
                for argument in call.arguments {
                    let Ok(value) = &argument.value else {
                        return self.fail(EvalErrorKind::NotEvaluable, frame.file, &argument.span);
                    };
                    values.push(Some(self.expression(frame, value)?));
                }
                for slot in &resolved.argument_order {
                    match slot.and_then(|index| values.get_mut(index).and_then(Option::take)) {
                        Some(value) => payload.push(value),
                        None => return self.fail(EvalErrorKind::NotEvaluable, frame.file, &call.span),
                    }
                }
                let ty = self
                    .type_at(frame, &call.span)
                    .unwrap_or(typed_music_semantics::Type::Error);
                Ok(Value::Enum(Arc::new(EnumValue {
                    ty,
                    variant: *variant,
                    payload,
                })))
            }
            CallTarget::Value => {
                let callee = self.expression(frame, &call.callee)?;
                let mut values = Vec::with_capacity(call.arguments.len());
                for argument in call.arguments {
                    let Ok(value) = &argument.value else {
                        return self.fail(EvalErrorKind::NotEvaluable, frame.file, &argument.span);
                    };
                    values.push(Some(self.expression(frame, value)?));
                }
                let mut args = Vec::with_capacity(values.len());
                for slot in &resolved.argument_order {
                    match slot.and_then(|index| values.get_mut(index).and_then(Option::take)) {
                        Some(value) => args.push(value),
                        None => return self.fail(EvalErrorKind::NotEvaluable, frame.file, &call.span),
                    }
                }
                self.call_value(&callee, args, site)
            }
        }
    }

    /// Stores a value into what an expression names: a local, `this`, a field or an
    /// element of one of those.
    pub(crate) fn write_place(
        &mut self,
        frame: &mut Frame<'ast>,
        target: &'ast Expression<'ast, 'ast>,
        value: Value<'ast>,
    ) -> R<'ast, ()> {
        match target {
            Expression::Identifier(name) => match self.resolution(frame.file, &name.span) {
                Some(Resolution::Local(id)) => {
                    frame.locals.insert(id, value);
                    Ok(())
                }
                _ => self.fail(EvalErrorKind::NotEvaluable, frame.file, &name.span),
            },
            Expression::This(_) => {
                frame.this = Some(value);
                Ok(())
            }
            Expression::Parenthesized(inner) => match &inner.inner {
                Ok(inner) => self.write_place(frame, inner, value),
                Err(()) => self.fail(EvalErrorKind::NotEvaluable, frame.file, &inner.span),
            },
            Expression::Member(member) => {
                let Ok(name) = &member.member else {
                    return self.fail(EvalErrorKind::NotEvaluable, frame.file, &member.span);
                };
                let field = match self.resolution(frame.file, &name.span) {
                    Some(Resolution::Symbol(field))
                        if self.a.table.symbol(field).kind == SymbolKind::Field =>
                    {
                        field
                    }
                    _ => return self.fail(EvalErrorKind::NotEvaluable, frame.file, &member.span),
                };
                let index = self.field_index(field);
                let mut owner = self.expression(frame, &member.target)?;
                match (&mut owner, index) {
                    (Value::Struct(owner), Some(index)) => {
                        let owner = Arc::make_mut(owner);
                        match owner.fields.get_mut(index) {
                            Some(slot) => *slot = value,
                            None => return self.fail(EvalErrorKind::NotEvaluable, frame.file, &member.span),
                        }
                    }
                    _ => return self.fail(EvalErrorKind::NotEvaluable, frame.file, &member.span),
                }
                self.write_place(frame, &member.target, owner)
            }
            Expression::Index(index) => {
                let Ok(position) = &index.index else {
                    return self.fail(EvalErrorKind::NotEvaluable, frame.file, &index.span);
                };
                let position_span = position.span();
                let position = self.expression(frame, position)?;
                let mut owner = self.expression(frame, &index.target)?;
                let (Value::Array(values), Some(position)) = (&mut owner, position.as_int()) else {
                    return self.fail(EvalErrorKind::NotEvaluable, frame.file, &index.span);
                };
                let len = values.len();
                match usize::try_from(position).ok().filter(|position| *position < len) {
                    Some(position) => Arc::make_mut(values)[position] = value,
                    None => {
                        return self.fail(
                            EvalErrorKind::IndexOutOfBounds { index: position, len },
                            frame.file,
                            &position_span,
                        );
                    }
                }
                self.write_place(frame, &index.target, owner)
            }
            _ => self.fail(EvalErrorKind::NotEvaluable, frame.file, &target.span()),
        }
    }
}

/// `x` in `x.f(...)` / `x.f::<T>(...)`.
fn method_target<'ast>(callee: &'ast Expression<'ast, 'ast>) -> Option<&'ast Expression<'ast, 'ast>> {
    match callee {
        Expression::Member(member) => Some(&member.target),
        Expression::GenericArguments(expression) => method_target(&expression.target),
        Expression::Parenthesized(inner) => inner.inner.as_ref().ok().and_then(method_target),
        _ => None,
    }
}

/// Whether an expression names something that can be written to.
fn is_place(expression: &Expression) -> bool {
    match expression {
        Expression::Identifier(_) | Expression::This(_) => true,
        Expression::Member(member) => is_place(&member.target),
        Expression::Index(index) => is_place(&index.target),
        Expression::Parenthesized(inner) => inner.inner.as_ref().is_ok_and(is_place),
        _ => false,
    }
}
