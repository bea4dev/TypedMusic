//! Completion.
//!
//! What is offered depends on where the cursor is:
//!
//! - after `.`: the fields and methods of the value's type, or the static functions and
//!   variants of a type;
//! - in `new T { ... }`: the fields of `T` not given yet;
//! - in an `import`: module paths, and the names a module declares;
//! - in a `chords` body: chord symbols on the root being typed (`Cm7`, `Cmaj7`, ...);
//!   after `@` the dynamics, after `^` the articulations;
//! - elsewhere: what is in scope (locals, the module's names, imports) and keywords.
//!
//! While a member access is being typed (`song.`) the source does not parse; the editor
//! analyses [`completion_source`] instead, which completes the access with a dummy
//! name, so the receiver's type is known.

use std::ops::Range;

use typed_music_parser::ast::{ChordAtom, ChordMeasure, ChordRoot, ChordsLiteral, Expression};
use typed_music_parser::walk::{Node, walk};
use typed_music_semantics::program::STD_MODULES;
use typed_music_semantics::{FileId, Member, SymbolId, SymbolKind};

use crate::Ide;
use crate::music::{chord_root, literal_key};
use crate::patterns::{Written, written};
use crate::index::Target;

/// The name [`completion_source`] puts after a bare `.`.
pub const DUMMY: &str = "__typed_music_completion";

const KEYWORDS: &[&str] = &[
    "function", "type", "interface", "enum", "const", "let", "var", "static", "import", "export", "from", "as", "if",
    "else", "match", "for", "in", "while", "return", "break", "continue", "new", "this", "This", "true",
    "false", "none", "chords", "phrase", "over", "octave", "where",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompletionKind {
    Function,
    Method,
    Field,
    Variable,
    Constant,
    Type,
    Interface,
    Enum,
    EnumMember,
    TypeParameter,
    Keyword,
    Module,
    /// A chord symbol, a dynamic, an articulation.
    Music,
    /// The rest of a well-known progression.
    Progression,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Completion {
    pub label: String,
    pub kind: CompletionKind,
    pub detail: String,
    /// What to insert in place of `replace`.
    pub insert: String,
    pub replace: Range<usize>,
    /// More about it, as markdown; may be empty.
    pub documentation: String,
}

/// The source to analyse for completion at `offset`: with a dummy member name after a
/// bare `.`, so that the receiver parses; `None` when the source is fine as it is.
pub fn completion_source(source: &str, offset: usize) -> Option<String> {
    let before = &source[..offset.min(source.len())];
    let rest = before.trim_end_matches(is_name_char);
    if rest.ends_with('.') && !rest.ends_with("..") && rest.len() == before.len() {
        let mut patched = String::with_capacity(source.len() + DUMMY.len());
        patched.push_str(before);
        patched.push_str(DUMMY);
        patched.push_str(&source[before.len()..]);
        return Some(patched);
    }
    None
}

fn is_name_char(character: char) -> bool {
    character == '_' || character.is_alphanumeric()
}

impl<'a, 'ast> Ide<'a, 'ast> {
    pub fn completions(&self, file: FileId, offset: usize) -> Vec<Completion> {
        let source = self.text(file);
        let offset = offset.min(source.len());
        let before = &source[..offset];
        // a dummy name the editor added after `.` starts at `offset`: it is not replaced
        let name_start = before.trim_end_matches(is_name_char).len();
        let replace = name_start..offset;
        let line_start = before.rfind('\n').map(|at| at + 1).unwrap_or(0);
        let line = &before[line_start..];

        if let Some(found) = self.import_completions(file, line, offset, replace.clone()) {
            return found;
        }
        if let Some(found) = self.music_completions(file, offset) {
            return found;
        }
        if before[..name_start].ends_with('.') && !before[..name_start].ends_with("..") {
            return self.member_completions(file, name_start - 1, replace);
        }
        if let Some(found) = self.field_completions(file, offset, replace.clone()) {
            return found;
        }
        self.scope_completions(file, offset, replace)
    }

    fn item(&self, label: impl Into<String>, kind: CompletionKind, detail: String, replace: &Range<usize>) -> Completion {
        let label = label.into();
        Completion {
            insert: label.clone(),
            label,
            kind,
            detail,
            replace: replace.clone(),
            documentation: String::new(),
        }
    }

    fn symbol_kind(&self, symbol: SymbolId) -> CompletionKind {
        let declared = self.analysis.table.symbol(symbol);
        let in_type = declared
            .parent
            .is_some_and(|parent| self.analysis.table.symbol(parent).kind != SymbolKind::Module);
        match declared.kind {
            SymbolKind::Module => CompletionKind::Module,
            SymbolKind::Type | SymbolKind::Alias | SymbolKind::AssociatedType => CompletionKind::Type,
            SymbolKind::Interface => CompletionKind::Interface,
            SymbolKind::Enum => CompletionKind::Enum,
            SymbolKind::Variant => CompletionKind::EnumMember,
            SymbolKind::Function if in_type => CompletionKind::Method,
            SymbolKind::Function => CompletionKind::Function,
            SymbolKind::Field => CompletionKind::Field,
            SymbolKind::Const => CompletionKind::Constant,
            SymbolKind::TypeParameter | SymbolKind::ConstParameter => CompletionKind::TypeParameter,
        }
    }

    fn member_completions(&self, file: FileId, dot: usize, replace: Range<usize>) -> Vec<Completion> {
        let mut found = Vec::new();
        // a type: `Instrument.sine`, `Mode.Major`
        if let Some(reference) = self.index.in_file(file).iter().find(|reference| reference.span.end == dot)
            && let Target::Symbol(symbol) = reference.target
            && self.analysis.table.symbol(symbol).kind.is_type()
        {
            for member in &self.analysis.table.symbol(symbol).members {
                let declared = self.analysis.table.symbol(*member);
                let is_static = match declared.kind {
                    SymbolKind::Variant => true,
                    SymbolKind::Function => self
                        .analysis
                        .signatures
                        .functions
                        .get(member)
                        .is_some_and(|signature| signature.receiver.is_none()),
                    _ => false,
                };
                if is_static {
                    found.push(self.item(declared.name, self.symbol_kind(*member), self.signature(*member), &replace));
                }
            }
            return found;
        }

        // a value: the type of the expression that ends at the dot
        let ty = self
            .analysis
            .bodies
            .expression_types
            .iter()
            .filter(|(key, _)| key.file == file && key.end == dot)
            .min_by_key(|(key, _)| key.start)
            .map(|(_, ty)| ty.clone());
        let Some(ty) = ty else { return found };
        let system = self.analysis.system();
        let mut names = system.member_names(&ty, &[]);
        names.sort_unstable();
        names.dedup();
        for name in names {
            match system.find_member(&ty, name, &[]) {
                Some(Member::Field { ty, .. }) => found.push(self.item(
                    name,
                    CompletionKind::Field,
                    format!("{name}: {}", self.display(&ty)),
                    &replace,
                )),
                Some(Member::Function { symbol, .. }) => {
                    let has_receiver = self
                        .analysis
                        .signatures
                        .functions
                        .get(&symbol)
                        .is_some_and(|signature| signature.receiver.is_some());
                    if has_receiver {
                        found.push(self.item(name, CompletionKind::Method, self.signature(symbol), &replace));
                    }
                }
                None => {}
            }
        }
        found
    }

    /// Inside the braces of `new T { ... }`: the fields not given yet.
    fn field_completions(&self, file: FileId, offset: usize, replace: Range<usize>) -> Option<Vec<Completion>> {
        let ast = self.analysis.program.unit(file).ast.ast();
        let mut innermost = None;
        walk(ast, &mut |node| {
            if let Node::Expression(Expression::New(new)) = node
                && let Ok(path) = &new.type_path
                && path.span.end < offset
                && offset < new.span.end
            {
                innermost = Some(new);
            }
        });
        let new = innermost?;
        // not inside a field's value
        if let Ok(fields) = &new.fields
            && fields.iter().any(|field| {
                field.value.as_ref().is_ok_and(|value| value.span().start <= offset && offset <= value.span().end)
            })
        {
            return None;
        }
        let path = new.type_path.as_ref().ok()?;
        let segment = path.segments.last()?;
        let ty = self.resolver.resolve(file, segment.value, segment.span.start)?;
        let given: Vec<&str> = new
            .fields
            .as_ref()
            .map(|fields| fields.iter().map(|field| field.name.value).collect())
            .unwrap_or_default();
        let fields = self
            .analysis
            .table
            .symbol(ty)
            .members
            .iter()
            .copied()
            .filter(|member| {
                let declared = self.analysis.table.symbol(*member);
                declared.kind == SymbolKind::Field && !given.contains(&declared.name)
            })
            .map(|member| {
                let name = self.analysis.table.symbol(member).name;
                let mut item = self.item(name, CompletionKind::Field, self.signature(member), &replace);
                item.insert = format!("{name}: ");
                item
            })
            .collect();
        Some(fields)
    }

    /// In an `import` line: module paths in the string, names in the braces.
    fn import_completions(&self, file: FileId, line: &str, offset: usize, replace: Range<usize>) -> Option<Vec<Completion>> {
        let trimmed = line.trim_start();
        if !trimmed.starts_with("import") {
            return None;
        }
        let source = self.text(file);
        // in the module string: `from "std/th|"`
        if let Some(quote) = line.rfind('"')
            && line[..quote].trim_end().ends_with("from")
        {
            let start = offset - (line.len() - quote - 1);
            let mut modules: Vec<String> = STD_MODULES.iter().map(|(name, _)| name.to_string()).collect();
            for unit in &self.analysis.program.units {
                if !unit.is_std && !modules.contains(&unit.module) {
                    modules.push(unit.module.clone());
                }
            }
            let current = &self.analysis.program.unit(file).module;
            return Some(
                modules
                    .into_iter()
                    .filter(|module| module != current)
                    .map(|module| self.item(module, CompletionKind::Module, String::new(), &(start..offset)))
                    .collect(),
            );
        }
        // in the braces: `import { In| } from "std/theory"`
        if line.contains('{') && !line.contains('}') || line.contains('{') && line.rfind('{') > line.rfind('}') {
            let rest_of_line = &source[offset..source[offset..].find('\n').map(|at| offset + at).unwrap_or(source.len())];
            let module = rest_of_line.split("from").nth(1)?.trim().trim_matches('"');
            let module = self.analysis.program.resolve(file, module);
            let target = self.analysis.program.file_of(&module)?;
            let scope = self.analysis.scopes.module(target);
            let mut names: Vec<(&str, SymbolId)> = scope.exported.iter().map(|(name, id)| (*name, *id)).collect();
            names.sort_unstable();
            return Some(
                names
                    .into_iter()
                    .map(|(name, symbol)| self.item(name, self.symbol_kind(symbol), self.signature(symbol), &replace))
                    .collect(),
            );
        }
        None
    }

    /// Inside a music body.
    fn music_completions(&self, file: FileId, offset: usize) -> Option<Vec<Completion>> {
        let source = self.text(file);
        let ast = self.analysis.program.unit(file).ast.ast();
        let mut body: Option<(bool, Range<usize>)> = None;
        let mut chords_literal: Option<&ChordsLiteral> = None;
        let mut in_embed = false;
        walk(ast, &mut |node| match node {
            Node::Expression(Expression::Chords(literal)) => {
                let start = literal.context.as_ref().map(|context| context.span.end).unwrap_or(literal.chords_keyword.end);
                if start < offset && offset < literal.span.end {
                    body = Some((true, start..literal.span.end));
                    chords_literal = Some(literal);
                }
            }
            Node::Expression(Expression::Phrase(literal)) => {
                let start = literal.context.as_ref().map(|context| context.span.end).unwrap_or(literal.phrase_keyword.end);
                if start < offset && offset < literal.span.end {
                    body = Some((false, start..literal.span.end));
                }
            }
            Node::Embed(embed) if embed.span.start < offset && offset < embed.span.end => in_embed = true,
            _ => {}
        });
        let (is_chords, range) = body?;
        if in_embed || !source[range.start..offset].contains('{') {
            return None;
        }
        let before = &source[..offset];
        let word_start = before
            .rfind(|character: char| character.is_whitespace() || character == '|')
            .map(|at| at + 1)
            .unwrap_or(0);
        let word = &before[word_start..];
        let replace = word_start..offset;
        let music = |label: String, detail: String| Completion {
            insert: label.clone(),
            label,
            kind: CompletionKind::Music,
            detail,
            replace: replace.clone(),
            documentation: String::new(),
        };

        if word.starts_with('@') {
            return Some(
                typed_music_semantics::DYNAMICS
                    .iter()
                    .map(|name| {
                        let detail = typed_music_eval::music::dynamic_velocity(name)
                            .map(|(velocity, _)| format!("velocity {velocity}"))
                            .unwrap_or_default();
                        Completion {
                            replace: word_start + 1..offset,
                            ..music(name.to_string(), detail)
                        }
                    })
                    .collect(),
            );
        }
        if let Some(caret) = word.rfind('^') {
            return Some(
                typed_music_semantics::ARTICULATIONS
                    .iter()
                    .map(|name| Completion {
                        replace: word_start + caret + 1..offset,
                        ..music(name.to_string(), String::new())
                    })
                    .collect(),
            );
        }
        if is_chords {
            let progressions = match chords_literal {
                Some(literal) => self.progression_completions(file, literal, word_start, offset),
                None => Vec::new(),
            };
            // the root being typed: a letter and its accidentals, or a roman numeral
            let word = word.trim_start_matches('!');
            let Some(root_length) = chord_root_length(word) else {
                return Some(progressions);
            };
            let root = &word[..root_length];
            let typed = &word[root_length..];
            let start = offset - word.len();
            let mut found = Vec::new();
            for quality in &self.theory.qualities {
                for symbol in &quality.symbols {
                    if symbol.starts_with(typed) {
                        found.push(Completion {
                            replace: start..offset,
                            ..music(format!("{root}{symbol}"), quality.name.clone())
                        });
                    }
                }
            }
            found.extend(progressions);
            return Some(found);
        }
        Some(Vec::new())
    }

    /// The well-known progressions that go on from the chords written before the cursor
    /// (and lead into those after it), spelled in the progression's key.
    fn progression_completions(
        &self,
        file: FileId,
        literal: &ChordsLiteral,
        word_start: usize,
        offset: usize,
    ) -> Vec<Completion> {
        let Some(library) = self.patterns else { return Vec::new() };
        let Some(key) = literal_key(self.analysis, &self.resolver, file, literal.context.as_ref().ok()) else {
            return Vec::new();
        };
        let source = self.text(file);
        let mut before: Vec<Written> = Vec::new();
        let mut after: Vec<Written> = Vec::new();
        let mut degrees = false;
        let mut previous_bar: Vec<Written> = Vec::new();
        for row in literal.rows.iter().flat_map(|rows| rows.iter()) {
            for measure in row.measures.iter() {
                let (bar, span): (Vec<(Written, Range<usize>)>, Range<usize>) = match measure {
                    ChordMeasure::Chords { items, span } => (
                        items
                            .iter()
                            .filter_map(|item| {
                                let Ok(ChordAtom::Symbol(symbol)) = &item.chord else { return None };
                                degrees |= matches!(symbol.root, ChordRoot::Degree(_));
                                let root = chord_root(&symbol.root, Some(&key))?;
                                Some((written(&key, root, self.theory.quality(symbol.body.value)), item.span.clone()))
                            })
                            .collect(),
                        span.clone(),
                    ),
                    ChordMeasure::Repeat(span) => (
                        previous_bar.iter().map(|chord| (*chord, span.clone())).collect(),
                        span.clone(),
                    ),
                };
                let _ = span;
                previous_bar = bar.iter().map(|(chord, _)| *chord).collect();
                for (chord, span) in bar {
                    if span.end <= word_start {
                        before.push(chord);
                    } else if span.start >= offset {
                        after.push(chord);
                    }
                }
            }
        }
        // a bar to open before the first chord, a bar to close after the last
        let opens = !matches!(source[..word_start].trim_end().chars().last(), Some('|'));
        let closes = !source[offset..].trim_start().starts_with('|');
        let language = self.catalog.language();
        library
            .offers(&before, &after, key.is_major)
            .into_iter()
            .take(12)
            .map(|offer| {
                let pattern = offer.pattern;
                let insert = pattern.text(offer.range.clone(), &key, degrees, opens, closes);
                let doc = typed_music_semantics::docs::localize(&pattern.doc, language);
                let summary = typed_music_semantics::docs::summary(&doc);
                let name = if summary.is_empty() { pattern.name.as_str() } else { summary };
                let whole = pattern.text(0..pattern.chords.len(), &key, degrees, false, true);
                let mut documentation = format!("**{name}** · `{}` · `{}`\n\n`{whole}`", pattern.name, pattern.module);
                let details = typed_music_semantics::docs::details(&doc);
                if !details.is_empty() {
                    documentation.push_str("\n\n");
                    documentation.push_str(details);
                }
                Completion {
                    label: insert.trim_start_matches("| ").to_string(),
                    kind: CompletionKind::Progression,
                    detail: name.to_string(),
                    insert,
                    replace: word_start..offset,
                    documentation,
                }
            })
            .collect()
    }

    fn scope_completions(&self, file: FileId, offset: usize, replace: Range<usize>) -> Vec<Completion> {
        let mut found: Vec<Completion> = Vec::new();
        let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();

        // locals declared before the cursor in the enclosing function
        let ast = self.analysis.program.unit(file).ast.ast();
        let mut function: Option<Range<usize>> = None;
        walk(ast, &mut |node| {
            if let Node::Function(declaration) = node
                && declaration.span.start <= offset
                && offset <= declaration.span.end
            {
                function = Some(declaration.span.clone());
            }
        });
        if let Some(function) = &function {
            let mut locals: Vec<_> = self
                .analysis
                .bodies
                .locals
                .iter()
                .filter(|local| {
                    local.file == file
                        && function.start <= local.span.start
                        && local.span.end <= offset
                        && local.name != "_"
                })
                .collect();
            locals.reverse();
            for local in locals {
                if seen.insert(local.name.clone()) {
                    found.push(self.item(
                        local.name.clone(),
                        CompletionKind::Variable,
                        format!("{}: {}", local.name, self.display(&local.ty)),
                        &replace,
                    ));
                }
            }
        }
        // generic parameters of the declarations around the cursor
        for id in self.analysis.table.ids() {
            let declared = self.analysis.table.symbol(id);
            if matches!(declared.kind, SymbolKind::TypeParameter | SymbolKind::ConstParameter)
                && declared.file == file
                && let Some(parent) = declared.parent
            {
                let span = crate::index::declaration_span(self.analysis.table.symbol(parent).syntax);
                if span.start <= offset && offset <= span.end && seen.insert(declared.name.to_string()) {
                    found.push(self.item(declared.name, CompletionKind::TypeParameter, String::new(), &replace));
                }
            }
        }
        for name in self.analysis.scopes.visible_names(file) {
            if !seen.insert(name.to_string()) {
                continue;
            }
            if let typed_music_semantics::semantics::scope::Lookup::Found(symbol) = self.analysis.scopes.lookup(file, name)
            {
                found.push(self.item(name, self.symbol_kind(symbol), self.signature(symbol), &replace));
            }
        }
        for keyword in KEYWORDS {
            if seen.insert(keyword.to_string()) {
                found.push(self.item(*keyword, CompletionKind::Keyword, String::new(), &replace));
            }
        }
        found
    }
}

/// How long the chord root at the start of `word` is: `C`, `F#`, `Bb`, `bVII`, `#IV`.
fn chord_root_length(word: &str) -> Option<usize> {
    let bytes = word.as_bytes();
    let first = *bytes.first()?;
    if (b'A'..=b'G').contains(&first) {
        let accidentals = bytes[1..].iter().take_while(|byte| matches!(byte, b'#' | b'b')).count();
        // `Cb` is C flat, but `Cbdim7`... is too; a lone `b` after the letter is a flat
        return Some(1 + accidentals);
    }
    let accidentals = bytes.iter().take_while(|byte| matches!(byte, b'#' | b'b')).count();
    let numeral = bytes[accidentals..].iter().take_while(|byte| matches!(byte, b'I' | b'V')).count();
    (numeral > 0).then_some(accidentals + numeral)
}
