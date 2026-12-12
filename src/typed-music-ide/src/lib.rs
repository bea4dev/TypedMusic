//! What an editor asks about a program, answered from its analysis: hover, go to
//! definition, references, rename, completion, highlighting, inlay hints, outlines.
//!
//! Everything works on byte offsets in the files of one [`Analysis`]; turning them into
//! lines and columns is [`LineIndex`]'s job, and the protocol is the LSP server's. Like
//! the session, this does no I/O and needs no threads, so a browser UI can use it too.
//!
//! ```
//! use typed_music_ide::Ide;
//! use typed_music_semantics::{analyze, MemoryLoader, Program};
//!
//! let source = "const BEAT = 4\nfunction main() { print(BEAT.to_string()) }";
//! let mut loader = MemoryLoader::new([("main", source)]);
//! let program = Program::load("main", &mut loader);
//! let analysis = analyze(&program);
//! let ide = Ide::new(&analysis, "en");
//! let file = program.entry().unwrap();
//!
//! let use_site = source.rfind("BEAT").unwrap();
//! let definition = ide.definition(file, use_site).unwrap();
//! assert_eq!(&source[definition.span], "BEAT");
//! assert!(ide.hover(file, use_site).unwrap().markdown.contains("const BEAT: int"));
//! ```

mod complete;
mod hints;
mod hover;
pub mod index;
mod line_index;
pub mod music;
pub mod patterns;
mod outline;
mod tokens;

use std::ops::Range;

use typed_music_diagnostics::{Catalog, Message};
use typed_music_semantics::{Analysis, FileId, SymbolId, SymbolKind, Type};

pub use complete::{Completion, CompletionKind, DUMMY, completion_source};
pub use hints::{Hint, HintKind, HintOptions};
pub use hover::HoverInfo;
pub use index::{Index, Reference, Target};
pub use line_index::{LineColumn, LineIndex};
pub use patterns::PatternLibrary;
pub use outline::{Lens, LensKind, Outline, OutlineKind, SignatureHelp};
pub use tokens::{TOKEN_MODIFIERS, TOKEN_TYPES, Token, TokenType};

use crate::index::Resolver;
use crate::music::Theory;

/// A range in one file of the program.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileRange {
    pub file: FileId,
    pub span: Range<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HighlightKind {
    Read,
    Write,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RenameError {
    /// Nothing that can be renamed is at the cursor.
    NothingHere,
    /// It is declared in a std module.
    InStd,
    /// The new name is not an identifier.
    NotAnIdentifier(String),
}

/// One edit of a rename.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edit {
    pub file: FileId,
    pub span: Range<usize>,
    pub text: String,
}

pub struct Ide<'a, 'ast> {
    pub analysis: &'a Analysis<'ast>,
    pub index: Index,
    resolver: Resolver<'a, 'ast>,
    theory: Theory,
    catalog: Catalog,
    /// The progressions a chord body may be completed with.
    patterns: Option<&'a PatternLibrary>,
}

impl<'a, 'ast> Ide<'a, 'ast> {
    /// Indexes the program. `language` is that of the words in hovers: `en`, `ja`.
    pub fn new(analysis: &'a Analysis<'ast>, language: &str) -> Self {
        Ide {
            analysis,
            index: Index::build(analysis),
            resolver: Resolver::new(analysis),
            theory: Theory::read(analysis),
            catalog: Catalog::for_language(language),
            patterns: None,
        }
    }

    /// Offers the library's progressions in chord bodies.
    pub fn with_patterns(mut self, patterns: &'a PatternLibrary) -> Self {
        self.patterns = Some(patterns);
        self
    }

    fn say(&self, message: Message) -> String {
        self.catalog.render(&message)
    }

    fn text(&self, file: FileId) -> &'ast str {
        self.analysis.program.unit(file).ast.source()
    }

    fn is_std(&self, file: FileId) -> bool {
        self.analysis.program.unit(file).is_std
    }

    /// Where a target is declared.
    pub fn declaration(&self, target: Target) -> FileRange {
        match target {
            Target::Symbol(symbol) => {
                let symbol = self.analysis.table.symbol(symbol);
                FileRange {
                    file: symbol.file,
                    span: symbol.span.clone(),
                }
            }
            Target::Local(local) => {
                let info = &self.analysis.bodies.locals[local.0 as usize];
                FileRange {
                    file: info.file,
                    span: info.span.clone(),
                }
            }
            Target::Module(file) => FileRange { file, span: 0..0 },
        }
    }

    /// "Go to definition".
    pub fn definition(&self, file: FileId, offset: usize) -> Option<FileRange> {
        let reference = self.index.at(file, offset)?;
        Some(self.declaration(reference.target))
    }

    /// "Go to type definition": the declaration of the type of what is at the cursor.
    pub fn type_definition(&self, file: FileId, offset: usize) -> Option<FileRange> {
        let ty = self.type_at(file, offset)?;
        let mut symbol = None;
        ty.visit(&mut |part| {
            if symbol.is_none()
                && let Type::Named { symbol: named, .. } = part
                && *named != self.analysis.lang.array
                && *named != self.analysis.lang.optional
            {
                symbol = Some(*named);
            }
        });
        symbol.map(|symbol| self.declaration(Target::Symbol(symbol)))
    }

    /// The type of the name or expression at the cursor.
    pub fn type_at(&self, file: FileId, offset: usize) -> Option<Type> {
        if let Some(reference) = self.index.at(file, offset) {
            match reference.target {
                Target::Local(local) => return Some(self.analysis.bodies.locals[local.0 as usize].ty.clone()),
                Target::Symbol(symbol) => {
                    let declared = self.analysis.table.symbol(symbol);
                    match declared.kind {
                        SymbolKind::Const => return self.analysis.bodies.const_types.get(&symbol).cloned(),
                        SymbolKind::Field => return self.analysis.signatures.fields.get(&symbol).cloned(),
                        kind if kind.is_type() => return Some(Type::named(symbol)),
                        _ => {}
                    }
                }
                Target::Module(_) => return None,
            }
        }
        self.analysis
            .bodies
            .expression_types
            .iter()
            .filter(|(key, _)| key.file == file && key.start <= offset && offset < key.end)
            .min_by_key(|(key, _)| key.end - key.start)
            .map(|(_, ty)| ty.clone())
    }

    /// Every use of what is at the cursor, across the program.
    pub fn references(&self, file: FileId, offset: usize, include_declaration: bool) -> Vec<FileRange> {
        let Some(reference) = self.index.at(file, offset) else {
            return Vec::new();
        };
        self.index
            .references(reference.target)
            .into_iter()
            .filter(|found| include_declaration || !found.declaration)
            .map(|found| FileRange {
                file: found.file,
                span: found.span.clone(),
            })
            .collect()
    }

    /// The uses of what is at the cursor in the same file, for highlighting.
    pub fn highlights(&self, file: FileId, offset: usize) -> Vec<(Range<usize>, HighlightKind)> {
        let Some(reference) = self.index.at(file, offset) else {
            return Vec::new();
        };
        self.index
            .references(reference.target)
            .into_iter()
            .filter(|found| found.file == file)
            .map(|found| {
                let kind = if found.write { HighlightKind::Write } else { HighlightKind::Read };
                (found.span.clone(), kind)
            })
            .collect()
    }

    /// What a rename at the cursor would rename.
    pub fn prepare_rename(&self, file: FileId, offset: usize) -> Result<Range<usize>, RenameError> {
        let reference = self.index.at(file, offset).ok_or(RenameError::NothingHere)?;
        if matches!(reference.target, Target::Module(_)) {
            return Err(RenameError::NothingHere);
        }
        if self.is_std(self.declaration(reference.target).file) {
            return Err(RenameError::InStd);
        }
        Ok(reference.span.clone())
    }

    /// Renames what is at the cursor everywhere it is used.
    pub fn rename(&self, file: FileId, offset: usize, new_name: &str) -> Result<Vec<Edit>, RenameError> {
        self.prepare_rename(file, offset)?;
        if !is_identifier(new_name) {
            return Err(RenameError::NotAnIdentifier(new_name.to_string()));
        }
        let reference = self.index.at(file, offset).ok_or(RenameError::NothingHere)?;
        let old_name = &self.text(reference.file)[reference.span.clone()];
        Ok(self
            .index
            .references(reference.target)
            .into_iter()
            // an import alias stands for the name: leave its uses alone
            .filter(|found| &self.text(found.file)[found.span.clone()] == old_name)
            .map(|found| Edit {
                file: found.file,
                span: found.span.clone(),
                text: new_name.to_string(),
            })
            .collect())
    }

    /// "Go to implementation": the types implementing an interface, or the methods
    /// implementing an interface's function.
    pub fn implementations(&self, file: FileId, offset: usize) -> Vec<FileRange> {
        let Some(Target::Symbol(symbol)) = self.index.at(file, offset).map(|reference| reference.target) else {
            return Vec::new();
        };
        let table = &self.analysis.table;
        let declared = table.symbol(symbol);
        let (interface, member) = match declared.kind {
            SymbolKind::Interface => (symbol, None),
            SymbolKind::Function => match declared.parent {
                Some(parent) if table.symbol(parent).kind == SymbolKind::Interface => (parent, Some(declared.name)),
                _ => return Vec::new(),
            },
            _ => return Vec::new(),
        };
        let mut found = Vec::new();
        for (ty, signature) in &self.analysis.signatures.types {
            if table.symbol(*ty).kind == SymbolKind::Interface
                || !signature.bounds.iter().any(|bound| self.extends(bound.symbol, interface))
            {
                continue;
            }
            let target = match member {
                None => Some(*ty),
                Some(name) => table.member(*ty, name),
            };
            if let Some(target) = target {
                found.push(self.declaration(Target::Symbol(target)));
            }
        }
        found.sort_by_key(|range| (range.file, range.span.start));
        found
    }

    /// Whether `interface` is `ancestor` or extends it.
    fn extends(&self, interface: SymbolId, ancestor: SymbolId) -> bool {
        if interface == ancestor {
            return true;
        }
        self.analysis
            .signatures
            .types
            .get(&interface)
            .is_some_and(|signature| signature.bounds.iter().any(|bound| self.extends(bound.symbol, ancestor)))
    }

    fn display(&self, ty: &Type) -> String {
        self.analysis.display(ty)
    }
}

/// Whether `name` lexes as one identifier (and not a keyword).
pub fn is_identifier(name: &str) -> bool {
    let mut lexer = typed_music_parser::lexer::Lexer::new(name);
    match (lexer.next(), lexer.next()) {
        (Some(token), None) => token.kind == typed_music_parser::lexer::TokenKind::Identifier,
        _ => false,
    }
}
