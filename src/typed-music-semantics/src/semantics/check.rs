//! Phase 4: bodies.
//!
//! Every function body, constant initializer, field default and parameter default is
//! checked here: names are resolved to locals or symbols, every expression gets a type,
//! calls are matched to their functions, and the `const` rules and the music literals are
//! checked. The results ([`BodyCheck`]) are what the evaluator runs on.
//!
//! Inference is local, as in Rust: parameter types are written, a binding's type comes
//! from its initializer, a lambda's from where it is passed, a generic function's
//! arguments from the call. Checking is bidirectional -- each expression is checked
//! against what its context expects ([`Expect`]) -- so `[]` and `none` get their element
//! types from where they go.
//!
//! The constants are checked on demand: a body that reads a constant without a written
//! type needs the type of its initializer first. A constant whose type depends on itself
//! is reported, as is (in [`super::consts`]) one whose value does.

mod calls;
mod expressions;
mod infer;
mod literals;
mod music;
mod patterns;
mod statements;

use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::Range;

use typed_music_parser::ast::{Mutability, TypeRef};

pub use literals::MODES;
pub use music::{ARTICULATIONS, DYNAMICS, MusicLayout, MusicSlot};

use crate::error::{SemanticError, SemanticErrorKind};
use crate::program::Program;
use crate::semantics::lookup::TypeSystem;
use crate::semantics::resolve::{Signatures, TypeEnv, TypeResolver, env_for};
use crate::semantics::scope::Scopes;
use crate::symbol::{FileId, SymbolId, SymbolKind, SymbolTable, SyntaxRef};
use crate::types::{GenericValue, InterfaceRef, LangItems, Substitution, Type, TypeDisplay};

use infer::InferTable;

/// A syntax node, by where it is. Spans of distinct expressions differ, so this is
/// unique enough to hang results on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NodeKey {
    pub file: FileId,
    pub start: usize,
    pub end: usize,
}

impl NodeKey {
    pub fn new(file: FileId, span: &Range<usize>) -> NodeKey {
        NodeKey {
            file,
            start: span.start,
            end: span.end,
        }
    }
}

/// Index into [`BodyCheck::locals`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct LocalId(pub u32);

#[derive(Debug, Clone)]
pub struct LocalInfo {
    pub name: String,
    pub file: FileId,
    pub span: Range<usize>,
    pub mutable: bool,
    pub ty: Type,
}

/// What an identifier or a member name refers to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Resolution {
    Local(LocalId),
    Symbol(SymbolId),
}

#[derive(Debug, Clone)]
pub enum CallTarget {
    /// A function or method. For an interface method the evaluator dispatches on the
    /// receiver (or, for a static one, on `This` in `substitution`).
    Function {
        symbol: SymbolId,
        /// What every generic parameter in play stood for at this call, `This` included.
        substitution: Substitution,
    },
    /// `Option.Some(x)`
    Variant(SymbolId),
    /// Calling a value of function type.
    Value,
}

#[derive(Debug, Clone)]
pub struct ResolvedCall {
    pub target: CallTarget,
    /// For each parameter of the target, the index of the argument passed for it; `None`
    /// where the default is used.
    pub argument_order: Vec<Option<usize>>,
}

/// One theory a `chords` / `phrase` binding is checked against.
#[derive(Debug, Clone)]
pub struct ResolvedTheory {
    /// The theory's type.
    pub ty: Type,
    /// `ChordTheory` or `PhraseTheory`.
    pub interface: SymbolId,
    /// A bare type name: the value is `ty.init()`.
    pub by_init: bool,
    pub span: Range<usize>,
}

/// Everything the body checker found out.
#[derive(Debug, Default)]
pub struct BodyCheck {
    pub expression_types: HashMap<NodeKey, Type>,
    pub resolutions: HashMap<NodeKey, Resolution>,
    pub calls: HashMap<NodeKey, ResolvedCall>,
    pub locals: Vec<LocalInfo>,
    /// The type of every top-level constant.
    pub const_types: HashMap<SymbolId, Type>,
    /// By the span of the binding.
    pub theories: HashMap<NodeKey, Vec<ResolvedTheory>>,
    /// By the span of the literal.
    pub music: HashMap<NodeKey, MusicLayout>,
    /// The constants and functions each body refers to: what evaluating it may need.
    pub dependencies: HashMap<SymbolId, Vec<SymbolId>>,
}

#[derive(Debug, Clone)]
enum ConstState {
    InProgress,
    Done(Type),
}

/// What all body checkers share.
pub(crate) struct Context<'a, 'ast> {
    /// The sources, for the evaluator that runs on the same context later.
    #[allow(dead_code)]
    pub program: &'ast Program,
    pub table: &'a SymbolTable<'ast>,
    pub scopes: &'a Scopes<'ast>,
    pub lang: &'a LangItems,
    pub signatures: &'a Signatures,
    pub output: RefCell<BodyCheck>,
    pub errors: RefCell<Vec<SemanticError>>,
    consts: RefCell<HashMap<SymbolId, ConstState>>,
}

impl<'a, 'ast> Context<'a, 'ast> {
    pub fn new(
        program: &'ast Program,
        table: &'a SymbolTable<'ast>,
        scopes: &'a Scopes<'ast>,
        lang: &'a LangItems,
        signatures: &'a Signatures,
    ) -> Self {
        Context {
            program,
            table,
            scopes,
            lang,
            signatures,
            output: RefCell::new(BodyCheck::default()),
            errors: RefCell::new(Vec::new()),
            consts: RefCell::new(HashMap::new()),
        }
    }

    pub fn system(&self) -> TypeSystem<'a, 'ast> {
        TypeSystem {
            table: self.table,
            signatures: self.signatures,
            lang: self.lang,
        }
    }

    /// Checks every body in the program.
    pub fn check_all(&self) {
        for id in self.table.ids() {
            let symbol = self.table.symbol(id);
            match symbol.kind {
                SymbolKind::Function => {
                    if let SyntaxRef::Function(function) = symbol.syntax {
                        Checker::new(self, id).check_function(function);
                    }
                }
                SymbolKind::Const => {
                    self.const_type(id, None);
                }
                SymbolKind::Field => {
                    if let SyntaxRef::Field(field) = symbol.syntax
                        && let Some(Ok(default)) = &field.default_value
                    {
                        let ty = self
                            .signatures
                            .fields
                            .get(&id)
                            .cloned()
                            .unwrap_or(Type::Error);
                        Checker::new(self, id).check_default(default, ty);
                    }
                }
                _ => {}
            }
        }
    }

    /// The type of a top-level constant, checking its initializer first if that is
    /// what decides it. `from` is where it is read, for the cycle error.
    pub fn const_type(&self, id: SymbolId, from: Option<(FileId, Range<usize>)>) -> Type {
        let state = self.consts.borrow().get(&id).cloned();
        match state {
            Some(ConstState::Done(ty)) => return ty,
            Some(ConstState::InProgress) => {
                // an annotated constant can be read while its own initializer is checked
                if let Some(Some(ty)) = self.signatures.consts.get(&id) {
                    return ty.clone();
                }
                let symbol = self.table.symbol(id);
                let (file, span) = from.unwrap_or((symbol.file, symbol.span.clone()));
                self.errors.borrow_mut().push(SemanticError::new(
                    SemanticErrorKind::ConstTypeCycle {
                        name: symbol.name.to_string(),
                    },
                    file,
                    span,
                ));
                return Type::Error;
            }
            None => {}
        }

        self.consts.borrow_mut().insert(id, ConstState::InProgress);
        let ty = match self.table.symbol(id).syntax {
            SyntaxRef::Const(binding) => Checker::new(self, id).check_const_binding(binding),
            _ => Type::Error,
        };
        self.consts
            .borrow_mut()
            .insert(id, ConstState::Done(ty.clone()));
        self.output.borrow_mut().const_types.insert(id, ty.clone());
        ty
    }

    pub fn display(&self, ty: &Type) -> String {
        TypeDisplay {
            table: self.table,
            lang: Some(self.lang),
        }
        .show(ty)
    }

    pub fn display_interface(&self, interface: &InterfaceRef) -> String {
        TypeDisplay {
            table: self.table,
            lang: Some(self.lang),
        }
        .show_interface(interface)
    }
}

/// What the context of an expression expects of it.
#[derive(Debug, Clone)]
pub(crate) enum Expect {
    /// Nothing: the expression decides its own type.
    None,
    /// A value of this type.
    Type(Type),
    /// The value is thrown away: a statement, or the tail of a block whose value is
    /// `unit`. Branches need not agree.
    Discard,
}

impl Expect {
    fn ty(&self) -> Option<&Type> {
        match self {
            Expect::Type(ty) => Some(ty),
            _ => None,
        }
    }
}

#[derive(Debug, Clone)]
struct Local {
    id: LocalId,
    name: String,
    mutable: bool,
    ty: Type,
    /// The frame it belongs to: a lambda may read but not assign the locals of the
    /// function around it.
    frame: usize,
}

#[derive(Debug, Clone)]
enum ScopeEntry {
    Local(Local),
    /// A function declared in the block.
    Function(SymbolId),
}

/// A function or lambda body being checked.
#[derive(Debug, Clone)]
struct Frame {
    /// `None` where `return` is not allowed: a constant initializer, a default value.
    return_type: Option<Type>,
    loops: usize,
    is_const: bool,
}

/// A generic bound to check once inference is done.
#[derive(Debug, Clone)]
struct Obligation {
    ty: Type,
    bound: InterfaceRef,
    span: Range<usize>,
}

pub(crate) struct Checker<'c, 'a, 'ast> {
    cx: &'c Context<'a, 'ast>,
    file: FileId,
    /// The function, constant or field whose body this is.
    owner: SymbolId,
    env: TypeEnv,
    infer: InferTable,
    scopes: Vec<Vec<(String, ScopeEntry)>>,
    frames: Vec<Frame>,
    /// `let this` / `var this`, when the body is a method.
    receiver: Option<Mutability>,
    /// Inside a `const` initializer or a theory list, even in a non-const body.
    const_depth: usize,
    recorded_types: Vec<(NodeKey, Type)>,
    recorded_calls: Vec<(NodeKey, ResolvedCall)>,
    recorded_locals: Vec<LocalId>,
    /// Bindings without a written type, to report if inference leaves them open.
    unannotated: Vec<(LocalId, Range<usize>)>,
    obligations: Vec<Obligation>,
    dependencies: Vec<SymbolId>,
}

impl<'c, 'a, 'ast> Checker<'c, 'a, 'ast> {
    pub fn new(cx: &'c Context<'a, 'ast>, owner: SymbolId) -> Self {
        let env = env_for(cx.table, cx.signatures, cx.lang, owner);
        Checker {
            cx,
            file: cx.table.symbol(owner).file,
            owner,
            env,
            infer: InferTable::default(),
            scopes: vec![Vec::new()],
            frames: Vec::new(),
            receiver: None,
            const_depth: 0,
            recorded_types: Vec::new(),
            recorded_calls: Vec::new(),
            recorded_locals: Vec::new(),
            unannotated: Vec::new(),
            obligations: Vec::new(),
            dependencies: Vec::new(),
        }
    }

    // ---- entry points ----------------------------------------------------------

    fn check_function(mut self, function: &'ast typed_music_parser::ast::FunctionDeclaration<'ast, 'ast>) {
        let Some(signature) = self.cx.signatures.functions.get(&self.owner).cloned() else {
            return;
        };
        self.receiver = signature.receiver;
        self.frames.push(Frame {
            return_type: Some(signature.ret.clone()),
            loops: 0,
            is_const: signature.is_const,
        });

        if let Ok(list) = &function.params {
            for (param, param_signature) in list.params.iter().zip(&signature.params) {
                if let Some(Ok(default)) = &param.default_value {
                    self.const_depth += 1;
                    self.check_expression(default, Expect::Type(param_signature.ty.clone()));
                    self.const_depth -= 1;
                }
                self.declare_local(
                    param.name.value,
                    &param.name.span,
                    false,
                    param_signature.ty.clone(),
                );
            }
        }

        if let Some(body) = function.body {
            let unit = self.cx.lang.unit();
            let expect = if signature.ret == unit {
                Expect::Discard
            } else {
                Expect::Type(signature.ret.clone())
            };
            self.check_block(body, expect);
        }
        self.finish();
    }

    /// A top-level constant: its initializer, checked at compile time.
    fn check_const_binding(
        mut self,
        binding: &'ast typed_music_parser::ast::Binding<'ast, 'ast>,
    ) -> Type {
        self.frames.push(Frame {
            return_type: None,
            loops: 0,
            is_const: true,
        });
        let ty = self.check_binding_value(binding, true, true);
        let ty = self.infer.finish(&ty, self.cx.lang);
        if let (Ok(name), true) = (&binding.name, ty.has_holes() && !ty.is_error()) {
            self.error(
                SemanticErrorKind::CannotInferType {
                    name: name.value.to_string(),
                },
                name.span.clone(),
            );
        }
        self.finish();
        ty
    }

    /// A field default: checked at compile time.
    fn check_default(mut self, default: &'ast typed_music_parser::ast::Expression<'ast, 'ast>, ty: Type) {
        self.frames.push(Frame {
            return_type: None,
            loops: 0,
            is_const: true,
        });
        self.check_expression(default, Expect::Type(ty));
        self.finish();
    }

    /// Settles inference and hands the results over.
    fn finish(mut self) {
        // integral variables default to `int` before the bounds are checked
        for obligation in std::mem::take(&mut self.obligations) {
            let ty = self.infer.finish(&obligation.ty, self.cx.lang);
            let ty = self.cx.system().normalize(&ty);
            let bound = InterfaceRef {
                symbol: obligation.bound.symbol,
                args: obligation
                    .bound
                    .args
                    .iter()
                    .map(|arg| match arg {
                        GenericValue::Type(ty) => {
                            GenericValue::Type(self.infer.finish(ty, self.cx.lang))
                        }
                        other => other.clone(),
                    })
                    .collect(),
            };
            if !self
                .cx
                .system()
                .implements(&ty, &bound, &self.env.predicates)
            {
                self.error(
                    SemanticErrorKind::BoundNotSatisfied {
                        ty: self.cx.display(&ty),
                        bound: self.cx.display_interface(&bound),
                    },
                    obligation.span,
                );
            }
        }

        for (local, span) in std::mem::take(&mut self.unannotated) {
            let ty = {
                let output = self.cx.output.borrow();
                output.locals[local.0 as usize].ty.clone()
            };
            let resolved = self.infer.resolve(&ty);
            let open = {
                let mut open = false;
                resolved.visit(&mut |part| {
                    open |= matches!(part, Type::Var(_)) && !self.infer.is_integral(part)
                });
                open
            };
            if open {
                let name = self.cx.output.borrow().locals[local.0 as usize].name.clone();
                self.error(SemanticErrorKind::CannotInferType { name }, span);
            }
        }

        let lang = self.cx.lang;
        let mut output = self.cx.output.borrow_mut();
        for (key, ty) in self.recorded_types.drain(..) {
            output.expression_types.insert(key, self.infer.finish(&ty, lang));
        }
        for local in self.recorded_locals.drain(..) {
            let ty = self.infer.finish(&output.locals[local.0 as usize].ty, lang);
            output.locals[local.0 as usize].ty = ty;
        }
        for (key, mut call) in self.recorded_calls.drain(..) {
            if let CallTarget::Function { substitution, .. } = &mut call.target {
                for value in substitution.params.values_mut() {
                    if let GenericValue::Type(ty) = value {
                        *ty = self.infer.finish(ty, lang);
                    }
                }
                if let Some(this) = &mut substitution.this {
                    *this = self.infer.finish(this, lang);
                }
            }
            output.calls.insert(key, call);
        }
        let mut dependencies = std::mem::take(&mut self.dependencies);
        dependencies.sort();
        dependencies.dedup();
        output
            .dependencies
            .entry(self.owner)
            .or_default()
            .extend(dependencies);
    }

    // ---- shared helpers --------------------------------------------------------

    fn error(&self, kind: SemanticErrorKind, span: Range<usize>) {
        self.cx
            .errors
            .borrow_mut()
            .push(SemanticError::new(kind, self.file, span));
    }

    fn display(&self, ty: &Type) -> String {
        let resolved = self.infer.resolve(ty);
        self.cx.display(&resolved)
    }

    fn is_const_context(&self) -> bool {
        self.const_depth > 0 || self.frames.last().is_some_and(|frame| frame.is_const)
    }

    fn frame(&mut self) -> &mut Frame {
        self.frames.last_mut().expect("a body is checked inside a frame")
    }

    fn record_type(&mut self, span: &Range<usize>, ty: &Type) {
        self.recorded_types
            .push((NodeKey::new(self.file, span), ty.clone()));
    }

    fn record_resolution(&self, span: &Range<usize>, resolution: Resolution) {
        self.cx
            .output
            .borrow_mut()
            .resolutions
            .insert(NodeKey::new(self.file, span), resolution);
    }

    fn depend(&mut self, symbol: SymbolId) {
        self.dependencies.push(symbol);
    }

    fn declare_local(&mut self, name: &str, span: &Range<usize>, mutable: bool, ty: Type) -> LocalId {
        let id = {
            let mut output = self.cx.output.borrow_mut();
            output.locals.push(LocalInfo {
                name: name.to_string(),
                file: self.file,
                span: span.clone(),
                mutable,
                ty: ty.clone(),
            });
            LocalId(output.locals.len() as u32 - 1)
        };
        self.recorded_locals.push(id);
        self.record_resolution(span, Resolution::Local(id));
        let frame = self.frames.len().saturating_sub(1);
        if name != "_" {
            self.scopes.last_mut().expect("a scope").push((
                name.to_string(),
                ScopeEntry::Local(Local {
                    id,
                    name: name.to_string(),
                    mutable,
                    ty,
                    frame,
                }),
            ));
        }
        id
    }

    fn lookup_local(&self, name: &str) -> Option<&ScopeEntry> {
        self.scopes
            .iter()
            .rev()
            .flat_map(|scope| scope.iter().rev())
            .find(|(candidate, _)| candidate == name)
            .map(|(_, entry)| entry)
    }

    fn local_names(&self) -> Vec<String> {
        self.scopes
            .iter()
            .flat_map(|scope| scope.iter().map(|(name, _)| name.clone()))
            .collect()
    }

    fn resolve_type(&mut self, written: &TypeRef) -> Type {
        let mut errors = Vec::new();
        let ty = TypeResolver {
            table: self.cx.table,
            scopes: self.cx.scopes,
            lang: self.cx.lang,
            signatures: self.cx.signatures,
            errors: &mut errors,
        }
        .resolve_type(&self.env, written);
        self.cx.errors.borrow_mut().extend(errors);
        ty
    }

    fn type_resolver<'r>(&'r self, errors: &'r mut Vec<SemanticError>) -> TypeResolver<'r, 'ast> {
        TypeResolver {
            table: self.cx.table,
            scopes: self.cx.scopes,
            lang: self.cx.lang,
            signatures: self.cx.signatures,
            errors,
        }
    }

    /// Unifies, reporting a mismatch at `span`.
    fn unify(&mut self, expected: &Type, found: &Type, span: &Range<usize>) -> bool {
        if self.infer.unify(found, expected, self.cx.lang).is_ok() {
            return true;
        }
        self.error(
            SemanticErrorKind::TypeMismatch {
                expected: self.display(expected),
                found: self.display(found),
            },
            span.clone(),
        );
        false
    }

    /// Makes a value of type `found` acceptable where `expected` is: unification, plus
    /// `T` to `T?`.
    fn coerce(&mut self, found: &Type, expected: &Type, span: &Range<usize>) -> Type {
        let found_shallow = self.infer.shallow(found);
        let expected_shallow = self.infer.shallow(expected);
        if matches!(found_shallow, Type::Never) {
            return expected.clone();
        }
        if let Some(inner) = self.cx.lang.optional_inner(&expected_shallow).cloned() {
            let found_is_optional = self.cx.lang.optional_inner(&found_shallow).is_some();
            // an integer literal is a number, not an optional, whatever it ends up as
            let found_is_known = !matches!(found_shallow, Type::Var(_) | Type::Error)
                || self.infer.is_integral(&found_shallow);
            if found_is_known && !found_is_optional {
                self.unify(&inner, found, span);
                return expected.clone();
            }
        }
        self.unify(expected, found, span);
        expected.clone()
    }

    /// Fresh inference variables for a declaration's generic parameters.
    fn fresh_generics(&mut self, params: &[SymbolId]) -> Substitution {
        let mut substitution = Substitution::default();
        for param in params {
            let value = match self.cx.table.symbol(*param).kind {
                SymbolKind::ConstParameter => GenericValue::Const(crate::types::ConstValue::Error),
                _ => GenericValue::Type(self.infer.fresh()),
            };
            substitution.params.insert(*param, value);
        }
        substitution
    }

    /// Requires `ty` to implement each bound, once inference is done.
    fn require_bounds(&mut self, predicates: &[crate::types::Predicate], substitution: &Substitution, span: &Range<usize>) {
        for predicate in predicates {
            self.obligations.push(Obligation {
                ty: predicate.target.substitute(substitution),
                bound: predicate.bound.substitute(substitution),
                span: span.clone(),
            });
        }
    }

    /// The type with inference so far applied and projections on known types replaced.
    fn settle(&mut self, ty: &Type) -> Type {
        let resolved = self.infer.resolve(ty);
        self.cx.system().normalize(&resolved)
    }
}
