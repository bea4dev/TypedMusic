//! The types the checker computes with.
//!
//! Every type is nominal except functions: `int` is the `std/core` declaration `type int`,
//! `[T]` is `Array<T>` and `T?` is `Optional<T>` (see [`LangItems`]). So a member lookup on
//! any value is a lookup in some declaration's members, and the primitive types need no
//! special case beyond the operators.

use std::collections::HashMap;
use std::fmt::Write;
use std::sync::Arc;

use typed_music_parser::ast::Mutability;

use crate::symbol::{SymbolId, SymbolKind, SymbolTable};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Type {
    /// A type, an enum, or a primitive, with its generic arguments.
    Named {
        symbol: SymbolId,
        args: Arc<[GenericValue]>,
    },
    /// `function(A, B) -> C`
    Function {
        params: Arc<[Type]>,
        ret: Arc<Type>,
    },
    /// A generic type parameter.
    Param(SymbolId),
    /// `This` inside an interface: whichever type implements it.
    This,
    /// `T.Output`: an associated type of a type that is not known yet.
    Projection {
        base: Arc<Type>,
        /// The associated type in the interface that declares it.
        associated: SymbolId,
    },
    /// An inference variable. Only ever seen inside the body checker.
    Var(u32),
    /// The type of `return`, `break` and `continue`: converts to anything.
    Never,
    /// Something already reported. Converts to and from anything, silently.
    Error,
}

impl Type {
    pub fn named(symbol: SymbolId) -> Type {
        Type::Named {
            symbol,
            args: Arc::from([]),
        }
    }

    pub fn named_with(symbol: SymbolId, args: Vec<GenericValue>) -> Type {
        Type::Named {
            symbol,
            args: args.into(),
        }
    }

    pub fn function(params: Vec<Type>, ret: Type) -> Type {
        Type::Function {
            params: params.into(),
            ret: Arc::new(ret),
        }
    }

    pub fn is_error(&self) -> bool {
        matches!(self, Type::Error)
    }

    /// The symbol of a named type.
    pub fn symbol(&self) -> Option<SymbolId> {
        match self {
            Type::Named { symbol, .. } => Some(*symbol),
            _ => None,
        }
    }

    /// The `index`th generic argument, when it is a type.
    pub fn type_arg(&self, index: usize) -> Option<&Type> {
        match self {
            Type::Named { args, .. } => match args.get(index) {
                Some(GenericValue::Type(ty)) => Some(ty),
                _ => None,
            },
            _ => None,
        }
    }

    /// Whether anything in the type is still an inference variable or an error.
    pub fn has_holes(&self) -> bool {
        let mut found = false;
        self.visit(&mut |ty| found |= matches!(ty, Type::Var(_) | Type::Error));
        found
    }

    pub fn contains_var(&self, var: u32) -> bool {
        let mut found = false;
        self.visit(&mut |ty| found |= *ty == Type::Var(var));
        found
    }

    /// Calls `f` on this type and every type inside it.
    pub fn visit(&self, f: &mut dyn FnMut(&Type)) {
        f(self);
        match self {
            Type::Named { args, .. } => {
                for arg in args.iter() {
                    if let GenericValue::Type(ty) = arg {
                        ty.visit(f);
                    }
                }
            }
            Type::Function { params, ret } => {
                for param in params.iter() {
                    param.visit(f);
                }
                ret.visit(f);
            }
            Type::Projection { base, .. } => base.visit(f),
            _ => {}
        }
    }

    /// Rebuilds the type bottom-up, `f` replacing each part it returns `Some` for.
    pub fn map(&self, f: &mut dyn FnMut(&Type) -> Option<Type>) -> Type {
        if let Some(replaced) = f(self) {
            return replaced;
        }
        match self {
            Type::Named { symbol, args } => Type::Named {
                symbol: *symbol,
                args: args.iter().map(|arg| arg.map(f)).collect(),
            },
            Type::Function { params, ret } => Type::Function {
                params: params.iter().map(|param| param.map(f)).collect(),
                ret: Arc::new(ret.map(f)),
            },
            Type::Projection { base, associated } => Type::Projection {
                base: Arc::new(base.map(f)),
                associated: *associated,
            },
            other => other.clone(),
        }
    }

    /// Replaces generic parameters and `This` as `substitution` says.
    pub fn substitute(&self, substitution: &Substitution) -> Type {
        if substitution.is_empty() {
            return self.clone();
        }
        self.map(&mut |ty| match ty {
            Type::Param(param) => match substitution.params.get(param) {
                Some(GenericValue::Type(replacement)) => Some(replacement.clone()),
                _ => None,
            },
            Type::This => substitution.this.clone(),
            _ => None,
        })
    }
}

/// A generic argument: a type, or the value of a `const` parameter.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum GenericValue {
    Type(Type),
    Const(ConstValue),
}

impl GenericValue {
    fn map(&self, f: &mut dyn FnMut(&Type) -> Option<Type>) -> GenericValue {
        match self {
            GenericValue::Type(ty) => GenericValue::Type(ty.map(f)),
            GenericValue::Const(value) => GenericValue::Const(value.clone()),
        }
    }

    pub fn substitute(&self, substitution: &Substitution) -> GenericValue {
        match self {
            GenericValue::Type(ty) => GenericValue::Type(ty.substitute(substitution)),
            GenericValue::Const(ConstValue::Param(param)) => {
                match substitution.params.get(param) {
                    Some(value @ GenericValue::Const(_)) => value.clone(),
                    _ => self.clone(),
                }
            }
            GenericValue::Const(_) => self.clone(),
        }
    }
}

/// The value of a const generic argument, as far as the checker can tell it apart from
/// others without evaluating anything: literals compare by value, constants by identity.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ConstValue {
    Int(i64),
    Bool(bool),
    String(Arc<str>),
    /// A `const N: int` parameter.
    Param(SymbolId),
    /// A top-level constant.
    Constant(SymbolId),
    Error,
}

/// An interface with its generic arguments: a bound.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct InterfaceRef {
    pub symbol: SymbolId,
    pub args: Arc<[GenericValue]>,
}

impl InterfaceRef {
    pub fn substitute(&self, substitution: &Substitution) -> InterfaceRef {
        InterfaceRef {
            symbol: self.symbol,
            args: self
                .args
                .iter()
                .map(|arg| arg.substitute(substitution))
                .collect(),
        }
    }
}

/// `target: bound`, from a generic parameter's bound or a `where` clause.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Predicate {
    pub target: Type,
    pub bound: InterfaceRef,
}

/// What generic parameters (and `This`) stand for at one use.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Substitution {
    pub params: HashMap<SymbolId, GenericValue>,
    pub this: Option<Type>,
}

impl Substitution {
    pub fn is_empty(&self) -> bool {
        self.params.is_empty() && self.this.is_none()
    }

    /// Maps `params` to `args` in order; missing arguments are left alone.
    pub fn from_pairs(params: &[SymbolId], args: &[GenericValue]) -> Substitution {
        Substitution {
            params: params.iter().copied().zip(args.iter().cloned()).collect(),
            this: None,
        }
    }

    pub fn with_this(mut self, this: Type) -> Substitution {
        self.this = Some(this);
        self
    }

    /// Applies `self`, then `other`.
    pub fn then(&self, other: &Substitution) -> Substitution {
        let mut params: HashMap<SymbolId, GenericValue> = self
            .params
            .iter()
            .map(|(param, value)| (*param, value.substitute(other)))
            .collect();
        for (param, value) in &other.params {
            params.entry(*param).or_insert_with(|| value.clone());
        }
        Substitution {
            params,
            this: self
                .this
                .as_ref()
                .map(|this| this.substitute(other))
                .or_else(|| other.this.clone()),
        }
    }
}

// ============================================================================
// signatures
// ============================================================================

#[derive(Debug, Clone)]
pub struct ParameterSignature {
    pub name: String,
    pub ty: Type,
    pub has_default: bool,
}

#[derive(Debug, Clone)]
pub struct FunctionSignature {
    /// The function's own generic parameters (not those of the type it is in).
    pub generics: Vec<SymbolId>,
    /// `let this` / `var this`; `None` for a static function.
    pub receiver: Option<Mutability>,
    pub params: Vec<ParameterSignature>,
    pub ret: Type,
    pub is_const: bool,
    /// Bounds on the function's own generic parameters, and its `where` clause.
    pub predicates: Vec<Predicate>,
    /// Declared without a body: an interface requirement, or an intrinsic.
    pub has_body: bool,
}

impl FunctionSignature {
    pub fn is_static(&self) -> bool {
        self.receiver.is_none()
    }

    /// The type of the function as a value, the receiver left out.
    pub fn as_type(&self) -> Type {
        Type::function(
            self.params.iter().map(|param| param.ty.clone()).collect(),
            self.ret.clone(),
        )
    }
}

/// A type, interface or enum: its bounds and the predicates its body may assume.
#[derive(Debug, Clone, Default)]
pub struct TypeSignature {
    /// The interfaces a type implements, or the super interfaces of an interface.
    pub bounds: Vec<InterfaceRef>,
    /// The bounds of its generic parameters and its `where` clause.
    pub predicates: Vec<Predicate>,
}

#[derive(Debug, Clone, Default)]
pub struct AssociatedSignature {
    /// In an interface: what the implementation's choice must satisfy.
    pub bounds: Vec<InterfaceRef>,
    /// In a type: the chosen type. In an interface: the default, if any.
    pub value: Option<Type>,
}

#[derive(Debug, Clone)]
pub struct GenericParamSignature {
    pub bounds: Vec<InterfaceRef>,
    pub default: Option<GenericValue>,
    /// The type of a `const` parameter.
    pub const_type: Option<Type>,
}

// ============================================================================
// lang items
// ============================================================================

/// The `std/core` declarations the compiler itself refers to.
#[derive(Debug, Clone)]
pub struct LangItems {
    pub unit: SymbolId,
    pub bool: SymbolId,
    pub int: SymbolId,
    pub rational: SymbolId,
    pub real: SymbolId,
    pub string: SymbolId,
    /// `Text`: words in several languages; a string literal converts to it.
    pub text: SymbolId,
    pub array: SymbolId,
    pub map: SymbolId,
    pub optional: SymbolId,
    pub range: SymbolId,
    pub pitch_class: SymbolId,
    pub note: SymbolId,
    pub key: SymbolId,
    pub meter: SymbolId,
    pub chord: SymbolId,
    pub chords: SymbolId,
    pub phrase: SymbolId,
    pub instrument: SymbolId,
    pub chord_theory: SymbolId,
    pub phrase_theory: SymbolId,
}

impl LangItems {
    /// Types whose values only the compiler makes: `new` refuses them.
    pub fn is_opaque(&self, symbol: SymbolId) -> bool {
        [
            self.unit,
            self.bool,
            self.int,
            self.rational,
            self.real,
            self.string,
            self.array,
            self.map,
            self.optional,
            self.range,
            self.pitch_class,
            self.note,
            self.key,
            self.meter,
            self.chords,
            self.phrase,
            self.instrument,
        ]
        .contains(&symbol)
    }

    pub fn unit(&self) -> Type {
        Type::named(self.unit)
    }
    pub fn bool(&self) -> Type {
        Type::named(self.bool)
    }
    pub fn int(&self) -> Type {
        Type::named(self.int)
    }
    pub fn rational(&self) -> Type {
        Type::named(self.rational)
    }
    pub fn real(&self) -> Type {
        Type::named(self.real)
    }
    pub fn string(&self) -> Type {
        Type::named(self.string)
    }
    pub fn array(&self, element: Type) -> Type {
        Type::named_with(self.array, vec![GenericValue::Type(element)])
    }
    pub fn map(&self, key: Type, value: Type) -> Type {
        Type::named_with(self.map, vec![GenericValue::Type(key), GenericValue::Type(value)])
    }
    pub fn optional(&self, inner: Type) -> Type {
        Type::named_with(self.optional, vec![GenericValue::Type(inner)])
    }

    /// The element type of `[T]`.
    pub fn array_element<'t>(&self, ty: &'t Type) -> Option<&'t Type> {
        match ty {
            Type::Named { symbol, .. } if *symbol == self.array => ty.type_arg(0),
            _ => None,
        }
    }

    /// The key and value types of `Map<K, V>`.
    pub fn map_types<'t>(&self, ty: &'t Type) -> Option<(&'t Type, &'t Type)> {
        match ty {
            Type::Named { symbol, .. } if *symbol == self.map => Some((ty.type_arg(0)?, ty.type_arg(1)?)),
            _ => None,
        }
    }

    /// The inner type of `T?`.
    pub fn optional_inner<'t>(&self, ty: &'t Type) -> Option<&'t Type> {
        match ty {
            Type::Named { symbol, .. } if *symbol == self.optional => ty.type_arg(0),
            _ => None,
        }
    }

    pub fn is_numeric(&self, ty: &Type) -> bool {
        matches!(ty, Type::Named { symbol, .. }
            if [self.int, self.rational, self.real].contains(symbol))
    }
}

// ============================================================================
// display
// ============================================================================

/// Writes types the way they are written in source: `[int]`, `Chord?`, `function(int) -> T`.
pub struct TypeDisplay<'a, 'ast> {
    pub table: &'a SymbolTable<'ast>,
    pub lang: Option<&'a LangItems>,
}

impl TypeDisplay<'_, '_> {
    pub fn show(&self, ty: &Type) -> String {
        let mut out = String::new();
        self.write(&mut out, ty);
        out
    }

    pub fn show_interface(&self, interface: &InterfaceRef) -> String {
        let mut out = String::from(self.table.symbol(interface.symbol).name);
        self.write_args(&mut out, &interface.args);
        out
    }

    fn write(&self, out: &mut String, ty: &Type) {
        match ty {
            Type::Named { symbol, args } => {
                if let Some(lang) = self.lang {
                    if *symbol == lang.array
                        && let Some(element) = ty.type_arg(0)
                    {
                        out.push('[');
                        self.write(out, element);
                        out.push(']');
                        return;
                    }
                    if *symbol == lang.optional
                        && let Some(inner) = ty.type_arg(0)
                    {
                        let wrap = matches!(inner, Type::Function { .. });
                        if wrap {
                            out.push('(');
                        }
                        self.write(out, inner);
                        if wrap {
                            out.push(')');
                        }
                        out.push('?');
                        return;
                    }
                }
                out.push_str(self.table.symbol(*symbol).name);
                self.write_args(out, args);
            }
            Type::Function { params, ret } => {
                out.push_str("function(");
                for (index, param) in params.iter().enumerate() {
                    if index > 0 {
                        out.push_str(", ");
                    }
                    self.write(out, param);
                }
                out.push_str(") -> ");
                self.write(out, ret);
            }
            Type::Param(param) => out.push_str(self.table.symbol(*param).name),
            Type::This => out.push_str("This"),
            Type::Projection { base, associated } => {
                self.write(out, base);
                out.push('.');
                out.push_str(self.table.symbol(*associated).name);
            }
            Type::Var(_) => out.push('_'),
            Type::Never => out.push_str("never"),
            Type::Error => out.push_str("{unknown}"),
        }
    }

    fn write_args(&self, out: &mut String, args: &[GenericValue]) {
        if args.is_empty() {
            return;
        }
        out.push('<');
        for (index, arg) in args.iter().enumerate() {
            if index > 0 {
                out.push_str(", ");
            }
            match arg {
                GenericValue::Type(ty) => self.write(out, ty),
                GenericValue::Const(value) => match value {
                    ConstValue::Int(value) => {
                        let _ = write!(out, "{value}");
                    }
                    ConstValue::Bool(value) => {
                        let _ = write!(out, "{value}");
                    }
                    ConstValue::String(value) => {
                        let _ = write!(out, "{value:?}");
                    }
                    ConstValue::Param(symbol) | ConstValue::Constant(symbol) => {
                        out.push_str(self.table.symbol(*symbol).name)
                    }
                    ConstValue::Error => out.push_str("{unknown}"),
                },
            }
        }
        out.push('>');
    }
}

/// Whether a symbol is something a value can have as its type.
pub fn is_value_type_kind(kind: SymbolKind) -> bool {
    matches!(kind, SymbolKind::Type | SymbolKind::Enum)
}
