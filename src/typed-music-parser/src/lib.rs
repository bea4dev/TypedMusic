//! Parser for TypedMusic, a programming language for writing music on top of music
//! theory.
//!
//! ```
//! use typed_music_parser::TypedMusicAST;
//!
//! let ast = TypedMusicAST::parse("function main() { play(SONG) }");
//! assert!(ast.errors().is_empty());
//! ```

use std::{mem::transmute, sync::Arc};

use bumpalo::Bump;

use crate::{
    ast::SourceFile,
    error::ParseError,
    lexer::{Lexer, Token},
    parser::parse_source_file,
};

pub mod ast;
pub mod error;
pub mod lexer;
pub mod music;
pub mod parser;
pub mod walk;

/// A parsed source file, together with the arena its tree lives in.
///
/// # Why this type exists
///
/// The tree is full of `&'input str` and `&'allocator T` borrows, which is what makes
/// parsing cheap -- no string copies, no per-node heap allocation. It also means the tree
/// cannot be returned from the function that owns the source text and the arena.
///
/// So the tree is *frozen*: the source and the arena are moved into `Arc`s here, and the
/// tree is stored with its lifetimes erased. [`TypedMusicAST::ast`] hands it back re-bound
/// to `&self`, which is the real lifetime, so no borrow can outlive the arena.
///
/// Freezing is also what makes the tree `Send + Sync`, so a later compiler stage can share
/// it across threads by `Arc`. Cloning is a refcount bump -- clones share one arena and one
/// copy of the source.
#[derive(Debug, Clone)]
pub struct TypedMusicAST {
    /// Lifetimes erased. Only ever handed out through [`TypedMusicAST::ast`], which re-binds
    /// them to the borrow of `self`.
    ast: &'static SourceFile<'static, 'static>,
    /// Keeps the text alive that every identifier and literal in the tree points into.
    /// `Arc<str>` rather than `String` on purpose: cloning must not move the bytes.
    source: Arc<str>,
    errors: Arc<[ParseError]>,
    /// Comments, in source order. Lifetimes erased like `ast`.
    comments: Arc<[Token<'static>]>,
    /// Keeps every node in the tree alive. Never handed out, and never allocated from
    /// again after `parse` returns -- see the `Sync` justification below.
    allocator: Arc<Bump>,
}

// SAFETY:
//
// `Send`: everything reachable from `ast` is a shared reference into the arena, a `&str`
// into `source`, or a plain `Range<usize>` / enum / integer. None of it has thread affinity,
// and the arena and the text are kept alive by the `Arc`s in this struct, which travel
// with it.
//
// `Sync`: `Bump` is deliberately not `Sync`, because `Bump::alloc` takes `&self` and moves
// its chunk pointer. That is exactly the operation this type never performs after
// construction: `allocator` is private, no method returns a `&Bump`, and parsing happens
// once, inside `parse`, before the value exists. What remains reachable is immutable, so
// concurrent `&TypedMusicAST` readers cannot race.
//
// The `'static` in the field type is not a claim that the data is immortal; it is erased
// state. `ast()` is the only reader and it shortens the lifetime back to `&'this self`, so
// a caller can never hold a node reference after the arena has been dropped.
unsafe impl Send for TypedMusicAST {}
unsafe impl Sync for TypedMusicAST {}

impl TypedMusicAST {
    /// Parses a source file. Always succeeds: syntax errors are collected rather than
    /// thrown, and the tree keeps a hole where each broken construct was.
    #[allow(
        clippy::arc_with_non_send_sync,
        reason = "`Bump` is not `Sync`, which is the whole point of the `Sync` justification \
                  above: the arena is sealed after this function returns, so sharing it is safe"
    )]
    pub fn parse(source: impl Into<Arc<str>>) -> Self {
        let source: Arc<str> = source.into();
        let allocator = Arc::new(Bump::new());
        let mut errors = std::vec::Vec::new();

        // Both borrows point at `Arc` contents, which do not move when the `Arc`s below do.
        let mut lexer = Lexer::new(&source);
        let ast = parse_source_file(&mut lexer, &mut errors, allocator.as_ref());
        let comments: Arc<[Token]> = lexer.comments.as_slice().into();

        // SAFETY: erases lifetimes that the accessors immediately re-bind to `&self`. The
        // arena and the source text outlive these references because this struct owns them.
        let ast: &'static SourceFile<'static, 'static> = unsafe { transmute(ast) };
        let comments: Arc<[Token<'static>]> = unsafe { transmute(comments) };

        Self {
            ast,
            source,
            errors: errors.into(),
            comments,
            allocator,
        }
    }

    /// The syntax tree, borrowed for as long as this value is.
    pub fn ast<'this>(&'this self) -> &'this SourceFile<'this, 'this> {
        self.ast
    }

    /// Syntax errors, in the order they were found.
    pub fn errors(&self) -> &[ParseError] {
        &self.errors
    }

    /// Comments, in source order.
    pub fn comments<'this>(&'this self) -> &'this [Token<'this>] {
        &self.comments
    }

    /// The source text the tree's `&str`s point into. Use it to turn a span into text.
    pub fn source(&self) -> &str {
        &self.source
    }

    /// The text a node's span covers.
    pub fn text(&self, span: &std::ops::Range<usize>) -> &str {
        &self.source[span.clone()]
    }

    /// Bytes the arena has reserved for the tree.
    pub fn allocated_bytes(&self) -> usize {
        self.allocator.allocated_bytes()
    }
}

#[cfg(test)]
mod tests;
