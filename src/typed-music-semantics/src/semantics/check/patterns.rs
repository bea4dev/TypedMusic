//! `match`: patterns, bindings and exhaustiveness.
//!
//! The exhaustiveness check is deliberately shallow: an enum match must name every
//! variant (a variant with payload patterns counts only if they cannot fail), a `bool`
//! match both values; anything else needs a wildcard or a binding.

use std::collections::HashSet;
use std::ops::Range;

use typed_music_parser::ast::{Literal, MatchExpression, Pattern};

use super::{Checker, Expect, Resolution};
use crate::error::SemanticErrorKind;
use crate::semantics::resolve::closest_name;
use crate::symbol::{SymbolId, SymbolKind};
use crate::types::Type;

/// What the arms so far cover.
#[derive(Default)]
struct Coverage {
    everything: bool,
    variants: HashSet<SymbolId>,
    bools: [bool; 2],
}

impl<'c, 'a, 'ast> Checker<'c, 'a, 'ast> {
    pub(super) fn check_match(&mut self, expression: &'ast MatchExpression<'ast, 'ast>, expect: Expect) -> Type {
        let scrutinee = match &expression.scrutinee {
            Ok(scrutinee) => self.check_expression(scrutinee, Expect::None),
            Err(()) => Type::Error,
        };
        let arm_expect = match &expect {
            Expect::None => Expect::Type(self.infer.fresh()),
            other => other.clone(),
        };

        let mut coverage = Coverage::default();
        let mut all_never = true;
        let arms = expression.arms.as_deref().unwrap_or(&[]);
        for arm in arms {
            let scrutinee_type = self.settle(&scrutinee);
            if coverage.everything {
                self.error(SemanticErrorKind::UnreachablePattern, arm.pattern.span());
            }
            let mut bindings = Vec::new();
            self.check_pattern(&arm.pattern, &scrutinee_type, &mut bindings);
            self.cover(&arm.pattern, &scrutinee_type, &mut coverage);

            self.scopes.push(Vec::new());
            let mut seen: HashSet<String> = HashSet::new();
            for (name, span, ty) in bindings {
                if !seen.insert(name.clone()) {
                    self.error(SemanticErrorKind::DuplicateBinding { name: name.clone() }, span.clone());
                }
                self.declare_local(&name, &span, false, ty);
            }
            let ty = match &arm.value {
                Ok(value) => self.check_expression(value, arm_expect.clone()),
                Err(()) => Type::Error,
            };
            if !matches!(self.infer.shallow(&ty), Type::Never) {
                all_never = false;
            }
            self.scopes.pop();
        }

        if expression.arms.is_ok() {
            let scrutinee_type = self.settle(&scrutinee);
            let missing = self.missing_cases(&scrutinee_type, &coverage);
            if !missing.is_empty() {
                self.error(
                    SemanticErrorKind::NonExhaustiveMatch { missing },
                    expression.match_keyword.clone(),
                );
            }
        }

        let ty = if all_never && !arms.is_empty() {
            Type::Never
        } else {
            match arm_expect {
                Expect::Type(ty) => ty,
                _ => self.cx.lang.unit(),
            }
        };
        self.record_type(&expression.span, &ty);
        ty
    }

    /// Checks a pattern against the scrutinee type, collecting the names it binds.
    fn check_pattern(
        &mut self,
        pattern: &'ast Pattern<'ast, 'ast>,
        expected: &Type,
        bindings: &mut Vec<(String, Range<usize>, Type)>,
    ) {
        match pattern {
            Pattern::Literal {
                minus,
                literal,
                span,
            } => {
                let ty = match literal {
                    Literal::Integer(_) | Literal::Real(_) => {
                        self.check_literal(literal, &Expect::Type(expected.clone()))
                    }
                    other => self.check_literal(other, &Expect::None),
                };
                if minus.is_some() {
                    let shallow = self.infer.shallow(&ty);
                    if !self.infer.is_integral(&shallow) && !self.cx.lang.is_numeric(&shallow) {
                        self.error(
                            SemanticErrorKind::InvalidOperand {
                                operator: "-",
                                ty: self.display(&ty),
                            },
                            span.clone(),
                        );
                    }
                }
                self.unify(expected, &ty, span);
            }
            Pattern::Path { path, fields, span } => {
                let segments = path.segments;
                // `_` and plain names bind, unless the name is a variant of the enum
                if let ([single], None) = (segments, fields)
                    && self.variant_of(expected, single.value).is_none()
                {
                    if single.value != "_" {
                        bindings.push((single.value.to_string(), single.span.clone(), expected.clone()));
                    }
                    return;
                }

                let Some((variant, enum_type)) = self.resolve_variant_pattern(path, expected) else {
                    for field in fields.iter().flat_map(|fields| fields.iter()) {
                        self.check_pattern(field, &Type::Error, bindings);
                    }
                    return;
                };
                self.unify(expected, &enum_type, span);

                let substitution = self.cx.system().substitution_for(&self.settle(&enum_type));
                let payload: Vec<Type> = self
                    .cx
                    .signatures
                    .variants
                    .get(&variant)
                    .cloned()
                    .unwrap_or_default()
                    .iter()
                    .map(|ty| ty.substitute(&substitution))
                    .collect();
                let written = fields.map(|fields| fields.len()).unwrap_or(0);
                if written != payload.len() {
                    self.error(
                        SemanticErrorKind::VariantFieldCountMismatch {
                            expected: payload.len(),
                            found: written,
                        },
                        span.clone(),
                    );
                }
                for (index, field) in fields.iter().flat_map(|fields| fields.iter()).enumerate() {
                    let ty = payload.get(index).cloned().unwrap_or(Type::Error);
                    self.check_pattern(field, &ty, bindings);
                }
            }
            Pattern::Or { alternatives, span } => {
                let mut first: Option<Vec<(String, Range<usize>, Type)>> = None;
                for alternative in alternatives.iter() {
                    let mut own = Vec::new();
                    self.check_pattern(alternative, expected, &mut own);
                    match &first {
                        None => first = Some(own),
                        Some(first) => {
                            let names = |list: &Vec<(String, Range<usize>, Type)>| {
                                let mut names: Vec<String> =
                                    list.iter().map(|(name, _, _)| name.clone()).collect();
                                names.sort();
                                names
                            };
                            if names(first) != names(&own) {
                                self.error(SemanticErrorKind::OrPatternBindingMismatch, span.clone());
                            } else {
                                for (name, binding_span, ty) in &own {
                                    if let Some((_, _, first_type)) =
                                        first.iter().find(|(first_name, _, _)| first_name == name)
                                    {
                                        let first_type = first_type.clone();
                                        self.unify(&first_type, ty, binding_span);
                                    }
                                }
                            }
                        }
                    }
                }
                bindings.extend(first.unwrap_or_default());
            }
        }
    }

    /// The variant of the scrutinee's enum called `name`, if the scrutinee is an enum.
    fn variant_of(&self, scrutinee: &Type, name: &str) -> Option<SymbolId> {
        let ty = self.infer.shallow(scrutinee);
        let Type::Named { symbol, .. } = ty else {
            return None;
        };
        if self.cx.table.symbol(symbol).kind != SymbolKind::Enum {
            return None;
        }
        self.cx.table.member(symbol, name)
    }

    /// `Mode.Major` / `Some` (a variant of the scrutinee's enum): the variant and its enum
    /// type, generic arguments to be inferred.
    fn resolve_variant_pattern(
        &mut self,
        path: &'ast typed_music_parser::ast::Path<'ast, 'ast>,
        scrutinee: &Type,
    ) -> Option<(SymbolId, Type)> {
        let (last, init) = path.segments.split_last()?;
        if init.is_empty() {
            let scrutinee = self.infer.shallow(scrutinee);
            if let Some(variant) = self.variant_of(&scrutinee, last.value) {
                self.record_resolution(&last.span, Resolution::Symbol(variant));
                return Some((variant, scrutinee));
            }
            self.error(
                SemanticErrorKind::NotAVariant {
                    name: last.value.to_string(),
                },
                last.span.clone(),
            );
            return None;
        }
        if init.len() > 1 {
            self.error(
                SemanticErrorKind::NotAVariant {
                    name: path
                        .segments
                        .iter()
                        .map(|segment| segment.value)
                        .collect::<Vec<_>>()
                        .join("."),
                },
                path.span.clone(),
            );
            return None;
        }

        let enum_symbol = self.lookup_type_symbol(init[0].value, &init[0].span)?;
        let table = self.cx.table;
        if table.symbol(enum_symbol).kind != SymbolKind::Enum {
            self.error(
                SemanticErrorKind::NotAVariant {
                    name: format!("{}.{}", init[0].value, last.value),
                },
                path.span.clone(),
            );
            return None;
        }
        let Some(variant) = table.member(enum_symbol, last.value) else {
            let names = table
                .symbol(enum_symbol)
                .members
                .iter()
                .map(|member| table.symbol(*member).name);
            self.error(
                SemanticErrorKind::UnknownVariant {
                    ty: table.symbol(enum_symbol).name.to_string(),
                    name: last.value.to_string(),
                    suggestion: closest_name(last.value, names),
                },
                last.span.clone(),
            );
            return None;
        };
        self.record_resolution(&last.span, Resolution::Symbol(variant));
        let enum_type = self.complete_type_operand(Type::named(enum_symbol), true);
        Some((variant, enum_type))
    }

    /// Adds what one arm's pattern covers.
    fn cover(&self, pattern: &Pattern, scrutinee: &Type, coverage: &mut Coverage) {
        match pattern {
            Pattern::Literal {
                literal: Literal::Bool(value),
                ..
            } => coverage.bools[value.value as usize] = true,
            Pattern::Literal { .. } => {}
            Pattern::Path { path, fields, .. } => {
                let last = path.segments.last().map(|segment| segment.value).unwrap_or("_");
                let variant = match path.segments.len() {
                    1 => self.variant_of(scrutinee, last),
                    _ => {
                        let ty = self.infer.shallow(scrutinee);
                        match ty {
                            Type::Named { symbol, .. } => self.cx.table.member(symbol, last),
                            _ => None,
                        }
                    }
                };
                match variant {
                    Some(variant) => {
                        let irrefutable = fields
                            .iter()
                            .flat_map(|fields| fields.iter())
                            .all(|field| self.irrefutable(field, scrutinee));
                        if irrefutable {
                            coverage.variants.insert(variant);
                        }
                    }
                    None if path.segments.len() == 1 && fields.is_none() => {
                        coverage.everything = true;
                    }
                    None => {}
                }
            }
            Pattern::Or { alternatives, .. } => {
                for alternative in alternatives.iter() {
                    self.cover(alternative, scrutinee, coverage);
                }
            }
        }
    }

    fn irrefutable(&self, pattern: &Pattern, scrutinee: &Type) -> bool {
        match pattern {
            Pattern::Path {
                path, fields: None, ..
            } if path.segments.len() == 1 => {
                // a payload pattern is checked against the payload type, which a plain
                // name binds unless it names a variant
                let _ = scrutinee;
                true
            }
            Pattern::Or { alternatives, .. } => {
                alternatives.iter().any(|alternative| self.irrefutable(alternative, scrutinee))
            }
            _ => false,
        }
    }

    fn missing_cases(&self, scrutinee: &Type, coverage: &Coverage) -> Vec<String> {
        if coverage.everything {
            return Vec::new();
        }
        let table = self.cx.table;
        match scrutinee {
            Type::Error | Type::Never | Type::Var(_) => Vec::new(),
            Type::Named { symbol, .. } if table.symbol(*symbol).kind == SymbolKind::Enum => table
                .symbol(*symbol)
                .members
                .iter()
                .filter(|variant| !coverage.variants.contains(variant))
                .map(|variant| format!("{}.{}", table.symbol(*symbol).name, table.symbol(*variant).name))
                .collect(),
            Type::Named { symbol, .. } if *symbol == self.cx.lang.bool => {
                let mut missing = Vec::new();
                if !coverage.bools[0] {
                    missing.push("false".to_string());
                }
                if !coverage.bools[1] {
                    missing.push("true".to_string());
                }
                missing
            }
            _ => vec!["_".to_string()],
        }
    }
}
