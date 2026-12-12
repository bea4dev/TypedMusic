//! Semantic highlighting: every token classified, names by what they resolve to, and
//! music notation by its parts (chord symbols, notes, note values, dynamics...).
//!
//! The kinds are LSP's standard ones, so an editor colours them without configuration.

use std::ops::Range;

use typed_music_parser::ast::{ChordAtom, ContextItem, KeySpec, PhraseAtom};
use typed_music_parser::lexer::{Lexer, TokenKind};
use typed_music_parser::walk::{Node, walk};
use typed_music_semantics::{FileId, SymbolKind};

use crate::Ide;
use crate::index::Target;

/// The token types, in legend order.
pub const TOKEN_TYPES: &[&str] = &[
    "namespace",
    "type",
    "class",
    "enum",
    "interface",
    "struct",
    "typeParameter",
    "parameter",
    "variable",
    "property",
    "enumMember",
    "function",
    "method",
    "keyword",
    "modifier",
    "comment",
    "string",
    "number",
    "operator",
    "decorator",
    "macro",
    "regexp",
];

/// The token modifiers, in legend order: bit `1 << index`.
pub const TOKEN_MODIFIERS: &[&str] = &["declaration", "readonly", "static", "defaultLibrary", "modification"];

const DECLARATION: u32 = 1;
const READONLY: u32 = 2;
const STATIC: u32 = 4;
const DEFAULT_LIBRARY: u32 = 8;
const MODIFICATION: u32 = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum TokenType {
    Namespace,
    Type,
    Class,
    Enum,
    Interface,
    Struct,
    TypeParameter,
    Parameter,
    Variable,
    Property,
    EnumMember,
    Function,
    Method,
    Keyword,
    Modifier,
    Comment,
    String,
    Number,
    Operator,
    Decorator,
    Macro,
    Regexp,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Token {
    pub span: Range<usize>,
    pub ty: TokenType,
    /// Bits of [`TOKEN_MODIFIERS`].
    pub modifiers: u32,
}

impl<'a, 'ast> Ide<'a, 'ast> {
    /// Every classified token of a file, in order, none overlapping. A token may span
    /// lines (a block comment).
    pub fn semantic_tokens(&self, file: FileId) -> Vec<Token> {
        let unit = self.analysis.program.unit(file);
        let source = unit.ast.source();
        let mut music: Vec<Token> = Vec::new();
        let mut push = |span: Range<usize>, ty: TokenType| {
            if !span.is_empty() {
                music.push(Token { span, ty, modifiers: 0 });
            }
        };
        walk(unit.ast.ast(), &mut |node| match node {
            Node::ChordItem(item) => {
                if let Some(unchecked) = &item.unchecked {
                    push(unchecked.clone(), TokenType::Operator);
                }
                match &item.chord {
                    Ok(ChordAtom::Symbol(symbol)) => push(symbol.text.span.clone(), TokenType::Class),
                    Ok(ChordAtom::Placeholder(span)) => push(span.clone(), TokenType::Regexp),
                    Err(()) => {}
                }
                if let Some(duration) = &item.duration {
                    push(duration.span.clone(), TokenType::Number);
                }
            }
            Node::NoteItem(note) => {
                if let Some(unchecked) = &note.unchecked {
                    push(unchecked.clone(), TokenType::Operator);
                }
                match &note.atom {
                    Ok(PhraseAtom::Tone(tone)) => push(tone.span(), TokenType::EnumMember),
                    Ok(PhraseAtom::Chord { tones, .. }) => {
                        for tone in tones.iter() {
                            push(tone.span(), TokenType::EnumMember);
                        }
                    }
                    Ok(PhraseAtom::Rest(span)) => push(span.clone(), TokenType::Macro),
                    Ok(PhraseAtom::Placeholder(span)) => push(span.clone(), TokenType::Regexp),
                    Err(()) => {}
                }
                if let Some(duration) = &note.duration {
                    push(duration.span.clone(), TokenType::Number);
                }
                for articulation in note.articulations.iter().flatten() {
                    let start = articulation.span.start;
                    let start = if source[..start].ends_with('^') { start - 1 } else { start };
                    push(start..articulation.span.end, TokenType::Decorator);
                }
                if let Some(tie) = &note.tie {
                    push(tie.clone(), TokenType::Operator);
                }
            }
            Node::Dynamic(dynamic) => push(dynamic.span.clone(), TokenType::Decorator),
            Node::Tuplet(tuplet) => {
                push(tuplet.count.span.clone(), TokenType::Number);
                if let Some(Ok(space)) = &tuplet.in_time_of {
                    push(space.span.clone(), TokenType::Number);
                }
            }
            Node::ContextItem(ContextItem::Key { key: Ok(KeySpec::Literal { tonic, mode, .. }), .. }) => {
                push(tonic.span.clone(), TokenType::EnumMember);
                push(mode.span.clone(), TokenType::EnumMember);
            }
            _ => {}
        });
        music.sort_by_key(|token| token.span.start);
        music.dedup_by(|later, earlier| later.span.start < earlier.span.end);

        let mut tokens: Vec<Token> = Vec::new();
        let mut music_index = 0;
        let lexer = Lexer::new(source).enable_comment_token();
        for token in lexer {
            while music_index < music.len() && music[music_index].span.end <= token.span.start {
                tokens.push(music[music_index].clone());
                music_index += 1;
            }
            if music
                .get(music_index)
                .is_some_and(|covering| covering.span.start < token.span.end)
            {
                continue;
            }
            if let Some(classified) = self.classify(file, &token.kind, token.span.clone()) {
                tokens.push(classified);
            }
        }
        tokens.extend(music.drain(music_index..));
        tokens
    }

    fn classify(&self, file: FileId, kind: &TokenKind, span: Range<usize>) -> Option<Token> {
        let plain = |ty| Some(Token { span: span.clone(), ty, modifiers: 0 });
        match kind {
            TokenKind::LineComment | TokenKind::BlockComment => plain(TokenType::Comment),
            TokenKind::StringLiteral | TokenKind::TaggedLiteral => plain(TokenType::String),
            TokenKind::IntegerLiteral | TokenKind::RealLiteral => plain(TokenType::Number),
            TokenKind::Arrow
            | TokenKind::FatArrow
            | TokenKind::VerticalLine
            | TokenKind::DoubleVerticalLine
            | TokenKind::Percent
            | TokenKind::QuestionMark => plain(TokenType::Operator),
            TokenKind::Identifier => self.classify_name(file, span),
            kind if kind.is_contextual_keyword() => self.classify_name(file, span.clone()).or_else(|| plain(TokenType::Keyword)),
            kind if kind.is_reserved_keyword() => plain(TokenType::Keyword),
            _ => None,
        }
    }

    fn classify_name(&self, file: FileId, span: Range<usize>) -> Option<Token> {
        let refs = self.index.in_file(file);
        let first = refs.partition_point(|reference| reference.span.start < span.start);
        let reference = refs[first..]
            .iter()
            .take_while(|reference| reference.span.start == span.start)
            .find(|reference| reference.span == span)?;
        let mut modifiers = 0;
        if reference.declaration {
            modifiers |= DECLARATION;
        }
        if reference.write {
            modifiers |= MODIFICATION;
        }
        let ty = match reference.target {
            Target::Module(_) => TokenType::Namespace,
            Target::Local(local) => {
                if !self.analysis.bodies.locals[local.0 as usize].mutable {
                    modifiers |= READONLY;
                }
                TokenType::Variable
            }
            Target::Symbol(symbol) => {
                let table = &self.analysis.table;
                let declared = table.symbol(symbol);
                if self.analysis.program.unit(declared.file).is_std {
                    modifiers |= DEFAULT_LIBRARY;
                }
                let in_type = declared
                    .parent
                    .is_some_and(|parent| table.symbol(parent).kind != SymbolKind::Module);
                match declared.kind {
                    SymbolKind::Module => TokenType::Namespace,
                    SymbolKind::Type | SymbolKind::Alias | SymbolKind::AssociatedType => TokenType::Type,
                    SymbolKind::Interface => TokenType::Interface,
                    SymbolKind::Enum => TokenType::Enum,
                    SymbolKind::Variant => TokenType::EnumMember,
                    SymbolKind::Function => {
                        if self
                            .analysis
                            .signatures
                            .functions
                            .get(&symbol)
                            .is_some_and(|signature| signature.receiver.is_none())
                            && in_type
                        {
                            modifiers |= STATIC;
                        }
                        if in_type { TokenType::Method } else { TokenType::Function }
                    }
                    SymbolKind::Field => TokenType::Property,
                    SymbolKind::Const => {
                        modifiers |= READONLY;
                        TokenType::Variable
                    }
                    SymbolKind::TypeParameter => TokenType::TypeParameter,
                    SymbolKind::ConstParameter => TokenType::Parameter,
                }
            }
        };
        Some(Token { span, ty, modifiers })
    }
}
