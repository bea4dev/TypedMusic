//! Member lookup and bounds: what a value of some type offers.
//!
//! [`TypeSystem`] is a read-only view over the symbol table and the resolved signatures.
//! Everything that asks "does this type have a `transpose`?" or "does `T` implement
//! `ChordTheory`?" asks it, so the body checker and the conformance checks agree.
//!
//! What a type offers comes from two places:
//! - a named type's own members: fields, functions and associated types, with its generic
//!   arguments substituted in;
//! - the interfaces it is bounded by: for a named type, the ones it declares
//!   (`type X: A + B`) and their super interfaces, which contribute default methods; for
//!   a generic parameter, `This` or a projection, the predicates in scope.

use crate::semantics::resolve::Signatures;
use crate::symbol::{SymbolId, SymbolKind, SymbolTable};
use crate::types::{GenericValue, InterfaceRef, LangItems, Predicate, Substitution, Type};

/// A member found by [`TypeSystem::find_member`].
#[derive(Debug, Clone)]
pub enum Member {
    Field {
        symbol: SymbolId,
        ty: Type,
    },
    Function {
        symbol: SymbolId,
        /// What the generic parameters of the type or interface the function is declared
        /// in stand for, and what `This` is.
        substitution: Substitution,
    },
}

#[derive(Clone, Copy)]
pub struct TypeSystem<'a, 'ast> {
    pub table: &'a SymbolTable<'ast>,
    pub signatures: &'a Signatures,
    pub lang: &'a LangItems,
}

impl<'a, 'ast> TypeSystem<'a, 'ast> {
    /// The type a declaration's own body sees as `This`: `Pair<A, B>` for `type Pair<A, B>`.
    pub fn self_type(&self, symbol: SymbolId) -> Type {
        Type::named_with(symbol, self.generic_values(symbol))
    }

    /// A declaration's generic parameters, as arguments.
    pub fn generic_values(&self, symbol: SymbolId) -> Vec<GenericValue> {
        self.table
            .symbol(symbol)
            .generics
            .iter()
            .map(|param| match self.table.symbol(*param).kind {
                SymbolKind::ConstParameter => {
                    GenericValue::Const(crate::types::ConstValue::Param(*param))
                }
                _ => GenericValue::Type(Type::Param(*param)),
            })
            .collect()
    }

    /// The substitution a named type's arguments make for its declaration's parameters.
    pub fn substitution_for(&self, ty: &Type) -> Substitution {
        match ty {
            Type::Named { symbol, args } => {
                Substitution::from_pairs(&self.table.symbol(*symbol).generics, args)
            }
            _ => Substitution::default(),
        }
    }

    /// An interface and all its super interfaces, arguments substituted, each once.
    pub fn interface_closure(&self, interface: &InterfaceRef) -> Vec<InterfaceRef> {
        let mut out: Vec<InterfaceRef> = Vec::new();
        let mut stack = vec![interface.clone()];
        while let Some(current) = stack.pop() {
            if out.contains(&current) || out.len() > 64 {
                continue;
            }
            let substitution =
                Substitution::from_pairs(&self.table.symbol(current.symbol).generics, &current.args);
            if let Some(signature) = self.signatures.types.get(&current.symbol) {
                for bound in &signature.bounds {
                    stack.push(bound.substitute(&substitution));
                }
            }
            out.push(current);
        }
        out
    }

    /// The interfaces a type is known to implement, super interfaces included.
    pub fn bounds_of(&self, ty: &Type, predicates: &[Predicate]) -> Vec<InterfaceRef> {
        let mut direct: Vec<InterfaceRef> = Vec::new();
        match ty {
            Type::Named { symbol, .. } => {
                if let Some(signature) = self.signatures.types.get(symbol) {
                    let substitution = self.substitution_for(ty);
                    direct.extend(
                        signature
                            .bounds
                            .iter()
                            .map(|bound| bound.substitute(&substitution)),
                    );
                }
            }
            Type::Projection { associated, .. } => {
                if let Some(signature) = self.signatures.associated.get(associated) {
                    direct.extend(signature.bounds.iter().cloned());
                }
            }
            _ => {}
        }
        if !matches!(ty, Type::Named { .. }) {
            for predicate in predicates {
                if predicate.target == *ty {
                    direct.push(predicate.bound.clone());
                }
            }
        }

        let mut out: Vec<InterfaceRef> = Vec::new();
        for bound in direct {
            for interface in self.interface_closure(&bound) {
                if !out.contains(&interface) {
                    out.push(interface);
                }
            }
        }
        out
    }

    /// Whether `ty` implements `interface`. Unknown types are given the benefit of the
    /// doubt: an error has already been reported, or inference has not finished.
    pub fn implements(&self, ty: &Type, interface: &InterfaceRef, predicates: &[Predicate]) -> bool {
        match ty {
            Type::Error | Type::Never | Type::Var(_) => true,
            _ => self
                .bounds_of(ty, predicates)
                .iter()
                .any(|bound| bound.symbol == interface.symbol && args_match(&bound.args, &interface.args)),
        }
    }

    /// A field or function called `name` on a value of type `ty`.
    pub fn find_member(&self, ty: &Type, name: &str, predicates: &[Predicate]) -> Option<Member> {
        if let Type::Named { symbol, .. } = ty {
            let kind = self.table.symbol(*symbol).kind;
            if matches!(kind, SymbolKind::Type | SymbolKind::Enum)
                && let Some(member) = self.table.member(*symbol, name)
            {
                let substitution = self.substitution_for(ty).with_this(ty.clone());
                match self.table.symbol(member).kind {
                    SymbolKind::Field => {
                        let field_type = self
                            .signatures
                            .fields
                            .get(&member)
                            .cloned()
                            .unwrap_or(Type::Error);
                        return Some(Member::Field {
                            symbol: member,
                            ty: self.normalize(&field_type.substitute(&substitution)),
                        });
                    }
                    SymbolKind::Function => {
                        return Some(Member::Function {
                            symbol: member,
                            substitution,
                        });
                    }
                    _ => {}
                }
            }
        }

        for interface in self.bounds_of(ty, predicates) {
            if let Some(member) = self.table.member(interface.symbol, name)
                && self.table.symbol(member).kind == SymbolKind::Function
            {
                let substitution = Substitution::from_pairs(
                    &self.table.symbol(interface.symbol).generics,
                    &interface.args,
                )
                .with_this(ty.clone());
                return Some(Member::Function {
                    symbol: member,
                    substitution,
                });
            }
        }
        None
    }

    /// Every member name a value of type `ty` offers, for "did you mean" suggestions.
    pub fn member_names(&self, ty: &Type, predicates: &[Predicate]) -> Vec<&'ast str> {
        let mut names = Vec::new();
        if let Type::Named { symbol, .. } = ty {
            for member in &self.table.symbol(*symbol).members {
                names.push(self.table.symbol(*member).name);
            }
        }
        for interface in self.bounds_of(ty, predicates) {
            for member in &self.table.symbol(interface.symbol).members {
                names.push(self.table.symbol(*member).name);
            }
        }
        names
    }

    /// `ty.name` as a type: an associated type.
    pub fn find_associated(&self, ty: &Type, name: &str, predicates: &[Predicate]) -> Option<Type> {
        if let Type::Named { symbol, .. } = ty
            && let Some(member) = self.table.member(*symbol, name)
            && self.table.symbol(member).kind == SymbolKind::AssociatedType
        {
            let value = self
                .signatures
                .associated
                .get(&member)
                .and_then(|signature| signature.value.clone())
                .unwrap_or(Type::Error);
            let substitution = self.substitution_for(ty).with_this(ty.clone());
            return Some(self.normalize(&value.substitute(&substitution)));
        }

        for interface in self.bounds_of(ty, predicates) {
            if let Some(member) = self.table.member(interface.symbol, name)
                && self.table.symbol(member).kind == SymbolKind::AssociatedType
            {
                let projection = Type::Projection {
                    base: ty.clone().into(),
                    associated: member,
                };
                return Some(self.normalize(&projection));
            }
        }
        None
    }

    /// Replaces each projection on a named type with the type that type chose.
    pub fn normalize(&self, ty: &Type) -> Type {
        ty.map(&mut |part| match part {
            Type::Projection { base, associated } => {
                let base = self.normalize(base);
                if let Type::Named { symbol, .. } = &base {
                    let name = self.table.symbol(*associated).name;
                    if let Some(member) = self.table.member(*symbol, name)
                        && self.table.symbol(member).kind == SymbolKind::AssociatedType
                    {
                        let value = self
                            .signatures
                            .associated
                            .get(&member)
                            .and_then(|signature| signature.value.clone())
                            .unwrap_or(Type::Error);
                        let substitution = self.substitution_for(&base).with_this(base.clone());
                        return Some(self.normalize(&value.substitute(&substitution)));
                    }
                    // a default from the interface
                    if let Some(default) = self
                        .signatures
                        .associated
                        .get(associated)
                        .and_then(|signature| signature.value.clone())
                    {
                        let substitution = Substitution::default().with_this(base.clone());
                        return Some(self.normalize(&default.substitute(&substitution)));
                    }
                    // the type does not choose one: reported as a missing implementation
                    return Some(Type::Error);
                }
                Some(Type::Projection {
                    base: base.into(),
                    associated: *associated,
                })
            }
            _ => None,
        })
    }

    /// Whether values of this type may exist at compile time.
    pub fn is_const_usable(&self, ty: &Type) -> bool {
        match ty {
            Type::Named { symbol, args } => {
                let symbol = self.table.symbol(*symbol);
                symbol.is_const
                    && args.iter().all(|arg| match arg {
                        GenericValue::Type(ty) => self.is_const_usable(ty),
                        GenericValue::Const(_) => true,
                    })
            }
            Type::Function { params, ret } => {
                params.iter().all(|param| self.is_const_usable(param)) && self.is_const_usable(ret)
            }
            _ => true,
        }
    }
}

fn args_match(left: &[GenericValue], right: &[GenericValue]) -> bool {
    left.len() == right.len()
        && left.iter().zip(right).all(|(left, right)| match (left, right) {
            (GenericValue::Type(left), GenericValue::Type(right)) => types_match(left, right),
            (left, right) => left == right,
        })
}

/// Equality that lets errors and inference variables match anything.
pub fn types_match(left: &Type, right: &Type) -> bool {
    match (left, right) {
        (Type::Error | Type::Var(_), _) | (_, Type::Error | Type::Var(_)) => true,
        (
            Type::Named {
                symbol: left_symbol,
                args: left_args,
            },
            Type::Named {
                symbol: right_symbol,
                args: right_args,
            },
        ) => left_symbol == right_symbol && args_match(left_args, right_args),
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
            left_params.len() == right_params.len()
                && left_params
                    .iter()
                    .zip(right_params.iter())
                    .all(|(left, right)| types_match(left, right))
                && types_match(left_ret, right_ret)
        }
        (left, right) => left == right,
    }
}
