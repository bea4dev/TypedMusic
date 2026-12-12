//! Phase 2: what each name at the top level of a module refers to.
//!
//! A module sees, in this order:
//! 1. its own top-level declarations,
//! 2. the names it imports one by one (`import { A, B as C } from "x"`),
//! 3. the top-level declarations of the modules it imports whole (`import * from "x"`),
//! 4. the prelude, `std/core`.
//!
//! An earlier source shadows a later one. Two whole-module imports offering different
//! items under one name make that name ambiguous, which is an error only where the name
//! is used. Imports are not re-exported: `import *` brings in a module's own
//! declarations, not what that module imported.
//!
//! Only declarations marked `export` leave their module: an import (of either kind) and
//! the prelude see a module's exported items, never the rest.

use std::collections::HashMap;
use std::ops::Range;

use typed_music_parser::ast::{ImportTarget, TopItem};

use crate::error::{SemanticError, SemanticErrorKind};
use crate::program::{PRELUDE, Program, unquote};
use crate::symbol::{FileId, SymbolId, SymbolTable};

#[derive(Debug, Default)]
pub struct ModuleScope<'ast> {
    pub own: HashMap<&'ast str, SymbolId>,
    /// The part of `own` declared `export`.
    pub exported: HashMap<&'ast str, SymbolId>,
    pub named_imports: HashMap<&'ast str, SymbolId>,
    pub glob_imports: Vec<FileId>,
}

#[derive(Debug)]
pub struct Scopes<'ast> {
    modules: Vec<ModuleScope<'ast>>,
    prelude: Option<FileId>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Lookup {
    Found(SymbolId),
    Ambiguous,
    NotFound,
}

impl<'ast> Scopes<'ast> {
    pub fn module(&self, file: FileId) -> &ModuleScope<'ast> {
        &self.modules[file.0 as usize]
    }

    /// What a name at the top level of `file` refers to.
    pub fn lookup(&self, file: FileId, name: &str) -> Lookup {
        let scope = self.module(file);
        if let Some(symbol) = scope.own.get(name) {
            return Lookup::Found(*symbol);
        }
        if let Some(symbol) = scope.named_imports.get(name) {
            return Lookup::Found(*symbol);
        }

        let mut found: Option<SymbolId> = None;
        for module in &scope.glob_imports {
            if let Some(symbol) = self.module(*module).exported.get(name) {
                match found {
                    Some(previous) if previous != *symbol => return Lookup::Ambiguous,
                    _ => found = Some(*symbol),
                }
            }
        }
        if let Some(symbol) = found {
            return Lookup::Found(symbol);
        }

        if let Some(prelude) = self.prelude
            && let Some(symbol) = self.module(prelude).exported.get(name)
        {
            return Lookup::Found(*symbol);
        }
        Lookup::NotFound
    }

    /// A module `file` imports whole that declares `name` without exporting it: for
    /// telling "not exported" apart from "unknown".
    pub fn hidden_in(&self, file: FileId, name: &str) -> Option<FileId> {
        self.module(file)
            .glob_imports
            .iter()
            .chain(self.prelude.iter())
            .copied()
            .find(|module| {
                let scope = self.module(*module);
                scope.own.contains_key(name) && !scope.exported.contains_key(name)
            })
    }

    /// Every name visible at the top level of `file`, for "did you mean" suggestions.
    pub fn visible_names(&self, file: FileId) -> Vec<&'ast str> {
        let scope = self.module(file);
        let mut names: Vec<&'ast str> = scope.own.keys().copied().collect();
        names.extend(scope.named_imports.keys().copied());
        for module in scope
            .glob_imports
            .iter()
            .chain(self.prelude.iter())
        {
            names.extend(self.module(*module).exported.keys().copied());
        }
        names.sort_unstable();
        names.dedup();
        names
    }

    /// The prelude's own declaration with this name, exported or not: the compiler's
    /// own way to the language items.
    pub fn prelude_item(&self, name: &str) -> Option<SymbolId> {
        self.prelude
            .and_then(|prelude| self.module(prelude).own.get(name).copied())
    }
}

pub(crate) fn build_scopes<'ast>(
    program: &'ast Program,
    table: &SymbolTable<'ast>,
    errors: &mut Vec<SemanticError>,
) -> Scopes<'ast> {
    let mut modules: Vec<ModuleScope<'ast>> = program
        .files()
        .map(|file| {
            let module = table.module(file);
            let own: HashMap<&'ast str, SymbolId> = table
                .symbol(module)
                .members
                .iter()
                .map(|member| (table.symbol(*member).name, *member))
                .collect();
            let exported = own
                .iter()
                .filter(|(_, symbol)| table.symbol(**symbol).is_exported)
                .map(|(name, symbol)| (*name, *symbol))
                .collect();
            ModuleScope {
                own,
                exported,
                ..ModuleScope::default()
            }
        })
        .collect();

    for file in program.files() {
        let unit = program.unit(file);
        let mut named_spans: HashMap<&'ast str, Range<usize>> = HashMap::new();

        for item in unit.ast.ast().items {
            let TopItem::Import(import) = item else { continue };
            let Ok(module_literal) = &import.module else { continue };
            let target = program
                .imports
                .get(&(file, import.span.start))
                .copied()
                .flatten();
            let Some(target) = target else {
                errors.push(SemanticError::new(
                    SemanticErrorKind::ModuleNotFound {
                        module: unquote(module_literal.value).to_string(),
                    },
                    file,
                    module_literal.span.clone(),
                ));
                continue;
            };

            match &import.target {
                Ok(ImportTarget::All(_)) => {
                    if target != file && !modules[file.0 as usize].glob_imports.contains(&target)
                    {
                        modules[file.0 as usize].glob_imports.push(target);
                    }
                }
                Ok(ImportTarget::Names { names, .. }) => {
                    for import_name in names.iter() {
                        let imported = table
                            .symbol(table.module(target))
                            .members
                            .iter()
                            .copied()
                            .find(|member| table.symbol(*member).name == import_name.name.value);
                        let Some(imported) = imported else {
                            errors.push(SemanticError::new(
                                SemanticErrorKind::ImportNameNotFound {
                                    name: import_name.name.value.to_string(),
                                    module: program.unit(target).module.clone(),
                                },
                                file,
                                import_name.name.span.clone(),
                            ));
                            continue;
                        };
                        // still imported, so the uses do not pile up errors of their own
                        if !table.symbol(imported).is_exported {
                            errors.push(
                                SemanticError::new(
                                    SemanticErrorKind::NotExported {
                                        name: import_name.name.value.to_string(),
                                        module: program.unit(target).module.clone(),
                                    },
                                    file,
                                    import_name.name.span.clone(),
                                )
                                .with_label(
                                    table.symbol(imported).file,
                                    table.symbol(imported).span.clone(),
                                    "ui.declared_here",
                                ),
                            );
                        }
                        let local = match &import_name.alias {
                            Some(Ok(alias)) => alias,
                            _ => &import_name.name,
                        };
                        let scope = &mut modules[file.0 as usize];
                        let first = scope
                            .own
                            .get(local.value)
                            .map(|symbol| table.symbol(*symbol).span.clone())
                            .or_else(|| named_spans.get(local.value).cloned());
                        if let Some(first) = first {
                            errors.push(
                                SemanticError::new(
                                    SemanticErrorKind::DuplicateDefinition {
                                        name: local.value.to_string(),
                                    },
                                    file,
                                    local.span.clone(),
                                )
                                .with_label(file, first, "ui.first_declared_here"),
                            );
                            continue;
                        }
                        named_spans.insert(local.value, local.span.clone());
                        scope.named_imports.insert(local.value, imported);
                    }
                }
                Err(()) => {}
            }
        }
    }

    let prelude = program.file_of(PRELUDE);
    debug_assert!(prelude.is_some(), "the prelude is always loaded");
    Scopes { modules, prelude }
}
