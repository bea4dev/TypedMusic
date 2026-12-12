//! `match` and patterns.

use std::collections::HashMap;
use std::ops::Range;

use typed_music_parser::ast::{Literal, MatchExpression, Pattern};
use typed_music_semantics::{LocalId, Resolution, SymbolKind};

use super::{Frame, Interp, R};
use crate::error::EvalErrorKind;
use crate::value::Value;

impl<'a, 'ast> Interp<'a, 'ast> {
    pub(crate) fn match_expression(
        &mut self,
        frame: &mut Frame<'ast>,
        expression: &'ast MatchExpression<'ast, 'ast>,
    ) -> R<'ast, Value<'ast>> {
        let (Ok(scrutinee), Ok(arms)) = (&expression.scrutinee, expression.arms) else {
            return self.fail(EvalErrorKind::NotEvaluable, frame.file, &expression.span);
        };
        let value = self.expression(frame, scrutinee)?;
        for arm in arms {
            let mut bound = Vec::new();
            if !self.pattern_matches(frame, &arm.pattern, &value, &mut bound)? {
                continue;
            }
            // names bound by a later alternative of `A | B` are declared where the first
            // alternative binds them
            let mut by_name: HashMap<&str, LocalId> = HashMap::new();
            self.binding_ids(frame, &arm.pattern, &mut by_name);
            for (name, span, value) in bound {
                let id = self.local(frame, &span).or_else(|| by_name.get(name).copied());
                if let Some(id) = id {
                    frame.locals.insert(id, value);
                }
            }
            return match &arm.value {
                Ok(body) => self.expression(frame, body),
                Err(()) => self.fail(EvalErrorKind::NotEvaluable, frame.file, &arm.span),
            };
        }
        // the checker makes matches exhaustive; only reached despite its errors
        self.fail(EvalErrorKind::NotEvaluable, frame.file, &expression.span)
    }

    fn pattern_matches(
        &mut self,
        frame: &mut Frame<'ast>,
        pattern: &'ast Pattern<'ast, 'ast>,
        value: &Value<'ast>,
        bound: &mut Vec<(&'ast str, Range<usize>, Value<'ast>)>,
    ) -> R<'ast, bool> {
        match pattern {
            Pattern::Literal {
                minus,
                literal,
                span,
            } => {
                let mut expected = self.literal(frame, literal)?;
                if minus.is_some() {
                    let zero = Value::Int(0);
                    expected = match expected {
                        Value::Real(value) => Value::Real(-value),
                        other => self.operate(
                            typed_music_parser::ast::BinaryOperator::Subtract,
                            &zero,
                            &other,
                            frame.file,
                            span,
                        )?,
                    };
                }
                if let (Literal::Integer(_), Value::Real(_)) = (literal, value) {
                    return Ok(expected.as_real() == value.as_real());
                }
                Ok(expected == *value)
            }
            Pattern::Path { path, fields, .. } => {
                let Some(last) = path.segments.last() else {
                    return Ok(false);
                };
                let variant = match self.resolution(frame.file, &last.span) {
                    Some(Resolution::Symbol(symbol))
                        if self.a.table.symbol(symbol).kind == SymbolKind::Variant =>
                    {
                        Some(symbol)
                    }
                    _ => None,
                };
                let Some(variant) = variant else {
                    // a binding, or `_`
                    if last.value != "_" {
                        bound.push((last.value, last.span.clone(), value.clone()));
                    }
                    return Ok(true);
                };
                let Value::Enum(actual) = value else {
                    return Ok(false);
                };
                if actual.variant != variant {
                    return Ok(false);
                }
                for (field, payload) in fields.iter().flat_map(|fields| fields.iter()).zip(&actual.payload) {
                    if !self.pattern_matches(frame, field, payload, bound)? {
                        return Ok(false);
                    }
                }
                Ok(true)
            }
            Pattern::Or { alternatives, .. } => {
                for alternative in alternatives.iter() {
                    let mut own = Vec::new();
                    if self.pattern_matches(frame, alternative, value, &mut own)? {
                        bound.extend(own);
                        return Ok(true);
                    }
                }
                Ok(false)
            }
        }
    }

    /// The local each name of a pattern binds, from wherever the checker declared it.
    fn binding_ids(&self, frame: &Frame<'ast>, pattern: &'ast Pattern<'ast, 'ast>, out: &mut HashMap<&'ast str, LocalId>) {
        match pattern {
            Pattern::Literal { .. } => {}
            Pattern::Path { path, fields, .. } => {
                if let ([single], None) = (path.segments, fields)
                    && let Some(id) = self.local(frame, &single.span)
                {
                    out.entry(single.value).or_insert(id);
                }
                for field in fields.iter().flat_map(|fields| fields.iter()) {
                    self.binding_ids(frame, field, out);
                }
            }
            Pattern::Or { alternatives, .. } => {
                for alternative in alternatives.iter() {
                    self.binding_ids(frame, alternative, out);
                }
            }
        }
    }
}
