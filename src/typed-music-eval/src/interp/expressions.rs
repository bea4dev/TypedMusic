//! Expressions.

use std::cmp::Ordering;
use std::collections::HashMap;
use std::sync::Arc;

use typed_music_parser::ast::{
    BinaryExpression, BinaryOperator, ElseBranch, Expression, IfExpression, IndexExpression,
    MemberExpression, NewExpression, UnaryExpression, UnaryOperator,
};
use typed_music_semantics::types::{ConstValue, GenericValue};
use typed_music_semantics::{Rational, Resolution, SymbolKind, Type};

use super::{Frame, Interp, R};
use crate::error::EvalErrorKind;
use crate::value::{Closure, EnumValue, FunctionValue, StructValue, Value};

impl<'a, 'ast> Interp<'a, 'ast> {
    pub(crate) fn expression(
        &mut self,
        frame: &mut Frame<'ast>,
        expression: &'ast Expression<'ast, 'ast>,
    ) -> R<'ast, Value<'ast>> {
        let span = expression.span();
        self.tick(frame.file, &span)?;
        match expression {
            Expression::Literal(literal) => self.literal(frame, literal),
            Expression::Identifier(name) => self.identifier(frame, name.value, &name.span),
            Expression::This(span) => match &frame.this {
                Some(this) => Ok(this.clone()),
                None => self.fail(EvalErrorKind::NotEvaluable, frame.file, span),
            },
            Expression::ThisType(span) => self.fail(EvalErrorKind::NotEvaluable, frame.file, span),
            Expression::Parenthesized(inner) => match &inner.inner {
                Ok(inner) => self.expression(frame, inner),
                Err(()) => self.fail(EvalErrorKind::NotEvaluable, frame.file, &span),
            },
            Expression::Array(array) => {
                let mut values = Vec::with_capacity(array.elements.len());
                for element in array.elements {
                    values.push(self.expression(frame, element)?);
                }
                Ok(Value::array(values))
            }
            Expression::Map(map) => {
                let mut entries = Vec::with_capacity(map.entries.len());
                for entry in map.entries {
                    let key = self.expression(frame, &entry.key)?;
                    let value = match &entry.value {
                        Ok(value) => self.expression(frame, value)?,
                        Err(()) => return self.fail(EvalErrorKind::NotEvaluable, frame.file, &entry.span),
                    };
                    entries.push((key, value));
                }
                Ok(Value::map(entries))
            }
            Expression::New(new) => self.new_value(frame, new),
            Expression::Block(block) => self.block(frame, block),
            Expression::If(expression) => self.if_expression(frame, expression),
            Expression::Match(expression) => self.match_expression(frame, expression),
            Expression::Chords(literal) => self.chords_literal(frame, literal),
            Expression::Phrase(literal) => self.phrase_literal(frame, literal),
            Expression::Lambda(lambda) => Ok(Value::Function(Arc::new(FunctionValue::Closure(Closure {
                lambda,
                file: frame.file,
                locals: Arc::new(frame.locals.clone()),
                this: frame.this.clone().map(Box::new),
                substitution: frame.substitution.clone(),
            })))),
            Expression::Range(range) => {
                let start = self.expression(frame, &range.start)?;
                let end = match &range.end {
                    Ok(end) => self.expression(frame, end)?,
                    Err(()) => return self.fail(EvalErrorKind::NotEvaluable, frame.file, &span),
                };
                match (start.as_int(), end.as_int()) {
                    (Some(start), Some(end)) => Ok(Value::Range(start, end)),
                    _ => self.fail(EvalErrorKind::NotEvaluable, frame.file, &span),
                }
            }
            Expression::Binary(binary) => self.binary(frame, binary),
            Expression::Unary(unary) => self.unary(frame, unary),
            Expression::Call(call) => self.call_expression(frame, call),
            Expression::Member(member) => self.member(frame, member),
            Expression::Index(index) => self.index(frame, index),
            Expression::GenericArguments(expression) => self.expression(frame, &expression.target),
        }
    }

    pub(crate) fn identifier(
        &mut self,
        frame: &mut Frame<'ast>,
        name: &str,
        span: &std::ops::Range<usize>,
    ) -> R<'ast, Value<'ast>> {
        let _ = name;
        match self.resolution(frame.file, span) {
            Some(Resolution::Local(id)) => match frame.locals.get(&id) {
                Some(value) => Ok(value.clone()),
                None => self.fail(EvalErrorKind::NotEvaluable, frame.file, span),
            },
            Some(Resolution::Symbol(symbol)) => {
                let declaration = self.a.table.symbol(symbol);
                match declaration.kind {
                    SymbolKind::Const => self.constant(symbol, frame.file, span),
                    SymbolKind::Function => Ok(Value::Function(Arc::new(FunctionValue::Declared {
                        symbol,
                        substitution: (*frame.substitution).clone(),
                        receiver: None,
                    }))),
                    SymbolKind::ConstParameter => match self.generic_value(frame, symbol) {
                        Some(GenericValue::Const(value)) => self.const_value(frame, &value, span),
                        _ => self.fail(EvalErrorKind::NotEvaluable, frame.file, span),
                    },
                    _ => self.fail(EvalErrorKind::NotEvaluable, frame.file, span),
                }
            }
            None => self.fail(EvalErrorKind::NotEvaluable, frame.file, span),
        }
    }

    /// The value of a const generic argument.
    pub(crate) fn const_value(
        &mut self,
        frame: &mut Frame<'ast>,
        value: &ConstValue,
        span: &std::ops::Range<usize>,
    ) -> R<'ast, Value<'ast>> {
        match value {
            ConstValue::Int(value) => Ok(Value::Int(*value)),
            ConstValue::Bool(value) => Ok(Value::Bool(*value)),
            ConstValue::String(text) => Ok(Value::String(text.clone())),
            ConstValue::Constant(symbol) => self.constant(*symbol, frame.file, span),
            ConstValue::Param(param) => match self.generic_value(frame, *param) {
                Some(GenericValue::Const(inner)) if inner != *value => self.const_value(frame, &inner, span),
                _ => self.fail(EvalErrorKind::NotEvaluable, frame.file, span),
            },
            ConstValue::Error => self.fail(EvalErrorKind::NotEvaluable, frame.file, span),
        }
    }

    /// The type an expression names, when it names one: `Mode`, `This`, `T`, `Pair<int>`.
    pub(crate) fn type_operand(&self, frame: &Frame<'ast>, expression: &'ast Expression<'ast, 'ast>) -> Option<Type> {
        match expression {
            Expression::Identifier(name) => match self.resolution(frame.file, &name.span)? {
                Resolution::Symbol(symbol) => match self.a.table.symbol(symbol).kind {
                    SymbolKind::Type | SymbolKind::Enum | SymbolKind::Interface => {
                        Some(Type::named(symbol))
                    }
                    SymbolKind::Alias => self
                        .a
                        .signatures
                        .aliases
                        .get(&symbol)
                        .map(|ty| ty.substitute(&frame.substitution)),
                    SymbolKind::TypeParameter => match self.generic_value(frame, symbol) {
                        Some(GenericValue::Type(ty)) => Some(ty),
                        _ => Some(Type::Param(symbol)),
                    },
                    _ => None,
                },
                Resolution::Local(_) => None,
            },
            Expression::ThisType(_) => frame.substitution.this.clone(),
            Expression::GenericArguments(expression) => self.type_operand(frame, &expression.target),
            Expression::Parenthesized(inner) => match &inner.inner {
                Ok(inner) => self.type_operand(frame, inner),
                Err(()) => None,
            },
            _ => None,
        }
    }

    fn member(&mut self, frame: &mut Frame<'ast>, member: &'ast MemberExpression<'ast, 'ast>) -> R<'ast, Value<'ast>> {
        let Ok(name) = &member.member else {
            return self.fail(EvalErrorKind::NotEvaluable, frame.file, &member.span);
        };
        let resolved = match self.resolution(frame.file, &name.span) {
            Some(Resolution::Symbol(symbol)) => symbol,
            _ => return self.fail(EvalErrorKind::NotEvaluable, frame.file, &member.span),
        };
        let kind = self.a.table.symbol(resolved).kind;

        if self.type_operand(frame, &member.target).is_some() {
            return match kind {
                SymbolKind::Variant => {
                    let ty = self
                        .type_at(frame, &member.span)
                        .unwrap_or(Type::Error);
                    let has_payload = self
                        .a
                        .signatures
                        .variants
                        .get(&resolved)
                        .is_some_and(|payload| !payload.is_empty());
                    if has_payload {
                        let ty = match &ty {
                            Type::Function { ret, .. } => (**ret).clone(),
                            other => other.clone(),
                        };
                        Ok(Value::Function(Arc::new(FunctionValue::Variant { ty, variant: resolved })))
                    } else {
                        Ok(Value::Enum(Arc::new(EnumValue {
                            ty,
                            variant: resolved,
                            payload: Vec::new(),
                        })))
                    }
                }
                SymbolKind::Function => Ok(Value::Function(Arc::new(FunctionValue::Declared {
                    symbol: resolved,
                    substitution: (*frame.substitution).clone(),
                    receiver: None,
                }))),
                _ => self.fail(EvalErrorKind::NotEvaluable, frame.file, &member.span),
            };
        }

        let target = self.expression(frame, &member.target)?;
        match kind {
            SymbolKind::Field => self.read_field(frame, &target, resolved, &member.span),
            SymbolKind::Function => {
                let ty = self.runtime_type(&target);
                let mut substitution = self.a.system().substitution_for(&ty);
                substitution.this = Some(ty);
                Ok(Value::Function(Arc::new(FunctionValue::Declared {
                    symbol: resolved,
                    substitution,
                    receiver: Some(target),
                })))
            }
            _ => self.fail(EvalErrorKind::NotEvaluable, frame.file, &member.span),
        }
    }

    pub(crate) fn read_field(
        &mut self,
        frame: &Frame<'ast>,
        target: &Value<'ast>,
        field: typed_music_semantics::SymbolId,
        span: &std::ops::Range<usize>,
    ) -> R<'ast, Value<'ast>> {
        let index = self.field_index(field);
        match (target, index) {
            (Value::Struct(value), Some(index)) if index < value.fields.len() => Ok(value.fields[index].clone()),
            _ => self.fail(EvalErrorKind::NotEvaluable, frame.file, span),
        }
    }

    pub(crate) fn new_value(&mut self, frame: &mut Frame<'ast>, new: &'ast NewExpression<'ast, 'ast>) -> R<'ast, Value<'ast>> {
        let ty = match self.type_at(frame, &new.span) {
            Some(ty @ Type::Named { .. }) => ty,
            _ => return self.fail(EvalErrorKind::NotEvaluable, frame.file, &new.span),
        };
        let Some(symbol) = ty.symbol() else {
            return self.fail(EvalErrorKind::NotEvaluable, frame.file, &new.span);
        };
        let Ok(inits) = new.fields else {
            return self.fail(EvalErrorKind::NotEvaluable, frame.file, &new.span);
        };

        // the written values, in the order written
        let mut given: HashMap<typed_music_semantics::SymbolId, Value<'ast>> = HashMap::new();
        for init in inits {
            let field = match self.resolution(frame.file, &init.name.span) {
                Some(Resolution::Symbol(field)) => field,
                _ => return self.fail(EvalErrorKind::NotEvaluable, frame.file, &init.span),
            };
            let Ok(expression) = &init.value else {
                return self.fail(EvalErrorKind::NotEvaluable, frame.file, &init.span);
            };
            let value = self.expression(frame, expression)?;
            given.insert(field, value);
        }

        let substitution = Arc::new(self.a.system().substitution_for(&ty).with_this(ty.clone()));
        let mut fields = Vec::new();
        for field in self.fields_of(symbol) {
            let value = match given.remove(&field) {
                Some(value) => value,
                None => self.field_default(field, substitution.clone())?,
            };
            fields.push(value);
        }
        Ok(Value::Struct(Arc::new(StructValue {
            ty,
            fields,
            origin: None,
        })))
    }

    fn if_expression(&mut self, frame: &mut Frame<'ast>, expression: &'ast IfExpression<'ast, 'ast>) -> R<'ast, Value<'ast>> {
        let Ok(condition) = &expression.condition else {
            return self.fail(EvalErrorKind::NotEvaluable, frame.file, &expression.span);
        };
        let condition = self.expression(frame, condition)?;
        let Some(condition) = condition.as_bool() else {
            return self.fail(EvalErrorKind::NotEvaluable, frame.file, &expression.span);
        };
        if condition {
            match expression.then_block {
                Ok(block) => self.block(frame, block),
                Err(()) => self.fail(EvalErrorKind::NotEvaluable, frame.file, &expression.span),
            }
        } else {
            match &expression.else_branch {
                None => Ok(Value::Unit),
                Some(Ok(ElseBranch::Block(block))) => self.block(frame, block),
                Some(Ok(ElseBranch::If(next))) => self.if_expression(frame, next),
                Some(Err(())) => self.fail(EvalErrorKind::NotEvaluable, frame.file, &expression.span),
            }
        }
    }

    fn index(&mut self, frame: &mut Frame<'ast>, index: &'ast IndexExpression<'ast, 'ast>) -> R<'ast, Value<'ast>> {
        let target = self.expression(frame, &index.target)?;
        let Ok(position) = &index.index else {
            return self.fail(EvalErrorKind::NotEvaluable, frame.file, &index.span);
        };
        let position_span = position.span();
        let position = self.expression(frame, position)?;
        let (Some(values), Some(position)) = (target.as_array(), position.as_int()) else {
            return self.fail(EvalErrorKind::NotEvaluable, frame.file, &index.span);
        };
        match usize::try_from(position).ok().and_then(|position| values.get(position)) {
            Some(value) => Ok(value.clone()),
            None => self.fail(
                EvalErrorKind::IndexOutOfBounds {
                    index: position,
                    len: values.len(),
                },
                frame.file,
                &position_span,
            ),
        }
    }

    fn unary(&mut self, frame: &mut Frame<'ast>, unary: &'ast UnaryExpression<'ast, 'ast>) -> R<'ast, Value<'ast>> {
        let Ok(operand) = &unary.operand else {
            return self.fail(EvalErrorKind::NotEvaluable, frame.file, &unary.span);
        };
        let value = self.expression(frame, operand)?;
        match (unary.operator.value, value) {
            (UnaryOperator::Not, Value::Bool(value)) => Ok(Value::Bool(!value)),
            (UnaryOperator::Negate, Value::Int(value)) => match value.checked_neg() {
                Some(value) => Ok(Value::Int(value)),
                None => self.fail(EvalErrorKind::Overflow, frame.file, &unary.span),
            },
            (UnaryOperator::Negate, Value::Rational(value)) => {
                match Rational::ZERO.checked_sub(value) {
                    Some(value) => Ok(Value::Rational(value)),
                    None => self.fail(EvalErrorKind::Overflow, frame.file, &unary.span),
                }
            }
            (UnaryOperator::Negate, Value::Real(value)) => Ok(Value::Real(-value)),
            _ => self.fail(EvalErrorKind::NotEvaluable, frame.file, &unary.span),
        }
    }

    fn binary(&mut self, frame: &mut Frame<'ast>, binary: &'ast BinaryExpression<'ast, 'ast>) -> R<'ast, Value<'ast>> {
        use BinaryOperator::*;
        let operator = binary.operator.value;
        let Ok(right) = &binary.right else {
            return self.fail(EvalErrorKind::NotEvaluable, frame.file, &binary.span);
        };
        let left = self.expression(frame, &binary.left)?;
        if matches!(operator, LogicalAnd | LogicalOr) {
            let Some(left) = left.as_bool() else {
                return self.fail(EvalErrorKind::NotEvaluable, frame.file, &binary.span);
            };
            if (operator == LogicalAnd) != left {
                return Ok(Value::Bool(left));
            }
            let right = self.expression(frame, right)?;
            return match right.as_bool() {
                Some(right) => Ok(Value::Bool(right)),
                None => self.fail(EvalErrorKind::NotEvaluable, frame.file, &binary.span),
            };
        }
        let right = self.expression(frame, right)?;
        self.operate(operator, &left, &right, frame.file, &binary.span)
    }

    /// `left op right` for evaluated operands. `int` and `rational` mix into `rational`;
    /// `int / int` is a `rational`.
    pub(crate) fn operate(
        &self,
        operator: BinaryOperator,
        left: &Value<'ast>,
        right: &Value<'ast>,
        file: typed_music_semantics::FileId,
        span: &std::ops::Range<usize>,
    ) -> R<'ast, Value<'ast>> {
        use BinaryOperator::*;
        let overflow = || self.error(EvalErrorKind::Overflow, file, span.clone());
        let by_zero = || self.error(EvalErrorKind::DivisionByZero, file, span.clone());
        match operator {
            Equal => return Ok(Value::Bool(left == right)),
            NotEqual => return Ok(Value::Bool(left != right)),
            LessThan | LessThanOrEqual | GreaterThan | GreaterThanOrEqual => {
                let ordering = match (left, right) {
                    (Value::String(a), Value::String(b)) => a.cmp(b),
                    (Value::Note(a), Value::Note(b)) => a.midi().cmp(&b.midi()),
                    (Value::Real(_), _) | (_, Value::Real(_)) => {
                        match (left.as_real(), right.as_real()) {
                            (Some(a), Some(b)) => a.partial_cmp(&b).unwrap_or(Ordering::Equal),
                            _ => return self.fail(EvalErrorKind::NotEvaluable, file, span),
                        }
                    }
                    _ => match (left.as_rational(), right.as_rational()) {
                        (Some(a), Some(b)) => a.cmp(&b),
                        _ => return self.fail(EvalErrorKind::NotEvaluable, file, span),
                    },
                };
                let result = match operator {
                    LessThan => ordering == Ordering::Less,
                    LessThanOrEqual => ordering != Ordering::Greater,
                    GreaterThan => ordering == Ordering::Greater,
                    _ => ordering != Ordering::Less,
                };
                return Ok(Value::Bool(result));
            }
            _ => {}
        }

        match (left, right) {
            (Value::String(a), Value::String(b)) if operator == Add => {
                let mut text = String::with_capacity(a.len() + b.len());
                text.push_str(a);
                text.push_str(b);
                Ok(Value::string(text))
            }
            (Value::Int(a), Value::Int(b)) => {
                let (a, b) = (*a, *b);
                let result = match operator {
                    Add => a.checked_add(b),
                    Subtract => a.checked_sub(b),
                    Multiply => a.checked_mul(b),
                    Remainder => {
                        if b == 0 {
                            return Err(by_zero());
                        }
                        a.checked_rem_euclid(b)
                    }
                    Divide => {
                        if b == 0 {
                            return Err(by_zero());
                        }
                        return match Rational::integer(a).checked_div(Rational::integer(b)) {
                            Some(value) => Ok(Value::Rational(value)),
                            None => Err(overflow()),
                        };
                    }
                    _ => None,
                };
                result.map(Value::Int).ok_or_else(overflow)
            }
            (Value::Real(a), Value::Real(b)) => {
                let (a, b) = (*a, *b);
                let result = match operator {
                    Add => a + b,
                    Subtract => a - b,
                    Multiply => a * b,
                    Divide | Remainder if b == 0.0 => return Err(by_zero()),
                    Divide => a / b,
                    Remainder => a.rem_euclid(b),
                    _ => return self.fail(EvalErrorKind::NotEvaluable, file, span),
                };
                Ok(Value::Real(result))
            }
            _ => {
                let (Some(a), Some(b)) = (left.as_rational(), right.as_rational()) else {
                    return self.fail(EvalErrorKind::NotEvaluable, file, span);
                };
                let result = match operator {
                    Add => a.checked_add(b),
                    Subtract => a.checked_sub(b),
                    Multiply => a.checked_mul(b),
                    Divide => {
                        if b.is_zero() {
                            return Err(by_zero());
                        }
                        a.checked_div(b)
                    }
                    Remainder => {
                        if b.is_zero() {
                            return Err(by_zero());
                        }
                        // a - b * floor(a / b)
                        a.checked_div(b)
                            .map(|quotient| Rational::integer(quotient.floor()))
                            .and_then(|floor| b.checked_mul(floor))
                            .and_then(|product| a.checked_sub(product))
                    }
                    _ => None,
                };
                result.map(Value::Rational).ok_or_else(overflow)
            }
        }
    }

    /// The value as a branch condition or a loop condition.
    pub(crate) fn condition(&mut self, frame: &mut Frame<'ast>, expression: &'ast Expression<'ast, 'ast>) -> R<'ast, bool> {
        let value = self.expression(frame, expression)?;
        match value.as_bool() {
            Some(value) => Ok(value),
            None => Err(self.error(EvalErrorKind::NotEvaluable, frame.file, expression.span())),
        }
    }
}
