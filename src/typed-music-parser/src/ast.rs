//! The TypedMusic syntax tree.
//!
//! Every node lives in a [`bumpalo::Bump`] arena: sequences are `&'allocator [T]` slices
//! rather than `Vec`, and recursive positions are `&'allocator T`. Nothing in here owns a
//! heap allocation of its own, so dropping the arena frees the whole tree at once.
//!
//! Two lifetimes run through the tree:
//! - `'input` borrows the source text, so identifiers and literals are `&str` slices of it
//!   rather than copies.
//! - `'allocator` borrows the arena.
//!
//! Recoverable holes are encoded in the types themselves: `Option<T>` is *syntactically
//! optional*, `Result<T, ()>` is *required but missing*, with the corresponding
//! [`crate::error::ParseError`] already recorded. The parser therefore always returns a
//! tree, never bails out, and a downstream pass can keep working around the holes.

use std::ops::Range;

/// A value with the source range it was read from.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Spanned<T> {
    pub value: T,
    pub span: Range<usize>,
}

impl<T> Spanned<T> {
    pub fn new(value: T, span: Range<usize>) -> Self {
        Self { value, span }
    }

    pub fn map<V, F: FnOnce(T) -> V>(self, f: F) -> Spanned<V> {
        Spanned::new(f(self.value), self.span)
    }
}

/// An identifier, borrowed from the source.
pub type Ident<'input> = Spanned<&'input str>;

/// The raw text of a literal token, borrowed from the source. Escape sequences are left
/// untouched; decoding them is a later pass.
pub type LiteralText<'input> = Spanned<&'input str>;

/// Joins two spans into the range that covers both.
pub fn merge_span(left: &Range<usize>, right: &Range<usize>) -> Range<usize> {
    left.start.min(right.start)..left.end.max(right.end)
}

// ============================================================================
// source file
// ============================================================================

#[derive(Debug)]
pub struct SourceFile<'input, 'allocator> {
    pub items: &'allocator [TopItem<'input, 'allocator>],
    pub span: Range<usize>,
}

#[derive(Debug)]
pub enum TopItem<'input, 'allocator> {
    Import(&'allocator ImportDeclaration<'input, 'allocator>),
    Function(&'allocator FunctionDeclaration<'input, 'allocator>),
    Type(&'allocator TypeDeclaration<'input, 'allocator>),
    Interface(&'allocator InterfaceDeclaration<'input, 'allocator>),
    Enum(&'allocator EnumDeclaration<'input, 'allocator>),
    /// Always a `const` binding: `let` and `var` are statements.
    Binding(&'allocator Binding<'input, 'allocator>),
}

impl TopItem<'_, '_> {
    /// The `export` in front of the item, if there is one.
    pub fn export_keyword(&self) -> Option<Range<usize>> {
        match self {
            TopItem::Import(_) => None,
            TopItem::Function(function) => function.modifiers.export_keyword.clone(),
            TopItem::Type(type_declaration) => type_declaration.modifiers.export_keyword.clone(),
            TopItem::Interface(interface) => interface.modifiers.export_keyword.clone(),
            TopItem::Enum(enum_declaration) => enum_declaration.modifiers.export_keyword.clone(),
            TopItem::Binding(binding) => binding.export_keyword.clone(),
        }
    }

    pub fn span(&self) -> Range<usize> {
        match self {
            TopItem::Import(import) => import.span.clone(),
            TopItem::Function(function) => function.span.clone(),
            TopItem::Type(type_declaration) => type_declaration.span.clone(),
            TopItem::Interface(interface) => interface.span.clone(),
            TopItem::Enum(enum_declaration) => enum_declaration.span.clone(),
            TopItem::Binding(binding) => binding.span.clone(),
        }
    }
}

// ============================================================================
// import
// ============================================================================

/// `import * from "std/interval"` / `import { Piano, Strings as Str } from "std/instrument"`
#[derive(Debug)]
pub struct ImportDeclaration<'input, 'allocator> {
    pub import_keyword: Range<usize>,
    pub target: Result<ImportTarget<'input, 'allocator>, ()>,
    pub from_keyword: Option<Range<usize>>,
    pub module: Result<LiteralText<'input>, ()>,
    pub span: Range<usize>,
}

#[derive(Debug)]
pub enum ImportTarget<'input, 'allocator> {
    /// `*`
    All(Range<usize>),
    /// `{ A, B as C }`
    Names {
        names: &'allocator [ImportName<'input>],
        span: Range<usize>,
    },
}

#[derive(Debug)]
pub struct ImportName<'input> {
    pub name: Ident<'input>,
    pub alias: Option<Result<Ident<'input>, ()>>,
    pub span: Range<usize>,
}

// ============================================================================
// declarations
// ============================================================================

/// `export`, `const` and `static`, in front of a declaration.
#[derive(Debug, Clone, Default)]
pub struct Modifiers {
    /// Visible to the modules that import this one. Only on a top-level item.
    pub export_keyword: Option<Range<usize>>,
    /// Evaluated at compile time.
    pub const_keyword: Option<Range<usize>>,
    /// No receiver; called on the type itself.
    pub static_keyword: Option<Range<usize>>,
}

// ---- bindings ---------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BindingKind {
    /// `const`: evaluated at compile time.
    Const,
    /// `let`: immutable.
    Let,
    /// `var`: mutable.
    Var,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MusicKind {
    Chords,
    Phrase,
}

/// `const KEY = key"Cb major"` / `let x: int = 1` /
/// `const chords MAIN: FunctionalHarmony + new VoiceLeading { max_leap: 5 } = chords ...`
#[derive(Debug)]
pub struct Binding<'input, 'allocator> {
    /// Only on a top-level `const`.
    pub export_keyword: Option<Range<usize>>,
    pub kind: Spanned<BindingKind>,
    pub music_kind: Option<Spanned<MusicKind>>,
    pub name: Result<Ident<'input>, ()>,
    pub annotation: Option<BindingAnnotation<'input, 'allocator>>,
    pub value: Result<Expression<'input, 'allocator>, ()>,
    pub span: Range<usize>,
}

#[derive(Debug)]
pub enum BindingAnnotation<'input, 'allocator> {
    /// After `:` in an ordinary binding.
    Type(Result<TypeRef<'input, 'allocator>, ()>),
    /// After `:` in a `chords` / `phrase` binding.
    Theories(&'allocator [Theory<'input, 'allocator>]),
}

/// One of the theories a `chords` / `phrase` binding is checked against.
#[derive(Debug)]
pub enum Theory<'input, 'allocator> {
    /// A bare type: the value is `T.init()`, evaluated at compile time.
    Type {
        path: Path<'input, 'allocator>,
        generic_args: Option<&'allocator GenericArgs<'input, 'allocator>>,
        span: Range<usize>,
    },
    /// `new T { ... }`: the value is used as is.
    New(&'allocator NewExpression<'input, 'allocator>),
    /// `( expr )`: the value of any expression.
    Expression(&'allocator ParenthesizedExpression<'input, 'allocator>),
}

impl Theory<'_, '_> {
    pub fn span(&self) -> Range<usize> {
        match self {
            Theory::Type { span, .. } => span.clone(),
            Theory::New(new) => new.span.clone(),
            Theory::Expression(expression) => expression.span.clone(),
        }
    }
}

// ---- functions --------------------------------------------------------------

/// `function name<T>(let this, x: int) -> T where T: Theory { ... }`
#[derive(Debug)]
pub struct FunctionDeclaration<'input, 'allocator> {
    pub modifiers: Modifiers,
    pub function_keyword: Range<usize>,
    pub name: Result<Ident<'input>, ()>,
    pub generic_params: Option<&'allocator GenericParams<'input, 'allocator>>,
    pub params: Result<ParamList<'input, 'allocator>, ()>,
    /// `-> T`. `Some(Err(()))` when the arrow is there but the type is not.
    pub return_type: Option<Result<TypeRef<'input, 'allocator>, ()>>,
    pub where_clause: Option<&'allocator WhereClause<'input, 'allocator>>,
    /// Only an interface member may leave the body out; elsewhere a missing body has
    /// already been reported.
    pub body: Option<&'allocator Block<'input, 'allocator>>,
    pub span: Range<usize>,
}

#[derive(Debug)]
pub struct ParamList<'input, 'allocator> {
    pub receiver: Option<Receiver>,
    pub params: &'allocator [Param<'input, 'allocator>],
    pub span: Range<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Mutability {
    /// `let this`
    Immutable,
    /// `var this`
    Mutable,
}

/// `let this` / `var this`
#[derive(Debug)]
pub struct Receiver {
    pub mutability: Spanned<Mutability>,
    pub this_keyword: Result<Range<usize>, ()>,
    pub span: Range<usize>,
}

/// `name: Type = default`
#[derive(Debug)]
pub struct Param<'input, 'allocator> {
    pub name: Ident<'input>,
    pub param_type: Option<Result<TypeRef<'input, 'allocator>, ()>>,
    pub default_value: Option<Result<Expression<'input, 'allocator>, ()>>,
    pub span: Range<usize>,
}

// ---- types ------------------------------------------------------------------

/// `type Interval { degree: int, semitones: int }` / `type Beat = rational`
#[derive(Debug)]
pub struct TypeDeclaration<'input, 'allocator> {
    pub modifiers: Modifiers,
    pub type_keyword: Range<usize>,
    pub name: Result<Ident<'input>, ()>,
    pub generic_params: Option<&'allocator GenericParams<'input, 'allocator>>,
    pub definition: TypeDefinition<'input, 'allocator>,
    pub span: Range<usize>,
}

#[derive(Debug)]
pub enum TypeDefinition<'input, 'allocator> {
    /// `= Target`
    Alias(Result<TypeRef<'input, 'allocator>, ()>),
    /// `: Interface + Interface where ... { members }`
    Nominal {
        /// The interfaces the type implements.
        bounds: Option<Result<TypeRef<'input, 'allocator>, ()>>,
        where_clause: Option<&'allocator WhereClause<'input, 'allocator>>,
        body: Option<&'allocator TypeBody<'input, 'allocator>>,
    },
}

#[derive(Debug)]
pub struct TypeBody<'input, 'allocator> {
    pub members: &'allocator [TypeMember<'input, 'allocator>],
    pub span: Range<usize>,
}

#[derive(Debug)]
pub enum TypeMember<'input, 'allocator> {
    Field(&'allocator FieldDeclaration<'input, 'allocator>),
    Function(&'allocator FunctionDeclaration<'input, 'allocator>),
    AssociatedType(&'allocator AssociatedType<'input, 'allocator>),
}

/// `degree: int = 1`
#[derive(Debug)]
pub struct FieldDeclaration<'input, 'allocator> {
    pub name: Ident<'input>,
    pub field_type: Result<TypeRef<'input, 'allocator>, ()>,
    pub default_value: Option<Result<Expression<'input, 'allocator>, ()>>,
    pub span: Range<usize>,
}

/// `type Output: Scored` (in an interface) / `type Output = int` (in a type)
#[derive(Debug)]
pub struct AssociatedType<'input, 'allocator> {
    pub type_keyword: Range<usize>,
    pub name: Result<Ident<'input>, ()>,
    pub generic_params: Option<&'allocator GenericParams<'input, 'allocator>>,
    pub bound: Option<Result<TypeRef<'input, 'allocator>, ()>>,
    pub default: Option<Result<TypeRef<'input, 'allocator>, ()>>,
    pub span: Range<usize>,
}

// ---- interfaces -------------------------------------------------------------

#[derive(Debug)]
pub struct InterfaceDeclaration<'input, 'allocator> {
    pub modifiers: Modifiers,
    pub interface_keyword: Range<usize>,
    pub name: Result<Ident<'input>, ()>,
    pub generic_params: Option<&'allocator GenericParams<'input, 'allocator>>,
    /// Super interfaces.
    pub bounds: Option<Result<TypeRef<'input, 'allocator>, ()>>,
    pub where_clause: Option<&'allocator WhereClause<'input, 'allocator>>,
    pub members: Result<&'allocator [InterfaceMember<'input, 'allocator>], ()>,
    pub span: Range<usize>,
}

#[derive(Debug)]
pub enum InterfaceMember<'input, 'allocator> {
    /// A body here is a default implementation.
    Function(&'allocator FunctionDeclaration<'input, 'allocator>),
    AssociatedType(&'allocator AssociatedType<'input, 'allocator>),
}

// ---- enums ------------------------------------------------------------------

#[derive(Debug)]
pub struct EnumDeclaration<'input, 'allocator> {
    pub modifiers: Modifiers,
    pub enum_keyword: Range<usize>,
    pub name: Result<Ident<'input>, ()>,
    pub generic_params: Option<&'allocator GenericParams<'input, 'allocator>>,
    pub where_clause: Option<&'allocator WhereClause<'input, 'allocator>>,
    pub variants: Result<&'allocator [Variant<'input, 'allocator>], ()>,
    pub span: Range<usize>,
}

/// `None` / `Some(T)`
#[derive(Debug)]
pub struct Variant<'input, 'allocator> {
    pub name: Ident<'input>,
    pub fields: Option<&'allocator [TypeRef<'input, 'allocator>]>,
    pub span: Range<usize>,
}

// ---- generics ---------------------------------------------------------------

/// `<T, U: Theory + Scored, V = int, const N: int = 4>`
#[derive(Debug)]
pub struct GenericParams<'input, 'allocator> {
    pub params: &'allocator [GenericParam<'input, 'allocator>],
    pub span: Range<usize>,
}

#[derive(Debug)]
pub enum GenericParam<'input, 'allocator> {
    /// `T: Bound = Default`
    Type {
        name: Ident<'input>,
        bound: Option<Result<TypeRef<'input, 'allocator>, ()>>,
        default: Option<Result<TypeRef<'input, 'allocator>, ()>>,
        span: Range<usize>,
    },
    /// `const N: int = 4`
    Const {
        const_keyword: Range<usize>,
        name: Result<Ident<'input>, ()>,
        param_type: Result<TypeRef<'input, 'allocator>, ()>,
        default: Option<Result<Expression<'input, 'allocator>, ()>>,
        span: Range<usize>,
    },
}

/// `where T: Theory, T.Output: Scored`
#[derive(Debug)]
pub struct WhereClause<'input, 'allocator> {
    pub where_keyword: Range<usize>,
    pub predicates: &'allocator [WherePredicate<'input, 'allocator>],
    pub span: Range<usize>,
}

#[derive(Debug)]
pub struct WherePredicate<'input, 'allocator> {
    pub target: TypeRef<'input, 'allocator>,
    pub bound: Result<TypeRef<'input, 'allocator>, ()>,
    pub span: Range<usize>,
}

/// `<K, V>` / `<3>` / `<{ N * 2 }>`
#[derive(Debug)]
pub struct GenericArgs<'input, 'allocator> {
    pub args: &'allocator [GenericArg<'input, 'allocator>],
    pub span: Range<usize>,
}

#[derive(Debug)]
pub enum GenericArg<'input, 'allocator> {
    Type(TypeRef<'input, 'allocator>),
    /// A literal, a negative integer, or a block.
    Const(Expression<'input, 'allocator>),
}

// ============================================================================
// types
// ============================================================================

/// `a.b.c`
#[derive(Debug)]
pub struct Path<'input, 'allocator> {
    pub segments: &'allocator [Ident<'input>],
    pub span: Range<usize>,
}

#[derive(Debug)]
pub enum TypeRef<'input, 'allocator> {
    /// `Map<K, V>` / `T.Output`
    Path {
        path: Path<'input, 'allocator>,
        generic_args: Option<&'allocator GenericArgs<'input, 'allocator>>,
        span: Range<usize>,
    },
    /// `This`
    This(Range<usize>),
    /// `[T]`
    Array {
        element: Result<&'allocator TypeRef<'input, 'allocator>, ()>,
        span: Range<usize>,
    },
    /// `(T)`
    Parenthesized {
        inner: Result<&'allocator TypeRef<'input, 'allocator>, ()>,
        span: Range<usize>,
    },
    /// `T?`
    Optional {
        inner: &'allocator TypeRef<'input, 'allocator>,
        span: Range<usize>,
    },
    /// `function(A, B) -> C`
    Function {
        params: &'allocator [TypeRef<'input, 'allocator>],
        return_type: Result<&'allocator TypeRef<'input, 'allocator>, ()>,
        span: Range<usize>,
    },
    /// `A + B`
    Bounds {
        bounds: &'allocator [TypeRef<'input, 'allocator>],
        span: Range<usize>,
    },
}

impl TypeRef<'_, '_> {
    pub fn span(&self) -> Range<usize> {
        match self {
            TypeRef::Path { span, .. }
            | TypeRef::Array { span, .. }
            | TypeRef::Parenthesized { span, .. }
            | TypeRef::Optional { span, .. }
            | TypeRef::Function { span, .. }
            | TypeRef::Bounds { span, .. } => span.clone(),
            TypeRef::This(span) => span.clone(),
        }
    }
}

// ============================================================================
// statements
// ============================================================================

#[derive(Debug)]
pub struct Block<'input, 'allocator> {
    pub statements: &'allocator [Statement<'input, 'allocator>],
    pub span: Range<usize>,
}

#[derive(Debug)]
pub enum Statement<'input, 'allocator> {
    Binding(&'allocator Binding<'input, 'allocator>),
    Function(&'allocator FunctionDeclaration<'input, 'allocator>),
    Return(&'allocator ReturnStatement<'input, 'allocator>),
    Break(Range<usize>),
    Continue(Range<usize>),
    While(&'allocator WhileStatement<'input, 'allocator>),
    For(&'allocator ForStatement<'input, 'allocator>),
    Assignment(&'allocator AssignmentStatement<'input, 'allocator>),
    Expression(Expression<'input, 'allocator>),
}

impl Statement<'_, '_> {
    pub fn span(&self) -> Range<usize> {
        match self {
            Statement::Binding(binding) => binding.span.clone(),
            Statement::Function(function) => function.span.clone(),
            Statement::Return(statement) => statement.span.clone(),
            Statement::Break(span) | Statement::Continue(span) => span.clone(),
            Statement::While(statement) => statement.span.clone(),
            Statement::For(statement) => statement.span.clone(),
            Statement::Assignment(statement) => statement.span.clone(),
            Statement::Expression(expression) => expression.span(),
        }
    }
}

#[derive(Debug)]
pub struct ReturnStatement<'input, 'allocator> {
    pub return_keyword: Range<usize>,
    pub value: Option<Expression<'input, 'allocator>>,
    pub span: Range<usize>,
}

#[derive(Debug)]
pub struct WhileStatement<'input, 'allocator> {
    pub while_keyword: Range<usize>,
    pub condition: Result<Expression<'input, 'allocator>, ()>,
    pub body: Result<&'allocator Block<'input, 'allocator>, ()>,
    pub span: Range<usize>,
}

/// `for x in xs { ... }`
#[derive(Debug)]
pub struct ForStatement<'input, 'allocator> {
    pub for_keyword: Range<usize>,
    pub variable: Result<Ident<'input>, ()>,
    pub in_keyword: Option<Range<usize>>,
    pub iterable: Result<Expression<'input, 'allocator>, ()>,
    pub body: Result<&'allocator Block<'input, 'allocator>, ()>,
    pub span: Range<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AssignmentOperator {
    /// `=`
    Assign,
    /// `+=`
    AddAssign,
    /// `-=`
    SubtractAssign,
    /// `*=`
    MultiplyAssign,
    /// `/=`
    DivideAssign,
}

#[derive(Debug)]
pub struct AssignmentStatement<'input, 'allocator> {
    pub target: Expression<'input, 'allocator>,
    pub operator: Spanned<AssignmentOperator>,
    pub value: Result<Expression<'input, 'allocator>, ()>,
    pub span: Range<usize>,
}

// ============================================================================
// expressions
// ============================================================================

#[derive(Debug)]
pub enum Expression<'input, 'allocator> {
    Literal(Literal<'input>),
    Identifier(Ident<'input>),
    /// `this`
    This(Range<usize>),
    /// `This`
    ThisType(Range<usize>),
    Parenthesized(&'allocator ParenthesizedExpression<'input, 'allocator>),
    Array(&'allocator ArrayExpression<'input, 'allocator>),
    /// `["ja": "...", "de": "..."]` / `[:]`
    Map(&'allocator MapExpression<'input, 'allocator>),
    New(&'allocator NewExpression<'input, 'allocator>),
    Block(&'allocator Block<'input, 'allocator>),
    If(&'allocator IfExpression<'input, 'allocator>),
    Match(&'allocator MatchExpression<'input, 'allocator>),
    Chords(&'allocator ChordsLiteral<'input, 'allocator>),
    Phrase(&'allocator PhraseLiteral<'input, 'allocator>),
    Lambda(&'allocator LambdaExpression<'input, 'allocator>),
    Range(&'allocator RangeExpression<'input, 'allocator>),
    Binary(&'allocator BinaryExpression<'input, 'allocator>),
    Unary(&'allocator UnaryExpression<'input, 'allocator>),
    Call(&'allocator CallExpression<'input, 'allocator>),
    Member(&'allocator MemberExpression<'input, 'allocator>),
    Index(&'allocator IndexExpression<'input, 'allocator>),
    /// `f::<T>`
    GenericArguments(&'allocator GenericArgumentsExpression<'input, 'allocator>),
}

impl Expression<'_, '_> {
    pub fn span(&self) -> Range<usize> {
        match self {
            Expression::Literal(literal) => literal.span(),
            Expression::Identifier(identifier) => identifier.span.clone(),
            Expression::This(span) | Expression::ThisType(span) => span.clone(),
            Expression::Parenthesized(expression) => expression.span.clone(),
            Expression::Array(expression) => expression.span.clone(),
            Expression::Map(expression) => expression.span.clone(),
            Expression::New(expression) => expression.span.clone(),
            Expression::Block(block) => block.span.clone(),
            Expression::If(expression) => expression.span.clone(),
            Expression::Match(expression) => expression.span.clone(),
            Expression::Chords(literal) => literal.span.clone(),
            Expression::Phrase(literal) => literal.span.clone(),
            Expression::Lambda(expression) => expression.span.clone(),
            Expression::Range(expression) => expression.span.clone(),
            Expression::Binary(expression) => expression.span.clone(),
            Expression::Unary(expression) => expression.span.clone(),
            Expression::Call(expression) => expression.span.clone(),
            Expression::Member(expression) => expression.span.clone(),
            Expression::Index(expression) => expression.span.clone(),
            Expression::GenericArguments(expression) => expression.span.clone(),
        }
    }
}

#[derive(Debug, Clone)]
pub enum Literal<'input> {
    Integer(LiteralText<'input>),
    Real(LiteralText<'input>),
    /// Quotes included, escapes undecoded.
    String(LiteralText<'input>),
    /// `key"Cb major"`: the tag, and the string with its quotes.
    Tagged {
        tag: Ident<'input>,
        content: LiteralText<'input>,
        span: Range<usize>,
    },
    Bool(Spanned<bool>),
    /// `none`
    None(Range<usize>),
}

impl Literal<'_> {
    pub fn span(&self) -> Range<usize> {
        match self {
            Literal::Integer(text) | Literal::Real(text) | Literal::String(text) => {
                text.span.clone()
            }
            Literal::Tagged { span, .. } => span.clone(),
            Literal::Bool(value) => value.span.clone(),
            Literal::None(span) => span.clone(),
        }
    }
}

#[derive(Debug)]
pub struct ParenthesizedExpression<'input, 'allocator> {
    pub inner: Result<Expression<'input, 'allocator>, ()>,
    pub span: Range<usize>,
}

#[derive(Debug)]
pub struct ArrayExpression<'input, 'allocator> {
    pub elements: &'allocator [Expression<'input, 'allocator>],
    pub span: Range<usize>,
}

/// `[key: value, ...]`, or `[:]` for an empty map.
#[derive(Debug)]
pub struct MapExpression<'input, 'allocator> {
    pub entries: &'allocator [MapEntry<'input, 'allocator>],
    pub span: Range<usize>,
}

/// `key: value`
#[derive(Debug)]
pub struct MapEntry<'input, 'allocator> {
    pub key: Expression<'input, 'allocator>,
    pub value: Result<Expression<'input, 'allocator>, ()>,
    pub span: Range<usize>,
}

/// `new Song { tempo: 120, tracks: [...] }`
#[derive(Debug)]
pub struct NewExpression<'input, 'allocator> {
    pub new_keyword: Range<usize>,
    pub type_path: Result<Path<'input, 'allocator>, ()>,
    pub generic_args: Option<&'allocator GenericArgs<'input, 'allocator>>,
    pub fields: Result<&'allocator [FieldInit<'input, 'allocator>], ()>,
    pub span: Range<usize>,
}

/// `name: value`
#[derive(Debug)]
pub struct FieldInit<'input, 'allocator> {
    pub name: Ident<'input>,
    pub value: Result<Expression<'input, 'allocator>, ()>,
    pub span: Range<usize>,
}

#[derive(Debug)]
pub struct IfExpression<'input, 'allocator> {
    pub if_keyword: Range<usize>,
    pub condition: Result<Expression<'input, 'allocator>, ()>,
    pub then_block: Result<&'allocator Block<'input, 'allocator>, ()>,
    pub else_branch: Option<Result<ElseBranch<'input, 'allocator>, ()>>,
    pub span: Range<usize>,
}

#[derive(Debug)]
pub enum ElseBranch<'input, 'allocator> {
    Block(&'allocator Block<'input, 'allocator>),
    If(&'allocator IfExpression<'input, 'allocator>),
}

#[derive(Debug)]
pub struct MatchExpression<'input, 'allocator> {
    pub match_keyword: Range<usize>,
    pub scrutinee: Result<Expression<'input, 'allocator>, ()>,
    pub arms: Result<&'allocator [MatchArm<'input, 'allocator>], ()>,
    pub span: Range<usize>,
}

/// `pattern => value`
#[derive(Debug)]
pub struct MatchArm<'input, 'allocator> {
    pub pattern: Pattern<'input, 'allocator>,
    pub value: Result<Expression<'input, 'allocator>, ()>,
    pub span: Range<usize>,
}

#[derive(Debug)]
pub enum Pattern<'input, 'allocator> {
    /// `1` / `"a"` / `-1`
    Literal {
        minus: Option<Range<usize>>,
        literal: Literal<'input>,
        span: Range<usize>,
    },
    /// `x` / `_` / `Mode.Major` / `Some(x)`
    Path {
        path: Path<'input, 'allocator>,
        fields: Option<&'allocator [Pattern<'input, 'allocator>]>,
        span: Range<usize>,
    },
    /// `A | B`
    Or {
        alternatives: &'allocator [Pattern<'input, 'allocator>],
        span: Range<usize>,
    },
}

impl Pattern<'_, '_> {
    pub fn span(&self) -> Range<usize> {
        match self {
            Pattern::Literal { span, .. }
            | Pattern::Path { span, .. }
            | Pattern::Or { span, .. } => span.clone(),
        }
    }
}

/// `|x: int, y| x + y` / `|| play(SONG)`
#[derive(Debug)]
pub struct LambdaExpression<'input, 'allocator> {
    pub params: &'allocator [Param<'input, 'allocator>],
    pub body: Result<Expression<'input, 'allocator>, ()>,
    pub span: Range<usize>,
}

/// `start..end`
#[derive(Debug)]
pub struct RangeExpression<'input, 'allocator> {
    pub start: Expression<'input, 'allocator>,
    pub end: Result<Expression<'input, 'allocator>, ()>,
    pub span: Range<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BinaryOperator {
    /// `||`
    LogicalOr,
    /// `&&`
    LogicalAnd,
    /// `==`
    Equal,
    /// `!=`
    NotEqual,
    /// `<`
    LessThan,
    /// `<=`
    LessThanOrEqual,
    /// `>`
    GreaterThan,
    /// `>=`
    GreaterThanOrEqual,
    /// `+`
    Add,
    /// `-`
    Subtract,
    /// `*`
    Multiply,
    /// `/`: a rational between integers.
    Divide,
    /// `%`
    Remainder,
}

#[derive(Debug)]
pub struct BinaryExpression<'input, 'allocator> {
    pub left: Expression<'input, 'allocator>,
    pub operator: Spanned<BinaryOperator>,
    pub right: Result<Expression<'input, 'allocator>, ()>,
    pub span: Range<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum UnaryOperator {
    /// `-`
    Negate,
    /// `!`
    Not,
}

#[derive(Debug)]
pub struct UnaryExpression<'input, 'allocator> {
    pub operator: Spanned<UnaryOperator>,
    pub operand: Result<Expression<'input, 'allocator>, ()>,
    pub span: Range<usize>,
}

#[derive(Debug)]
pub struct CallExpression<'input, 'allocator> {
    pub callee: Expression<'input, 'allocator>,
    pub arguments: &'allocator [Argument<'input, 'allocator>],
    pub span: Range<usize>,
}

/// `value` / `name: value`
#[derive(Debug)]
pub struct Argument<'input, 'allocator> {
    pub name: Option<Ident<'input>>,
    pub value: Result<Expression<'input, 'allocator>, ()>,
    pub span: Range<usize>,
}

#[derive(Debug)]
pub struct MemberExpression<'input, 'allocator> {
    pub target: Expression<'input, 'allocator>,
    pub member: Result<Ident<'input>, ()>,
    pub span: Range<usize>,
}

#[derive(Debug)]
pub struct IndexExpression<'input, 'allocator> {
    pub target: Expression<'input, 'allocator>,
    pub index: Result<Expression<'input, 'allocator>, ()>,
    pub span: Range<usize>,
}

#[derive(Debug)]
pub struct GenericArgumentsExpression<'input, 'allocator> {
    pub target: Expression<'input, 'allocator>,
    pub generic_args: Result<&'allocator GenericArgs<'input, 'allocator>, ()>,
    pub span: Range<usize>,
}

// ============================================================================
// music notation
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Letter {
    C,
    D,
    E,
    F,
    G,
    A,
    B,
}

/// `C` / `F#` / `Bb` / `Cbb`
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PitchClass {
    pub letter: Letter,
    /// Sharps are positive, flats negative.
    pub accidental: i8,
    pub span: Range<usize>,
}

/// A roman numeral scale degree with accidentals: `#IV` / `bVII`
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RomanDegree {
    pub accidental: i8,
    /// 1 to 7.
    pub degree: u8,
    pub span: Range<usize>,
}

/// The root of a chord symbol, or what follows its `/`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ChordRoot {
    Pitch(PitchClass),
    Degree(RomanDegree),
}

impl ChordRoot {
    pub fn span(&self) -> Range<usize> {
        match self {
            ChordRoot::Pitch(pitch) => pitch.span.clone(),
            ChordRoot::Degree(degree) => degree.span.clone(),
        }
    }
}

/// `C#m7(b9)/E`: split syntactically only. What `body` means is decided by semantic
/// analysis, against the `ChordQuality` constants in scope.
#[derive(Debug, Clone)]
pub struct ChordSymbol<'input> {
    pub root: ChordRoot,
    /// `m7` in `C#m7(b9)/E`. May be empty (a major triad).
    pub body: LiteralText<'input>,
    /// `b9` in `C#m7(b9)/E`, without the parentheses.
    pub tensions: Option<LiteralText<'input>>,
    /// `E` in `C#m7(b9)/E`: the bass note, or with a degree root (`V7/V`) the degree the
    /// chord is borrowed from. Interpreting it is up to semantic analysis.
    pub slash: Option<ChordRoot>,
    /// The whole symbol.
    pub text: LiteralText<'input>,
}

/// `Eb5` / `C-1`
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NoteSymbol {
    pub pitch: PitchClass,
    /// Scientific pitch notation: C4 is middle C.
    pub octave: i32,
    pub span: Range<usize>,
}

/// `1` / `b3` / `#4'` / `7,`
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct DegreeNote {
    pub accidental: i8,
    /// 1 to 7.
    pub degree: u8,
    /// `'` adds one, `,` subtracts one.
    pub octave_shift: i8,
    pub span: Range<usize>,
}

/// A pitch in a phrase: absolute, or a scale degree.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Tone {
    Note(NoteSymbol),
    Degree(DegreeNote),
}

impl Tone {
    pub fn span(&self) -> Range<usize> {
        match self {
            Tone::Note(note) => note.span.clone(),
            Tone::Degree(degree) => degree.span.clone(),
        }
    }
}

/// The header of a `chords` / `phrase` literal: `in Cb major, 4/4` / `over MAIN, octave 5`
#[derive(Debug)]
pub struct MusicContext<'input, 'allocator> {
    pub items: &'allocator [ContextItem<'input, 'allocator>],
    pub span: Range<usize>,
}

#[derive(Debug)]
pub enum ContextItem<'input, 'allocator> {
    /// `in Cb major` / `in KEY`
    Key {
        in_keyword: Range<usize>,
        key: Result<KeySpec<'input, 'allocator>, ()>,
        span: Range<usize>,
    },
    /// `over MAIN`
    Over {
        over_keyword: Range<usize>,
        progression: Result<Path<'input, 'allocator>, ()>,
        span: Range<usize>,
    },
    /// `4/4`
    Meter(Meter<'input>),
    /// `octave 5`
    Octave {
        octave_keyword: Range<usize>,
        octave: Result<LiteralText<'input>, ()>,
        span: Range<usize>,
    },
}

#[derive(Debug)]
pub enum KeySpec<'input, 'allocator> {
    /// `Cb major`
    Literal {
        tonic: PitchClass,
        mode: Ident<'input>,
        span: Range<usize>,
    },
    /// A constant: `KEY`
    Path(Path<'input, 'allocator>),
}

/// `3/4`
#[derive(Debug)]
pub struct Meter<'input> {
    pub numerator: LiteralText<'input>,
    pub denominator: Result<LiteralText<'input>, ()>,
    pub span: Range<usize>,
}

/// `:4` / `:2.`
#[derive(Debug)]
pub struct Duration<'input> {
    /// `4` in `:4`: the denominator of the note value.
    pub value: Result<LiteralText<'input>, ()>,
    pub dots: u8,
    pub span: Range<usize>,
}

// ---- chord progressions -------------------------------------------------------

/// `chords in Cb major, 4/4 { | Cb | Cbdim7 | }`
#[derive(Debug)]
pub struct ChordsLiteral<'input, 'allocator> {
    pub chords_keyword: Range<usize>,
    pub context: Result<MusicContext<'input, 'allocator>, ()>,
    pub rows: Result<&'allocator [ChordRow<'input, 'allocator>], ()>,
    pub span: Range<usize>,
}

/// One line of bars.
#[derive(Debug)]
pub struct ChordRow<'input, 'allocator> {
    pub measures: &'allocator [ChordMeasure<'input, 'allocator>],
    pub span: Range<usize>,
}

#[derive(Debug)]
pub enum ChordMeasure<'input, 'allocator> {
    Chords {
        items: &'allocator [ChordItem<'input>],
        span: Range<usize>,
    },
    /// `%`
    Repeat(Range<usize>),
}

/// `!Bbm7:2.`
#[derive(Debug)]
pub struct ChordItem<'input> {
    /// `!`: the transition into this chord is exempt from theory checks.
    pub unchecked: Option<Range<usize>>,
    pub chord: Result<ChordAtom<'input>, ()>,
    pub duration: Option<Duration<'input>>,
    pub span: Range<usize>,
}

#[derive(Debug)]
pub enum ChordAtom<'input> {
    Symbol(ChordSymbol<'input>),
    /// `?`: to be suggested by the theories.
    Placeholder(Range<usize>),
}

// ---- phrases ------------------------------------------------------------------

/// `phrase over MAIN { | Eb5:4 Gb5:8 | }`
#[derive(Debug)]
pub struct PhraseLiteral<'input, 'allocator> {
    pub phrase_keyword: Range<usize>,
    pub context: Option<MusicContext<'input, 'allocator>>,
    pub rows: Result<&'allocator [PhraseRow<'input, 'allocator>], ()>,
    pub span: Range<usize>,
}

#[derive(Debug)]
pub struct PhraseRow<'input, 'allocator> {
    pub measures: &'allocator [PhraseMeasure<'input, 'allocator>],
    pub span: Range<usize>,
}

#[derive(Debug)]
pub enum PhraseMeasure<'input, 'allocator> {
    Items {
        items: &'allocator [PhraseItem<'input, 'allocator>],
        span: Range<usize>,
    },
    /// `%`
    Repeat(Range<usize>),
}

#[derive(Debug)]
pub enum PhraseItem<'input, 'allocator> {
    Note(&'allocator NoteItem<'input, 'allocator>),
    Tuplet(&'allocator Tuplet<'input, 'allocator>),
    Dynamic(Dynamic<'input>),
    /// `{ MOTIF }`
    Embed(&'allocator PhraseEmbed<'input, 'allocator>),
}

impl PhraseItem<'_, '_> {
    pub fn span(&self) -> Range<usize> {
        match self {
            PhraseItem::Note(note) => note.span.clone(),
            PhraseItem::Tuplet(tuplet) => tuplet.span.clone(),
            PhraseItem::Dynamic(dynamic) => dynamic.span.clone(),
            PhraseItem::Embed(embed) => embed.span.clone(),
        }
    }
}

/// `!Eb5:4^ten~`
#[derive(Debug)]
pub struct NoteItem<'input, 'allocator> {
    /// `!`: this note is exempt from theory checks.
    pub unchecked: Option<Range<usize>>,
    pub atom: Result<PhraseAtom<'allocator>, ()>,
    pub duration: Option<Duration<'input>>,
    /// `^ten` / `^stacc`, without the `^`.
    pub articulations: &'allocator [Result<Ident<'input>, ()>],
    /// `~`: tied to the next note.
    pub tie: Option<Range<usize>>,
    pub span: Range<usize>,
}

#[derive(Debug)]
pub enum PhraseAtom<'allocator> {
    Tone(Tone),
    /// `r`
    Rest(Range<usize>),
    /// `[C4 E4 G4]`
    Chord {
        tones: &'allocator [Tone],
        span: Range<usize>,
    },
    /// `?`: to be suggested from the current chord and the theories.
    Placeholder(Range<usize>),
}

/// `(3 E5:8 F5 G5)` / `(5:4 ...)`
#[derive(Debug)]
pub struct Tuplet<'input, 'allocator> {
    /// Notes played...
    pub count: LiteralText<'input>,
    /// ...in the time of this many. `None` leaves it to the usual convention.
    pub in_time_of: Option<Result<LiteralText<'input>, ()>>,
    pub items: &'allocator [PhraseItem<'input, 'allocator>],
    pub span: Range<usize>,
}

/// `@mf` / `@96`
#[derive(Debug)]
pub struct Dynamic<'input> {
    pub value: Result<DynamicValue<'input>, ()>,
    pub span: Range<usize>,
}

#[derive(Debug)]
pub enum DynamicValue<'input> {
    Name(Ident<'input>),
    Velocity(LiteralText<'input>),
}

#[derive(Debug)]
pub struct PhraseEmbed<'input, 'allocator> {
    pub expression: Result<Expression<'input, 'allocator>, ()>,
    pub span: Range<usize>,
}
