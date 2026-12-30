mod casing;
mod character;
mod complex;
mod contexts;
mod failures;
mod files;
mod hex;
mod limits;
mod results;
mod tabs;
mod translation;
mod unions;
use super::*;
use crate::{
  ir::{Context, Inst, KeyOperation, Op, PythonOp, Reg},
  link::temporaries,
  syntax::{Binary, Unary},
};
pub(super) use failures::value_entry;
use goo_runtime::{Access, Collection, Kind, Primitive, Sequence, TextPattern, TextSource};

// CPython's BINARY_OP arguments from opcode.h.
pub(super) const ADD: u32 = 0;
const AND: u32 = 1;
const FLOOR_DIV: u32 = 2;
const SHL: u32 = 3;
const MUL: u32 = 5;
const REM: u32 = 6;
const POW: u32 = 8;
const TRUE_DIV: u32 = 11;
const OR: u32 = 7;
const SHR: u32 = 9;
const SUB: u32 = 10;
const XOR: u32 = 12;

fn arithmetic_code(op: Binary) -> u32 {
  use Binary::*;
  match op {
    Add => ADD,
    Sub => SUB,
    Mul => MUL,
    Div => TRUE_DIV,
    Rem => REM,
    Pow => POW,
    Shl => SHL,
    Shr => SHR,
    BitAnd => AND,
    BitOr => OR,
    BitXor => XOR,
    _ => unreachable!("expected an arithmetic operator"),
  }
}

// COMPARE_OP includes a relation, a boolean-result flag and an outcome mask.
pub(super) const LT: u32 = 16 | 2;
pub(super) const LE: u32 = (1 << 5) | 16 | 10;
pub(super) const EQ: u32 = (2 << 5) | 16 | 8;
const NE: u32 = (3 << 5) | 16 | 7;
pub(super) const GT: u32 = (4 << 5) | 16 | 4;
const GE: u32 = (5 << 5) | 16 | 12;

fn comparison_code(op: Binary) -> u32 {
  match op {
    Binary::Eq => EQ,
    Binary::Ne => NE,
    Binary::Lt => LT,
    Binary::Le => LE,
    Binary::Gt => GT,
    Binary::Ge => GE,
    _ => unreachable!("expected a comparison"),
  }
}

pub(super) fn write_function(version: Version) -> Result<Code> {
  // Prefer a byte stream for deterministic UTF-8. A host can also replace
  // stdout with a text stream such as io.StringIO.
  let mut f = Builder::new(version, "print", 1, 2, false);
  f.global("$getattr", true);
  f.global("$sys", false);
  f.attr("stdout");
  f.text("buffer");
  f.literal(Literal::None);
  f.asm.op(Call, 3);
  f.asm.op(StoreFast, 1);
  f.load(1);
  f.literal(Literal::None);
  f.asm.op(IsOp, 0);
  let binary = f.asm.label();
  f.asm.jump(PopJumpIfFalse, binary);
  f.callable(|f| {
    f.global("$sys", false);
    f.attr("stdout");
    f.attr("write");
  });
  f.load(0);
  f.asm.op(Call, 1);
  f.asm.op(ReturnValue, 0);

  f.asm.mark(binary);
  f.callable(|f| {
    f.load(1);
    f.attr("write");
  });
  f.callable(|f| {
    f.load(0);
    f.attr("encode");
  });
  f.text("utf-8");
  f.asm.op(Call, 1);
  f.asm.op(Call, 1);
  f.asm.op(ReturnValue, 0);
  f.finish()
}

#[derive(Default)]
pub(super) struct Flow<'code> {
  loops: Vec<(Label, Label, usize)>,
  managers: Vec<contexts::Manager<'code>>,
  // Exceptional cleanup keeps the active exception above the stack
  // height to which a failing cleanup will unwind.
  pending_exception: bool,
  pub(super) callback: Option<&'code Function>,
}

impl Builder {
  pub(super) fn block<'code>(&mut self, code: &'code [Inst], flow: &mut Flow<'code>) {
    let mut release = if self.asm.has_handler() {
      BTreeMap::new()
    } else {
      temporaries::releases(code)
    };
    let plan = failures::Plan::new(self, code, flow);
    for (index, inst) in code.iter().enumerate() {
      if plan.emit(self, index, inst, flow) {
        continue;
      }
      match inst {
        Inst::Set(dest, op) => {
          if self.set_result(*dest, op, flow) {
            continue;
          }
          let mut last = release.remove(&index).unwrap_or_default();
          self.expression(*dest, op, &mut last);
          self.asm.op(StoreFast, *dest);
          for slot in last {
            self.asm.op(DeleteFast, slot);
          }
          match op {
            Op::Format(..) => self.check_text_length(*dest),
            Op::Text(op, _) if op.method == goo_runtime::TextMethod::Translate && !op.unicode() => {
              self.check_byte_length(*dest);
            }
            Op::Apply(primitive, ..) => self.check_result(*primitive, *dest),
            Op::ModularPower(op, _) if op.modulus == Kind::Int => self.check_magnitude(*dest),
            Op::Divmod(operation, ..) => self.check_divmod(*operation, *dest),
            _ => (),
          }
        }
        Inst::If(test, yes, no) => {
          self.load(*test);
          self.asm.op(ToBool, 0);
          let otherwise = self.asm.label();
          self.asm.jump(PopJumpIfFalse, otherwise);
          self.block(yes, flow);
          if no.is_empty() {
            self.asm.mark(otherwise);
          } else {
            let end = self.asm.label();
            self.asm.jump(JumpForward, end);
            self.asm.mark(otherwise);
            self.block(no, flow);
            self.asm.mark(end);
          }
        }
        Inst::With(manager, binding, body) => {
          self.context(body, Context::Python(*manager, *binding), flow);
        }
        Inst::Catch {
          filter,
          body,
          error,
          handler,
        } => {
          self.try_python(filter, body, *error, handler, flow);
        }
        Inst::Finally(body, cleanup) => self.context(body, Context::Goo(cleanup), flow),
        Inst::Loop(body) => {
          let head = self.asm.label();
          let end = self.asm.label();
          self.asm.mark(head);
          flow.loops.push((head, end, flow.managers.len()));
          self.block(body, flow);
          flow.loops.pop();
          self.asm.jump(JumpBackward, head);
          self.asm.mark(end);
        }
        Inst::Break | Inst::Continue | Inst::BreakTo(_) | Inst::ContinueTo(_) => {
          let skip = match inst {
            Inst::BreakTo(n) | Inst::ContinueTo(n) => *n,
            _ => 0,
          };
          let (head, end, depth) = flow.loops[flow.loops.len() - 1 - skip];
          self.leave_contexts(flow, depth);
          if matches!(inst, Inst::Break | Inst::BreakTo(_)) {
            self.asm.jump(JumpForward, end);
          } else {
            self.asm.jump(JumpBackward, head);
          }
          self.protect_contexts(&flow.managers);
        }
        Inst::Return(r) => {
          self.leave_contexts(flow, 0);
          if self.returns_result {
            self.return_result(*r);
          } else {
            self.load(*r);
            if let Some(callback) = flow.callback {
              let (ty, error) = callback.python_result();
              if let Some(error) = error {
                self.unwrap_export(callback, error);
              }
              self.snapshot_result(ty);
            }
          }
          self.asm.op(ReturnValue, 0);
          self.protect_contexts(&flow.managers);
        }
        Inst::Push(seq, value) => {
          self.load(*seq);
          self.load(*value);
          self.asm.op(ListAppend, 1);
          self.asm.op(PopTop, 0);
        }
        Inst::PushByte(seq, value) => {
          self.callable(|f| {
            f.load(*seq);
            f.attr("append");
          });
          self.load(*value);
          self.asm.op(Call, 1);
          self.asm.op(PopTop, 0);
        }
        Inst::PushBuffer(seq, part, source) => {
          self.callable(|f| {
            f.load(*seq);
            f.attr("extend");
          });
          if *source == TextSource::Str {
            self.callable(|f| {
              f.load(*part);
              f.attr("encode");
            });
            self.asm.op(Call, 0);
          } else {
            self.load(*part);
          }
          self.asm.op(Call, 1);
          self.asm.op(PopTop, 0);
        }
        Inst::Write(r) => {
          self.global("$write", true);
          self.load(*r);
          self.asm.op(Call, 1);
          self.asm.op(PopTop, 0);
        }
        Inst::CheckIndex(index, len) => self.check_index(*index, Some(*len)),
        Inst::RequirePosition(index) => {
          self.check_position(*index, None, "$ValueError", "item not found in sequence");
        }
        Inst::Trap(message) => self.raise("$AssertionError", message),
      }
    }
  }

  // Both Python unpack instructions put the first field on top.
  // Reverse once to use ordinary zero-based tuple projections.
  fn pack_unpacked(&mut self, width: u32) {
    for offset in 0..width / 2 {
      if offset > 0 {
        self.asm.op(Swap, offset + 1);
      }
      self.asm.op(Swap, width - offset);
      if offset > 0 {
        self.asm.op(Swap, offset + 1);
      }
    }
    self.asm.op(BuildTuple, width);
  }

  pub(super) fn require_callable(&mut self, value: Reg) {
    self.global("$callable", true);
    self.load(value);
    self.asm.op(Call, 1);
    let valid = self.asm.label();
    self.asm.jump(PopJumpIfTrue, valid);
    self.raise("$TypeError", "expected a callable Python object");
    self.asm.mark(valid);
  }

  fn call_with_keywords(&mut self) {
    self.asm.op(
      CallFunctionEx,
      u32::from(self.asm.version != Version::Py314),
    );
  }

  fn python_op(&mut self, op: &PythonOp, last: &mut Vec<Reg>) {
    match op {
      PythonOp::BoxValue {
        value,
        snapshot_dictionaries,
      } => self.box_python_value(value, *snapshot_dictionaries),
      PythonOp::Dictionary { entries, ty } => {
        self.global(&dictionaries::class_name(ty), true);
        self.dictionary_entries(ty, |f| f.load(*entries));
        self.asm.op(Call, 1);
      }
      PythonOp::Imported(path) => self.global(&format!("$python.{path}"), false),
      PythonOp::Matches { value, ty } => {
        if ty.shared_dictionary() {
          inputs::test_exact(self, *value, &dictionaries::class_name(ty));
        } else {
          inputs::test(self, ty, *value);
        }
      }
      PythonOp::Subclass { child, parent } => {
        self.global("$issubclass", true);
        self.global(&format!("$python.{child}"), false);
        self.global(&format!("$python.{parent}"), false);
        self.asm.op(Call, 2);
      }
      PythonOp::RequireOverload { choice, name } => {
        for (flag, why) in [(-1, "no matching overload of"), (-2, "ambiguous call to")] {
          let next = self.asm.label();
          self.load(*choice);
          self.int(flag);
          self.asm.op(CompareOp, EQ);
          self.asm.jump(PopJumpIfFalse, next);
          self.raise("$TypeError", &format!("{why} `{name}`"));
          self.asm.mark(next);
        }
        self.load(*choice);
      }
      PythonOp::Callback {
        adapter,
        closure,
        defaults,
      } => {
        // Keep the closure tuple alive after its creator has returned.
        self.global("$python.functools.partial", true);
        let name = format!("$f{adapter}");
        if defaults.is_empty() {
          self.global(&name, false);
        } else {
          // Registrations share the adapter's code but each function
          // owns its own defaults. An explicit Ellipsis remains a value.
          for arg in defaults {
            self.python_argument(arg);
          }
          self.asm.op(BuildTuple, defaults.len() as u32);
          self.global(&name, false);
          self.attr("__code__");
          self.make_function(true);
        }
        self.load(*closure);
        self.asm.op(Call, 2);
      }
      PythonOp::Attribute(base, name) => {
        self.load(*base);
        self.attr(name);
      }
      // Goo has already evaluated the operands in source order. The
      // CPython store instructions take the assigned value first.
      PythonOp::SetAttribute(base, name, value) => {
        self.python_argument(value);
        self.load(*base);
        let id = self.name(name);
        self.asm.op(StoreAttr, id);
        self.literal(Literal::None);
      }
      PythonOp::SetItem(base, key, value) => {
        self.python_argument(value);
        self.load(*base);
        self.python_argument(key);
        self.asm.op(StoreSubscript, 0);
        self.literal(Literal::None);
      }
      PythonOp::Slice(start, stop) => {
        self.python_argument(start);
        self.python_argument(stop);
        self.asm.op(BuildSlice, 2);
      }
      PythonOp::Index(base, key) => {
        self.load(*base);
        self.python_argument(key);
        self.asm.op(BinarySubscript, 0);
      }
      PythonOp::Unpack(source, width) => {
        self.load(*source);
        self.asm.op(UnpackSequence, *width);
        self.pack_unpacked(*width);
      }
      PythonOp::UnpackRest(source, before, after) => {
        self.load(*source);
        let prefix = u32::from(*before);
        self.asm.op(UnpackEx, prefix | (after << 8));
        self.pack_unpacked(prefix + 1 + after);
      }
      PythonOp::Iter(source) => {
        self.global("$python.builtins.iter", true);
        self.load(*source);
        self.asm.op(Call, 1);
      }
      PythonOp::IterEnd => {
        self.global("$python.builtins.object", true);
        self.asm.op(Call, 0);
      }
      PythonOp::Next(cursor, end) => {
        self.global("$python.builtins.next", true);
        self.pair(*cursor, *end);
        self.asm.op(Call, 2);
      }
      PythonOp::Contains(source, key) => {
        self.python_argument(key);
        self.load(*source);
        self.asm.op(ContainsOp, 0);
      }
      PythonOp::Identical(base, value) => {
        self.pair(*base, value.reg);
        self.asm.op(IsOp, 0);
      }
      PythonOp::IsEnd(item, end) => {
        self.pair(*item, *end);
        self.asm.op(IsOp, 0);
      }
      PythonOp::Unary(op, reg) => {
        self.load(*reg);
        self.asm.op(
          match op {
            Unary::Neg => UnaryNegative,
            Unary::BitNot => UnaryInvert,
            Unary::Not => unreachable!("truth tests require bool"),
          },
          0,
        );
      }
      PythonOp::Binary(op, left, right) => {
        self.python_argument(left);
        self.python_argument(right);
        if op.is_comparison() {
          // Clear the boolean-result flag. Preserve rich results without
          // invoking __bool__ on a tensor or a user-defined object.
          self.asm.op(CompareOp, comparison_code(*op) & !16);
        } else {
          self.asm.op(BinaryOp, arithmetic_code(*op));
        }
      }
      PythonOp::Positional => self.asm.op(BuildList, 0),
      PythonOp::Keywords => self.asm.op(BuildMap, 0),
      PythonOp::PushArgument {
        list,
        value,
        expand,
      } => {
        self.load(*list);
        self.python_argument(value);
        self
          .asm
          .op(if *expand { ListExtend } else { ListAppend }, 1);
        self.asm.op(PopTop, 0);
        self.literal(Literal::None);
      }
      PythonOp::MergeKeywords {
        function,
        dict,
        label,
        value,
      } => {
        // DICT_MERGE uses the callable below the argument slots for
        // diagnostics. Use a real reference for the unused self slot
        // so these temporary entries can all be popped as objects.
        self.pair(*function, *function);
        self.literal(Literal::None);
        self.load(*dict);
        if let Some(name) = label {
          self.literal(Literal::Text(name.clone()));
          self.python_argument(value);
          self.asm.op(BuildMap, 1);
        } else {
          self.python_argument(value);
        }
        self.asm.op(DictMerge, 1);
        for _ in 0..4 {
          self.asm.op(PopTop, 0);
        }
        self.literal(Literal::None);
      }
      PythonOp::CallKeywords { function, mapping } => {
        self.callable(|b| b.load(*function));
        self.literal(Literal::StringTuple(Vec::new()));
        self.asm.op(BuildMap, 0);
        self.python_argument(mapping);
        self.asm.op(DictMerge, 1);
        if temporaries::take_mapping(last, *function, mapping.reg) {
          self.asm.op(DeleteFast, mapping.reg);
        }
        self.call_with_keywords();
      }
      PythonOp::CallExpanded {
        function,
        list,
        dict,
      } => {
        self.callable(|b| b.load(*function));
        self.load(*list);
        self.asm.op(CallIntrinsic1, 6); // INTRINSIC_LIST_TO_TUPLE
        self.load(*dict);
        self.call_with_keywords();
      }
      PythonOp::Call {
        function,
        args,
        keywords,
      } => {
        self.callable(|b| b.load(*function));
        for arg in args {
          self.python_argument(arg);
        }
        if keywords.is_empty() {
          self.asm.op(Call, args.len() as u32);
        } else {
          self.keyword_call(args.len() as u32, keywords);
        }
      }
      PythonOp::Convert(kind, value) => {
        let name = if *kind == Kind::I32 {
          "$int".to_owned()
        } else {
          format!("${}", Ty::from(*kind))
        };
        self.global(&name, true);
        self.load(*value);
        self.asm.op(Call, 1);
        if *kind == Kind::I32 {
          self.wrap();
        }
      }
      PythonOp::RequireCallable(value) => {
        self.require_callable(*value);
        self.load(*value);
      }
      PythonOp::Checked { value, ty, message } => self.python_result(*value, ty, message),
      PythonOp::Repr(value) => {
        self.global("$repr", true);
        self.load(*value);
        self.asm.op(Call, 1);
      }
    }
  }

  pub(super) fn python_result(&mut self, value: Reg, ty: &Ty, message: &str) {
    if *ty == Ty::PyObject {
      self.load(value);
      return;
    }
    if let Ty::Union(members) = ty {
      self.union_input(value, members, message, |f, member| {
        f.python_payload(value, member);
      });
      return;
    }
    if self.dictionaries.contains(ty) {
      // A matching Goo dictionary has already crossed the boundary.
      // Plain Python dictionaries still require a checked snapshot.
      self.bind_dictionary(value, ty);
      self.global("$type", true);
      self.load(value);
      self.asm.op(Call, 1);
      self.global(&dictionaries::class_name(ty), false);
      self.asm.op(IsOp, 0);
      let snapshot = self.asm.label();
      let done = self.asm.label();
      self.asm.jump(PopJumpIfFalse, snapshot);
      self.load(value);
      self.asm.jump(JumpForward, done);
      self.asm.mark(snapshot);
      inputs::require(self, ty, value, message);
      self.python_payload(value, ty);
      self.asm.mark(done);
      return;
    }
    inputs::require(self, ty, value, message);
    self.python_payload(value, ty);
  }

  fn python_payload(&mut self, value: Reg, ty: &Ty) {
    match ty {
      Ty::List(_) | Ty::Tuple(_) | Ty::Dict(..) | Ty::Set(..) => {
        self.convert_sequence(value, ty, Transfer::FromPython);
        return;
      }
      Ty::Range => self.check_range_field(value),
      Ty::MemoryView => return self.checked_view_field(value),
      Ty::I32 => self.check_i32(value),
      Ty::Int => self.check_magnitude(value),
      Ty::Str => self.check_text_length(value),
      Ty::Bytes | Ty::ByteArray => self.check_byte_length(value),
      _ => {}
    }
    if *ty == Ty::ByteArray {
      self.global("$bytearray", true);
      self.load(value);
      self.asm.op(Call, 1);
    } else {
      self.load(value);
    }
  }

  fn host_call(&mut self, kind: Host, args: &[Reg], dest: Reg) {
    let input = args[0];
    let missing = self.asm.label();
    let done = self.asm.label();
    match kind {
      Host::ReadFile | Host::WriteFile => {
        self.global(&format!("${}", kind.name()), true);
        for &reg in args {
          self.load(reg);
        }
        self.asm.op(Call, args.len() as u32);
        return;
      }
      Host::Argument => {
        self.load(input);
        self.int(0);
        self.asm.op(CompareOp, GE);
        self.asm.jump(PopJumpIfFalse, missing);
        self.load(input);
        self.global("$len", true);
        self.global("$args", false);
        self.asm.op(Call, 1);
        self.asm.op(CompareOp, LT);
        self.asm.jump(PopJumpIfFalse, missing);
        self.global("$args", false);
        self.load(input);
        self.asm.op(BinarySubscript, 0);
        self.asm.op(StoreFast, dest);
      }
      Host::Environment => {
        self.callable(|b| {
          b.global("$python.os.environ", false);
          b.attr("get");
        });
        self.load(input);
        self.asm.op(Call, 1);
        self.asm.op(StoreFast, dest);
        self.load(dest);
        self.literal(Literal::None);
        self.asm.op(IsOp, 1);
        self.asm.jump(PopJumpIfFalse, missing);
      }
    }
    self.int(0);
    self.callable(|b| {
      b.load(dest);
      b.attr("encode");
    });
    self.text("utf-8");
    self.text("surrogateescape");
    self.asm.op(Call, 2);
    self.asm.op(BuildTuple, 2);
    self.asm.jump(JumpForward, done);
    self.asm.mark(missing);
    self.int(1);
    self.literal(Literal::None);
    self.asm.op(BuildTuple, 2);
    self.asm.mark(done);
  }

  fn expression(&mut self, dest: Reg, op: &Op, last: &mut Vec<Reg>) {
    match op {
      Op::ExceptionIs(error, kind) => {
        inputs::test(self, &Ty::Exception(*kind), *error);
      }
      Op::ExceptionName(error) => {
        self.global("$type", true);
        self.load(*error);
        self.asm.op(Call, 1);
        self.attr("__name__");
      }
      Op::ExceptionMessage(error) => {
        self.global("$str", true);
        self.load(*error);
        self.asm.op(Call, 1);
      }
      Op::Host(kind, args) => self.host_call(*kind, args, dest),
      Op::Native(..) => unreachable!("native binding in CPython bytecode"),
      Op::Python(op) => self.python_op(op, last),
      Op::Unit => self.literal(Literal::None),
      Op::Bool(b) => self.literal(Literal::Bool(*b)),
      Op::Int(i) => self.int(i64::from(*i)),
      Op::Str(s) => self.text(s),
      Op::TilePlan(key) => self.global(&crate::tilelang::plan_binding(key), false),
      Op::Scalar(v) => self.scalar(v),
      Op::Format(format, value) => self.format_field(*format, *value, dest),
      Op::Apply(p, a, b) => self.primitive(*p, *a, *b, dest),
      Op::ModularPower(_, args) => {
        self.global("$pow", true);
        for &arg in args {
          self.load(arg);
        }
        self.asm.op(Call, 3);
      }
      Op::Divmod(_, a, b) => {
        self.global("$divmod", true);
        self.pair(*a, *b);
        self.asm.op(Call, 2);
      }
      Op::Hex(operation, args) => self.hex(*operation, args, dest),
      Op::IntegerBytes(op, args) => self.integer_bytes(*op, args, dest),
      Op::Classify(test, source, data) => self.character_test(*test, *source, *data),
      Op::Sequence(operation, args) => self.sequence(*operation, args, dest),
      Op::Text(operation, args) => {
        if operation.method == goo_runtime::TextMethod::Translate && operation.unicode() {
          self.check_translation(args[0], args[1]);
        }
        if operation.method == goo_runtime::TextMethod::ExpandTabs {
          self.check_tabs(args[0], args[1], operation.unicode());
        } else if operation.method.padding() {
          self.check_padding(args, operation.unicode());
        }
        if operation.method == goo_runtime::TextMethod::SplitLines {
          self.check_line_count(args[0], operation.unicode());
        }
        self.callable(|f| {
          if operation.source == TextSource::View {
            f.sequence(Sequence::ViewBytes, &args[..1], dest);
          } else {
            f.load(args[0]);
          }
          f.attr(operation.method.name());
        });
        for (i, &arg) in args[1..].iter().enumerate() {
          if i == 0 && operation.pattern == TextPattern::Mixed {
            // Native binary methods read views in the original tuple.
            self.field(arg, 0);
          } else {
            self.load(arg);
          }
        }
        self.asm.op(Call, args.len() as u32 - 1);
      }
      Op::GenericKey(KeyOperation::Equal, _, a, b) => self.binary(Binary::Eq, *a, b.unwrap()),
      Op::Keyed(goo_runtime::Table { form, .. }, Access::Collect, source, _)
      | Op::GenericKey(KeyOperation::Table(form, Access::Collect), _, source, _) => {
        self.global(
          match form {
            Collection::Dict if !self.dictionaries.is_empty() => "$pending_dict",
            Collection::Dict => "$dict",
            Collection::Set => "$set",
            Collection::FrozenSet => "$frozenset",
          },
          true,
        );
        self.load(*source);
        self.asm.op(Call, 1);
      }
      Op::Keyed(_, Access::Contains, source, key)
      | Op::GenericKey(KeyOperation::Table(_, Access::Contains), _, source, key) => {
        self.callable(|f| {
          f.load(*source);
          f.attr("__contains__");
        });
        self.load(key.unwrap());
        self.asm.op(Call, 1);
      }
      Op::Keyed(_, Access::Index, source, key)
      | Op::GenericKey(KeyOperation::Table(_, Access::Index), _, source, key) => {
        if self.dictionaries.is_empty() {
          self.pair(*source, key.unwrap());
          self.asm.op(BinarySubscript, 0);
        } else {
          self.callable(|f| f.dictionary_reader(*source));
          self.load(key.unwrap());
          self.asm.op(Call, 1);
        }
      }
      Op::Sorted {
        items,
        keys,
        reverse,
        ..
      } => self.sorted(*items, *keys, *reverse),
      Op::Entries(Collection::Dict, source) => {
        self.global("$list", true);
        self.checked_entries(*source);
        self.asm.op(Call, 1);
      }
      Op::Entries(_, source) => {
        self.global("$sorted", true);
        self.load(*source);
        self.asm.op(Call, 1);
      }
      Op::Copy(reg) => self.load(*reg),
      Op::Unary(op, r) => {
        self.load(*r);
        match op {
          Unary::Neg => {
            self.asm.op(UnaryNegative, 0);
            self.wrap();
          }
          Unary::BitNot => self.asm.op(UnaryInvert, 0),
          Unary::Not => {
            self.asm.op(ToBool, 0);
            self.asm.op(UnaryNot, 0);
          }
        }
      }
      Op::Binary(op, a, b) => self.binary(*op, *a, *b),
      Op::Call(id, args) => self.direct_call(*id, args),
      Op::Closure(id, captures) => {
        self.global(&value_entry(*id, &self.fallible), false);
        self.pack(captures, 1);
      }
      Op::Invoke(closure, args) => {
        self.callable(|f| f.field(*closure, 0));
        self.load(*closure);
        self.arguments(args);
      }
      Op::Pack(fields) => self.pack(fields, 0),
      Op::MakeResult { failed, payload } => {
        self.int(i64::from(*failed));
        self.pack(&[*payload], 1);
      }
      Op::Field(value, index) => self.field(*value, *index),
      Op::ResultTag(value) => self.field(*value, 0),
      Op::TakePayload(value) => {
        self.field(*value, 1);
        self.asm.op(DeleteFast, *value);
      }
      Op::ListWithCapacity(_) => self.asm.op(BuildList, 0),
      Op::ListWithPrefix(source, _) | Op::ArrayWithPrefix(source, _) => {
        // CPython grows native containers as items arrive. Only the
        // new object is ever passed to a push instruction.
        let list = matches!(op, Op::ListWithPrefix(..));
        self.global(if list { "$list" } else { "$bytearray" }, true);
        self.load(*source);
        self.asm.op(Call, 1);
      }
      Op::Index(xs, index)
      | Op::TupleIndex(xs, index, _)
      | Op::StrIndex(xs, index)
      | Op::ByteIndex(xs, index) => {
        self.index(*xs, *index);
      }
      // Python string positions are already scalar boundaries.
      Op::StrOffset(_, index) | Op::SeekCursor { to: index, .. } => self.load(*index),
      Op::PrevCursor(_, index) => {
        self.load(*index);
        self.int(1);
        self.asm.op(BinaryOp, SUB);
      }
      Op::ReadScalar(s, index) => {
        self.pair(*s, *index);
        self.asm.op(BinarySubscript, 0);
      }
      Op::GrowList(list, value) => {
        self.load(*list);
        self.load(*value);
        self.asm.op(ListAppend, 1);
      }
      Op::Length(r) | Op::StrLength(r) => {
        self.global("$len", true);
        self.load(*r);
        self.asm.op(Call, 1);
      }
      Op::TupleFields {
        source,
        start,
        width,
      } => {
        self.load(*source);
        self.global("$slice", true);
        self.int(i64::from(*start));
        self.int(i64::from(start + width));
        self.asm.op(Call, 2);
        self.asm.op(BinarySubscript, 0);
      }
      Op::TupleRepeat { source, count, .. } => {
        self.load(*source);
        self.int(i64::from(*count));
        self.asm.op(BinaryOp, MUL);
      }
      Op::ListRepeat(source, count) => {
        self.pair(*source, *count);
        self.asm.op(BinaryOp, MUL);
      }
      Op::TupleConcat {
        left: a, right: b, ..
      }
      | Op::ListConcat(a, b)
      | Op::Concat(a, b)
      | Op::ConcatView(a, b) => {
        self.pair(*a, *b);
        self.asm.op(BinaryOp, ADD);
      }
      Op::StrEqual(a, b) => {
        self.pair(*a, *b);
        self.asm.op(CompareOp, EQ);
      }
      Op::JoinScalars {
        separator, text, ..
      } => {
        self.callable(|f| {
          f.load(*separator);
          f.attr("join");
        });
        self.load(*text);
        self.asm.op(Call, 1);
      }
      Op::FinishText(r) => {
        self.callable(|f| {
          f.load(*r);
          f.attr("decode");
        });
        self.asm.op(Call, 0);
      }
      Op::BytesFromList(r) | Op::ArrayFromList(r) | Op::FinishBytes(r) => {
        let array = matches!(op, Op::ArrayFromList(_));
        self.global(if array { "$bytearray" } else { "$bytes" }, true);
        self.load(*r);
        self.asm.op(Call, 1);
      }
      Op::IntToStr(r) => {
        self.global("$str", true);
        self.load(*r);
        self.asm.op(Call, 1);
      }
    }
  }

  fn check_index(&mut self, index: Reg, length: Option<Reg>) {
    self.check_position(index, length, "$IndexError", "index out of bounds");
  }

  fn check_position(&mut self, index: Reg, length: Option<Reg>, error: &str, message: &str) {
    let invalid = self.asm.label();
    if let Some(length) = length {
      self.pair(index, length);
      self.asm.op(CompareOp, LT);
      self.asm.jump(PopJumpIfFalse, invalid);
    }
    self.load(index);
    self.int(0);
    self.asm.op(CompareOp, LT);
    let valid = self.asm.label();
    self.asm.jump(PopJumpIfFalse, valid);
    self.asm.mark(invalid);
    self.raise(error, message);
    self.asm.mark(valid);
  }

  fn index(&mut self, xs: Reg, index: Reg) {
    self.check_index(index, None);
    self.pair(xs, index);
    self.asm.op(BinarySubscript, 0);
  }

  fn integer_bytes(&mut self, op: goo_runtime::IntegerBytes, args: &[Reg], dest: Reg) {
    use goo_runtime::IntegerBytes::*;
    match op {
      Read | ReadView => {
        self.callable(|f| {
          f.global("$int", false);
          f.attr("from_bytes");
        });
        self.load(args[0]);
        self.pair(args[1], args[2]);
        self.keyword_call(3, &["signed"]);
        self.asm.op(StoreFast, dest);
        self.check_magnitude(dest);
        self.load(dest);
      }
      WriteInt | WriteI32 => {
        let (value, width) = (args[0], args[1]);
        self.check_byte_count(width);
        // CPython 3.12 accepts signed -1 at width zero, which loses
        // information. Only zero can round-trip through empty bytes.
        let ok = self.asm.label();
        self.load(width);
        self.int(0);
        self.asm.op(CompareOp, EQ);
        self.asm.jump(PopJumpIfFalse, ok);
        self.load(value);
        self.asm.op(ToBool, 0);
        self.asm.jump(PopJumpIfFalse, ok);
        self.raise("$OverflowError", "a zero byte width requires zero");
        self.asm.mark(ok);
        self.callable(|f| {
          f.load(value);
          f.attr("to_bytes");
        });
        self.load(width);
        self.pair(args[2], args[3]);
        self.keyword_call(3, &["signed"]);
      }
    }
  }

  fn slice_key(&mut self, start: Reg, end: Reg) {
    self.global("$slice", true);
    self.pair(start, end);
    self.asm.op(Call, 2);
  }

  fn sequence(&mut self, op: Sequence, args: &[Reg], dest: Reg) {
    use Sequence::*;
    let source = args[0];
    match op {
      TextMap | ByteMap => self.make_translation(op == TextMap, args),
      RangeText => {
        self.global("$str", true);
        self.load(source);
        self.asm.op(Call, 1);
      }
      FloatRatio => {
        self.callable(|f| {
          f.load(source);
          f.attr("as_integer_ratio");
        });
        self.asm.op(Call, 0);
      }
      ByteMin | ByteMax | ViewMin | ViewMax => {
        let select = if matches!(op, ByteMin | ViewMin) {
          "$python.builtins.min"
        } else {
          "$python.builtins.max"
        };
        self.global(select, true);
        self.load(source);
        self.asm.op(Call, 1);
      }
      Utf8Size => self.utf8_size(source),
      Range => {
        self.global("$range", true);
        for &r in args {
          self.load(r);
        }
        self.asm.op(Call, 3);
        self.asm.op(StoreFast, dest);
        self.global("$len", true);
        self.load(dest);
        self.asm.op(Call, 1);
        self.int(i32::MAX.into());
        self.asm.op(CompareOp, GT);
        let valid = self.asm.label();
        self.asm.jump(PopJumpIfFalse, valid);
        self.raise("$OverflowError", "range length exceeds i32");
        self.asm.mark(valid);
        self.load(dest);
      }
      RangeIndex | ViewIndex => self.index(source, args[1]),
      RangeContains | RangePosition => {
        self.callable(|f| {
          f.load(source);
          f.attr("__contains__");
        });
        self.load(args[1]);
        self.asm.op(Call, 1);
        if op == RangePosition {
          // Both native operations receive a plain integer. An absent
          // item must also be usable by a nonthrowing count query.
          let missing = self.asm.label();
          let done = self.asm.label();
          self.asm.jump(PopJumpIfFalse, missing);
          self.callable(|f| {
            f.load(source);
            f.attr("index");
          });
          self.load(args[1]);
          self.asm.op(Call, 1);
          self.asm.jump(JumpForward, done);
          self.asm.mark(missing);
          self.int(-1);
          self.asm.mark(done);
        }
      }
      RangeEqual => {
        self.pair(source, args[1]);
        self.asm.op(CompareOp, EQ);
      }
      Start | Stop | Step | ReadOnly => {
        self.load(source);
        self.attr(match op {
          Start => "start",
          Stop => "stop",
          Step => "step",
          _ => "readonly",
        });
      }
      Array | Freeze | ViewBytes | View => {
        self.global(
          match op {
            Array => "$bytearray",
            View => "$memoryview",
            _ => "$bytes",
          },
          true,
        );
        self.load(source);
        self.asm.op(Call, 1);
      }
      Replace | ReplaceList | SpliceList | SpliceBytes | SpliceFromView => {
        let slice = matches!(op, SpliceList | SpliceBytes | SpliceFromView);
        if !slice {
          self.check_index(args[1], None);
        }
        // Only the fresh container is updated. Elements of a copied
        // list can still be reachable from earlier snapshots.
        let list = matches!(op, ReplaceList | SpliceList);
        self.global(if list { "$list" } else { "$bytearray" }, true);
        self.load(source);
        self.asm.op(Call, 1);
        self.asm.op(StoreFast, dest);
        self.callable(|f| {
          f.load(dest);
          f.attr("__setitem__");
        });
        if slice {
          self.slice_key(args[1], args[2]);
          self.load(args[3]);
        } else {
          self.pair(args[1], args[2]);
        }
        self.asm.op(Call, 2);
        self.asm.op(PopTop, 0);
        self.load(dest);
      }
      SliceBytes | SliceView | SliceStr | SliceList => {
        self.load(source);
        self.slice_key(args[1], args[2]);
        self.asm.op(BinarySubscript, 0);
      }
    }
  }

  fn sorted(&mut self, items: Reg, keys: Option<Reg>, reverse: Reg) {
    if let Some(keys) = keys {
      // Sort indices by their already evaluated keys. Equal keys never
      // compare payloads. Map the stable permutation back to the items.
      self.global("$list", true);
      self.global("$map", true);
      self.load(items);
      self.attr("__getitem__");
      self.global("$sorted", true);
      self.global("$range", true);
      self.global("$len", true);
      self.load(items);
      self.asm.op(Call, 1);
      self.asm.op(Call, 1);
      self.load(keys);
      self.attr("__getitem__");
      self.load(reverse);
      self.keyword_call(3, &["key", "reverse"]);
      self.asm.op(Call, 2);
      self.asm.op(Call, 1);
    } else {
      self.global("$sorted", true);
      self.load(items);
      self.load(reverse);
      self.keyword_call(2, &["reverse"]);
    }
  }

  pub(super) fn link_text_escapes(&mut self, caller: &Self) {
    if !caller.names.contains_key("$escapes") || self.names.contains_key("$escapes") {
      return;
    }
    self.callable(|module| module.load_name("$dict"));
    let mut count = 0;
    for (ch, escape) in goo_runtime::text_escapes() {
      self.int(i64::from(ch as u32));
      self.text(&escape);
      self.asm.op(BuildTuple, 2);
      count += 1;
    }
    self.asm.op(BuildTuple, count);
    self.asm.op(Call, 1);
    self.store_name("$escapes");
  }

  // Earlier interpreters lack some Unicode 16 digit groups. Generate a
  // translation table once in modules that parse numbers from text.
  pub(super) fn link_decimal_digits(&mut self, caller: &Self) {
    if !caller.names.contains_key("$digits") || self.names.contains_key("$digits") {
      return;
    }
    let groups = &goo_runtime::DECIMAL_ZEROES[1..]; // skip ASCII
    let source: String = groups
      .iter()
      .flat_map(|&zero| (zero..zero + 10).map(|n| char::from_u32(n).unwrap()))
      .collect();
    self.callable(|module| {
      module.load_name("$str");
      module.attr("maketrans");
    });
    self.text(&source);
    self.text(&"0123456789".repeat(groups.len()));
    self.asm.op(Call, 2);
    self.store_name("$digits");
  }

  // CPython already implements the unbounded and mixed numeric cases.
  // These instructions deliberately skip the i32 wrapping sequence.
  fn primitive(&mut self, primitive: Primitive, a: Reg, b: Option<Reg>, dest: Reg) {
    use goo_runtime::Operation::*;
    let op = primitive.op;
    if let Some(name) = op.case_name() {
      if primitive.lhs == Kind::Str && self.asm.version != Version::Py314 {
        self.unicode_case(a, op);
      } else {
        self.callable(|f| {
          f.load(a);
          f.attr(name);
        });
        self.asm.op(Call, 0);
      }
      return;
    }
    match op {
      Neg | Invert => {
        self.load(a);
        self.asm.op(
          if op == Neg {
            UnaryNegative
          } else {
            UnaryInvert
          },
          0,
        );
      }
      EscapeAscii => {
        // The input already has Goo quoting. The ASCII encoder leaves
        // those escapes alone and spells each remaining scalar once.
        self.callable(|f| {
          f.load(a);
          f.attr("encode");
        });
        self.text("ascii");
        self.text("backslashreplace");
        self.asm.op(Call, 2);
        self.asm.op(StoreFast, dest);
        // One ASCII byte gives one character. Reject excessive expansion
        // before allocating a second copy as a string.
        self.check_byte_length(dest);
        self.callable(|f| {
          f.load(dest);
          f.attr("decode");
        });
        self.asm.op(Call, 0);
      }
      Repr => {
        debug_assert_eq!(primitive.lhs, Kind::Str);
        self.text("\"");
        self.callable(|f| {
          f.load(a);
          f.attr("translate");
        });
        self.global("$escapes", false);
        self.asm.op(Call, 1);
        self.asm.op(BinaryOp, ADD);
        self.text("\"");
        self.asm.op(BinaryOp, ADD);
      }
      Round if primitive.lhs.integer() && primitive.rhs.is_some_and(Kind::integer) => {
        self.round_integer(a, b.unwrap());
      }
      ToInt | ToI32 | ToBool | ToFloat | ToComplex | ToBytes | ToStr | Abs | Round | Ord | Chr => {
        if op == Chr {
          self.reject_surrogate(a);
        }
        if op == ToBytes && primitive.lhs.integer() {
          self.check_byte_count(a);
        }
        let name = match op {
          ToInt | ToI32 => "$int",
          ToBool => "$bool",
          ToFloat => "$float",
          ToComplex => "$complex",
          ToBytes => "$bytes",
          ToStr => "$str",
          Abs => "$abs",
          Round => "$round",
          Ord => "$ord",
          Chr => "$chr",
          _ => unreachable!(),
        };
        self.global(name, true);
        if self.asm.version != Version::Py314
          && primitive.lhs == Kind::Str
          && matches!(op, ToInt | ToI32 | ToFloat | ToComplex)
        {
          self.callable(|f| {
            f.load(a);
            f.attr("translate");
          });
          self.global("$digits", false);
          self.asm.op(Call, 1);
        } else {
          self.load(a);
        }
        if let Some(b) = b {
          self.load(b);
        }
        self.asm.op(Call, 1 + u32::from(b.is_some()));
      }
      Real | Imag | Numerator | Denominator => {
        self.load(a);
        self.attr(match op {
          Real => "real",
          Imag => "imag",
          Numerator => "numerator",
          _ => "denominator",
        });
      }
      Contains => {
        self.callable(|f| {
          f.load(a);
          f.attr("__contains__");
        });
        self.load(b.unwrap());
        self.asm.op(Call, 1);
      }
      Bin | Oct | Hex if primitive.lhs.integer() => {
        if primitive.lhs == Kind::Int {
          self.check_radix_length(a, op.bits_per_digit().unwrap());
        }
        let name = match op {
          Bin => "$bin",
          Oct => "$oct",
          _ => "$hex",
        };
        self.global(name, true);
        self.load(a);
        self.asm.op(Call, 1);
      }
      FloatFromHex => {
        self.callable(|f| {
          f.global("$float", false);
          f.attr("fromhex");
        });
        self.load(a);
        self.asm.op(Call, 1);
      }
      Hex if primitive.lhs == Kind::Bytes => self.format_hex(TextSource::Bytes, &[a]),
      IsUtf8 => {
        // Every valid sequence round-trips, including an actual U+FFFD.
        // Replacing malformed input always produces different bytes.
        self.callable(|f| {
          f.callable(|f| {
            f.load(a);
            f.attr("decode");
          });
          f.text("utf-8");
          f.text("replace");
          f.asm.op(Call, 2);
          f.attr("encode");
        });
        self.asm.op(Call, 0);
        self.load(a);
        self.asm.op(CompareOp, EQ);
      }
      Conjugate | Encode | Decode | Hex | BitLength | BitCount | IsInteger => {
        self.callable(|f| {
          f.load(a);
          f.attr(match op {
            Encode => "encode",
            Decode => "decode",
            Hex => "hex",
            BitLength => "bit_length",
            BitCount => "bit_count",
            IsInteger => "is_integer",
            _ => "conjugate",
          });
        });
        self.asm.op(Call, 0);
      }
      _ => {
        let b = b.unwrap();
        match op {
          Mul if matches!(primitive.result(), Some(Kind::Str | Kind::Bytes)) => {
            return self.repeat(primitive, a, b);
          }
          Mul if primitive.result() == Some(Kind::Int) => self.check_product(a, b),
          Pow => self.check_power(a, b),
          Shl => return self.shift_left(a, b),
          _ => {}
        }
        let (instruction, argument) = match op {
          Add => (BinaryOp, ADD),
          Sub => (BinaryOp, SUB),
          Mul => (BinaryOp, MUL),
          Div => (BinaryOp, TRUE_DIV),
          FloorDiv => (BinaryOp, FLOOR_DIV),
          Rem => (BinaryOp, REM),
          Pow => (BinaryOp, POW),
          Shr => (BinaryOp, SHR),
          BitAnd => (BinaryOp, AND),
          BitOr => (BinaryOp, OR),
          BitXor => (BinaryOp, XOR),
          Eq => (CompareOp, EQ),
          Ne => (CompareOp, NE),
          Gt => (CompareOp, GT),
          Ge => (CompareOp, GE),
          Lt => (CompareOp, LT),
          Le => (CompareOp, LE),
          _ => unreachable!(),
        };
        if matches!(op, Add | Sub | Mul | Div) && primitive.result() == Some(Kind::Complex) {
          self.complex_binary(primitive, a, b, argument);
        } else {
          self.pair(a, b);
          self.asm.op(instruction, argument);
        }
      }
    }
  }

  fn pair(&mut self, a: Reg, b: Reg) {
    self.load(a);
    self.load(b);
  }

  fn direct_call(&mut self, id: usize, args: &[Reg]) {
    self.global(&format!("$f{id}"), true);
    self.literal(Literal::None);
    self.arguments(args);
  }

  fn arguments(&mut self, args: &[Reg]) {
    for &r in args {
      self.load(r);
    }
    self.asm.op(Call, args.len() as u32 + 1);
  }

  fn pack(&mut self, fields: &[Reg], header: u32) {
    for &r in fields {
      self.load(r);
    }
    self.asm.op(BuildTuple, fields.len() as u32 + header);
  }

  pub(super) fn field(&mut self, r: Reg, index: u32) {
    if let Some(&tag) = self.result_tags.get(&r) {
      debug_assert!(index <= 1);
      self.asm.op(LoadFastCheck, if index == 0 { tag } else { r });
      return;
    }
    self.load(r);
    self.int(i64::from(index));
    self.asm.op(BinarySubscript, 0);
  }

  pub(super) fn wrap(&mut self) {
    // Keep the low 32 bits and map back into the signed interval.
    self.int(1 << 31);
    self.asm.op(BinaryOp, ADD);
    self.int(0xffff_ffff);
    self.asm.op(BinaryOp, AND);
    self.int(1 << 31);
    self.asm.op(BinaryOp, SUB);
  }

  fn binary(&mut self, op: Binary, a: Reg, b: Reg) {
    use Binary::*;
    if op == Add {
      self.add_i32(a, b);
      return;
    }
    if matches!(op, Div | Rem) {
      self.division(op, a, b);
      return;
    }
    self.pair(a, b);
    if matches!(op, Shl | Shr) {
      self.int(31);
      self.asm.op(BinaryOp, AND);
    }
    let (byte, arg) = match op {
      Sub | Mul | Shl | Shr | BitAnd | BitOr | BitXor => (BinaryOp, arithmetic_code(op)),
      Eq | Ne | Lt | Le | Gt | Ge => (CompareOp, comparison_code(op)),
      _ => unreachable!("operator already lowered"),
    };
    self.asm.op(byte, arg);
    if matches!(op, Sub | Mul | Shl) {
      self.wrap();
    }
  }

  fn division(&mut self, op: Binary, a: Reg, b: Reg) {
    let quotient = op == Binary::Div;
    if quotient {
      let valid = self.asm.label();
      self.load(a);
      self.int(i32::MIN.into());
      self.asm.op(CompareOp, EQ);
      self.asm.jump(PopJumpIfFalse, valid);
      self.load(b);
      self.int(-1);
      self.asm.op(CompareOp, EQ);
      self.asm.jump(PopJumpIfFalse, valid);
      self.raise("$OverflowError", "i32 division overflow");
      self.asm.mark(valid);
    }
    for r in [a, b] {
      self.global("$abs", true);
      self.load(r);
      self.asm.op(Call, 1);
    }
    self
      .asm
      .op(BinaryOp, if quotient { FLOOR_DIV } else { REM });
    // Absolute division followed by sign correction truncates toward zero.
    // The sign of the remainder always follows the dividend.
    self.load(a);
    if quotient {
      self.load(b);
      self.asm.op(BinaryOp, XOR);
    }
    self.int(0);
    self.asm.op(CompareOp, LT);
    let done = self.asm.label();
    self.asm.jump(PopJumpIfFalse, done);
    self.asm.op(UnaryNegative, 0);
    self.asm.mark(done);
  }
}
