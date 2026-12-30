//! Structured intermediate code shared by the target emitters.
//!
//! An operand always names an already evaluated local. Register 0 is the
//! closure environment, followed by the declared arguments and temporaries.
//! Aggregate fields have fixed offsets. Lists additionally carry a length.

pub(crate) mod callables;
pub mod tile;
use crate::{
  Span,
  syntax::{Binary, Host, Unary},
  types::Ty,
};

pub type Reg = u32;
pub type Code = Vec<Inst>;

#[derive(Clone, Debug, serde::Serialize)]
pub struct Program {
  pub functions: Vec<Function>,
  /// Python types built once at host initialization. Keys are qualified
  /// Goo declarations. Methods are linked like other host entry points.
  #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
  pub python_classes: std::collections::BTreeMap<String, PythonClass>,
  /// Target variants use the same checked plan for inspection and JIT compilation.
  #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
  pub tiles: std::collections::BTreeMap<String, crate::tilelang::Kernel>,
  /// Call-site shapes that differ from the declaration, including explicit `_`.
  #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
  pub tile_specializations: std::collections::BTreeMap<String, crate::tilelang::Kernel>,
  pub entry: Option<usize>,
  /// Source contracts survive even when linking drops all callers.
  #[serde(skip_serializing_if = "Vec::is_empty")]
  pub type_requirements: Vec<TypeRequirements>,
  /// Only public constants need a runtime binding. All uses are folded.
  pub constants: std::collections::BTreeMap<String, crate::resolve::Constant>,
  /// A type-only import or an unannotated parameter can request a
  /// CPython host without importing any external modules.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub python_imports: Option<std::collections::BTreeSet<String>>,
  /// Retain a source declaration for target diagnostics even if it
  /// becomes unreachable during linking.
  #[serde(skip)]
  pub(crate) unannotated_function: Option<String>,
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct PythonClass {
  pub name: String,
  pub public: bool,
  pub base: String,
  pub methods: std::collections::BTreeMap<String, PythonMethod>,
  pub fields: std::collections::BTreeMap<String, Ty>,
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct PythonMethod {
  pub function: usize,
  pub is_static: bool,
  /// Python import paths in source order, applied from last to first.
  #[serde(skip_serializing_if = "Vec::is_empty")]
  pub decorators: Vec<String>,
}

// Locally defined classes live in the same per-module slots used by
// checked Python values. Their keys are never importable package paths.
pub(crate) const CLASS_PREFIX: &str = "$class:";

impl PythonClass {
  pub(crate) fn binding(key: &str) -> String {
    format!("{CLASS_PREFIX}{key}")
  }
}

/// Effective collection requirements, using the source type parameter
/// names. The signature includes both written and inferred requirements.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct TypeRequirements {
  pub name: String,
  /// Linked function index. Data declarations and unreachable functions
  /// retain their contract without a live body.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub function: Option<usize>,
  pub signature: String,
  pub declared: Vec<String>,
  pub inferred: Vec<String>,
}

impl Program {
  /// Collect class references before any user export can shadow a Python builtin.
  pub(crate) fn exception_classes(&self) -> std::collections::BTreeSet<goo_runtime::ExceptionKind> {
    use goo_runtime::ExceptionKind;
    fn include(ty: &Ty, classes: &mut std::collections::BTreeSet<ExceptionKind>) {
      if let Ty::Exception(kind) = ty {
        classes.insert(*kind);
      }
      for part in ty.parts() {
        include(part, classes);
      }
    }
    fn scan(code: &[Inst], classes: &mut std::collections::BTreeSet<ExceptionKind>) {
      for inst in code {
        match inst {
          Inst::Catch {
            filter,
            body,
            handler,
            ..
          } => {
            if *filter == Ty::PyObject {
              classes.insert(ExceptionKind::Exception);
            } else {
              classes.extend(filter.exception_kinds());
            }
            scan(body, classes);
            scan(handler, classes);
          }
          Inst::Set(_, Op::ExceptionIs(_, kind)) => {
            classes.insert(*kind);
          }
          Inst::Set(_, Op::Python(op))
            if let PythonOp::Checked { ty, .. }
            | PythonOp::Dictionary { ty, .. }
            | PythonOp::Matches { ty, .. } = op.as_ref() =>
          {
            include(ty, classes);
          }
          Inst::If(_, a, b) | Inst::Finally(a, b) => {
            scan(a, classes);
            scan(b, classes);
          }
          Inst::Loop(body) | Inst::With(_, _, body) => scan(body, classes),
          _ => {}
        }
      }
    }
    let mut classes = std::collections::BTreeSet::new();
    for f in &self.functions {
      if f.python_export() {
        for ty in &f.params {
          include(ty, &mut classes);
        }
      }
      scan(&f.body, &mut classes);
    }
    classes
  }

  // A host operation is the body of a binding. Linking has already
  // discarded unreferenced functions, including unused std wrappers.
  pub(crate) fn uses_host(&self, input: Host) -> bool {
    self.functions.iter().any(|f| {
      f.body
        .iter()
        .any(|inst| matches!(inst, Inst::Set(_, Op::Host(kind, _)) if *kind == input))
    })
  }

  pub(crate) fn native_calls(&self) -> Vec<&NativeCall> {
    let mut calls = Vec::new();
    self.visit_ops(|op| {
      if let Op::Native(call, _) = op {
        calls.push(call.as_ref());
      }
    });
    calls
  }

  pub(crate) fn reject_native(&self, target: &str) -> Result<(), String> {
    if let Some(call) = self.native_calls().first() {
      return Err(format!(
        "{target} cannot link native binding `native::{}::{}`. Use --target native or --target extension.",
        call.library, call.symbol
      ));
    }
    Ok(())
  }

  pub(crate) fn check_standalone(
    &self,
    backend: crate::syntax::FunctionTarget,
  ) -> Result<(), String> {
    for f in &self.functions {
      if let Some(target) = f.target
        && target != backend
      {
        return Err(format!(
          "the {} backend cannot run `#[target({})]` function `{}`. Use --target python to combine backends.",
          backend.name(),
          target.name(),
          f.name
        ));
      }
    }
    Ok(())
  }

  pub(crate) fn visit_ops<'a>(&'a self, mut visit: impl FnMut(&'a Op)) {
    fn collect<'a>(code: &'a [Inst], visit: &mut impl FnMut(&'a Op)) {
      for inst in code {
        match inst {
          Inst::Set(_, op) => visit(op),
          Inst::If(_, a, b)
          | Inst::Finally(a, b)
          | Inst::Catch {
            body: a,
            handler: b,
            ..
          } => {
            collect(a, visit);
            collect(b, visit);
          }
          Inst::Loop(body) | Inst::With(_, _, body) => collect(body, visit),
          _ => {}
        }
      }
    }
    for f in &self.functions {
      collect(&f.body, &mut visit);
    }
  }

  /// Collect linked adapter IDs, including those created inside nested
  /// branches. A dead callback requests no Python helpers.
  pub(crate) fn python_callbacks(&self) -> std::collections::BTreeSet<usize> {
    let mut ids = std::collections::BTreeSet::new();
    if self.python_imports.is_some() {
      self.visit_ops(|op| {
        if let Op::Python(op) = op
          && let PythonOp::Callback { adapter, .. } = **op
        {
          ids.insert(adapter);
        }
      });
    }
    ids
  }
}

/// ABI types at a foreign call, distinct from Goo's managed representation.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub enum NativeType {
  Void,
  I32,
  Bool,
  Float,
  Bytes,
  I32Slice,
  FloatSlice,
  TextSlice,
  Text,
  Resource(Box<NativeResource>),
  Resources(Box<NativeResource>),
  PyObject,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct NativeResource {
  pub(crate) name: String,
  pub(crate) release: String,
  #[serde(skip)]
  pub(crate) archive: std::path::PathBuf,
  #[serde(skip)]
  pub(crate) id: usize,
  #[serde(skip)]
  pub(crate) tag: usize,
}

impl NativeCall {
  pub(crate) fn resources(&self) -> impl Iterator<Item = &NativeResource> {
    self
      .params
      .iter()
      .chain([&self.result])
      .filter_map(|ty| match ty {
        NativeType::Resource(r) | NativeType::Resources(r) => Some(r.as_ref()),
        _ => None,
      })
  }
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct NativeCall {
  pub(crate) library: String,
  pub(crate) symbol: String,
  pub(crate) params: Vec<NativeType>,
  pub(crate) result: NativeType,
  /// A Result<T, i32> uses an i32 status and writes T on success.
  pub(crate) status: bool,
  /// Raise a portable exception on nonzero status instead of producing a Result.
  pub(crate) checked: bool,
  /// Resolved relative to the declaring package. Never expose host paths
  /// in portable inspection output.
  #[serde(skip)]
  pub(crate) archive: std::path::PathBuf,
  #[serde(skip)]
  pub(crate) id: usize,
  #[serde(skip)]
  pub(crate) span: Span,
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct PythonArg {
  pub reg: Reg,
  /// The native host needs the source type to construct a Python value.
  pub ty: Ty,
}

#[derive(Clone, Debug, serde::Serialize)]
pub enum PythonOp {
  /// Construct a typed dictionary directly in its shared CPython storage.
  Dictionary {
    entries: Reg,
    ty: Ty,
  },
  /// Box a Goo value, copying mutable fields. A direct dictionary can
  /// stay live, while a boxed Goo aggregate snapshots its nested tables.
  BoxValue {
    value: PythonArg,
    snapshot_dictionaries: bool,
  },
  Imported(String),
  Attribute(Reg, String),
  Index(Reg, PythonArg),
  Contains(Reg, PythonArg),
  Identical(Reg, PythonArg),
  Slice(PythonArg, PythonArg),
  SetAttribute(Reg, String, PythonArg),
  SetItem(Reg, PythonArg, PythonArg),
  Iter(Reg),
  /// Produce an ordinary packed tuple of Python handles with exact arity.
  Unpack(Reg, u32),
  /// Prefix handles, one Python list, then suffix handles.
  UnpackRest(Reg, u8, u32),
  /// Private per-loop marker. Only Next and IsEnd can observe it.
  IterEnd,
  Next(Reg, Reg),
  IsEnd(Reg, Reg),
  Unary(Unary, Reg),
  Binary(Binary, PythonArg, PythonArg),
  /// Keyword names correspond to the final arguments, in written order.
  Call {
    function: Reg,
    args: Vec<PythonArg>,
    keywords: Vec<String>,
  },
  /// Call with a single **mapping and no other arguments.
  CallKeywords {
    function: Reg,
    mapping: PythonArg,
  },
  // Fresh literal containers and expanded calls both accumulate values
  // in source order. Each insert runs before evaluating the next operand.
  Positional,
  Keywords,
  PushArgument {
    list: Reg,
    value: PythonArg,
    expand: bool,
  },
  MergeKeywords {
    function: Reg,
    dict: Reg,
    label: Option<String>,
    value: PythonArg,
  },
  CallExpanded {
    function: Reg,
    list: Reg,
    dict: Reg,
  },
  Convert(goo_runtime::Kind, Reg),
  /// Bind an existing Goo closure to a checked Python entry point.
  Callback {
    adapter: usize,
    closure: Reg,
    /// Explicit defaults on this instance in trailing parameter order.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    defaults: Vec<PythonArg>,
  },
  /// Retain a Python callable for a Goo closure without invoking it.
  RequireCallable(Reg),
  /// Non-converting runtime applicability test for a multi argument.
  Matches {
    value: Reg,
    ty: Ty,
  },
  /// Compare two matched classes using the host's actual hierarchy.
  Subclass {
    child: String,
    parent: String,
  },
  /// Validate the selected index. Negative sentinels denote a missing
  /// or ambiguous implementation and raise a catchable TypeError.
  RequireOverload {
    choice: Reg,
    name: String,
  },
  /// Validate a built-in result or imported Python class instance.
  Checked {
    value: Reg,
    ty: Ty,
    message: String,
  },
  Repr(Reg),
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct PythonDefault {
  /// Linked initializer and the earlier argument positions it takes.
  pub function: usize,
  pub inputs: Vec<usize>,
}

/// Most exports call a separate initializer for each missing input.
/// An initializer that needs a one-shot binding runs inside an entry
/// that projects the argument once and shares the resulting fields.
#[derive(Clone, Debug, Default, serde::Serialize)]
#[serde(untagged)]
pub enum PythonDefaults {
  #[default]
  None,
  Initializers(Vec<PythonDefault>),
  Bound {
    entry: usize,
    count: usize,
  },
}

impl PythonDefaults {
  pub fn len(&self) -> usize {
    match self {
      Self::None => 0,
      Self::Initializers(items) => items.len(),
      Self::Bound { count, .. } => *count,
    }
  }

  pub fn is_empty(&self) -> bool {
    self.len() == 0
  }
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct Function {
  pub name: String,
  pub span: Span,
  pub public: bool,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub target: Option<crate::syntax::FunctionTarget>,
  /// Emit additional contiguous-buffer entry points on supported targets.
  #[serde(skip_serializing_if = "std::ops::Not::not")]
  pub kernel: bool,
  #[serde(flatten)]
  pub kernel_options: crate::syntax::KernelOptions,
  pub params: Vec<Ty>,
  /// Source labels on host exports and named callbacks. Unnamed patterns have no label.
  #[serde(skip_serializing_if = "Vec::is_empty")]
  pub parameter_labels: Vec<Option<String>>,
  /// Per-call initializers for the final optional arguments of an export.
  #[serde(skip_serializing_if = "PythonDefaults::is_empty")]
  pub python_defaults: PythonDefaults,
  /// Bind the first input when a Python class exposes this function.
  #[serde(skip_serializing_if = "std::ops::Not::not")]
  pub python_method: bool,
  /// Goo display helpers used only when a Python caller receives a
  /// domain error without a direct Python representation.
  #[serde(skip_serializing_if = "Vec::is_empty")]
  pub python_error_formats: Vec<(Ty, usize)>,
  pub result: Ty,
  /// Locals that always hold the two fields of an outer Result, including
  /// across copies and branch joins. The Python emitter can keep them apart.
  #[serde(skip_serializing_if = "Vec::is_empty")]
  pub result_slots: Vec<Reg>,
  /// Checked types of virtual locals. Consumed by SSA construction.
  #[serde(skip)]
  pub(crate) hints: crate::mir::Hints,
  /// Includes the implicit environment and parameters.
  pub locals: u32,
  pub body: Code,
}

impl Function {
  /// Bound class methods have a Python ABI without being free exports.
  pub(crate) fn python_export(&self) -> bool {
    self.public || self.python_method
  }

  pub(crate) fn class_member(&self) -> Option<(&str, &str)> {
    if self.python_method && !self.public {
      self.name.rsplit_once("::")
    } else {
      None
    }
  }

  // A positional input after a named one forces both into the prefix.
  pub(crate) fn python_positional_only(&self) -> usize {
    if self.parameter_labels.is_empty() {
      return self.params.len();
    }
    self
      .parameter_labels
      .iter()
      .rposition(Option::is_none)
      .map_or(0, |i| i + 1)
  }

  pub(crate) fn python_result(&self) -> (&Ty, Option<&Ty>) {
    match self.result.result_parts() {
      Some((value, error)) => (value, Some(error)),
      None => (&self.result, None),
    }
  }

  pub(crate) fn python_error_format(&self, ty: &Ty) -> Option<usize> {
    self
      .python_error_formats
      .iter()
      .find(|(error, _)| error == ty)
      .map(|(_, id)| *id)
  }
}

#[derive(Clone, Debug, serde::Serialize)]
pub enum Inst {
  Set(Reg, Op),
  If(Reg, Code, Code),
  /// Enter a Python context manager. Only a successful entry assigns
  /// the optional binding and executes the protected body.
  With(Reg, Option<Reg>, Code),
  /// Protect an inline region. A matching exception is assigned to
  /// error before recovery. PyObject denotes a Python-only boundary.
  Catch {
    filter: Ty,
    body: Code,
    error: Reg,
    handler: Code,
  },
  /// A Goo manager has already entered. Whenever control leaves the
  /// first block, run the checked exit call in the second block.
  Finally(Code, Code),
  Loop(Code),
  Break,
  Continue,
  /// Cross one or more intervening loops to reach an enclosing loop.
  BreakTo(usize),
  ContinueTo(usize),
  Return(Reg),
  Push(Reg, Reg),
  /// Check and append one octet to private byte-array storage.
  PushByte(Reg, Reg),
  /// Append a measured UTF-8 string, buffer or visible view to private storage.
  PushBuffer(Reg, Reg, goo_runtime::TextSource),
  /// Require an index in [0, length) before projecting a logical row.
  CheckIndex(Reg, Reg),
  /// Require a nonnegative result from a value search.
  RequirePosition(Reg),
  Write(Reg),
  Trap(&'static str),
}

/// The two forms of a `with` scope seen by emitters with Python support.
/// A Goo manager is already entered when its cleanup becomes active.
#[derive(Clone, Copy)]
pub(crate) enum Context<'code> {
  Python(Reg, Option<Reg>),
  Goo(&'code [Inst]),
}

/// The scalar kind comes from the enclosing generic function. Equality
/// is used internally when removing a key from an ordered collection.
#[derive(Clone, Copy, Debug, serde::Serialize)]
pub enum KeyOperation {
  Table(goo_runtime::Collection, goo_runtime::Access),
  Equal,
}

impl KeyOperation {
  /// The evaluator's operation word is linear in the kind tag. A table
  /// fills one byte and equality fills both operand kind bytes. Derive
  /// the stride from the ordinary encoders to share their layout.
  pub(crate) fn encoding(self) -> (u32, u32) {
    use goo_runtime::{Kind, Operation, Primitive, Table};
    let encode = |key| match self {
      Self::Table(form, access) => Table { form, key }.encode(access),
      Self::Equal => Primitive::new(Operation::Eq, key, Some(key)).encode(),
    };
    let base = encode(Kind::I32);
    (base, encode(Kind::Int) - base)
  }
}

#[derive(Clone, Debug, serde::Serialize)]
pub enum Op {
  ExceptionIs(Reg, goo_runtime::ExceptionKind),
  ExceptionName(Reg),
  ExceptionMessage(Reg),
  Host(Host, Vec<Reg>),
  Native(Box<NativeCall>, Vec<Reg>),
  Python(Box<PythonOp>),
  Unit,
  Bool(bool),
  Int(i32),
  Str(String),
  /// Load the checked schedule by its key in `tiles` or `tile_specializations`.
  TilePlan(String),
  Scalar(goo_runtime::Scalar),
  Apply(goo_runtime::Primitive, Reg, Option<Reg>),
  Divmod(goo_runtime::Divmod, Reg, Reg),
  ModularPower(goo_runtime::ModularPower, [Reg; 3]),
  ByteIndex(Reg, Reg),
  BytesFromList(Reg),
  /// Copy an i32 list directly into a new byte array, checking each item.
  ArrayFromList(Reg),
  /// Finalize private byte storage. No writes may follow this operation.
  FinishBytes(Reg),
  /// Finalize private storage containing complete UTF-8 chunks.
  FinishText(Reg),
  Keyed(goo_runtime::Table, goo_runtime::Access, Reg, Option<Reg>),
  GenericKey(KeyOperation, Reg, Reg, Option<Reg>),
  Entries(goo_runtime::Collection, Reg),
  /// Optional parallel keys have already been evaluated in input order.
  Sorted {
    items: Reg,
    keys: Option<Reg>,
    kind: goo_runtime::Kind,
    reverse: Reg,
  },
  Sequence(goo_runtime::Sequence, Vec<Reg>),
  Text(goo_runtime::Text, Vec<Reg>),
  Hex(goo_runtime::Hex, Vec<Reg>),
  IntegerBytes(goo_runtime::IntegerBytes, Vec<Reg>),
  Format(goo_runtime::FieldFormat, Reg),
  Classify(
    goo_runtime::character::CharacterTest,
    goo_runtime::TextSource,
    Reg,
  ),
  Copy(Reg),
  Unary(Unary, Reg),
  Binary(Binary, Reg, Reg),
  Call(usize, Vec<Reg>),
  Closure(usize, Vec<Reg>),
  Invoke(Reg, Vec<Reg>),
  Pack(Vec<Reg>),
  /// A Result with a statically known variant. A backend can forward
  /// this directly at a return or materialize the ordinary tagged pair.
  MakeResult {
    failed: bool,
    payload: Reg,
  },
  /// Read the discriminator of a checked Result. Other enums and
  /// pairs use Field even when their physical layout is identical.
  ResultTag(Reg),
  Field(Reg, u32),
  /// Read field 1 of a checked result and release its dead local. A
  /// payload can retain a whole tuple of tensors after destructuring.
  TakePayload(Reg),
  /// Checked access to a packed tuple. The width comes from the static type.
  TupleIndex(Reg, Reg, u32),
  /// Both tuple widths are fixed by their types, in fields.
  TupleConcat {
    left: Reg,
    right: Reg,
    left_width: u32,
    right_width: u32,
  },
  /// A nonempty, statically selected run of fields forming a new tuple.
  TupleFields {
    source: Reg,
    start: u32,
    width: u32,
  },
  /// Repeat a packed tuple of a statically known width and count.
  TupleRepeat {
    source: Reg,
    width: u32,
    count: u32,
  },
  ListWithCapacity(Reg),
  /// Copy the prefix and reserve room for the given number of pushes.
  ListWithPrefix(Reg, Reg),
  /// Copy the prefix and reserve room for the given number of byte pushes.
  ArrayWithPrefix(Reg, Reg),
  /// Append to a private, initially empty list. The backing storage may move.
  GrowList(Reg, Reg),
  Index(Reg, Reg),
  /// Native storage length, also used to advance a string cursor.
  Length(Reg),
  Concat(Reg, Reg),
  /// Append the visible octets of a view to bytes or a byte array.
  ConcatView(Reg, Reg),
  /// Shallow copies of list slots. Repetition receives a checked i32 count.
  ListConcat(Reg, Reg),
  ListRepeat(Reg, Reg),
  StrEqual(Reg, Reg),
  StrLength(Reg),
  /// Interleave a separator and the Unicode scalars of one string.
  JoinScalars {
    separator: Reg,
    text: Reg,
    size: Reg,
  },
  StrIndex(Reg, Reg),
  // Native offset of a scalar boundary and the boundary before it.
  StrOffset(Reg, Reg),
  PrevCursor(Reg, Reg),
  /// Reposition a native text cursor between two valid scalar indexes.
  SeekCursor {
    source: Reg,
    offset: Reg,
    from: Reg,
    to: Reg,
  },
  ReadScalar(Reg, Reg),
  IntToStr(Reg),
}
