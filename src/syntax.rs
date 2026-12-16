//! Syntax before name resolution, type checking, and desugaring.

use crate::{Span, Spanned};

pub type Ident = Spanned<String>;
pub type Type = Spanned<TypeKind>;
pub type Expr = Spanned<ExprKind>;
pub type Stmt = Spanned<StmtKind>;
pub type Pattern = Spanned<PatternKind>;

#[derive(Clone, Debug, Default)]
pub struct Module {
  pub items: Vec<Item>,
  pub imports: Vec<Import>,
  pub(crate) scopes: crate::package::Scopes,
}

#[derive(Clone, Debug)]
pub struct Import {
  pub dependency: Ident,
  pub name: Ident,
  pub local: Ident,
}

#[derive(Clone, Debug)]
pub struct Item {
  pub public: bool,
  pub name: Ident,
  pub kind: ItemKind,
}

impl Item {
  pub(crate) fn implementation(&self) -> Option<&Implementation> {
    match &self.kind {
      ItemKind::Function { implementation, .. } => implementation.as_ref(),
      _ => None,
    }
  }
}

/// A function declared in an impl block. The first `slots` type
/// parameters of the function are bound by the block.
#[derive(Clone, Debug)]
pub struct Implementation {
  pub target: Ident,
  pub slots: usize,
  pub receiver: bool,
}

#[derive(Clone, Debug)]
pub enum ItemKind {
  Function {
    implementation: Option<Implementation>,
    test: bool,
    multi: bool,
    generics: Vec<Ident>,
    params: Vec<(Ident, Type)>,
    /// Initializers for the final `defaults.len()` parameters, in order.
    defaults: Vec<Expr>,
    result: Type,
    body: Block,
  },
  Alias(Vec<Ident>, Type),
  Struct(Vec<Ident>, Vec<(Ident, Type)>),
  Enum(Vec<Ident>, Vec<(Ident, Vec<Type>)>),
  Const(Type, Expr),
}

#[derive(Clone, Debug)]
pub enum TypeKind {
  Named(String, Vec<Type>),
  List(Box<Type>),
  Tuple(Vec<Type>),
  Union(Vec<Type>),
  Function(Vec<Type>, Box<Type>),
}

#[derive(Clone, Debug)]
pub struct Block {
  pub span: Span,
  pub stmts: Vec<Stmt>,
  pub tail: Option<Box<Expr>>,
}

#[derive(Clone, Debug)]
pub enum Condition {
  Bool(Box<Expr>),
  Let(Box<Pattern>, Box<Expr>),
}

#[derive(Clone, Debug)]
pub struct Iteration {
  pub pattern: Pattern,
  pub iter: Expr,
  pub end: Option<(bool, Expr)>,
}

#[derive(Clone, Debug)]
pub struct Generator {
  pub iteration: Iteration,
  pub guards: Vec<Condition>,
}

#[derive(Clone, Debug)]
pub enum Projection {
  List(Expr),
  Set(Expr),
  Dict(Expr, Expr),
}

#[derive(Clone, Debug)]
pub enum StmtKind {
  Let {
    pattern: Pattern,
    ty: Option<Type>,
    init: Expr,
  },
  LetElse(Pattern, Expr, Block),
  Assign(Ident, Option<Binary>, Expr),
  AssignIndex(Ident, Box<Expr>, Expr),
  While(Condition, Block),
  For(Iteration, Block),
  Return(Option<Expr>),
  Break(Option<Expr>),
  Continue,
  Eval(Expr),
}

#[derive(serde::Serialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unary {
  Neg,
  Not,
  BitNot,
}

#[derive(serde::Serialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Binary {
  Add,
  Sub,
  Mul,
  Pow,
  Div,
  Rem,
  Shl,
  Shr,
  BitAnd,
  BitOr,
  BitXor,
  Eq,
  Ne,
  In,
  Lt,
  Le,
  Gt,
  Ge,
  And,
  Or,
  Pipe,
}

#[derive(Clone, Debug)]
pub struct TypePath {
  pub name: Ident,
  pub args: Vec<Type>,
}

#[derive(Clone, Debug)]
pub enum ExprKind {
  Int(i64),
  Literal(goo_runtime::Scalar),
  Bool(bool),
  Str(String),
  Interpolate(Vec<FormatPart>),
  Var(Ident),
  Variant(TypePath, Ident),
  Record(TypePath, Vec<(Ident, Expr)>, Option<Box<Expr>>),
  Specialize(Box<Expr>, Vec<Type>),
  Tuple(Vec<Expr>),
  List(Vec<Expr>),
  Comprehension(Box<Projection>, Vec<Generator>),
  Dict(Vec<(Expr, Expr)>),
  Set(Vec<Expr>),
  Block(Block),
  Loop(Ident, Block),
  If(Condition, Block, Option<Box<Expr>>),
  Match(Box<Expr>, Vec<Arm>),
  Lambda(Vec<(Pattern, Option<Type>)>, Box<Expr>),
  Call(Box<Expr>, Vec<Expr>),
  NamedCall(Box<NamedCall>),
  Field(Box<Expr>, Ident),
  Index(Box<Expr>, Box<Expr>),
  Slice(Box<Expr>, Option<Box<Expr>>, Option<Box<Expr>>),
  Unary(Unary, Box<Expr>),
  Binary(Binary, Box<Expr>, Box<Expr>),
  Is(Box<Expr>, Type),
  Try(Box<Expr>),
}

/// Positional arguments are a prefix. Named arguments stay in source
/// order until a signature selects their parameter slots.
#[derive(Clone, Debug)]
pub struct NamedCall {
  pub callee: Expr,
  pub positional: Vec<Expr>,
  pub named: Vec<(Ident, Expr)>,
}

/// Literal fragments are ordinary, unquoted string expressions.
#[derive(Clone, Debug)]
pub struct FormatPart {
  pub value: Expr,
  pub quoted: bool,
}

#[derive(Clone, Debug)]
pub struct Arm {
  pub pattern: Pattern,
  pub guard: Option<Expr>,
  pub body: Expr,
}

#[derive(Clone, Debug)]
pub struct ListPattern {
  pub prefix: Vec<Pattern>,
  pub rest: Option<PatternRest>,
  pub suffix: Vec<Pattern>,
}

#[derive(Clone, Debug)]
pub struct PatternRest {
  pub span: Span,
  pub binding: Option<(Ident, bool)>,
}

#[derive(Clone, Debug)]
pub enum PatternKind {
  Bind(Ident, bool),
  Tuple(Vec<Pattern>),
  List(Box<ListPattern>),
  Struct {
    path: TypePath,
    fields: Vec<(Ident, Pattern)>,
    rest: bool,
  },
  Int(i64),
  Literal(goo_runtime::Scalar),
  Bool(bool),
  Str(String),
  Variant(TypePath, Ident, Vec<Pattern>),
  Typed(Box<Pattern>, Type),
  Or(Vec<Pattern>),
}
