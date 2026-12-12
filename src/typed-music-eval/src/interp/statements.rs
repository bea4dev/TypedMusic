//! Blocks and statements.

use std::sync::Arc;

use typed_music_parser::ast::{AssignmentOperator, BinaryOperator, Block, Statement};

use super::{Flow, Frame, Interp, R};
use crate::error::EvalErrorKind;
use crate::value::Value;

impl<'a, 'ast> Interp<'a, 'ast> {
    /// A block's value is its last statement, when that is an expression.
    pub(crate) fn block(&mut self, frame: &mut Frame<'ast>, block: &'ast Block<'ast, 'ast>) -> R<'ast, Value<'ast>> {
        let mut value = Value::Unit;
        for (index, statement) in block.statements.iter().enumerate() {
            let last = index + 1 == block.statements.len();
            match statement {
                Statement::Expression(expression) if last => {
                    value = self.expression(frame, expression)?;
                }
                statement => self.statement(frame, statement)?,
            }
        }
        Ok(value)
    }

    fn statement(&mut self, frame: &mut Frame<'ast>, statement: &'ast Statement<'ast, 'ast>) -> R<'ast, ()> {
        match statement {
            Statement::Binding(binding) => {
                let Ok(expression) = &binding.value else {
                    return self.fail(EvalErrorKind::NotEvaluable, frame.file, &binding.span);
                };
                let value = self.expression(frame, expression)?;
                if let Ok(name) = &binding.name
                    && let Some(id) = self.local(frame, &name.span)
                {
                    frame.locals.insert(id, value);
                }
                Ok(())
            }
            // called through its symbol; it captures nothing
            Statement::Function(_) => Ok(()),
            Statement::Return(statement) => {
                let value = match &statement.value {
                    Some(value) => self.expression(frame, value)?,
                    None => Value::Unit,
                };
                Err(Flow::Return(value))
            }
            Statement::Break(_) => Err(Flow::Break),
            Statement::Continue(_) => Err(Flow::Continue),
            Statement::While(statement) => {
                let (Ok(condition), Ok(body)) = (&statement.condition, statement.body) else {
                    return self.fail(EvalErrorKind::NotEvaluable, frame.file, &statement.span);
                };
                while self.condition(frame, condition)? {
                    self.tick(frame.file, &statement.span)?;
                    match self.block(frame, body) {
                        Ok(_) | Err(Flow::Continue) => {}
                        Err(Flow::Break) => break,
                        Err(other) => return Err(other),
                    }
                }
                Ok(())
            }
            Statement::For(statement) => {
                let (Ok(iterable), Ok(body)) = (&statement.iterable, statement.body) else {
                    return self.fail(EvalErrorKind::NotEvaluable, frame.file, &statement.span);
                };
                let variable = match &statement.variable {
                    Ok(variable) => self.local(frame, &variable.span),
                    Err(()) => None,
                };
                let iterable = self.expression(frame, iterable)?;
                let items: Arc<Vec<Value<'ast>>> = match iterable {
                    Value::Array(values) => values,
                    Value::Range(start, end) => {
                        // walked lazily: a long range need not be built
                        let mut current = start;
                        while current < end {
                            self.tick(frame.file, &statement.span)?;
                            if let Some(id) = variable {
                                frame.locals.insert(id, Value::Int(current));
                            }
                            match self.block(frame, body) {
                                Ok(_) | Err(Flow::Continue) => {}
                                Err(Flow::Break) => break,
                                Err(other) => return Err(other),
                            }
                            current += 1;
                        }
                        return Ok(());
                    }
                    _ => return self.fail(EvalErrorKind::NotEvaluable, frame.file, &statement.span),
                };
                for item in items.iter() {
                    self.tick(frame.file, &statement.span)?;
                    if let Some(id) = variable {
                        frame.locals.insert(id, item.clone());
                    }
                    match self.block(frame, body) {
                        Ok(_) | Err(Flow::Continue) => {}
                        Err(Flow::Break) => break,
                        Err(other) => return Err(other),
                    }
                }
                Ok(())
            }
            Statement::Assignment(statement) => {
                let Ok(value) = &statement.value else {
                    return self.fail(EvalErrorKind::NotEvaluable, frame.file, &statement.span);
                };
                let operator = match statement.operator.value {
                    AssignmentOperator::Assign => None,
                    AssignmentOperator::AddAssign => Some(BinaryOperator::Add),
                    AssignmentOperator::SubtractAssign => Some(BinaryOperator::Subtract),
                    AssignmentOperator::MultiplyAssign => Some(BinaryOperator::Multiply),
                    AssignmentOperator::DivideAssign => Some(BinaryOperator::Divide),
                };
                let value = match operator {
                    None => self.expression(frame, value)?,
                    Some(operator) => {
                        let current = self.expression(frame, &statement.target)?;
                        let value = self.expression(frame, value)?;
                        let result = self.operate(operator, &current, &value, frame.file, &statement.span)?;
                        // `x /= 2` on a `rational` stays one; on `int`s the checker
                        // allows only what keeps the type
                        result
                    }
                };
                self.write_place(frame, &statement.target, value)
            }
            Statement::Expression(expression) => {
                self.expression(frame, expression)?;
                Ok(())
            }
        }
    }
}
