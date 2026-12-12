//! The shape of a file: its declarations (for an outline), the places to run or play
//! from (code lenses), and the call around the cursor (signature help).

use std::ops::Range;

use typed_music_diagnostics::Message;
use typed_music_parser::ast::{Expression, InterfaceMember, MusicKind, TopItem, TypeDefinition, TypeMember};
use typed_music_parser::walk::{Node, walk};
use typed_music_semantics::{CallTarget, FileId, NodeKey, SymbolKind};

use crate::Ide;
use crate::index::{Target, declaration_span};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutlineKind {
    Function,
    Method,
    Type,
    Interface,
    Enum,
    Variant,
    Field,
    Constant,
    /// A `chords` constant.
    Progression,
    /// A `phrase` constant.
    Phrase,
    Import,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outline {
    pub name: String,
    pub detail: String,
    pub kind: OutlineKind,
    /// The whole declaration.
    pub span: Range<usize>,
    /// Its name.
    pub name_span: Range<usize>,
    pub children: Vec<Outline>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LensKind {
    /// Run `main`.
    Run,
    /// Stop what is playing.
    Stop,
    /// Play the constant of this name.
    Play(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lens {
    pub span: Range<usize>,
    pub title: String,
    pub kind: LensKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignatureHelp {
    pub label: String,
    /// Byte ranges of each parameter within `label`.
    pub parameters: Vec<Range<usize>>,
    pub active: Option<usize>,
    pub documentation: String,
}

impl<'a, 'ast> Ide<'a, 'ast> {
    /// The declarations of a file, members inside their types.
    pub fn outline(&self, file: FileId) -> Vec<Outline> {
        let ast = self.analysis.program.unit(file).ast.ast();
        let detail = |target: Option<Target>| match target {
            Some(Target::Symbol(symbol)) => self.signature(symbol),
            _ => String::new(),
        };
        let symbol_at = |span: &Range<usize>| self.index.at(file, span.start).map(|reference| reference.target);
        let mut outline = Vec::new();
        for item in ast.items.iter() {
            let entry = match item {
                TopItem::Import(import) => Outline {
                    name: import.module.as_ref().map(|module| module.value.to_string()).unwrap_or_default(),
                    detail: String::new(),
                    kind: OutlineKind::Import,
                    span: import.span.clone(),
                    name_span: import.module.as_ref().map(|module| module.span.clone()).unwrap_or(import.span.clone()),
                    children: Vec::new(),
                },
                TopItem::Function(function) => {
                    let Ok(name) = &function.name else { continue };
                    Outline {
                        name: name.value.to_string(),
                        detail: detail(symbol_at(&name.span)),
                        kind: OutlineKind::Function,
                        span: function.span.clone(),
                        name_span: name.span.clone(),
                        children: Vec::new(),
                    }
                }
                TopItem::Binding(binding) => {
                    let Ok(name) = &binding.name else { continue };
                    let kind = match binding.music_kind.as_ref().map(|kind| kind.value) {
                        Some(MusicKind::Chords) => OutlineKind::Progression,
                        Some(MusicKind::Phrase) => OutlineKind::Phrase,
                        None => OutlineKind::Constant,
                    };
                    Outline {
                        name: name.value.to_string(),
                        detail: detail(symbol_at(&name.span)),
                        kind,
                        span: binding.span.clone(),
                        name_span: name.span.clone(),
                        children: Vec::new(),
                    }
                }
                TopItem::Type(declaration) => {
                    let Ok(name) = &declaration.name else { continue };
                    let mut children = Vec::new();
                    if let TypeDefinition::Nominal { body: Some(body), .. } = &declaration.definition {
                        for member in body.members.iter() {
                            match member {
                                TypeMember::Field(field) => children.push(Outline {
                                    name: field.name.value.to_string(),
                                    detail: detail(symbol_at(&field.name.span)),
                                    kind: OutlineKind::Field,
                                    span: field.span.clone(),
                                    name_span: field.name.span.clone(),
                                    children: Vec::new(),
                                }),
                                TypeMember::Function(function) => {
                                    if let Ok(name) = &function.name {
                                        children.push(Outline {
                                            name: name.value.to_string(),
                                            detail: detail(symbol_at(&name.span)),
                                            kind: OutlineKind::Method,
                                            span: function.span.clone(),
                                            name_span: name.span.clone(),
                                            children: Vec::new(),
                                        });
                                    }
                                }
                                TypeMember::AssociatedType(_) => {}
                            }
                        }
                    }
                    Outline {
                        name: name.value.to_string(),
                        detail: String::new(),
                        kind: OutlineKind::Type,
                        span: declaration.span.clone(),
                        name_span: name.span.clone(),
                        children,
                    }
                }
                TopItem::Interface(interface) => {
                    let Ok(name) = &interface.name else { continue };
                    let children = interface
                        .members
                        .iter()
                        .flat_map(|members| members.iter())
                        .filter_map(|member| match member {
                            InterfaceMember::Function(function) => function.name.as_ref().ok().map(|name| Outline {
                                name: name.value.to_string(),
                                detail: detail(symbol_at(&name.span)),
                                kind: OutlineKind::Method,
                                span: function.span.clone(),
                                name_span: name.span.clone(),
                                children: Vec::new(),
                            }),
                            InterfaceMember::AssociatedType(_) => None,
                        })
                        .collect();
                    Outline {
                        name: name.value.to_string(),
                        detail: String::new(),
                        kind: OutlineKind::Interface,
                        span: interface.span.clone(),
                        name_span: name.span.clone(),
                        children,
                    }
                }
                TopItem::Enum(declaration) => {
                    let Ok(name) = &declaration.name else { continue };
                    let children = declaration
                        .variants
                        .iter()
                        .flat_map(|variants| variants.iter())
                        .map(|variant| Outline {
                            name: variant.name.value.to_string(),
                            detail: String::new(),
                            kind: OutlineKind::Variant,
                            span: variant.span.clone(),
                            name_span: variant.name.span.clone(),
                            children: Vec::new(),
                        })
                        .collect();
                    Outline {
                        name: name.value.to_string(),
                        detail: String::new(),
                        kind: OutlineKind::Enum,
                        span: declaration.span.clone(),
                        name_span: name.span.clone(),
                        children,
                    }
                }
            };
            outline.push(entry);
        }
        outline
    }

    /// Top-level declarations of the files that are not std, whose name contains
    /// `query` (case ignored).
    pub fn workspace_symbols(&self, query: &str) -> Vec<(FileId, Outline)> {
        let query = query.to_lowercase();
        let mut found = Vec::new();
        for file in self.analysis.program.files() {
            if self.analysis.program.unit(file).is_std {
                continue;
            }
            let mut stack = self.outline(file);
            while let Some(entry) = stack.pop() {
                stack.extend(entry.children.iter().cloned());
                if entry.kind != OutlineKind::Import && entry.name.to_lowercase().contains(&query) {
                    found.push((file, Outline { children: Vec::new(), ..entry }));
                }
            }
        }
        found
    }

    /// "Run" over `main`, "Play" over each `chords` and `phrase` constant.
    pub fn lenses(&self, file: FileId) -> Vec<Lens> {
        let ast = self.analysis.program.unit(file).ast.ast();
        let mut lenses = Vec::new();
        for item in ast.items.iter() {
            match item {
                TopItem::Function(function) => {
                    if let Ok(name) = &function.name
                        && name.value == "main"
                    {
                        lenses.push(Lens {
                            span: function.span.clone(),
                            title: self.say(Message::key("ide.lens_run")),
                            kind: LensKind::Run,
                        });
                        lenses.push(Lens {
                            span: function.span.clone(),
                            title: self.say(Message::key("ide.lens_stop")),
                            kind: LensKind::Stop,
                        });
                    }
                }
                TopItem::Binding(binding) if binding.music_kind.is_some() => {
                    if let Ok(name) = &binding.name {
                        lenses.push(Lens {
                            span: binding.span.clone(),
                            title: self.say(Message::key("ide.lens_play")),
                            kind: LensKind::Play(name.value.to_string()),
                        });
                    }
                }
                _ => {}
            }
        }
        lenses
    }

    /// The function being called around the cursor, and which argument it is at.
    pub fn signature_help(&self, file: FileId, offset: usize) -> Option<SignatureHelp> {
        let ast = self.analysis.program.unit(file).ast.ast();
        let source = self.text(file);
        let mut call = None;
        walk(ast, &mut |node| {
            if let Node::Expression(Expression::Call(expression)) = node {
                let open = expression.callee.span().end;
                let end = expression.span.end;
                // an unclosed call reaches up to the cursor on the same line
                let unclosed = !source[..end].ends_with(')')
                    && offset >= end
                    && !source[end..offset].contains([')', '\n']);
                if open < offset && (offset < end || unclosed) {
                    call = Some(expression);
                }
            }
        });
        let call = call?;
        let symbol = match self.analysis.bodies.calls.get(&NodeKey::new(file, &call.span)).map(|call| &call.target) {
            Some(CallTarget::Function { symbol, .. }) => *symbol,
            _ => {
                // not resolved (being typed): what the callee's name refers to
                let callee = call.callee.span();
                match self.index.at(file, callee.end.saturating_sub(1))?.target {
                    Target::Symbol(symbol) => symbol,
                    _ => return None,
                }
            }
        };
        if self.analysis.table.symbol(symbol).kind != SymbolKind::Function {
            return None;
        }
        let signature = self.analysis.signatures.functions.get(&symbol)?;
        let name = self.analysis.table.symbol(symbol).name;
        let mut label = format!("{name}(");
        let mut parameters = Vec::new();
        for (index, param) in signature.params.iter().enumerate() {
            if index > 0 {
                label.push_str(", ");
            }
            let start = label.len();
            label.push_str(&format!("{}: {}", param.name, self.display(&param.ty)));
            if param.has_default {
                label.push_str(" = …");
            }
            parameters.push(start..label.len());
        }
        label.push(')');
        if signature.ret != typed_music_semantics::Type::named(self.analysis.lang.unit) {
            label.push_str(&format!(" -> {}", self.display(&signature.ret)));
        }

        // the argument the cursor is in: by name when named, else by position
        let active = call
            .arguments
            .iter()
            .position(|argument| offset <= argument.span.end)
            .unwrap_or(call.arguments.len());
        let active = match call.arguments.get(active).and_then(|argument| argument.name.as_ref()) {
            Some(named) => signature.params.iter().position(|param| param.name == named.value),
            None => Some(active),
        };
        let declared = self.analysis.table.symbol(symbol);
        Some(SignatureHelp {
            label,
            parameters,
            active,
            documentation: self.doc_comment(declared.file, declaration_span(declared.syntax).start),
        })
    }
}
