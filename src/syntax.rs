//! Syntax before name resolution, type checking, and desugaring.

use crate::{Span, Spanned};
use std::ops::Bound;

pub type Ident = Spanned<String>;
pub type Type = Spanned<TypeKind>;
pub type Expr = Spanned<ExprKind>;
/// A private local in the present branch of a safe access.
pub(crate) const SAFE_RECEIVER: &str = "$safe_receiver";
pub(crate) const MAX_PROPAGATION_LABEL_BYTES: usize = 120;
pub type Stmt = Spanned<StmtKind>;
pub type Pattern = Spanned<PatternKind>;

impl Ident {
  /// A saved capture or a narrowed spread input already uses its local key.
  pub(crate) fn from_local_key(key: String, span: Span) -> Self {
    Span {
      expansion: 0,
      ..span
    }
    .at(key)
  }

  /// File names, method names and diagnostics use the source spelling.
  /// Only local bindings are private to an individual expansion.
  pub(crate) fn local_key(&self) -> std::borrow::Cow<'_, str> {
    if self.span.expansion == 0 || self.value.starts_with('$') {
      self.value.as_str().into()
    } else {
      // Capture slots follow key order. Fixed-width numbers preserve
      // relative order when another source shifts every expansion ID.
      format!("$macro{:08x}:{}", self.span.expansion, self.value).into()
    }
  }
}

impl Expr {
  /// An implicit receiver call belongs to the enclosing `with` or `for`.
  /// A spliced receiver may have come from a different lexical scope.
  pub(crate) fn protocol_span(&self, header: Span) -> Span {
    if self.span.expansion == header.expansion {
      self.span
    } else {
      header
    }
  }
}

#[derive(Clone, Debug, Default)]
pub struct Module {
  pub items: Vec<Item>,
  pub(crate) tiles: std::collections::BTreeMap<String, crate::tilelang::Kernel>,
  /// Signatures describe Python values visible in this file. They never
  /// define package-level functions or attach methods to a Goo type.
  pub(crate) python_stubs: Vec<PythonStub>,
  /// Imports at file scope, independent of item order.
  pub imports: Vec<Import>,
  /// Local declarations grouped by their enclosing source block.
  pub block_imports: Vec<BlockImports>,
  /// First direct reference to a bundled source module in each input file.
  /// Prelude operations at the root of std need no extra source.
  pub(crate) standard_paths: Vec<Span>,
  pub(crate) scopes: crate::package::Scopes,
  /// One call per expansion, indexed by the one-based context in a Span.
  pub(crate) macro_sites: Vec<Ident>,
}

/// The bindings apply throughout `span`, including nested expressions.
/// Like file imports they have no runtime statement.
#[derive(Clone, Debug)]
pub struct BlockImports {
  pub span: Span,
  pub imports: Vec<Import>,
}

#[derive(Clone, Debug)]
pub struct Import {
  /// A file-level `pub use` also exposes the name as a module member.
  pub public: bool,
  /// Source path from the package root or a direct dependency.
  pub dependency: Ident,
  /// Selected declaration. A module import binds the file itself.
  pub name: Option<Ident>,
  pub local: Ident,
}

/// A named set of live members on an existing Python class.
#[derive(Clone, Debug)]
pub struct PythonView {
  pub base: Type,
  pub(crate) members: Vec<PythonStub>,
}

#[derive(Clone, Debug)]
pub(crate) struct PythonStub {
  pub name: Ident,
  pub target: StubTarget,
  pub params: Vec<StubParameter>,
  pub result: Type,
}

#[derive(Clone, Debug)]
pub(crate) enum StubTarget {
  /// With an explicit source the name also binds a file-local alias.
  Function(Option<Ident>),
  Constructor(Ident),
  Attribute(Ident),
  Key(Ident),
  Method(Ident),
  Call(Ident),
  GetItem(Ident),
  Iter(Ident),
}

#[derive(Clone, Debug)]
pub(crate) struct StubParameter {
  pub name: Ident,
  pub ty: Option<Type>,
  pub keyword_only: bool,
  pub optional: bool,
}

#[derive(Clone, Debug)]
pub struct Item {
  pub public: bool,
  pub name: Ident,
  pub kind: ItemKind,
  /// Skip the expansion walk for items containing no applications.
  pub(crate) macro_calls: bool,
}

impl Item {
  pub(crate) fn tile(&self) -> Option<&crate::tilelang::Declaration> {
    match &self.kind {
      ItemKind::Function { tile, .. } => tile.as_deref(),
      _ => None,
    }
  }

  pub(crate) fn is_multi(&self) -> bool {
    matches!(self.kind, ItemKind::Function { multi: true, .. })
  }

  pub(crate) fn implementation(&self) -> Option<&Implementation> {
    match &self.kind {
      ItemKind::Function { implementation, .. } => implementation.as_deref(),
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
  /// Imported callable wrappers in source order on a Python class member.
  pub python_decorators: Vec<Ident>,
  /// Optional compiler-defined role of this receiver method.
  pub protocol: Option<Ident>,
}

/// How a direct call supplies an omitted trailing parameter.
#[derive(Clone, Debug)]
pub enum ParameterDefault {
  /// Evaluate an expression in the declaring function's scope.
  Expression(Expr),
  /// Resolve a callback by name in the caller's scope.
  Using(Ident),
}

/// A named type can omit trailing arguments that have defaults.
#[derive(Clone, Debug, Default)]
pub struct TypeParameters {
  pub names: Vec<Ident>,
  /// One entry for each trailing parameter, in declaration order.
  pub defaults: Vec<Type>,
}

/// Explicit execution backend of a Goo function in a Python module.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum FunctionTarget {
  Native,
  Wasm,
}

impl FunctionTarget {
  pub fn name(self) -> &'static str {
    match self {
      Self::Native => "native",
      Self::Wasm => "wasm",
    }
  }
}

/// Tensor operations requested at a host boundary. Scalar Goo calls
/// always evaluate the original function body.
#[derive(Clone, Copy, Debug, Default, serde::Serialize)]
pub struct KernelOptions {
  #[serde(rename = "kernel_grad", skip_serializing_if = "std::ops::Not::not")]
  pub grad: bool,
  #[serde(rename = "kernel_sum", skip_serializing_if = "std::ops::Not::not")]
  pub sum: bool,
}

/// A closed set of typed host calls. The source name never becomes a
/// dynamic linker symbol or an arbitrary operating system operation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, serde::Serialize)]
pub enum Host {
  Argument,
  Environment,
  ReadFile,
  WriteFile,
}

impl Host {
  pub(crate) fn parse(name: &str) -> Option<Self> {
    [
      Self::Argument,
      Self::Environment,
      Self::ReadFile,
      Self::WriteFile,
    ]
    .into_iter()
    .find(|kind| kind.name() == name)
  }

  pub(crate) fn name(self) -> &'static str {
    match self {
      Self::Argument => "argument",
      Self::Environment => "environment",
      Self::ReadFile => "read_file",
      Self::WriteFile => "write_file",
    }
  }
}

/// A Python comment in generated stubs preserves descriptor binding.
pub(crate) const PYTHON_METHOD_MARKER: &str = "#[python(method)]";

#[derive(Clone, Debug)]
pub enum FunctionBinding {
  Host(Host),
  Native {
    library: Ident,
    symbol: Ident,
    checked: bool,
  },
  Python(Ident),
}

#[derive(Clone, Debug)]
pub struct InterfaceMethod {
  pub name: Ident,
  pub protocol: Option<Ident>,
  /// The receiver is implicit in the resolved signature.
  pub params: Vec<(Ident, Type)>,
  pub result: Type,
}

#[derive(Clone, Debug)]
pub enum ItemKind {
  Function {
    implementation: Option<Box<Implementation>>,
    binding: Option<FunctionBinding>,
    attributes: Vec<MacroCall>,
    python_defaults: bool,
    python_method: bool,
    test: bool,
    kernel: Option<KernelOptions>,
    /// Consumed by schedule checking before scalar kernel validation.
    tile: Option<Box<crate::tilelang::Declaration>>,
    target: Option<FunctionTarget>,
    multi: bool,
    generics: Vec<Ident>,
    /// Indices include the enclosing impl's parameters.
    bounds: Vec<(usize, Type)>,
    /// Types that must be valid for every use of this declaration.
    requirements: Vec<Type>,
    params: Vec<(Pattern, Type)>,
    /// Omission rules for the final `defaults.len()` parameters, in order.
    defaults: Vec<ParameterDefault>,
    result: Type,
    body: Block,
  },
  Alias(TypeParameters, Type),
  Interface(TypeParameters, Vec<InterfaceMethod>),
  PythonView(PythonView),
  PythonClass(Type),
  Struct(TypeParameters, Vec<(Ident, Type)>, Option<(Ident, Ident)>),
  Enum {
    params: TypeParameters,
    variants: Vec<(Ident, Vec<Type>)>,
    transparent: bool,
  },
  Const(Type, Expr),
  Macro(MacroDefinition),
}

#[derive(Clone, Debug)]
pub struct MacroDefinition {
  pub type_params: Vec<Ident>,
  pub declaration: bool,
  /// Expression parameters in order, excluding the implicit declaration.
  pub params: Vec<Ident>,
  pub body: Block,
}

#[derive(Clone, Debug)]
pub struct MacroCall {
  pub name: Ident,
  pub types: Vec<Type>,
  pub positional: Vec<Expr>,
  pub named: Vec<(Ident, Expr)>,
}

#[derive(Clone, Copy, Debug)]
pub enum Capture {
  Argument(usize),
  FunctionName,
  FunctionBody,
}

#[derive(Clone, Debug)]
pub enum TypeKind {
  /// A literal in an expression specialization such as `matmul::<64>`.
  /// Only a resolved tile function can consume this argument.
  Const(u32),
  /// A missing return annotation. Distinct from a written singleton type.
  OmittedResult,
  /// A parameter without a type, or the implicit result of such a function.
  ImplicitPython,
  /// A type slot substituted during template expansion.
  Capture(usize),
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

impl Condition {
  pub(crate) fn input(&self) -> &Expr {
    match self {
      Self::Bool(e) | Self::Let(_, e) => e,
    }
  }
}

#[derive(Clone, Debug)]
pub struct Iteration {
  pub pattern: Pattern,
  pub iter: Expr,
  pub end: Option<(bool, Expr)>,
}

impl Iteration {
  pub(crate) fn protocol_span(&self) -> Span {
    self.iter.protocol_span(self.pattern.span)
  }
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

/// One component of a comma-separated subscript.
#[derive(Clone, Debug)]
pub enum Axis {
  Key(Expr),
  Slice(SliceBounds),
}

/// Positions in a Goo sequence or the raw endpoints of a Python slice.
#[derive(Clone, Debug)]
pub struct SliceBounds {
  pub start: Option<Box<Expr>>,
  pub end: Bound<Box<Expr>>,
}

impl SliceBounds {
  pub fn end_expr(&self) -> Option<&Expr> {
    match &self.end {
      Bound::Included(e) | Bound::Excluded(e) => Some(e),
      Bound::Unbounded => None,
    }
  }

  pub(crate) fn expressions(&self) -> impl Iterator<Item = &Expr> {
    self.start.as_deref().into_iter().chain(self.end_expr())
  }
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
  AssignAccess(Box<Expr>, Option<Binary>, Expr),
  While(Option<Ident>, Box<[Condition]>, Block),
  For(Option<Ident>, Box<Iteration>, Block),
  With(Expr, Option<Ident>, Block),
  Return(Option<Expr>),
  Break(Option<Ident>, Option<Expr>),
  Continue(Option<Ident>),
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
}

#[derive(Clone, Debug)]
pub struct TypePath {
  pub name: Ident,
  pub args: Vec<Type>,
}

/// The bare contextual word may name a record. A label always
/// introduces a loop expression, independent of the package's types.
#[derive(Clone, Debug)]
pub enum LoopHead {
  Word(Ident),
  Label(Ident),
}

impl LoopHead {
  pub fn label(&self) -> Option<&Ident> {
    match self {
      Self::Word(_) => None,
      Self::Label(name) => Some(name),
    }
  }
}

/// Arrow lambdas take an expression. A declared result introduces
/// a block with the same tail and return rules as a named function.
#[derive(Clone, Debug)]
pub enum LambdaBody {
  Expression(Expr),
  Block { result: Type, body: Block },
}

#[derive(Clone, Debug)]
pub enum ExprKind {
  Macro(Box<MacroCall>),
  Capture(Capture),
  Int(i64),
  Literal(goo_runtime::Scalar),
  Bool(bool),
  Str(String),
  /// Compiler-generated reference to a checked kernel or one of its specializations.
  TilePlan(String),
  Interpolate(Vec<FormatPart>),
  Var(Ident),
  Variant(Box<TypePath>, Ident),
  Record(Box<TypePath>, Vec<(Ident, Expr)>, Option<Box<Expr>>),
  Specialize(Box<Expr>, Vec<Type>),
  Ascribe(Box<Expr>, Box<Type>),
  Convert(Box<Expr>, Box<Type>),
  Tuple(Vec<Expr>),
  List(Vec<Expr>),
  Comprehension(Box<Projection>, Vec<Generator>),
  Dict(Vec<(Expr, Expr)>),
  Set(Vec<Expr>),
  Block(Block),
  Loop(LoopHead, Block),
  If(Box<[Condition]>, Block, Option<Box<Expr>>),
  Match(Box<Expr>, Vec<Arm>),
  Lambda(Vec<(Pattern, Option<Type>)>, Box<LambdaBody>),
  Call(Box<Expr>, Vec<Expr>),
  NamedCall(Box<NamedCall>),
  /// Expand a tuple in a positional argument. Inline tuple literals
  /// supply their fields directly during parsing.
  Spread(Box<Expr>),
  /// Runtime expansion. The positional or named list determines
  /// whether this expands an iterable (`*`) or a mapping (`**`).
  Starred(Box<Expr>),
  Field(Box<Expr>, Ident),
  /// A function selected explicitly by `::f(...)`, `x.::f(...)` or
  /// `x.module::f(...)`. Keep the dot operand separate for evaluation order.
  Selector(Option<Box<Expr>>, Ident),
  Index(Box<Expr>, Box<Expr>),
  Slice(Box<Expr>, SliceBounds),
  Axes(Box<Expr>, Vec<Axis>),
  Range(Box<RangeExpr>),
  Unary(Unary, Box<Expr>),
  Binary(Binary, Box<Expr>, Box<Expr>),
  Is(Box<Expr>, IsTarget, bool),
  /// Save a short spelling for compound operands. Variables already
  /// carry their name, including when spliced into a macro.
  Try(Box<Expr>, Option<Box<str>>),
  /// An inline exception boundary. The filter is a type, never a value.
  Catch(Box<Expr>, Option<Box<Type>>),
  /// Evaluate the second expression only when the first has a payload.
  Safe(Box<Expr>, Box<Expr>),
}

/// A bare name can denote a union member type or a Python reference.
/// Boolean singletons and computed references require Python object identity.
#[derive(Clone, Debug)]
pub enum IsTarget {
  TypeOrName(Type),
  Bool(Spanned<bool>),
  Computed(Box<Expr>),
}

/// A compact progression with two explicit integer bounds.
#[derive(Clone, Debug)]
pub struct RangeExpr {
  pub start: Expr,
  pub end: Expr,
  pub inclusive: bool,
  /// The `..` or `..=` token, kept for diagnostics.
  pub separator: Span,
}

/// One view of positional, named and explicitly specialized calls.
/// A field in callee position can also name a lexical function.
pub(crate) struct CallSite<'e> {
  pub callee: &'e Expr,
  pub types: &'e [Type],
  pub positional: &'e [Expr],
  pub named: &'e [(Ident, Expr)],
}

/// A named callee, before overload resolution. A leading operand supplied
/// by a dot need not participate in receiver lookup.
pub(crate) struct CallName<'e> {
  pub name: &'e Ident,
  pub prefix: Option<&'e Expr>,
  pub uniform: bool,
}

impl<'e> CallName<'e> {
  pub fn split(&self, args: &'e [Expr]) -> Option<(&'e Expr, &'e [Expr])> {
    self
      .prefix
      .map(|base| (base, args))
      .or_else(|| args.split_first())
  }
}

impl CallSite<'_> {
  pub(crate) fn has_spread(&self) -> bool {
    self
      .positional
      .iter()
      .any(|arg| matches!(arg.value, ExprKind::Spread(_)))
  }
}

impl ExprKind {
  pub(crate) fn call_name(&self) -> Option<CallName<'_>> {
    let (name, prefix, uniform) = match self {
      Self::Var(name) => (name, None, !name.value.contains("::")),
      Self::Field(base, name) => (name, Some(base.as_ref()), true),
      Self::Selector(base, name) => (name, base.as_deref(), false),
      _ => return None,
    };
    Some(CallName {
      name,
      prefix,
      uniform,
    })
  }

  pub(crate) fn call_site(&self) -> Option<CallSite<'_>> {
    let (callee, positional, named) = match self {
      Self::Call(callee, args) => (callee.as_ref(), args.as_slice(), &[][..]),
      Self::NamedCall(call) => (
        &call.callee,
        call.positional.as_slice(),
        call.named.as_slice(),
      ),
      _ => return None,
    };
    let (callee, types) = match &callee.value {
      Self::Specialize(base, types) => (base.as_ref(), types.as_slice()),
      _ => (callee, &[][..]),
    };
    Some(CallSite {
      callee,
      types,
      positional,
      named,
    })
  }

  /// Visit inputs that share the current scope in source order. Stop
  /// when the visitor returns false. Callers handle blocks, branches,
  /// loop bodies, comprehensions and lambdas with their own scoping rules.
  pub(crate) fn visit_operands<'e>(&'e self, mut visit: impl FnMut(&'e Expr) -> bool) -> bool {
    use ExprKind as E;
    match self {
      E::Macro(call) => {
        call.positional.iter().all(&mut visit) && call.named.iter().all(|(_, value)| visit(value))
      }
      E::Capture(_) => true,
      E::Selector(base, _) => base.as_deref().is_none_or(visit),
      E::Is(base, IsTarget::Computed(right), _) => visit(base) && visit(right),
      E::Specialize(e, _)
      | E::Ascribe(e, _)
      | E::Convert(e, _)
      | E::Spread(e)
      | E::Starred(e)
      | E::Field(e, _)
      | E::Catch(e, _)
      | E::Try(e, _)
      | E::Is(e, ..)
      | E::Unary(_, e) => visit(e),
      E::Binary(_, a, b) | E::Index(a, b) | E::Safe(a, b) => visit(a) && visit(b),
      E::Range(bounds) => visit(&bounds.start) && visit(&bounds.end),
      E::Tuple(items) | E::List(items) | E::Set(items) => items.iter().all(visit),
      E::Dict(pairs) => pairs.iter().all(|(k, v)| visit(k) && visit(v)),
      E::Record(_, fields, base) => {
        fields.iter().all(|(_, value)| visit(value)) && base.as_deref().is_none_or(visit)
      }
      E::Interpolate(parts) => parts.iter().all(|part| visit(&part.value)),
      E::Call(callee, args) => visit(callee) && args.iter().all(visit),
      E::NamedCall(call) => {
        visit(&call.callee)
          && call.positional.iter().all(&mut visit)
          && call.named.iter().all(|(_, value)| visit(value))
      }
      E::Slice(base, bounds) => visit(base) && bounds.expressions().all(visit),
      E::Axes(base, axes) => {
        visit(base)
          && axes.iter().all(|axis| match axis {
            Axis::Key(expr) => visit(expr),
            Axis::Slice(bounds) => bounds.expressions().all(&mut visit),
          })
      }
      E::Literal(_)
      | E::Int(_)
      | E::Bool(_)
      | E::Str(_)
      | E::TilePlan(_)
      | E::Variant(..)
      | E::Var(_)
      | E::Block(_)
      | E::Loop(..)
      | E::If(..)
      | E::Match(..)
      | E::Comprehension(..)
      | E::Lambda(..) => true,
    }
  }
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
/// A source label such as `x=` in `f"{x=}"` is a literal before its value.
#[derive(Clone, Debug)]
pub struct FormatPart {
  pub value: Expr,
  pub conversion: Option<FieldConversion>,
  pub spec: Option<Box<Spanned<goo_runtime::FormatSpec>>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldConversion {
  Display,
  Repr,
  Ascii,
}

#[derive(Clone, Debug)]
pub struct Arm {
  pub pattern: Pattern,
  /// Empty for an unguarded arm. Later tests can read earlier bindings.
  pub guard: Box<[Condition]>,
  pub body: Expr,
}

impl Arm {
  // A single boolean guard retains the arm pattern's original types.
  pub(crate) fn has_guard_bindings(&self) -> bool {
    !matches!(self.guard.as_ref(), [] | [Condition::Bool(_)])
  }
}

#[derive(Clone, Debug)]
pub struct SequencePattern {
  pub prefix: Vec<Pattern>,
  pub rest: Option<PatternRest>,
  pub suffix: Vec<Pattern>,
}

/// Existing name for the parts of a list pattern.
pub type ListPattern = SequencePattern;

#[derive(Clone, Debug)]
pub struct RangePattern {
  pub start: Option<Pattern>,
  pub end: Option<Pattern>,
  pub inclusive: bool,
}

#[derive(Clone, Debug)]
pub struct PatternRest {
  pub span: Span,
  pub binding: Option<(Ident, bool)>,
}

#[derive(Clone, Debug)]
pub enum PatternKind {
  Bind(Ident, bool),
  At(Ident, bool, Box<Pattern>),
  Range(Box<RangePattern>),
  Tuple(Vec<Pattern>),
  /// A tuple with one rest between its prefix and suffix patterns.
  TupleRest(Box<SequencePattern>),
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
