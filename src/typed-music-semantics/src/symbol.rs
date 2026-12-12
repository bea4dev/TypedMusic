//! Symbols and the symbol table.
//!
//! A symbol is what a name in the source refers to: a module, a type, a function, a field,
//! a generic parameter... Local variables are not symbols; the body checker keeps them in
//! its own scopes.
//!
//! The table borrows the syntax trees (`'ast`): symbol names are slices of the source text
//! and every symbol keeps a typed reference back to the syntax that declared it, which is
//! where the later phases read the written-out signature from. Nothing is copied, so the
//! trees must outlive the table; [`crate::Program`] owns them.

use std::collections::HashMap;
use std::ops::Range;

use typed_music_parser::ast::{
    AssociatedType, Binding, EnumDeclaration, FieldDeclaration, FunctionDeclaration, GenericParam,
    InterfaceDeclaration, SourceFile, TypeDeclaration, Variant,
};

/// Index of a source file within one [`crate::Program`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FileId(pub u32);

/// Index into a [`SymbolTable`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SymbolId(pub(crate) u32);

impl SymbolId {
    pub fn index(self) -> usize {
        self.0 as usize
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SymbolKind {
    Module,
    /// `type X { ... }`, and the primitive types of `std/core`.
    Type,
    /// `type X = Y`
    Alias,
    Interface,
    Enum,
    Variant,
    /// A function at the top level, in a type, in an interface, or in a block.
    Function,
    Field,
    AssociatedType,
    /// A top-level `const` binding.
    Const,
    TypeParameter,
    ConstParameter,
}

impl SymbolKind {
    /// Kinds that name a type.
    pub fn is_type(self) -> bool {
        matches!(
            self,
            SymbolKind::Type | SymbolKind::Alias | SymbolKind::Interface | SymbolKind::Enum
        )
    }

    /// The word the diagnostics use for the kind.
    pub fn describe(self) -> &'static str {
        match self {
            SymbolKind::Module => "module",
            SymbolKind::Type => "type",
            SymbolKind::Alias => "type alias",
            SymbolKind::Interface => "interface",
            SymbolKind::Enum => "enum",
            SymbolKind::Variant => "variant",
            SymbolKind::Function => "function",
            SymbolKind::Field => "field",
            SymbolKind::AssociatedType => "associated type",
            SymbolKind::Const => "constant",
            SymbolKind::TypeParameter => "type parameter",
            SymbolKind::ConstParameter => "const parameter",
        }
    }
}

/// A typed reference from a symbol back to the syntax that declared it.
#[derive(Debug, Clone, Copy)]
pub enum SyntaxRef<'ast> {
    Module(&'ast SourceFile<'ast, 'ast>),
    Type(&'ast TypeDeclaration<'ast, 'ast>),
    Interface(&'ast InterfaceDeclaration<'ast, 'ast>),
    Enum(&'ast EnumDeclaration<'ast, 'ast>),
    Variant(&'ast Variant<'ast, 'ast>),
    Function(&'ast FunctionDeclaration<'ast, 'ast>),
    Field(&'ast FieldDeclaration<'ast, 'ast>),
    AssociatedType(&'ast AssociatedType<'ast, 'ast>),
    Const(&'ast Binding<'ast, 'ast>),
    GenericParam(&'ast GenericParam<'ast, 'ast>),
}

impl SyntaxRef<'_> {
    /// The `export` in front of a top-level declaration.
    pub fn export_keyword(&self) -> Option<Range<usize>> {
        match self {
            SyntaxRef::Type(declaration) => declaration.modifiers.export_keyword.clone(),
            SyntaxRef::Interface(declaration) => declaration.modifiers.export_keyword.clone(),
            SyntaxRef::Enum(declaration) => declaration.modifiers.export_keyword.clone(),
            SyntaxRef::Function(declaration) => declaration.modifiers.export_keyword.clone(),
            SyntaxRef::Const(binding) => binding.export_keyword.clone(),
            _ => None,
        }
    }
}

#[derive(Debug)]
pub struct Symbol<'ast> {
    pub kind: SymbolKind,
    pub name: &'ast str,
    pub file: FileId,
    /// The span of the name, or of the whole declaration when it has none.
    pub span: Range<usize>,
    /// The module, type, interface, enum or function the symbol is declared in.
    pub parent: Option<SymbolId>,
    pub syntax: SyntaxRef<'ast>,
    /// Declared `const`.
    pub is_const: bool,
    /// Declared in a std module and implemented by the compiler: a function without a
    /// body, or one of the types that cannot be built with `new`.
    pub is_intrinsic: bool,
    /// A top-level item declared `export`: visible to the modules that import its module.
    pub is_exported: bool,
    /// Members in declaration order: the items of a module, the fields, functions and
    /// associated types of a type or an interface, the variants of an enum.
    pub members: Vec<SymbolId>,
    /// Generic parameters in declaration order.
    pub generics: Vec<SymbolId>,
}

#[derive(Debug, Default)]
pub struct SymbolTable<'ast> {
    symbols: Vec<Symbol<'ast>>,
    /// The module symbol of each file, by [`FileId`].
    modules: Vec<SymbolId>,
    /// Functions declared inside blocks, by the address of their syntax node.
    local_functions: HashMap<usize, SymbolId>,
}

impl<'ast> SymbolTable<'ast> {
    pub fn add(&mut self, symbol: Symbol<'ast>) -> SymbolId {
        let id = SymbolId(self.symbols.len() as u32);
        if symbol.kind == SymbolKind::Module {
            self.modules.push(id);
        }
        if let (Some(parent), true) = (symbol.parent, symbol.kind != SymbolKind::Module) {
            let is_generic = matches!(
                symbol.kind,
                SymbolKind::TypeParameter | SymbolKind::ConstParameter
            );
            let parent = &mut self.symbols[parent.index()];
            if is_generic {
                parent.generics.push(id);
            } else {
                parent.members.push(id);
            }
        }
        self.symbols.push(symbol);
        id
    }

    pub fn symbol(&self, id: SymbolId) -> &Symbol<'ast> {
        &self.symbols[id.index()]
    }

    pub(crate) fn symbol_mut(&mut self, id: SymbolId) -> &mut Symbol<'ast> {
        &mut self.symbols[id.index()]
    }

    pub fn len(&self) -> usize {
        self.symbols.len()
    }

    pub fn is_empty(&self) -> bool {
        self.symbols.is_empty()
    }

    pub fn ids(&self) -> impl Iterator<Item = SymbolId> + use<'_, 'ast> {
        (0..self.symbols.len() as u32).map(SymbolId)
    }

    pub fn module(&self, file: FileId) -> SymbolId {
        self.modules[file.0 as usize]
    }

    /// The direct member with this name.
    pub fn member(&self, owner: SymbolId, name: &str) -> Option<SymbolId> {
        self.symbol(owner)
            .members
            .iter()
            .copied()
            .find(|member| self.symbol(*member).name == name)
    }

    pub(crate) fn register_local_function(
        &mut self,
        declaration: &FunctionDeclaration,
        id: SymbolId,
    ) {
        self.local_functions
            .insert(declaration as *const _ as usize, id);
    }

    /// The symbol of a function declared in a block.
    pub fn local_function(&self, declaration: &FunctionDeclaration) -> Option<SymbolId> {
        self.local_functions
            .get(&(declaration as *const _ as usize))
            .copied()
    }

    /// The module a symbol is declared in.
    pub fn module_of(&self, mut id: SymbolId) -> SymbolId {
        while let Some(parent) = self.symbol(id).parent {
            id = parent;
        }
        id
    }

    /// `Chord.tones`, `Mode.Major`: the name with its enclosing type, for diagnostics.
    pub fn qualified_name(&self, id: SymbolId) -> String {
        let symbol = self.symbol(id);
        match symbol.parent {
            Some(parent) if self.symbol(parent).kind.is_type() => {
                format!("{}.{}", self.symbol(parent).name, symbol.name)
            }
            _ => symbol.name.to_string(),
        }
    }
}
