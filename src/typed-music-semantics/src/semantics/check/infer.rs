//! Inference variables and unification.
//!
//! One table per body. A variable is either unbound or bound to a type; binding is
//! permanent, so `resolve` just follows the chain. Integer literals get *integral*
//! variables, which unify only with `int`, `rational` and `real` (or another integral
//! variable) and become `int` when nothing else decides -- so `let x: real = 1` works,
//! and `let y = 1` is an `int`.

use crate::types::{GenericValue, LangItems, Type};

#[derive(Debug, Clone)]
enum VarState {
    Unbound { integral: bool },
    Bound(Type),
}

#[derive(Debug, Clone, Default)]
pub(crate) struct InferTable {
    vars: Vec<VarState>,
}

impl InferTable {
    pub fn fresh(&mut self) -> Type {
        self.vars.push(VarState::Unbound { integral: false });
        Type::Var(self.vars.len() as u32 - 1)
    }

    pub fn fresh_integral(&mut self) -> Type {
        self.vars.push(VarState::Unbound { integral: true });
        Type::Var(self.vars.len() as u32 - 1)
    }

    pub fn is_integral(&self, ty: &Type) -> bool {
        matches!(ty, Type::Var(var) if matches!(self.vars[*var as usize], VarState::Unbound { integral: true }))
    }

    /// Follows bound variables at the top of `ty`.
    pub fn shallow(&self, ty: &Type) -> Type {
        let mut current = ty.clone();
        while let Type::Var(var) = current {
            match &self.vars[var as usize] {
                VarState::Bound(bound) => current = bound.clone(),
                VarState::Unbound { .. } => break,
            }
        }
        current
    }

    /// Replaces every bound variable inside `ty`.
    pub fn resolve(&self, ty: &Type) -> Type {
        ty.map(&mut |part| match part {
            Type::Var(_) => {
                let shallow = self.shallow(part);
                if matches!(shallow, Type::Var(_)) {
                    Some(shallow)
                } else {
                    Some(self.resolve(&shallow))
                }
            }
            _ => None,
        })
    }

    /// The type as the outside world sees it: integral variables become `int`, and what
    /// nothing determined becomes an error type.
    pub fn finish(&self, ty: &Type, lang: &LangItems) -> Type {
        self.resolve(ty).map(&mut |part| match part {
            Type::Var(_) if self.is_integral(part) => Some(lang.int()),
            Type::Var(_) => Some(Type::Error),
            _ => None,
        })
    }

    /// Makes an unbound integral variable `int`, so that a member lookup on `1` works.
    pub fn default_integral(&mut self, ty: &Type, lang: &LangItems) -> Type {
        let shallow = self.shallow(ty);
        if let Type::Var(var) = shallow
            && self.is_integral(&shallow)
        {
            self.vars[var as usize] = VarState::Bound(lang.int());
            return lang.int();
        }
        shallow
    }

    pub fn snapshot(&self) -> InferTable {
        self.clone()
    }

    pub fn rollback(&mut self, snapshot: InferTable) {
        *self = snapshot;
    }

    /// Makes two types equal, binding variables as needed. On failure some variables
    /// may already be bound; the caller reports the mismatch and carries on.
    pub fn unify(&mut self, left: &Type, right: &Type, lang: &LangItems) -> Result<(), ()> {
        let left = self.shallow(left);
        let right = self.shallow(right);
        match (&left, &right) {
            (Type::Error, _) | (_, Type::Error) | (Type::Never, _) | (_, Type::Never) => Ok(()),
            (Type::Var(a), Type::Var(b)) if a == b => Ok(()),
            (Type::Var(a), Type::Var(b)) => {
                let a_integral = self.is_integral(&left);
                let b_integral = self.is_integral(&right);
                // keep the integral flag on whichever survives
                if a_integral && !b_integral {
                    self.vars[*b as usize] = VarState::Bound(left.clone());
                } else {
                    self.vars[*a as usize] = VarState::Bound(right.clone());
                }
                Ok(())
            }
            (Type::Var(var), other) | (other, Type::Var(var)) => {
                let integral = matches!(self.vars[*var as usize], VarState::Unbound { integral: true });
                if integral && !lang.is_numeric(other) {
                    return Err(());
                }
                if other.contains_var(*var) {
                    return Err(());
                }
                self.vars[*var as usize] = VarState::Bound(other.clone());
                Ok(())
            }
            (
                Type::Named {
                    symbol: left_symbol,
                    args: left_args,
                },
                Type::Named {
                    symbol: right_symbol,
                    args: right_args,
                },
            ) => {
                if left_symbol != right_symbol || left_args.len() != right_args.len() {
                    return Err(());
                }
                let mut result = Ok(());
                for (left, right) in left_args.iter().zip(right_args.iter()) {
                    let step = match (left, right) {
                        (GenericValue::Type(left), GenericValue::Type(right)) => {
                            self.unify(left, right, lang)
                        }
                        (GenericValue::Const(left), GenericValue::Const(right)) => {
                            if left == right
                                || matches!(left, crate::types::ConstValue::Error)
                                || matches!(right, crate::types::ConstValue::Error)
                            {
                                Ok(())
                            } else {
                                Err(())
                            }
                        }
                        _ => Err(()),
                    };
                    if step.is_err() {
                        result = Err(());
                    }
                }
                result
            }
            (
                Type::Function {
                    params: left_params,
                    ret: left_ret,
                },
                Type::Function {
                    params: right_params,
                    ret: right_ret,
                },
            ) => {
                if left_params.len() != right_params.len() {
                    return Err(());
                }
                let mut result = Ok(());
                for (left, right) in left_params.iter().zip(right_params.iter()) {
                    if self.unify(left, right, lang).is_err() {
                        result = Err(());
                    }
                }
                if self.unify(left_ret, right_ret, lang).is_err() {
                    result = Err(());
                }
                result
            }
            (
                Type::Projection {
                    base: left_base,
                    associated: left_associated,
                },
                Type::Projection {
                    base: right_base,
                    associated: right_associated,
                },
            ) if left_associated == right_associated => self.unify(left_base, right_base, lang),
            (left, right) if left == right => Ok(()),
            _ => Err(()),
        }
    }
}
