//! Every name in the program and what it refers to: what "go to definition", "find
//! references", rename and highlighting are built on.
//!
//! The body checker records what identifiers and member names in expressions resolve
//! to. Names in types and in music headers (`x: Phrase`, `new Song`, `over MAIN`) are
//! resolved here, the way the checker does: generic parameters of the enclosing
//! declarations first, then the module's scope.

use std::collections::HashMap;
use std::ops::Range;

use typed_music_parser::ast::{ImportTarget, Path, Pattern, TopItem};
use typed_music_parser::walk::{Node, walk};
use typed_music_semantics::semantics::scope::Lookup;
use typed_music_semantics::{Analysis, FileId, LocalId, NodeKey, Resolution, SymbolId, SymbolKind, SyntaxRef};

/// What a name refers to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Target {
    Symbol(SymbolId),
    Local(LocalId),
    /// An import's module path.
    Module(FileId),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reference {
    pub file: FileId,
    pub span: Range<usize>,
    pub target: Target,
    /// The name being declared, not a use of it.
    pub declaration: bool,
    /// Assigned to (`x = ...`, `x += ...`).
    pub write: bool,
}

#[derive(Debug, Default)]
pub struct Index {
    /// By file, sorted by start.
    by_file: HashMap<FileId, Vec<Reference>>,
}

impl Index {
    pub fn build(analysis: &Analysis) -> Index {
        let mut refs: HashMap<(FileId, usize, usize), Reference> = HashMap::new();
        let mut add = |reference: Reference| {
            refs.entry((reference.file, reference.span.start, reference.span.end))
                .or_insert(reference);
        };
        let table = &analysis.table;

        // declarations
        for id in table.ids() {
            let symbol = table.symbol(id);
            if symbol.kind == SymbolKind::Module || symbol.span.is_empty() {
                continue;
            }
            add(Reference {
                file: symbol.file,
                span: symbol.span.clone(),
                target: Target::Symbol(id),
                declaration: true,
                write: false,
            });
        }
        let writes = assignment_targets(analysis);
        for (key, resolution) in &analysis.bodies.resolutions {
            let span = key.start..key.end;
            let (target, declaration) = match *resolution {
                Resolution::Symbol(symbol) => (Target::Symbol(symbol), table.symbol(symbol).span == span && table.symbol(symbol).file == key.file),
                Resolution::Local(local) => {
                    let info = &analysis.bodies.locals[local.0 as usize];
                    (Target::Local(local), info.file == key.file && info.span == span)
                }
            };
            add(Reference {
                file: key.file,
                span,
                target,
                declaration,
                write: writes.contains(key),
            });
        }

        // names in types, `new`, music headers, imports
        let resolver = Resolver::new(analysis);
        for file in analysis.program.files() {
            let unit = analysis.program.unit(file);
            for item in unit.ast.ast().items.iter() {
                if let TopItem::Import(import) = item {
                    if let (Ok(module), Some(Some(target))) =
                        (&import.module, analysis.program.imports.get(&(file, import.span.start)))
                    {
                        add(Reference {
                            file,
                            span: module.span.clone(),
                            target: Target::Module(*target),
                            declaration: false,
                            write: false,
                        });
                    }
                    if let (Ok(ImportTarget::Names { names, .. }), Some(Some(target))) =
                        (&import.target, analysis.program.imports.get(&(file, import.span.start)))
                    {
                        let module = table.module(*target);
                        for name in names.iter() {
                            if let Some(symbol) = table.member(module, name.name.value) {
                                add(Reference {
                                    file,
                                    span: name.name.span.clone(),
                                    target: Target::Symbol(symbol),
                                    declaration: false,
                                    write: false,
                                });
                            }
                        }
                    }
                }
            }
            let mut paths: Vec<&Path> = Vec::new();
            let mut pattern_paths: std::collections::HashSet<usize> = std::collections::HashSet::new();
            walk(unit.ast.ast(), &mut |node| match node {
                Node::Path(path) => paths.push(path),
                Node::Pattern(Pattern::Path { path, .. }) => {
                    pattern_paths.insert(path.span.start);
                },
                _ => {}
            });
            for path in paths {
                let Some(first) = path.segments.first() else {
                    continue;
                };
                let key = NodeKey::new(file, &first.span);
                if analysis.bodies.resolutions.contains_key(&key) {
                    continue;
                }
                // a lone name in a pattern binds a new local; that is recorded already
                if path.segments.len() == 1 && pattern_paths.contains(&path.span.start) {
                    continue;
                }
                if let Some(symbol) = resolver.resolve(file, first.value, first.span.start) {
                    add(Reference {
                        file,
                        span: first.span.clone(),
                        target: Target::Symbol(symbol),
                        declaration: false,
                        write: false,
                    });
                    // `Mode.Major`, `Keys.C`: the member of what the first names
                    for (owner, segment) in [symbol].into_iter().zip(path.segments.get(1)) {
                        if let Some(member) = table.member(owner, segment.value) {
                            add(Reference {
                                file,
                                span: segment.span.clone(),
                                target: Target::Symbol(member),
                                declaration: false,
                                write: false,
                            });
                        }
                    }
                }
            }
        }

        let mut by_file: HashMap<FileId, Vec<Reference>> = HashMap::new();
        for reference in refs.into_values() {
            by_file.entry(reference.file).or_default().push(reference);
        }
        for list in by_file.values_mut() {
            list.sort_by_key(|reference| (reference.span.start, reference.span.end));
        }
        Index { by_file }
    }

    pub fn in_file(&self, file: FileId) -> &[Reference] {
        self.by_file.get(&file).map(Vec::as_slice).unwrap_or(&[])
    }

    /// The name at `offset`: the smallest reference whose span contains it, or ends at it
    /// (the cursor just after a name).
    pub fn at(&self, file: FileId, offset: usize) -> Option<&Reference> {
        let refs = self.in_file(file);
        let inside = refs
            .iter()
            .filter(|reference| reference.span.start <= offset && offset < reference.span.end)
            .min_by_key(|reference| reference.span.len());
        inside.or_else(|| refs.iter().find(|reference| reference.span.end == offset && !reference.span.is_empty()))
    }

    /// Every reference to `target`, declarations included, in all files.
    pub fn references(&self, target: Target) -> Vec<&Reference> {
        let mut found: Vec<&Reference> = self
            .by_file
            .values()
            .flatten()
            .filter(|reference| reference.target == target)
            .collect();
        found.sort_by_key(|reference| (reference.file, reference.span.start));
        found
    }
}

/// Spans of the names assigned to.
fn assignment_targets(analysis: &Analysis) -> std::collections::HashSet<NodeKey> {
    use typed_music_parser::ast::{Expression, Statement};
    let mut targets = std::collections::HashSet::new();
    for file in analysis.program.files() {
        let unit = analysis.program.unit(file);
        walk(unit.ast.ast(), &mut |node| {
            if let Node::Statement(Statement::Assignment(assignment)) = node {
                let span = match &assignment.target {
                    Expression::Identifier(name) => Some(name.span.clone()),
                    Expression::Member(member) => member.member.as_ref().ok().map(|name| name.span.clone()),
                    _ => None,
                };
                if let Some(span) = span {
                    targets.insert(NodeKey::new(file, &span));
                }
            }
        });
    }
    targets
}

/// Generic parameters by file and name: the declaration each belongs to, and its id.
type GenericsByName<'ast> = HashMap<(FileId, &'ast str), Vec<(Range<usize>, SymbolId)>>;

/// Names in type positions.
pub struct Resolver<'a, 'ast> {
    analysis: &'a Analysis<'ast>,
    generics: GenericsByName<'ast>,
}

impl<'a, 'ast> Resolver<'a, 'ast> {
    pub fn new(analysis: &'a Analysis<'ast>) -> Self {
        let table = &analysis.table;
        let mut generics: GenericsByName<'ast> = HashMap::new();
        for id in table.ids() {
            let symbol = table.symbol(id);
            if !matches!(symbol.kind, SymbolKind::TypeParameter | SymbolKind::ConstParameter) {
                continue;
            }
            if let Some(span) = symbol.parent.map(|owner| declaration_span(table.symbol(owner).syntax)) {
                generics.entry((symbol.file, symbol.name)).or_default().push((span, id));
            }
        }
        Resolver { analysis, generics }
    }

    pub fn resolve(&self, file: FileId, name: &str, offset: usize) -> Option<SymbolId> {
        // a generic parameter of the innermost declaration around `offset`
        let generic = self
            .generics
            .get(&(file, name))
            .into_iter()
            .flatten()
            .filter(|(span, _)| span.start <= offset && offset <= span.end)
            .min_by_key(|(span, _)| span.len())
            .map(|(_, id)| *id);
        if generic.is_some() {
            return generic;
        }
        match self.analysis.scopes.lookup(file, name) {
            Lookup::Found(symbol) => Some(symbol),
            _ => None,
        }
    }
}

/// The whole declaration a symbol's syntax is.
pub fn declaration_span(syntax: SyntaxRef) -> Range<usize> {
    match syntax {
        SyntaxRef::Module(file) => file.span.clone(),
        SyntaxRef::Type(declaration) => declaration.span.clone(),
        SyntaxRef::Interface(declaration) => declaration.span.clone(),
        SyntaxRef::Enum(declaration) => declaration.span.clone(),
        SyntaxRef::Variant(variant) => variant.span.clone(),
        SyntaxRef::Function(function) => function.span.clone(),
        SyntaxRef::Field(field) => field.span.clone(),
        SyntaxRef::AssociatedType(associated) => associated.span.clone(),
        SyntaxRef::Const(binding) => binding.span.clone(),
        SyntaxRef::GenericParam(param) => match param {
            typed_music_parser::ast::GenericParam::Type { span, .. }
            | typed_music_parser::ast::GenericParam::Const { span, .. } => span.clone(),
        },
    }
}
