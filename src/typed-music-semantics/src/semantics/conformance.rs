//! Declaration-level rules, checked once every signature is known.
//!
//! - A type implements every function and associated type its interfaces require, with
//!   the same receiver, constness and signature (`This` and the interface's generic
//!   arguments substituted).
//! - A `const interface` has only `const` members, and only a `const type` implements it.
//! - Everything a `const` declaration exposes can exist at compile time: the fields of a
//!   `const type`, the payloads of a `const enum`, the parameters and result of a `const
//!   function`.

use std::collections::HashMap;

use typed_music_parser::ast::Mutability;

use crate::error::{SemanticError, SemanticErrorKind};
use crate::semantics::lookup::{TypeSystem, types_match};
use crate::semantics::resolve::interface_functions;
use crate::symbol::{SymbolId, SymbolKind};
use crate::types::{FunctionSignature, GenericValue, Substitution, Type, TypeDisplay};

pub(crate) fn check_conformance(system: TypeSystem, errors: &mut Vec<SemanticError>) {
    let table = system.table;
    for id in table.ids() {
        let symbol = table.symbol(id);
        match symbol.kind {
            SymbolKind::Type => {
                check_implementations(system, id, errors);
                if symbol.is_const {
                    for member in &symbol.members {
                        if table.symbol(*member).kind == SymbolKind::Field
                            && let Some(ty) = system.signatures.fields.get(member)
                        {
                            require_const_usable(system, ty, *member, errors);
                        }
                    }
                }
            }
            SymbolKind::Enum if symbol.is_const => {
                for variant in &symbol.members {
                    for ty in system.signatures.variants.get(variant).into_iter().flatten() {
                        require_const_usable(system, ty, *variant, errors);
                    }
                }
            }
            SymbolKind::Interface if symbol.is_const => {
                for member in interface_functions(table, id) {
                    if !table.symbol(member).is_const {
                        let member_symbol = table.symbol(member);
                        errors.push(SemanticError::new(
                            SemanticErrorKind::ConstInterfaceMemberNotConst {
                                member: member_symbol.name.to_string(),
                            },
                            member_symbol.file,
                            member_symbol.span.clone(),
                        ));
                    }
                }
            }
            SymbolKind::Function if symbol.is_const => {
                if let Some(signature) = system.signatures.functions.get(&id) {
                    for param in &signature.params {
                        require_const_usable(system, &param.ty, id, errors);
                    }
                    require_const_usable(system, &signature.ret, id, errors);
                }
            }
            _ => {}
        }
    }
}

fn require_const_usable(
    system: TypeSystem,
    ty: &Type,
    at: SymbolId,
    errors: &mut Vec<SemanticError>,
) {
    if system.is_const_usable(ty) {
        return;
    }
    let symbol = system.table.symbol(at);
    errors.push(SemanticError::new(
        SemanticErrorKind::NotConstUsable {
            ty: display(system, ty),
        },
        symbol.file,
        symbol.span.clone(),
    ));
}

fn display(system: TypeSystem, ty: &Type) -> String {
    TypeDisplay {
        table: system.table,
        lang: Some(system.lang),
    }
    .show(ty)
}

fn check_implementations(system: TypeSystem, ty: SymbolId, errors: &mut Vec<SemanticError>) {
    let table = system.table;
    let Some(signature) = system.signatures.types.get(&ty) else {
        return;
    };
    let declaration = table.symbol(ty);
    let self_type = system.self_type(ty);

    let mut seen = Vec::new();
    for bound in &signature.bounds {
        for interface in system.interface_closure(bound) {
            if seen.contains(&interface.symbol) {
                continue;
            }
            seen.push(interface.symbol);

            let interface_symbol = table.symbol(interface.symbol);
            if interface_symbol.is_const && !declaration.is_const {
                errors.push(SemanticError::new(
                    SemanticErrorKind::ConstInterfaceNeedsConstType {
                        ty: declaration.name.to_string(),
                        interface: interface_symbol.name.to_string(),
                    },
                    declaration.file,
                    declaration.span.clone(),
                ));
            }

            let substitution = Substitution::from_pairs(&interface_symbol.generics, &interface.args)
                .with_this(self_type.clone());

            for required in interface_symbol.members.iter().copied() {
                let required_symbol = table.symbol(required);
                let implementation = table.member(ty, required_symbol.name);
                match required_symbol.kind {
                    SymbolKind::Function => {
                        let Some(required_signature) = system.signatures.functions.get(&required)
                        else {
                            continue;
                        };
                        let implementation = implementation
                            .filter(|member| table.symbol(*member).kind == SymbolKind::Function);
                        let Some(implementation) = implementation else {
                            if !required_signature.has_body {
                                errors.push(SemanticError::new(
                                    SemanticErrorKind::MissingImplementation {
                                        ty: declaration.name.to_string(),
                                        interface: interface_symbol.name.to_string(),
                                        member: required_symbol.name.to_string(),
                                    },
                                    declaration.file,
                                    declaration.span.clone(),
                                ));
                            }
                            continue;
                        };
                        if let Some(implemented) = system.signatures.functions.get(&implementation)
                        {
                            compare_functions(
                                system,
                                required_signature,
                                &substitution,
                                implementation,
                                implemented,
                                errors,
                            );
                        }
                    }
                    SymbolKind::AssociatedType => {
                        let required_signature = system.signatures.associated.get(&required);
                        let chosen = implementation
                            .filter(|member| {
                                table.symbol(*member).kind == SymbolKind::AssociatedType
                            })
                            .and_then(|member| system.signatures.associated.get(&member))
                            .and_then(|signature| signature.value.clone());
                        let chosen = match chosen {
                            Some(chosen) => chosen,
                            None => {
                                if required_signature.is_some_and(|signature| signature.value.is_none())
                                {
                                    errors.push(SemanticError::new(
                                        SemanticErrorKind::MissingImplementation {
                                            ty: declaration.name.to_string(),
                                            interface: interface_symbol.name.to_string(),
                                            member: required_symbol.name.to_string(),
                                        },
                                        declaration.file,
                                        declaration.span.clone(),
                                    ));
                                }
                                continue;
                            }
                        };
                        for bound in required_signature
                            .map(|signature| signature.bounds.clone())
                            .unwrap_or_default()
                        {
                            let bound = bound.substitute(&substitution);
                            if !system.implements(&chosen, &bound, &signature.predicates) {
                                let at = implementation.map(|member| table.symbol(member));
                                let (file, span) = at
                                    .map(|symbol| (symbol.file, symbol.span.clone()))
                                    .unwrap_or((declaration.file, declaration.span.clone()));
                                errors.push(SemanticError::new(
                                    SemanticErrorKind::BoundNotSatisfied {
                                        ty: display(system, &chosen),
                                        bound: TypeDisplay {
                                            table,
                                            lang: Some(system.lang),
                                        }
                                        .show_interface(&bound),
                                    },
                                    file,
                                    span,
                                ));
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
    }
}

fn compare_functions(
    system: TypeSystem,
    required: &FunctionSignature,
    substitution: &Substitution,
    implementation: SymbolId,
    implemented: &FunctionSignature,
    errors: &mut Vec<SemanticError>,
) {
    let table = system.table;
    let symbol = table.symbol(implementation);
    let member = symbol.name.to_string();
    let error = |kind| SemanticError::new(kind, symbol.file, symbol.span.clone());

    if required.receiver != implemented.receiver {
        errors.push(error(SemanticErrorKind::ReceiverMismatch {
            member,
            expected: receiver_text(required.receiver).to_string(),
        }));
        return;
    }
    if required.is_const && !implemented.is_const {
        errors.push(error(SemanticErrorKind::ConstnessMismatch { member }));
        return;
    }

    // the implementation's own generics, renamed to the requirement's
    let mut renaming = Substitution::default();
    if required.generics.len() == implemented.generics.len() {
        renaming.params = implemented
            .generics
            .iter()
            .zip(&required.generics)
            .map(|(own, theirs)| (*own, GenericValue::Type(Type::Param(*theirs))))
            .collect::<HashMap<_, _>>();
    }

    let expected_params: Vec<Type> = required
        .params
        .iter()
        .map(|param| system.normalize(&param.ty.substitute(substitution)))
        .collect();
    let expected_ret = system.normalize(&required.ret.substitute(substitution));
    let found_params: Vec<Type> = implemented
        .params
        .iter()
        .map(|param| system.normalize(&param.ty.substitute(&renaming)))
        .collect();
    let found_ret = system.normalize(&implemented.ret.substitute(&renaming));

    let same = required.generics.len() == implemented.generics.len()
        && expected_params.len() == found_params.len()
        && expected_params
            .iter()
            .zip(&found_params)
            .all(|(expected, found)| types_match(expected, found))
        && types_match(&expected_ret, &found_ret);
    if !same {
        errors.push(error(SemanticErrorKind::ImplementationMismatch {
            member,
            expected: show_signature(system, required.receiver, &expected_params, &expected_ret),
            found: show_signature(system, implemented.receiver, &found_params, &found_ret),
        }));
    }
}

fn receiver_text(receiver: Option<Mutability>) -> &'static str {
    match receiver {
        Some(Mutability::Immutable) => "let this",
        Some(Mutability::Mutable) => "var this",
        None => "static",
    }
}

fn show_signature(
    system: TypeSystem,
    receiver: Option<Mutability>,
    params: &[Type],
    ret: &Type,
) -> String {
    let mut parts: Vec<String> = Vec::new();
    if receiver.is_some() {
        parts.push(receiver_text(receiver).to_string());
    }
    parts.extend(params.iter().map(|param| display(system, param)));
    format!("({}) -> {}", parts.join(", "), display(system, ret))
}
