//! Inlay hints: the inferred types of bindings, and what each chord of a progression
//! is in its key (`ii7`, `V7`), or which chord a degree names (`V7/V` is `D7`).

use std::ops::Range;

use typed_music_parser::ast::{ChordAtom, ChordRoot, Expression};
use typed_music_parser::walk::{Node, walk};
use typed_music_semantics::{FileId, Type};

use crate::Ide;
use crate::index::Target;
use crate::music::{chord_root, literal_key};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HintOptions {
    /// `: Type` after bindings without one.
    pub types: bool,
    /// Roman numerals after chord symbols, in a key.
    pub chord_degrees: bool,
}

impl Default for HintOptions {
    fn default() -> Self {
        HintOptions {
            types: true,
            chord_degrees: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HintKind {
    Type,
    /// About music: a degree, a chord name.
    Music,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hint {
    /// Where the hint goes: before the character at this offset.
    pub offset: usize,
    pub label: String,
    pub kind: HintKind,
}

impl<'a, 'ast> Ide<'a, 'ast> {
    /// The hints whose place lies in `range`.
    pub fn inlay_hints(&self, file: FileId, range: Range<usize>, options: HintOptions) -> Vec<Hint> {
        let ast = self.analysis.program.unit(file).ast.ast();
        let mut hints = Vec::new();
        let inside = |offset: usize| range.start <= offset && offset <= range.end;
        let mut names: Vec<Range<usize>> = Vec::new();
        let mut literals = Vec::new();
        walk(ast, &mut |node| match node {
            Node::Binding(binding) => {
                let obvious = matches!(
                    binding.value,
                    Ok(Expression::New(_) | Expression::Chords(_) | Expression::Phrase(_) | Expression::Literal(_))
                );
                if binding.annotation.is_none()
                    && binding.music_kind.is_none()
                    && !obvious
                    && let Ok(name) = &binding.name
                {
                    names.push(name.span.clone());
                }
            }
            Node::Statement(typed_music_parser::ast::Statement::For(statement)) => {
                if let Ok(variable) = &statement.variable {
                    names.push(variable.span.clone());
                }
            }
            Node::Expression(Expression::Lambda(lambda)) => {
                for param in lambda.params.iter().filter(|param| param.param_type.is_none()) {
                    names.push(param.name.span.clone());
                }
            }
            Node::Expression(Expression::Chords(literal)) => literals.push(*literal),
            _ => {}
        });

        if options.types {
            for name in names.into_iter().filter(|name| inside(name.end)) {
                let Some(reference) = self.index.at(file, name.start) else { continue };
                let ty = match reference.target {
                    Target::Local(local) => Some(self.analysis.bodies.locals[local.0 as usize].ty.clone()),
                    Target::Symbol(symbol) => self.analysis.bodies.const_types.get(&symbol).cloned(),
                    Target::Module(_) => None,
                };
                let Some(ty) = ty else { continue };
                let mut unknown = false;
                ty.visit(&mut |part| unknown |= matches!(part, Type::Error | Type::Var(_) | Type::Never));
                if unknown {
                    continue;
                }
                hints.push(Hint {
                    offset: name.end,
                    label: format!(": {}", self.display(&ty)),
                    kind: HintKind::Type,
                });
            }
        }

        if options.chord_degrees {
            for literal in literals {
                let Some(key) = literal_key(self.analysis, &self.resolver, file, literal.context.as_ref().ok()) else {
                    continue;
                };
                let Ok(rows) = &literal.rows else { continue };
                for row in rows.iter() {
                    for measure in row.measures.iter() {
                        let typed_music_parser::ast::ChordMeasure::Chords { items, .. } = measure else { continue };
                        for item in items.iter().filter(|item| inside(item.span.end)) {
                            let Ok(ChordAtom::Symbol(symbol)) = &item.chord else { continue };
                            let Some(root) = chord_root(&symbol.root, Some(&key)) else { continue };
                            let label = match &symbol.root {
                                ChordRoot::Pitch(_) => self.theory.roman(&key, root, symbol.body.value),
                                ChordRoot::Degree(_) => format!("{}{}", root.name(), symbol.body.value),
                            };
                            hints.push(Hint {
                                offset: item.span.end,
                                label,
                                kind: HintKind::Music,
                            });
                        }
                    }
                }
            }
        }
        hints.sort_by_key(|hint| hint.offset);
        hints
    }
}
