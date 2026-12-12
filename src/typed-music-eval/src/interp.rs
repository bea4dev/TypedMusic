//! The interpreter: walks the syntax trees, using what semantic analysis recorded about
//! them -- what each name refers to, which function each call calls -- so nothing is
//! looked up again by name.
//!
//! Locals live in one map per call, keyed by [`LocalId`]: every declaration has its own
//! id, so shadowing needs no scopes. Generic parameters are known at run time through
//! each call's [`Substitution`], which is how `T.init()` and an interface method called
//! on a `T` find the type's implementation.

mod calls;
mod expressions;
mod intrinsics;
mod literals;
mod music;
mod patterns;
mod play;
mod preview;
mod statements;

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use typed_music_diagnostics::Localized;

use typed_music_parser::ast::Expression;
use typed_music_semantics::types::{GenericValue, Substitution};
use typed_music_semantics::{
    Analysis, FileId, LocalId, NodeKey, Resolution, ResolvedCall, SymbolId, SymbolKind, SyntaxRef,
    Type,
};

use crate::error::{EvalError, EvalErrorKind, TraceEntry};
use crate::score::Score;
use crate::value::{StructValue, Value};

pub(crate) use music::Quality;

/// How much an evaluation may do before it is stopped.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// Steps: roughly, expressions evaluated and loop iterations.
    pub fuel: u64,
    /// Calls nested in each other.
    pub max_depth: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            fuel: 20_000_000,
            max_depth: 256,
        }
    }
}

/// Stops an evaluation from another thread: set it, and the evaluation ends at its next
/// check, reporting nothing.
#[derive(Debug, Clone, Default)]
pub struct CancelToken(Arc<AtomicBool>);

impl CancelToken {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn cancel(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

/// Whoever runs the program: what `play` and `print` reach.
pub trait Host {
    fn play(&mut self, score: Score);
    fn print(&mut self, text: &str);
}

/// A host that keeps what it is given.
#[derive(Debug, Default)]
pub struct RecordingHost {
    pub scores: Vec<Score>,
    pub output: Vec<String>,
}

impl Host for RecordingHost {
    fn play(&mut self, score: Score) {
        self.scores.push(score);
    }

    fn print(&mut self, text: &str) {
        self.output.push(text.to_string());
    }
}

/// Control leaving an expression some other way than with a value.
pub(crate) enum Flow<'ast> {
    Return(Value<'ast>),
    Break,
    Continue,
    Error(Box<EvalError>),
}

pub(crate) type R<'ast, T> = Result<T, Flow<'ast>>;

/// One function call (or constant, or default value) being evaluated.
pub(crate) struct Frame<'ast> {
    pub file: FileId,
    pub locals: HashMap<LocalId, Value<'ast>>,
    pub this: Option<Value<'ast>>,
    pub substitution: Arc<Substitution>,
}

impl<'ast> Frame<'ast> {
    pub fn new(file: FileId) -> Self {
        Frame {
            file,
            locals: HashMap::new(),
            this: None,
            substitution: Arc::new(Substitution::default()),
        }
    }

    pub fn with(file: FileId, substitution: Arc<Substitution>, this: Option<Value<'ast>>) -> Self {
        Frame {
            file,
            locals: HashMap::new(),
            this,
            substitution,
        }
    }
}

enum ConstState<'ast> {
    InProgress,
    Done(Value<'ast>),
    Failed,
}

/// The `std/core` types the evaluator builds values of.
pub(crate) struct StdItems {
    pub interval: SymbolId,
    pub chord_quality: SymbolId,
    pub chord: SymbolId,
    pub chord_event: SymbolId,
    pub note_event: SymbolId,
    pub chord_context: SymbolId,
    pub phrase_context: SymbolId,
    pub mode: SymbolId,
    pub severity: SymbolId,
}

pub(crate) struct Interp<'a, 'ast> {
    pub a: &'a Analysis<'ast>,
    pub limits: Limits,
    pub cancel: Option<CancelToken>,
    pub host: &'a mut dyn Host,
    pub std: StdItems,
    steps: u64,
    depth: usize,
    /// Call sites, outermost first.
    trace: Vec<TraceEntry>,
    consts: HashMap<SymbolId, ConstState<'ast>>,
    qualities: HashMap<FileId, Arc<Vec<Quality<'ast>>>>,
    field_indices: HashMap<SymbolId, usize>,
}

impl<'a, 'ast> Interp<'a, 'ast> {
    pub fn new(
        analysis: &'a Analysis<'ast>,
        limits: Limits,
        cancel: Option<CancelToken>,
        host: &'a mut dyn Host,
    ) -> Self {
        let item = |name: &str| {
            analysis
                .scopes
                .prelude_item(name)
                .unwrap_or_else(|| panic!("std/core must declare `{name}`"))
        };
        let std = StdItems {
            interval: item("Interval"),
            chord_quality: item("ChordQuality"),
            chord: item("Chord"),
            chord_event: item("ChordEvent"),
            note_event: item("NoteEvent"),
            chord_context: item("ChordContext"),
            phrase_context: item("PhraseContext"),
            mode: item("Mode"),
            severity: item("Severity"),
        };
        Interp {
            a: analysis,
            limits,
            cancel,
            host,
            std,
            steps: 0,
            depth: 0,
            trace: Vec::new(),
            consts: HashMap::new(),
            qualities: HashMap::new(),
            field_indices: HashMap::new(),
        }
    }

    // ---- errors and limits ------------------------------------------------------

    pub fn error(&self, kind: EvalErrorKind, file: FileId, span: Range<usize>) -> Flow<'ast> {
        let mut error = EvalError::new(kind, file, span);
        error.trace = self.trace.iter().rev().cloned().collect();
        // an intrinsic fails at its own call: that call is the error, not a caller
        if error
            .trace
            .first()
            .is_some_and(|entry| entry.file == error.file && entry.span == error.span)
        {
            error.trace.remove(0);
        }
        Flow::Error(Box::new(error))
    }

    pub fn fail<T>(&self, kind: EvalErrorKind, file: FileId, span: &Range<usize>) -> R<'ast, T> {
        Err(self.error(kind, file, span.clone()))
    }

    /// Counts a step; stops a runaway evaluation, or a cancelled one.
    pub fn tick(&mut self, file: FileId, span: &Range<usize>) -> R<'ast, ()> {
        self.steps += 1;
        if self.steps > self.limits.fuel {
            return self.fail(
                EvalErrorKind::OutOfFuel {
                    limit: self.limits.fuel,
                },
                file,
                span,
            );
        }
        if self.steps.is_multiple_of(4096)
            && let Some(cancel) = &self.cancel
            && cancel.is_cancelled()
        {
            return self.fail(EvalErrorKind::Cancelled, file, span);
        }
        Ok(())
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancel.as_ref().is_some_and(CancelToken::is_cancelled)
    }

    // ---- what the checker recorded ----------------------------------------------

    pub fn resolution(&self, file: FileId, span: &Range<usize>) -> Option<Resolution> {
        self.a
            .bodies
            .resolutions
            .get(&NodeKey::new(file, span))
            .copied()
    }

    pub fn call(&self, file: FileId, span: &Range<usize>) -> Option<&'a ResolvedCall> {
        self.a.bodies.calls.get(&NodeKey::new(file, span))
    }

    /// The type the checker gave an expression, with this call's generic arguments.
    pub fn type_at(&self, frame: &Frame<'ast>, span: &Range<usize>) -> Option<Type> {
        self.a
            .bodies
            .expression_types
            .get(&NodeKey::new(frame.file, span))
            .map(|ty| ty.substitute(&frame.substitution))
    }

    pub fn local(&self, frame: &Frame<'ast>, span: &Range<usize>) -> Option<LocalId> {
        match self.resolution(frame.file, span) {
            Some(Resolution::Local(id)) => Some(id),
            _ => None,
        }
    }

    /// A substitution recorded at a call, in terms of the caller's generic parameters,
    /// made concrete.
    pub fn concrete(&self, frame: &Frame<'ast>, substitution: &Substitution) -> Substitution {
        if frame.substitution.is_empty() {
            return substitution.clone();
        }
        Substitution {
            params: substitution
                .params
                .iter()
                .map(|(param, value)| (*param, value.substitute(&frame.substitution)))
                .collect(),
            this: substitution
                .this
                .as_ref()
                .map(|this| this.substitute(&frame.substitution))
                .or_else(|| frame.substitution.this.clone()),
        }
    }

    /// The type a value has at run time. Only the symbol is exact for arrays and
    /// optionals, which is all dispatch needs.
    pub fn runtime_type(&self, value: &Value<'ast>) -> Type {
        let lang = &self.a.lang;
        match value {
            Value::Unit => lang.unit(),
            Value::Bool(_) => lang.bool(),
            Value::Int(_) => lang.int(),
            Value::Rational(_) => lang.rational(),
            Value::Real(_) => lang.real(),
            Value::String(_) => lang.string(),
            Value::None => lang.optional(Type::Error),
            Value::Array(_) => lang.array(Type::Error),
            Value::Map(_) => lang.map(Type::Error, Type::Error),
            Value::Range(..) => Type::named(lang.range),
            Value::Struct(value) => value.ty.clone(),
            Value::Enum(value) => value.ty.clone(),
            Value::PitchClass(_) => Type::named(lang.pitch_class),
            Value::Note(_) => Type::named(lang.note),
            Value::Key(_) => Type::named(lang.key),
            Value::Meter(..) => Type::named(lang.meter),
            Value::Chords(_) => Type::named(lang.chords),
            Value::Phrase(_) => Type::named(lang.phrase),
            Value::Instrument(_) => Type::named(lang.instrument),
            Value::Function(_) => Type::Error,
        }
    }

    // ---- constants ----------------------------------------------------------------

    /// The value of a top-level constant, evaluated the first time it is needed.
    pub fn constant(&mut self, symbol: SymbolId, file: FileId, span: &Range<usize>) -> R<'ast, Value<'ast>> {
        match self.consts.get(&symbol) {
            Some(ConstState::Done(value)) => return Ok(value.clone()),
            Some(ConstState::Failed) => return self.fail(EvalErrorKind::AlreadyReported, file, span),
            Some(ConstState::InProgress) => return self.fail(EvalErrorKind::NotEvaluable, file, span),
            None => {}
        }
        let declaration = self.a.table.symbol(symbol);
        let SyntaxRef::Const(binding) = declaration.syntax else {
            return self.fail(EvalErrorKind::NotEvaluable, file, span);
        };
        let Ok(expression) = &binding.value else {
            return self.fail(EvalErrorKind::NotEvaluable, file, span);
        };
        self.consts.insert(symbol, ConstState::InProgress);
        let mut frame = Frame::new(declaration.file);
        let result = self.value(&mut frame, expression);
        match result {
            Ok(value) => {
                self.consts.insert(symbol, ConstState::Done(value.clone()));
                Ok(value)
            }
            Err(Flow::Error(error)) => {
                self.consts.insert(symbol, ConstState::Failed);
                Err(Flow::Error(error))
            }
            Err(_) => {
                self.consts.insert(symbol, ConstState::Failed);
                self.fail(EvalErrorKind::NotEvaluable, file, span)
            }
        }
    }

    /// Whether a constant was evaluated and failed (its error already reported).
    pub fn constant_failed(&self, symbol: SymbolId) -> bool {
        matches!(self.consts.get(&symbol), Some(ConstState::Failed))
    }

    // ---- structs --------------------------------------------------------------------

    /// The fields of a type, in declaration order.
    pub fn fields_of(&self, ty: SymbolId) -> Vec<SymbolId> {
        self.a
            .table
            .symbol(ty)
            .members
            .iter()
            .copied()
            .filter(|member| self.a.table.symbol(*member).kind == SymbolKind::Field)
            .collect()
    }

    pub fn field_index(&mut self, field: SymbolId) -> Option<usize> {
        if let Some(index) = self.field_indices.get(&field) {
            return Some(*index);
        }
        let parent = self.a.table.symbol(field).parent?;
        let index = self.fields_of(parent).iter().position(|f| *f == field)?;
        self.field_indices.insert(field, index);
        Some(index)
    }

    /// A field of a struct by name: for the std types the evaluator reads.
    pub fn field<'v>(&self, value: &'v Value<'ast>, name: &str) -> Option<&'v Value<'ast>> {
        let value = value.as_struct()?;
        let ty = value.ty.symbol()?;
        let index = self
            .fields_of(ty)
            .iter()
            .position(|field| self.a.table.symbol(*field).name == name)?;
        value.fields.get(index)
    }

    /// A `Text` value as English and translations; `None` for anything else. A plain
    /// string is English only.
    pub fn localized(&self, value: &Value<'ast>) -> Option<Localized> {
        if let Value::String(text) = value {
            return Some(Localized::plain(text.to_string()));
        }
        let ty = value.as_struct()?.ty.symbol()?;
        if ty != self.a.lang.text {
            return None;
        }
        let en = self.field(value, "en")?.as_str()?.to_string();
        let translations = self
            .field(value, "translations")
            .and_then(Value::as_map)
            .unwrap_or(&[])
            .iter()
            .filter_map(|(language, text)| Some((language.as_str()?.to_string(), text.as_str()?.to_string())))
            .collect();
        Some(Localized { en, translations })
    }

    /// The `Text` value for English and translations.
    pub fn text_value(&mut self, text: &Localized) -> R<'ast, Value<'ast>> {
        let translations = Value::map(
            text.translations
                .iter()
                .map(|(language, words)| (Value::string(language.as_str()), Value::string(words.as_str()))),
        );
        self.make_struct(
            self.a.lang.text,
            vec![("en", Value::string(text.en.as_str())), ("translations", translations)],
            None,
        )
    }

    /// A value of a std type, fields by name. Fields left out get their defaults.
    pub fn make_struct(
        &mut self,
        ty: SymbolId,
        values: Vec<(&str, Value<'ast>)>,
        origin: Option<crate::value::Source>,
    ) -> R<'ast, Value<'ast>> {
        let fields = self.fields_of(ty);
        let mut out = Vec::with_capacity(fields.len());
        for field in fields {
            let name = self.a.table.symbol(field).name;
            let value = match values.iter().find(|(given, _)| *given == name) {
                Some((_, value)) => value.clone(),
                None => self.field_default(field, Arc::new(Substitution::default()))?,
            };
            out.push(value);
        }
        Ok(Value::Struct(Arc::new(StructValue {
            ty: Type::named(ty),
            fields: out,
            origin,
        })))
    }

    pub fn field_default(&mut self, field: SymbolId, substitution: Arc<Substitution>) -> R<'ast, Value<'ast>> {
        let symbol = self.a.table.symbol(field);
        match symbol.syntax {
            SyntaxRef::Field(declaration) => match &declaration.default_value {
                Some(Ok(default)) => {
                    let mut frame = Frame::with(symbol.file, substitution, None);
                    self.value(&mut frame, default)
                }
                _ => self.fail(EvalErrorKind::NotEvaluable, symbol.file, &symbol.span),
            },
            _ => self.fail(EvalErrorKind::NotEvaluable, symbol.file, &symbol.span),
        }
    }

    /// A unit variant of a std enum, by name.
    pub fn variant(&self, enumeration: SymbolId, name: &str) -> Value<'ast> {
        match self.a.table.member(enumeration, name) {
            Some(variant) => Value::Enum(Arc::new(crate::value::EnumValue {
                ty: Type::named(enumeration),
                variant,
                payload: Vec::new(),
            })),
            None => Value::Unit,
        }
    }

    // ---- calls ----------------------------------------------------------------------

    /// Calls a declared function. `this` is the receiver of a method; for a `var this`
    /// method the receiver as the call left it comes back with the result.
    pub fn invoke(
        &mut self,
        symbol: SymbolId,
        substitution: Substitution,
        this: Option<Value<'ast>>,
        args: Vec<Value<'ast>>,
        site: (FileId, Range<usize>),
    ) -> R<'ast, (Value<'ast>, Option<Value<'ast>>)> {
        let (symbol, substitution) = self.dispatch(symbol, substitution, this.as_ref(), &site)?;
        let declaration = self.a.table.symbol(symbol);

        if self.depth >= self.limits.max_depth {
            return self.fail(
                EvalErrorKind::StackOverflow {
                    limit: self.limits.max_depth,
                },
                site.0,
                &site.1,
            );
        }
        self.depth += 1;
        self.trace.push(TraceEntry {
            file: site.0,
            span: site.1.clone(),
        });
        let result = if declaration.is_intrinsic {
            self.intrinsic(symbol, &substitution, this, args, &site)
        } else {
            self.call_body(symbol, substitution, this, args, &site)
        };
        self.trace.pop();
        self.depth -= 1;
        result
    }

    /// The function a call really runs: for an interface method, the implementation of
    /// the receiver's type (or of `This`, for a static one), or the interface's default.
    fn dispatch(
        &self,
        symbol: SymbolId,
        substitution: Substitution,
        this: Option<&Value<'ast>>,
        site: &(FileId, Range<usize>),
    ) -> R<'ast, (SymbolId, Substitution)> {
        let table = &self.a.table;
        let declaration = table.symbol(symbol);
        let Some(parent) = declaration.parent else {
            return Ok((symbol, substitution));
        };
        if table.symbol(parent).kind != SymbolKind::Interface {
            // a method of a concrete type: `This` is the receiver's type
            let mut substitution = substitution;
            if substitution.this.is_none()
                && let Some(this) = this
            {
                substitution.this = Some(self.runtime_type(this));
            }
            return Ok((symbol, substitution));
        }

        let implementor = match this {
            Some(value) => self.runtime_type(value),
            None => match &substitution.this {
                Some(ty) => ty.clone(),
                None => return self.fail(EvalErrorKind::NotEvaluable, site.0, &site.1),
            },
        };
        let Some(type_symbol) = implementor.symbol() else {
            return self.fail(EvalErrorKind::NotEvaluable, site.0, &site.1);
        };

        let own = table
            .symbol(type_symbol)
            .members
            .iter()
            .copied()
            .find(|member| {
                let member = table.symbol(*member);
                member.kind == SymbolKind::Function && member.name == declaration.name
            });
        let system = self.a.system();
        match own {
            Some(implementation) => {
                let mut concrete = system.substitution_for(&implementor);
                concrete.this = Some(implementor.clone());
                // the method's own generic parameters, by position
                let interface_generics = &self.a.table.symbol(symbol).generics;
                let own_generics = &self.a.table.symbol(implementation).generics;
                for (from, to) in interface_generics.iter().zip(own_generics) {
                    if let Some(value) = substitution.params.get(from) {
                        concrete.params.insert(*to, value.clone());
                    }
                }
                Ok((implementation, concrete))
            }
            None => {
                let has_body = self
                    .a
                    .signatures
                    .functions
                    .get(&symbol)
                    .is_some_and(|signature| signature.has_body);
                if !has_body {
                    return self.fail(EvalErrorKind::NotEvaluable, site.0, &site.1);
                }
                let mut substitution = substitution;
                substitution.this = Some(implementor);
                Ok((symbol, substitution))
            }
        }
    }

    fn call_body(
        &mut self,
        symbol: SymbolId,
        substitution: Substitution,
        this: Option<Value<'ast>>,
        args: Vec<Value<'ast>>,
        site: &(FileId, Range<usize>),
    ) -> R<'ast, (Value<'ast>, Option<Value<'ast>>)> {
        let declaration = self.a.table.symbol(symbol);
        let SyntaxRef::Function(function) = declaration.syntax else {
            return self.fail(EvalErrorKind::NotEvaluable, site.0, &site.1);
        };
        let (Some(body), Ok(params)) = (function.body, &function.params) else {
            return self.fail(EvalErrorKind::NotEvaluable, site.0, &site.1);
        };
        let mut frame = Frame::with(declaration.file, Arc::new(substitution), this);
        for (param, value) in params.params.iter().zip(args) {
            if let Some(id) = self.local(&frame, &param.name.span) {
                frame.locals.insert(id, value);
            }
        }
        let value = match self.block(&mut frame, body) {
            Ok(value) => value,
            Err(Flow::Return(value)) => value,
            Err(Flow::Break | Flow::Continue) => {
                return self.fail(EvalErrorKind::NotEvaluable, declaration.file, &body.span);
            }
            Err(error) => return Err(error),
        };
        Ok((value, frame.this))
    }

    /// The value of each parameter's default, for the parameters a call left out.
    pub fn complete_arguments(
        &mut self,
        symbol: SymbolId,
        substitution: &Substitution,
        order: &[Option<usize>],
        mut given: Vec<Option<Value<'ast>>>,
        site: &(FileId, Range<usize>),
    ) -> R<'ast, Vec<Value<'ast>>> {
        let declaration = self.a.table.symbol(symbol);
        let SyntaxRef::Function(function) = declaration.syntax else {
            return self.fail(EvalErrorKind::NotEvaluable, site.0, &site.1);
        };
        let params = match &function.params {
            Ok(params) => params.params,
            Err(()) => return self.fail(EvalErrorKind::NotEvaluable, site.0, &site.1),
        };
        let mut out = Vec::with_capacity(params.len());
        for (index, param) in params.iter().enumerate() {
            let value = match order.get(index).copied().flatten() {
                Some(argument) => given.get_mut(argument).and_then(Option::take),
                None => None,
            };
            let value = match value {
                Some(value) => value,
                None => match &param.default_value {
                    Some(Ok(default)) => {
                        let mut frame =
                            Frame::with(declaration.file, Arc::new(substitution.clone()), None);
                        self.value(&mut frame, default)?
                    }
                    _ => return self.fail(EvalErrorKind::NotEvaluable, site.0, &site.1),
                },
            };
            out.push(value);
        }
        Ok(out)
    }

    /// Calls a function value with its arguments.
    pub fn call_value(
        &mut self,
        callee: &Value<'ast>,
        mut args: Vec<Value<'ast>>,
        site: (FileId, Range<usize>),
    ) -> R<'ast, Value<'ast>> {
        let Value::Function(function) = callee else {
            return self.fail(EvalErrorKind::NotEvaluable, site.0, &site.1);
        };
        match &**function {
            crate::value::FunctionValue::Declared {
                symbol,
                substitution,
                receiver,
            } => {
                let has_receiver = self
                    .a
                    .signatures
                    .functions
                    .get(symbol)
                    .is_some_and(|signature| !signature.is_static());
                let this = match receiver {
                    Some(receiver) => Some(receiver.clone()),
                    None if has_receiver && !args.is_empty() => Some(args.remove(0)),
                    None => None,
                };
                let order: Vec<Option<usize>> = (0..args.len()).map(Some).collect();
                let given = args.into_iter().map(Some).collect();
                let args = self.complete_arguments(*symbol, substitution, &order, given, &site)?;
                Ok(self.invoke(*symbol, substitution.clone(), this, args, site)?.0)
            }
            crate::value::FunctionValue::Variant { ty, variant } => {
                Ok(Value::Enum(Arc::new(crate::value::EnumValue {
                    ty: ty.clone(),
                    variant: *variant,
                    payload: args,
                })))
            }
            crate::value::FunctionValue::Closure(closure) => {
                if self.depth >= self.limits.max_depth {
                    return self.fail(
                        EvalErrorKind::StackOverflow {
                            limit: self.limits.max_depth,
                        },
                        site.0,
                        &site.1,
                    );
                }
                let mut frame = Frame {
                    file: closure.file,
                    locals: (*closure.locals).clone(),
                    this: closure.this.as_deref().cloned(),
                    substitution: closure.substitution.clone(),
                };
                for (param, value) in closure.lambda.params.iter().zip(args) {
                    if let Some(id) = self.local(&frame, &param.name.span) {
                        frame.locals.insert(id, value);
                    }
                }
                let Ok(body) = &closure.lambda.body else {
                    return self.fail(EvalErrorKind::NotEvaluable, closure.file, &closure.lambda.span);
                };
                self.depth += 1;
                self.trace.push(TraceEntry {
                    file: site.0,
                    span: site.1.clone(),
                });
                let result = match self.value(&mut frame, body) {
                    Ok(value) | Err(Flow::Return(value)) => Ok(value),
                    Err(Flow::Break | Flow::Continue) => {
                        self.fail(EvalErrorKind::NotEvaluable, closure.file, &closure.lambda.span)
                    }
                    Err(error) => Err(error),
                };
                self.trace.pop();
                self.depth -= 1;
                result
            }
        }
    }

    /// `T` in a body: the type this call gave it.
    pub fn generic_value(&self, frame: &Frame<'ast>, param: SymbolId) -> Option<GenericValue> {
        frame.substitution.params.get(&param).cloned()
    }

    /// The value of an expression, which must have one.
    pub fn value(&mut self, frame: &mut Frame<'ast>, expression: &'ast Expression<'ast, 'ast>) -> R<'ast, Value<'ast>> {
        self.expression(frame, expression)
    }

    /// Runs a function that takes no arguments: `main`.
    pub fn run_function(&mut self, symbol: SymbolId) -> R<'ast, Value<'ast>> {
        let declaration = self.a.table.symbol(symbol);
        let site = (declaration.file, declaration.span.clone());
        // the entry point is not a call anyone made: no trace entry
        self.depth += 1;
        let result = self.call_body(symbol, Substitution::default(), None, Vec::new(), &site);
        self.depth -= 1;
        Ok(result?.0)
    }
}
