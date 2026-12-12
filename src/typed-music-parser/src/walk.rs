//! A walk over every node of a syntax tree, in source order.
//!
//! Tools that look at the tree as a whole -- the formatter, an editor's "what is under
//! the cursor" -- want every node without writing out the recursion each time.
//! [`walk`] calls a function on each node, parents before their children; holes left by
//! syntax errors (`Err(())`) are skipped.
//!
//! ```
//! use typed_music_parser::{TypedMusicAST, walk::{walk, Node}};
//!
//! let ast = TypedMusicAST::parse("function f(x: int) -> int { -x }");
//! let mut unary = 0;
//! walk(ast.ast(), &mut |node| {
//!     if let Node::Expression(typed_music_parser::ast::Expression::Unary(_)) = node {
//!         unary += 1;
//!     }
//! });
//! assert_eq!(unary, 1);
//! ```

use std::ops::Range;

use crate::ast::*;

/// One node of the tree. All lifetimes are one: the borrow of the tree.
#[derive(Debug, Clone, Copy)]
pub enum Node<'a> {
    Import(&'a ImportDeclaration<'a, 'a>),
    ImportName(&'a ImportName<'a>),
    Function(&'a FunctionDeclaration<'a, 'a>),
    Param(&'a Param<'a, 'a>),
    Receiver(&'a Receiver),
    Type(&'a TypeDeclaration<'a, 'a>),
    Field(&'a FieldDeclaration<'a, 'a>),
    AssociatedType(&'a AssociatedType<'a, 'a>),
    Interface(&'a InterfaceDeclaration<'a, 'a>),
    Enum(&'a EnumDeclaration<'a, 'a>),
    Variant(&'a Variant<'a, 'a>),
    GenericParams(&'a GenericParams<'a, 'a>),
    GenericParam(&'a GenericParam<'a, 'a>),
    WhereClause(&'a WhereClause<'a, 'a>),
    GenericArgs(&'a GenericArgs<'a, 'a>),
    Path(&'a Path<'a, 'a>),
    TypeRef(&'a TypeRef<'a, 'a>),
    /// A top-level `const`, or a `let` / `var` / `const` statement.
    Binding(&'a Binding<'a, 'a>),
    Theory(&'a Theory<'a, 'a>),
    Block(&'a Block<'a, 'a>),
    Statement(&'a Statement<'a, 'a>),
    Expression(&'a Expression<'a, 'a>),
    Argument(&'a Argument<'a, 'a>),
    FieldInit(&'a FieldInit<'a, 'a>),
    MatchArm(&'a MatchArm<'a, 'a>),
    Pattern(&'a Pattern<'a, 'a>),
    MusicContext(&'a MusicContext<'a, 'a>),
    ContextItem(&'a ContextItem<'a, 'a>),
    ChordItem(&'a ChordItem<'a>),
    NoteItem(&'a NoteItem<'a, 'a>),
    Tuplet(&'a Tuplet<'a, 'a>),
    Dynamic(&'a Dynamic<'a>),
    Embed(&'a PhraseEmbed<'a, 'a>),
}

impl Node<'_> {
    /// The source range the node covers.
    pub fn span(&self) -> Range<usize> {
        match self {
            Node::Import(node) => node.span.clone(),
            Node::ImportName(node) => node.span.clone(),
            Node::Function(node) => node.span.clone(),
            Node::Param(node) => node.span.clone(),
            Node::Receiver(node) => node.span.clone(),
            Node::Type(node) => node.span.clone(),
            Node::Field(node) => node.span.clone(),
            Node::AssociatedType(node) => node.span.clone(),
            Node::Interface(node) => node.span.clone(),
            Node::Enum(node) => node.span.clone(),
            Node::Variant(node) => node.span.clone(),
            Node::GenericParams(node) => node.span.clone(),
            Node::GenericParam(node) => match node {
                GenericParam::Type { span, .. } | GenericParam::Const { span, .. } => span.clone(),
            },
            Node::WhereClause(node) => node.span.clone(),
            Node::GenericArgs(node) => node.span.clone(),
            Node::Path(node) => node.span.clone(),
            Node::TypeRef(node) => node.span(),
            Node::Binding(node) => node.span.clone(),
            Node::Theory(node) => node.span(),
            Node::Block(node) => node.span.clone(),
            Node::Statement(node) => node.span(),
            Node::Expression(node) => node.span(),
            Node::Argument(node) => node.span.clone(),
            Node::FieldInit(node) => node.span.clone(),
            Node::MatchArm(node) => node.span.clone(),
            Node::Pattern(node) => node.span(),
            Node::MusicContext(node) => node.span.clone(),
            Node::ContextItem(node) => match node {
                ContextItem::Key { span, .. }
                | ContextItem::Over { span, .. }
                | ContextItem::Octave { span, .. } => span.clone(),
                ContextItem::Meter(meter) => meter.span.clone(),
            },
            Node::ChordItem(node) => node.span.clone(),
            Node::NoteItem(node) => node.span.clone(),
            Node::Tuplet(node) => node.span.clone(),
            Node::Dynamic(node) => node.span.clone(),
            Node::Embed(node) => node.span.clone(),
        }
    }
}

/// Calls `visit` on every node of `file`, parents first, in source order.
pub fn walk<'a>(file: &'a SourceFile<'a, 'a>, visit: &mut dyn FnMut(Node<'a>)) {
    let mut walker = Walker { visit };
    for item in file.items {
        walker.top_item(item);
    }
}

struct Walker<'v, 'a> {
    visit: &'v mut dyn FnMut(Node<'a>),
}

impl<'a> Walker<'_, 'a> {
    fn emit(&mut self, node: Node<'a>) {
        (self.visit)(node);
    }

    fn top_item(&mut self, item: &'a TopItem<'a, 'a>) {
        match item {
            TopItem::Import(import) => {
                self.emit(Node::Import(import));
                if let Ok(ImportTarget::Names { names, .. }) = &import.target {
                    for name in names.iter() {
                        self.emit(Node::ImportName(name));
                    }
                }
            }
            TopItem::Function(function) => self.function(function),
            TopItem::Type(declaration) => self.type_declaration(declaration),
            TopItem::Interface(interface) => self.interface(interface),
            TopItem::Enum(declaration) => self.enum_declaration(declaration),
            TopItem::Binding(binding) => self.binding(binding),
        }
    }

    fn function(&mut self, function: &'a FunctionDeclaration<'a, 'a>) {
        self.emit(Node::Function(function));
        if let Some(generics) = function.generic_params {
            self.generic_params(generics);
        }
        if let Ok(params) = &function.params {
            if let Some(receiver) = &params.receiver {
                self.emit(Node::Receiver(receiver));
            }
            for param in params.params.iter() {
                self.param(param);
            }
        }
        if let Some(Ok(return_type)) = &function.return_type {
            self.type_ref(return_type);
        }
        if let Some(clause) = function.where_clause {
            self.where_clause(clause);
        }
        if let Some(body) = function.body {
            self.block(body);
        }
    }

    fn param(&mut self, param: &'a Param<'a, 'a>) {
        self.emit(Node::Param(param));
        if let Some(Ok(ty)) = &param.param_type {
            self.type_ref(ty);
        }
        if let Some(Ok(value)) = &param.default_value {
            self.expression(value);
        }
    }

    fn type_declaration(&mut self, declaration: &'a TypeDeclaration<'a, 'a>) {
        self.emit(Node::Type(declaration));
        if let Some(generics) = declaration.generic_params {
            self.generic_params(generics);
        }
        match &declaration.definition {
            TypeDefinition::Alias(target) => {
                if let Ok(target) = target {
                    self.type_ref(target);
                }
            }
            TypeDefinition::Nominal {
                bounds,
                where_clause,
                body,
            } => {
                if let Some(Ok(bounds)) = bounds {
                    self.type_ref(bounds);
                }
                if let Some(clause) = where_clause {
                    self.where_clause(clause);
                }
                if let Some(body) = body {
                    for member in body.members.iter() {
                        match member {
                            TypeMember::Field(field) => {
                                self.emit(Node::Field(field));
                                if let Ok(ty) = &field.field_type {
                                    self.type_ref(ty);
                                }
                                if let Some(Ok(value)) = &field.default_value {
                                    self.expression(value);
                                }
                            }
                            TypeMember::Function(function) => self.function(function),
                            TypeMember::AssociatedType(associated) => self.associated(associated),
                        }
                    }
                }
            }
        }
    }

    fn associated(&mut self, associated: &'a AssociatedType<'a, 'a>) {
        self.emit(Node::AssociatedType(associated));
        if let Some(generics) = associated.generic_params {
            self.generic_params(generics);
        }
        if let Some(Ok(bound)) = &associated.bound {
            self.type_ref(bound);
        }
        if let Some(Ok(default)) = &associated.default {
            self.type_ref(default);
        }
    }

    fn interface(&mut self, interface: &'a InterfaceDeclaration<'a, 'a>) {
        self.emit(Node::Interface(interface));
        if let Some(generics) = interface.generic_params {
            self.generic_params(generics);
        }
        if let Some(Ok(bounds)) = &interface.bounds {
            self.type_ref(bounds);
        }
        if let Some(clause) = interface.where_clause {
            self.where_clause(clause);
        }
        if let Ok(members) = &interface.members {
            for member in members.iter() {
                match member {
                    InterfaceMember::Function(function) => self.function(function),
                    InterfaceMember::AssociatedType(associated) => self.associated(associated),
                }
            }
        }
    }

    fn enum_declaration(&mut self, declaration: &'a EnumDeclaration<'a, 'a>) {
        self.emit(Node::Enum(declaration));
        if let Some(generics) = declaration.generic_params {
            self.generic_params(generics);
        }
        if let Some(clause) = declaration.where_clause {
            self.where_clause(clause);
        }
        if let Ok(variants) = &declaration.variants {
            for variant in variants.iter() {
                self.emit(Node::Variant(variant));
                for field in variant.fields.into_iter().flatten() {
                    self.type_ref(field);
                }
            }
        }
    }

    fn generic_params(&mut self, generics: &'a GenericParams<'a, 'a>) {
        self.emit(Node::GenericParams(generics));
        for param in generics.params.iter() {
            self.emit(Node::GenericParam(param));
            match param {
                GenericParam::Type { bound, default, .. } => {
                    if let Some(Ok(bound)) = bound {
                        self.type_ref(bound);
                    }
                    if let Some(Ok(default)) = default {
                        self.type_ref(default);
                    }
                }
                GenericParam::Const {
                    param_type, default, ..
                } => {
                    if let Ok(ty) = param_type {
                        self.type_ref(ty);
                    }
                    if let Some(Ok(default)) = default {
                        self.expression(default);
                    }
                }
            }
        }
    }

    fn where_clause(&mut self, clause: &'a WhereClause<'a, 'a>) {
        self.emit(Node::WhereClause(clause));
        for predicate in clause.predicates.iter() {
            self.type_ref(&predicate.target);
            if let Ok(bound) = &predicate.bound {
                self.type_ref(bound);
            }
        }
    }

    fn generic_args(&mut self, args: &'a GenericArgs<'a, 'a>) {
        self.emit(Node::GenericArgs(args));
        for arg in args.args.iter() {
            match arg {
                GenericArg::Type(ty) => self.type_ref(ty),
                GenericArg::Const(value) => self.expression(value),
            }
        }
    }

    fn path(&mut self, path: &'a Path<'a, 'a>) {
        self.emit(Node::Path(path));
    }

    fn type_ref(&mut self, ty: &'a TypeRef<'a, 'a>) {
        self.emit(Node::TypeRef(ty));
        match ty {
            TypeRef::Path {
                path, generic_args, ..
            } => {
                self.path(path);
                if let Some(args) = generic_args {
                    self.generic_args(args);
                }
            }
            TypeRef::This(_) => {}
            TypeRef::Array { element: inner, .. } | TypeRef::Parenthesized { inner, .. } => {
                if let Ok(inner) = inner {
                    self.type_ref(inner);
                }
            }
            TypeRef::Optional { inner, .. } => self.type_ref(inner),
            TypeRef::Function {
                params,
                return_type,
                ..
            } => {
                for param in params.iter() {
                    self.type_ref(param);
                }
                if let Ok(return_type) = return_type {
                    self.type_ref(return_type);
                }
            }
            TypeRef::Bounds { bounds, .. } => {
                for bound in bounds.iter() {
                    self.type_ref(bound);
                }
            }
        }
    }

    fn binding(&mut self, binding: &'a Binding<'a, 'a>) {
        self.emit(Node::Binding(binding));
        match &binding.annotation {
            Some(BindingAnnotation::Type(Ok(ty))) => self.type_ref(ty),
            Some(BindingAnnotation::Theories(theories)) => {
                for theory in theories.iter() {
                    self.emit(Node::Theory(theory));
                    match theory {
                        Theory::Type {
                            path, generic_args, ..
                        } => {
                            self.path(path);
                            if let Some(args) = generic_args {
                                self.generic_args(args);
                            }
                        }
                        Theory::New(new) => self.new_expression(new),
                        Theory::Expression(expression) => {
                            if let Ok(inner) = &expression.inner {
                                self.expression(inner);
                            }
                        }
                    }
                }
            }
            Some(BindingAnnotation::Type(Err(()))) | None => {}
        }
        if let Ok(value) = &binding.value {
            self.expression(value);
        }
    }

    fn block(&mut self, block: &'a Block<'a, 'a>) {
        self.emit(Node::Block(block));
        for statement in block.statements.iter() {
            self.statement(statement);
        }
    }

    fn statement(&mut self, statement: &'a Statement<'a, 'a>) {
        self.emit(Node::Statement(statement));
        match statement {
            Statement::Binding(binding) => self.binding(binding),
            Statement::Function(function) => self.function(function),
            Statement::Return(statement) => {
                if let Some(value) = &statement.value {
                    self.expression(value);
                }
            }
            Statement::Break(_) | Statement::Continue(_) => {}
            Statement::While(statement) => {
                if let Ok(condition) = &statement.condition {
                    self.expression(condition);
                }
                if let Ok(body) = statement.body {
                    self.block(body);
                }
            }
            Statement::For(statement) => {
                if let Ok(iterable) = &statement.iterable {
                    self.expression(iterable);
                }
                if let Ok(body) = statement.body {
                    self.block(body);
                }
            }
            Statement::Assignment(statement) => {
                self.expression(&statement.target);
                if let Ok(value) = &statement.value {
                    self.expression(value);
                }
            }
            Statement::Expression(expression) => self.expression(expression),
        }
    }

    fn new_expression(&mut self, new: &'a NewExpression<'a, 'a>) {
        if let Ok(path) = &new.type_path {
            self.path(path);
        }
        if let Some(args) = new.generic_args {
            self.generic_args(args);
        }
        if let Ok(fields) = &new.fields {
            for field in fields.iter() {
                self.emit(Node::FieldInit(field));
                if let Ok(value) = &field.value {
                    self.expression(value);
                }
            }
        }
    }

    fn expression(&mut self, expression: &'a Expression<'a, 'a>) {
        self.emit(Node::Expression(expression));
        match expression {
            Expression::Literal(_)
            | Expression::Identifier(_)
            | Expression::This(_)
            | Expression::ThisType(_) => {}
            Expression::Parenthesized(expression) => {
                if let Ok(inner) = &expression.inner {
                    self.expression(inner);
                }
            }
            Expression::Array(array) => {
                for element in array.elements.iter() {
                    self.expression(element);
                }
            }
            Expression::Map(map) => {
                for entry in map.entries.iter() {
                    self.expression(&entry.key);
                    if let Ok(value) = &entry.value {
                        self.expression(value);
                    }
                }
            }
            Expression::New(new) => self.new_expression(new),
            Expression::Block(block) => self.block(block),
            Expression::If(expression) => self.if_expression(expression),
            Expression::Match(expression) => {
                if let Ok(scrutinee) = &expression.scrutinee {
                    self.expression(scrutinee);
                }
                if let Ok(arms) = &expression.arms {
                    for arm in arms.iter() {
                        self.emit(Node::MatchArm(arm));
                        self.pattern(&arm.pattern);
                        if let Ok(value) = &arm.value {
                            self.expression(value);
                        }
                    }
                }
            }
            Expression::Chords(literal) => {
                if let Ok(context) = &literal.context {
                    self.music_context(context);
                }
                if let Ok(rows) = &literal.rows {
                    for row in rows.iter() {
                        for measure in row.measures.iter() {
                            if let ChordMeasure::Chords { items, .. } = measure {
                                for item in items.iter() {
                                    self.emit(Node::ChordItem(item));
                                }
                            }
                        }
                    }
                }
            }
            Expression::Phrase(literal) => {
                if let Some(context) = &literal.context {
                    self.music_context(context);
                }
                if let Ok(rows) = &literal.rows {
                    for row in rows.iter() {
                        for measure in row.measures.iter() {
                            if let PhraseMeasure::Items { items, .. } = measure {
                                self.phrase_items(items);
                            }
                        }
                    }
                }
            }
            Expression::Lambda(lambda) => {
                for param in lambda.params.iter() {
                    self.param(param);
                }
                if let Ok(body) = &lambda.body {
                    self.expression(body);
                }
            }
            Expression::Range(range) => {
                self.expression(&range.start);
                if let Ok(end) = &range.end {
                    self.expression(end);
                }
            }
            Expression::Binary(binary) => {
                self.expression(&binary.left);
                if let Ok(right) = &binary.right {
                    self.expression(right);
                }
            }
            Expression::Unary(unary) => {
                if let Ok(operand) = &unary.operand {
                    self.expression(operand);
                }
            }
            Expression::Call(call) => {
                self.expression(&call.callee);
                for argument in call.arguments.iter() {
                    self.emit(Node::Argument(argument));
                    if let Ok(value) = &argument.value {
                        self.expression(value);
                    }
                }
            }
            Expression::Member(member) => self.expression(&member.target),
            Expression::Index(index) => {
                self.expression(&index.target);
                if let Ok(value) = &index.index {
                    self.expression(value);
                }
            }
            Expression::GenericArguments(expression) => {
                self.expression(&expression.target);
                if let Ok(args) = expression.generic_args {
                    self.generic_args(args);
                }
            }
        }
    }

    fn if_expression(&mut self, expression: &'a IfExpression<'a, 'a>) {
        if let Ok(condition) = &expression.condition {
            self.expression(condition);
        }
        if let Ok(block) = expression.then_block {
            self.block(block);
        }
        match &expression.else_branch {
            Some(Ok(ElseBranch::Block(block))) => self.block(block),
            Some(Ok(ElseBranch::If(nested))) => self.if_expression(nested),
            Some(Err(())) | None => {}
        }
    }

    fn pattern(&mut self, pattern: &'a Pattern<'a, 'a>) {
        self.emit(Node::Pattern(pattern));
        match pattern {
            Pattern::Literal { .. } => {}
            Pattern::Path { path, fields, .. } => {
                self.path(path);
                for field in fields.iter().flat_map(|fields| fields.iter()) {
                    self.pattern(field);
                }
            }
            Pattern::Or { alternatives, .. } => {
                for alternative in alternatives.iter() {
                    self.pattern(alternative);
                }
            }
        }
    }

    fn music_context(&mut self, context: &'a MusicContext<'a, 'a>) {
        self.emit(Node::MusicContext(context));
        for item in context.items.iter() {
            self.emit(Node::ContextItem(item));
            match item {
                ContextItem::Key {
                    key: Ok(KeySpec::Path(path)),
                    ..
                }
                | ContextItem::Over {
                    progression: Ok(path),
                    ..
                } => self.path(path),
                _ => {}
            }
        }
    }

    fn phrase_items(&mut self, items: &'a [PhraseItem<'a, 'a>]) {
        for item in items {
            match item {
                PhraseItem::Note(note) => self.emit(Node::NoteItem(note)),
                PhraseItem::Tuplet(tuplet) => {
                    self.emit(Node::Tuplet(tuplet));
                    self.phrase_items(tuplet.items);
                }
                PhraseItem::Dynamic(dynamic) => self.emit(Node::Dynamic(dynamic)),
                PhraseItem::Embed(embed) => {
                    self.emit(Node::Embed(embed));
                    if let Ok(expression) = &embed.expression {
                        self.expression(expression);
                    }
                }
            }
        }
    }
}
