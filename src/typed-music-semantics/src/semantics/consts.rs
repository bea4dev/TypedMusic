//! Phase 5: the order constants are evaluated in.
//!
//! A constant's value may need other constants, directly or through the functions its
//! initializer calls. The body checker recorded what each body refers to; this phase
//! orders the constants so that each comes after what it needs, and reports a constant
//! that needs itself. Calls through an interface are dispatched at evaluation time and
//! are not followed here.

use std::collections::{HashMap, HashSet};

use crate::error::{SemanticError, SemanticErrorKind};
use crate::symbol::{SymbolId, SymbolKind, SymbolTable};

pub(crate) fn order_constants(
    table: &SymbolTable,
    dependencies: &HashMap<SymbolId, Vec<SymbolId>>,
    errors: &mut Vec<SemanticError>,
) -> Vec<SymbolId> {
    let already_cyclic: HashSet<(String, u32)> = errors
        .iter()
        .filter_map(|error| match &error.kind {
            SemanticErrorKind::ConstTypeCycle { name } => Some((name.clone(), error.file.0)),
            _ => None,
        })
        .collect();

    let constants: Vec<SymbolId> = table
        .ids()
        .filter(|id| table.symbol(*id).kind == SymbolKind::Const)
        .collect();

    // the constants each constant reaches, through functions
    let reach = |start: SymbolId| -> Vec<SymbolId> {
        let mut seen: HashSet<SymbolId> = HashSet::new();
        let mut found = Vec::new();
        let mut stack: Vec<SymbolId> = dependencies.get(&start).cloned().unwrap_or_default();
        while let Some(current) = stack.pop() {
            if !seen.insert(current) {
                continue;
            }
            if table.symbol(current).kind == SymbolKind::Const {
                found.push(current);
                continue; // its own needs are its own ordering problem
            }
            stack.extend(dependencies.get(&current).into_iter().flatten().copied());
        }
        found
    };
    let needs: HashMap<SymbolId, Vec<SymbolId>> = constants
        .iter()
        .map(|constant| (*constant, reach(*constant)))
        .collect();

    let mut order = Vec::new();
    let mut state: HashMap<SymbolId, bool> = HashMap::new(); // false: on the stack
    let mut reported: HashSet<SymbolId> = HashSet::new();

    fn visit(
        constant: SymbolId,
        needs: &HashMap<SymbolId, Vec<SymbolId>>,
        state: &mut HashMap<SymbolId, bool>,
        order: &mut Vec<SymbolId>,
        cycles: &mut Vec<SymbolId>,
    ) {
        match state.get(&constant) {
            Some(true) => return,
            Some(false) => {
                cycles.push(constant);
                return;
            }
            None => {}
        }
        state.insert(constant, false);
        for need in needs.get(&constant).into_iter().flatten() {
            visit(*need, needs, state, order, cycles);
        }
        state.insert(constant, true);
        order.push(constant);
    }

    for constant in &constants {
        let mut cycles = Vec::new();
        visit(*constant, &needs, &mut state, &mut order, &mut cycles);
        for cyclic in cycles {
            let symbol = table.symbol(cyclic);
            if already_cyclic.contains(&(symbol.name.to_string(), symbol.file.0))
                || !reported.insert(cyclic)
            {
                continue;
            }
            errors.push(SemanticError::new(
                SemanticErrorKind::ConstEvaluationCycle {
                    name: symbol.name.to_string(),
                },
                symbol.file,
                symbol.span.clone(),
            ));
        }
    }
    order
}
