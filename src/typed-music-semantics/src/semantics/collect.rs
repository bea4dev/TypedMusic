//! Phase 1: a symbol for everything declared.
//!
//! Walks each syntax tree once, in file order, and adds a symbol for the module, every
//! top-level item, every member, every generic parameter, and every function declared
//! inside a block. Nothing is resolved here -- a field's type is still the syntax it was
//! written as -- so the phase needs no other file and cannot fail beyond duplicate names.

use std::collections::HashMap;
use std::ops::Range;

use typed_music_parser::ast::{
    Block, ElseBranch, Expression, FunctionDeclaration, GenericParams, InterfaceMember,
    PhraseItem, PhraseMeasure, Statement, TopItem, TypeDefinition, TypeMember,
};

use crate::error::{SemanticError, SemanticErrorKind};
use crate::program::Program;
use crate::symbol::{FileId, Symbol, SymbolId, SymbolKind, SymbolTable, SyntaxRef};

pub(crate) struct Collector<'ast> {
    pub table: SymbolTable<'ast>,
    pub errors: Vec<SemanticError>,
    file: FileId,
    is_std: bool,
}

/// Declares every file of the program.
pub(crate) fn collect(program: &Program) -> (SymbolTable<'_>, Vec<SemanticError>) {
    let mut collector = Collector {
        table: SymbolTable::default(),
        errors: Vec::new(),
        file: FileId(0),
        is_std: false,
    };
    for file in program.files() {
        collector.collect_file(program, file);
    }
    (collector.table, collector.errors)
}

/// Remembers the first declaration of each name in one scope.
#[derive(Default)]
struct Names<'ast> {
    seen: HashMap<&'ast str, Range<usize>>,
}

impl<'ast> Collector<'ast> {
    fn collect_file(&mut self, program: &'ast Program, file: FileId) {
        self.file = file;
        let unit = program.unit(file);
        self.is_std = unit.is_std;
        let source = unit.ast.ast();

        let module = self.table.add(Symbol {
            kind: SymbolKind::Module,
            name: &unit.module,
            file,
            span: source.span.clone(),
            parent: None,
            syntax: SyntaxRef::Module(source),
            is_const: false,
            is_intrinsic: false,
            is_exported: false,
            members: Vec::new(),
            generics: Vec::new(),
        });

        let mut names = Names::default();
        for item in source.items {
            match item {
                TopItem::Import(_) => {}
                TopItem::Function(function) => {
                    self.declare_function(module, function, &mut names);
                }
                TopItem::Type(declaration) => {
                    let Ok(name) = &declaration.name else { continue };
                    let id = self.declare(
                        module,
                        SymbolKind::Type,
                        name.value,
                        name.span.clone(),
                        SyntaxRef::Type(declaration),
                        declaration.modifiers.const_keyword.is_some(),
                        &mut names,
                    );
                    if let TypeDefinition::Alias(_) = declaration.definition {
                        self.table.symbol_mut(id).kind = SymbolKind::Alias;
                    }
                    self.declare_generics(id, declaration.generic_params);
                    if let TypeDefinition::Nominal {
                        body: Some(body), ..
                    } = &declaration.definition
                    {
                        let mut members = Names::default();
                        for member in body.members {
                            self.declare_type_member(id, member, &mut members);
                        }
                    }
                }
                TopItem::Interface(declaration) => {
                    let Ok(name) = &declaration.name else { continue };
                    let id = self.declare(
                        module,
                        SymbolKind::Interface,
                        name.value,
                        name.span.clone(),
                        SyntaxRef::Interface(declaration),
                        declaration.modifiers.const_keyword.is_some(),
                        &mut names,
                    );
                    self.declare_generics(id, declaration.generic_params);
                    let mut members = Names::default();
                    for member in declaration.members.iter().flat_map(|members| members.iter()) {
                        match member {
                            InterfaceMember::Function(function) => {
                                self.declare_function(id, function, &mut members);
                            }
                            InterfaceMember::AssociatedType(associated) => {
                                let Ok(name) = &associated.name else { continue };
                                let associated_id = self.declare(
                                    id,
                                    SymbolKind::AssociatedType,
                                    name.value,
                                    name.span.clone(),
                                    SyntaxRef::AssociatedType(associated),
                                    false,
                                    &mut members,
                                );
                                self.declare_generics(associated_id, associated.generic_params);
                            }
                        }
                    }
                }
                TopItem::Enum(declaration) => {
                    let Ok(name) = &declaration.name else { continue };
                    let id = self.declare(
                        module,
                        SymbolKind::Enum,
                        name.value,
                        name.span.clone(),
                        SyntaxRef::Enum(declaration),
                        declaration.modifiers.const_keyword.is_some(),
                        &mut names,
                    );
                    self.declare_generics(id, declaration.generic_params);
                    let mut variants = Names::default();
                    for variant in declaration.variants.iter().flat_map(|variants| variants.iter())
                    {
                        self.declare(
                            id,
                            SymbolKind::Variant,
                            variant.name.value,
                            variant.name.span.clone(),
                            SyntaxRef::Variant(variant),
                            false,
                            &mut variants,
                        );
                    }
                }
                TopItem::Binding(binding) => {
                    let Ok(name) = &binding.name else { continue };
                    let id = self.declare(
                        module,
                        SymbolKind::Const,
                        name.value,
                        name.span.clone(),
                        SyntaxRef::Const(binding),
                        true,
                        &mut names,
                    );
                    if let Ok(value) = &binding.value {
                        self.collect_local_functions_in_expression(id, value);
                    }
                }
            }
        }

        let items = self.table.symbol(module).members.clone();
        for item in items {
            let exported = self.table.symbol(item).syntax.export_keyword().is_some();
            self.table.symbol_mut(item).is_exported = exported;
        }
    }

    fn declare_type_member(
        &mut self,
        owner: SymbolId,
        member: &'ast TypeMember<'ast, 'ast>,
        names: &mut Names<'ast>,
    ) {
        match member {
            TypeMember::Field(field) => {
                let id = self.declare(
                    owner,
                    SymbolKind::Field,
                    field.name.value,
                    field.name.span.clone(),
                    SyntaxRef::Field(field),
                    false,
                    names,
                );
                if let Some(Ok(value)) = &field.default_value {
                    self.collect_local_functions_in_expression(id, value);
                }
            }
            TypeMember::Function(function) => {
                self.declare_function(owner, function, names);
            }
            TypeMember::AssociatedType(associated) => {
                let Ok(name) = &associated.name else { return };
                let id = self.declare(
                    owner,
                    SymbolKind::AssociatedType,
                    name.value,
                    name.span.clone(),
                    SyntaxRef::AssociatedType(associated),
                    false,
                    names,
                );
                self.declare_generics(id, associated.generic_params);
            }
        }
    }

    fn declare_function(
        &mut self,
        owner: SymbolId,
        function: &'ast FunctionDeclaration<'ast, 'ast>,
        names: &mut Names<'ast>,
    ) -> Option<SymbolId> {
        let Ok(name) = &function.name else {
            return None;
        };
        let id = self.declare(
            owner,
            SymbolKind::Function,
            name.value,
            name.span.clone(),
            SyntaxRef::Function(function),
            function.modifiers.const_keyword.is_some(),
            names,
        );
        let in_interface = self.table.symbol(owner).kind == SymbolKind::Interface;
        if function.body.is_none() && self.is_std && !in_interface {
            self.table.symbol_mut(id).is_intrinsic = true;
        }
        self.declare_generics(id, function.generic_params);
        if let Some(body) = function.body {
            self.collect_local_functions(id, body);
        }
        Some(id)
    }

    fn declare_generics(
        &mut self,
        owner: SymbolId,
        generics: Option<&'ast GenericParams<'ast, 'ast>>,
    ) {
        let Some(generics) = generics else { return };
        let mut names = Names::default();
        for param in generics.params {
            let (kind, name) = match param {
                typed_music_parser::ast::GenericParam::Type { name, .. } => {
                    (SymbolKind::TypeParameter, name)
                }
                typed_music_parser::ast::GenericParam::Const { name: Ok(name), .. } => {
                    (SymbolKind::ConstParameter, name)
                }
                typed_music_parser::ast::GenericParam::Const { name: Err(()), .. } => continue,
            };
            self.declare(
                owner,
                kind,
                name.value,
                name.span.clone(),
                SyntaxRef::GenericParam(param),
                kind == SymbolKind::ConstParameter,
                &mut names,
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn declare(
        &mut self,
        parent: SymbolId,
        kind: SymbolKind,
        name: &'ast str,
        span: Range<usize>,
        syntax: SyntaxRef<'ast>,
        is_const: bool,
        names: &mut Names<'ast>,
    ) -> SymbolId {
        if let Some(first) = names.seen.get(name) {
            self.errors.push(
                SemanticError::new(
                    SemanticErrorKind::DuplicateDefinition {
                        name: name.to_string(),
                    },
                    self.file,
                    span.clone(),
                )
                .with_label(self.file, first.clone(), "ui.first_declared_here"),
            );
        } else {
            names.seen.insert(name, span.clone());
        }

        self.table.add(Symbol {
            kind,
            name,
            file: self.file,
            span,
            parent: Some(parent),
            syntax,
            is_const,
            is_intrinsic: false,
            is_exported: false,
            members: Vec::new(),
            generics: Vec::new(),
        })
    }

    // ---- functions inside blocks --------------------------------------------------

    /// Declares the functions of a block and of every block nested in it. A local
    /// function's parent is the function (or constant) whose body it is in; its name is
    /// scoped to its block, which the body checker takes care of.
    fn collect_local_functions(&mut self, owner: SymbolId, block: &'ast Block<'ast, 'ast>) {
        let mut names = Names::default();
        for statement in block.statements {
            match statement {
                Statement::Function(function) => {
                    if let Some(id) = self.declare_function(owner, function, &mut names) {
                        self.table.register_local_function(function, id);
                    }
                }
                Statement::Binding(binding) => {
                    if let Ok(value) = &binding.value {
                        self.collect_local_functions_in_expression(owner, value);
                    }
                }
                Statement::Return(statement) => {
                    if let Some(value) = &statement.value {
                        self.collect_local_functions_in_expression(owner, value);
                    }
                }
                Statement::While(statement) => {
                    if let Ok(condition) = &statement.condition {
                        self.collect_local_functions_in_expression(owner, condition);
                    }
                    if let Ok(body) = statement.body {
                        self.collect_local_functions(owner, body);
                    }
                }
                Statement::For(statement) => {
                    if let Ok(iterable) = &statement.iterable {
                        self.collect_local_functions_in_expression(owner, iterable);
                    }
                    if let Ok(body) = statement.body {
                        self.collect_local_functions(owner, body);
                    }
                }
                Statement::Assignment(statement) => {
                    self.collect_local_functions_in_expression(owner, &statement.target);
                    if let Ok(value) = &statement.value {
                        self.collect_local_functions_in_expression(owner, value);
                    }
                }
                Statement::Expression(expression) => {
                    self.collect_local_functions_in_expression(owner, expression);
                }
                Statement::Break(_) | Statement::Continue(_) => {}
            }
        }
    }

    fn collect_local_functions_in_expression(
        &mut self,
        owner: SymbolId,
        expression: &'ast Expression<'ast, 'ast>,
    ) {
        for_each_block(expression, &mut |block| {
            self.collect_local_functions(owner, block)
        });
    }
}

/// Calls `f` on every block directly inside an expression: the outermost blocks only,
/// since `f` is expected to handle a block's own statements.
pub(crate) fn for_each_block<'ast>(
    expression: &'ast Expression<'ast, 'ast>,
    f: &mut dyn FnMut(&'ast Block<'ast, 'ast>),
) {
    let sub = |expression: &'ast Expression<'ast, 'ast>,
                   f: &mut dyn FnMut(&'ast Block<'ast, 'ast>)| {
        for_each_block(expression, f)
    };
    match expression {
        Expression::Literal(_)
        | Expression::Identifier(_)
        | Expression::This(_)
        | Expression::ThisType(_) => {}
        Expression::Parenthesized(expression) => {
            if let Ok(inner) = &expression.inner {
                sub(inner, f);
            }
        }
        Expression::Array(array) => {
            for element in array.elements {
                sub(element, f);
            }
        }
        Expression::Map(map) => {
            for entry in map.entries {
                sub(&entry.key, f);
                if let Ok(value) = &entry.value {
                    sub(value, f);
                }
            }
        }
        Expression::New(new) => {
            for field in new.fields.iter().flat_map(|fields| fields.iter()) {
                if let Ok(value) = &field.value {
                    sub(value, f);
                }
            }
        }
        Expression::Block(block) => f(block),
        Expression::If(expression) => {
            let mut current = Some(*expression);
            while let Some(branch) = current {
                current = None;
                if let Ok(condition) = &branch.condition {
                    sub(condition, f);
                }
                if let Ok(block) = branch.then_block {
                    f(block);
                }
                match &branch.else_branch {
                    Some(Ok(ElseBranch::Block(block))) => f(block),
                    Some(Ok(ElseBranch::If(next))) => current = Some(next),
                    _ => {}
                }
            }
        }
        Expression::Match(expression) => {
            if let Ok(scrutinee) = &expression.scrutinee {
                sub(scrutinee, f);
            }
            for arm in expression.arms.iter().flat_map(|arms| arms.iter()) {
                if let Ok(value) = &arm.value {
                    sub(value, f);
                }
            }
        }
        Expression::Chords(_) => {}
        Expression::Phrase(phrase) => {
            for row in phrase.rows.iter().flat_map(|rows| rows.iter()) {
                for measure in row.measures {
                    if let PhraseMeasure::Items { items, .. } = measure {
                        for_each_embed(items, &mut |expression| sub(expression, f));
                    }
                }
            }
        }
        Expression::Lambda(lambda) => {
            if let Ok(body) = &lambda.body {
                sub(body, f);
            }
        }
        Expression::Range(range) => {
            sub(&range.start, f);
            if let Ok(end) = &range.end {
                sub(end, f);
            }
        }
        Expression::Binary(binary) => {
            sub(&binary.left, f);
            if let Ok(right) = &binary.right {
                sub(right, f);
            }
        }
        Expression::Unary(unary) => {
            if let Ok(operand) = &unary.operand {
                sub(operand, f);
            }
        }
        Expression::Call(call) => {
            sub(&call.callee, f);
            for argument in call.arguments {
                if let Ok(value) = &argument.value {
                    sub(value, f);
                }
            }
        }
        Expression::Member(member) => sub(&member.target, f),
        Expression::Index(index) => {
            sub(&index.target, f);
            if let Ok(value) = &index.index {
                sub(value, f);
            }
        }
        Expression::GenericArguments(expression) => sub(&expression.target, f),
    }
}

fn for_each_embed<'ast>(
    items: &'ast [PhraseItem<'ast, 'ast>],
    f: &mut dyn FnMut(&'ast Expression<'ast, 'ast>),
) {
    for item in items {
        match item {
            PhraseItem::Embed(embed) => {
                if let Ok(expression) = &embed.expression {
                    f(expression);
                }
            }
            PhraseItem::Tuplet(tuplet) => for_each_embed(tuplet.items, f),
            PhraseItem::Note(_) | PhraseItem::Dynamic(_) => {}
        }
    }
}
