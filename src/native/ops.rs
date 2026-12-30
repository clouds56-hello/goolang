//! Map already-evaluated registers to C expressions. Operands never
//! contain calls with side effects, so C argument order cannot change Goo.

use super::*;
use crate::syntax::{Binary, Unary};
use goo_runtime::Scalar;

pub(super) fn escape(bytes: &[u8]) -> String {
  let mut out = String::from("\"");
  for b in bytes {
    write!(out, "\\x{b:02x}").unwrap();
  }
  out.push('"');
  out
}

pub(super) fn constant(value: &Scalar) -> String {
  match value {
    Scalar::Bool(v) => v.to_string(),
    Scalar::I32(n) => format!("{}u", *n as u32),
    Scalar::None => "0".into(),
    _ => {
      let bytes = value.native_storage().unwrap();
      format!("literal({}, {}u)", escape(&bytes), bytes.len())
    }
  }
}

fn binary(op: Binary, a: Reg, b: Reg) -> String {
  use Binary::*;
  let operator = match op {
    Add => "+",
    Sub => "-",
    Mul => "*",
    BitAnd => "&",
    BitOr => "|",
    BitXor => "^",
    Eq => "==",
    Ne => "!=",
    Div => return format!("quotient(r[{a}], r[{b}])"),
    Rem => return format!("integer_remainder(r[{a}], r[{b}])"),
    Shl => return format!("r[{a}] << (r[{b}] & 31)"),
    Shr => return format!("(W)((int32_t)r[{a}] >> (r[{b}] & 31))"),
    Lt | Le | Gt | Ge => {
      let signed = match op {
        Lt => "<",
        Le => "<=",
        Gt => ">",
        _ => ">=",
      };
      return format!("(int32_t)r[{a}] {signed} (int32_t)r[{b}]");
    }
    And | Or | In | Pow => unreachable!("desugared before emission"),
  };
  format!("r[{a}] {operator} r[{b}]")
}

fn evaluate(code: u32, regs: &[Reg]) -> String {
  let mut args = format!("eval({code}u");
  for reg in regs {
    write!(args, ", r[{reg}]").unwrap();
  }
  // The fourth operand defaults to an unbounded search end or
  // replacement count, just like the short Wasm evaluator entry.
  for i in regs.len()..4 {
    args.push_str(if i == 3 { ", INT32_MAX" } else { ", 0" });
  }
  args.push(')');
  args
}

fn values(id: Option<usize>, regs: &[Reg]) -> String {
  if regs.is_empty() && id.is_none() {
    return "NULL".into();
  }
  let mut out = String::from("(const W[]){");
  if let Some(id) = id {
    write!(out, "{id},").unwrap();
  }
  for reg in regs {
    write!(out, "r[{reg}],").unwrap();
  }
  out.push('}');
  out
}

pub(super) fn expression(op: &Op, hosted: bool) -> String {
  match op {
    Op::ExceptionIs(error, kind) => exceptions::matches(*error, *kind, hosted),
    Op::ExceptionName(error) if hosted => format!(
      "from_py_text(PyObject_GetAttrString((PyObject *)Py_TYPE(py_get(r[{error}])), \"__name__\"))"
    ),
    Op::ExceptionMessage(error) if hosted => {
      format!("from_py_text(PyObject_Str(py_get(r[{error}])))")
    }
    Op::ExceptionName(error) => format!("exception_text(exception_name(r[{error}]))"),
    Op::ExceptionMessage(error) => format!("exception_text(exception_message(r[{error}]))"),
    Op::Native(call, args) => super::bindings::expression(call, args),
    Op::Host(kind, args) => {
      let args = args.iter().map(|r| format!("r[{r}]")).collect::<Vec<_>>();
      format!("host_{}({})", kind.name(), args.join(", "))
    }
    Op::Python(_) => unreachable!("a Python operation needs the CPython host"),
    Op::Unit => "0".into(),
    Op::Bool(v) => v.to_string(),
    Op::Int(v) => format!("{}u", *v as u32),
    Op::Str(s) => constant(&Scalar::Str(s.clone())),
    Op::TilePlan(key) => format!(
      "py_imported({})",
      escape(crate::tilelang::plan_binding(key).as_bytes())
    ),
    Op::Scalar(v) => constant(v),
    Op::Copy(r) | Op::Entries(_, r) | Op::FinishBytes(r) | Op::FinishText(r) => format!("r[{r}]"),
    Op::Unary(Unary::Neg, a) => format!("0u - r[{a}]"),
    Op::Unary(Unary::BitNot, a) => format!("~r[{a}]"),
    Op::Unary(Unary::Not, a) => format!("!r[{a}]"),
    Op::Binary(op, a, b) => binary(*op, *a, *b),
    Op::Call(id, args) => format!("f{id}(0, {})", values(None, args)),
    Op::Closure(id, captures) => format!(
      "pack({}, {})",
      values(Some(*id), captures),
      captures.len() + 1
    ),
    Op::Invoke(f, args) => format!("invoke(r[{f}], {}, {})", args.len(), values(None, args)),
    Op::Pack(fields) => format!("pack({}, {})", values(None, fields), fields.len()),
    Op::MakeResult { failed, payload } => {
      format!(
        "pack({}, 2)",
        values(Some(usize::from(*failed)), &[*payload])
      )
    }
    Op::Field(a, field) => format!("data(r[{a}])[{field}]"),
    Op::ResultTag(a) => format!("data(r[{a}])[0]"),
    Op::TakePayload(a) => format!("data(r[{a}])[1]"),
    Op::TupleIndex(a, i, width) => format!("tuple_index(r[{a}], r[{i}], {width})"),
    Op::TupleFields {
      source,
      start,
      width,
    } => format!("pack(data(r[{source}]) + {start}, {width})"),
    Op::TupleConcat {
      left,
      right,
      left_width,
      right_width,
    } => format!("tuple_concat(r[{left}], r[{right}], {left_width}, {right_width})"),
    Op::TupleRepeat {
      source,
      width,
      count,
    } => format!("repeat(r[{source}], {width}, {count}, false)"),
    Op::ListRepeat(xs, n) => format!("repeat(r[{xs}], data(r[{xs}])[0], r[{n}], true)"),
    Op::ListWithCapacity(n) => format!("new_list(r[{n}])"),
    Op::ListWithPrefix(xs, n) => format!("prefix(r[{xs}], r[{n}], true)"),
    Op::ArrayWithPrefix(xs, n) => format!("prefix(r[{xs}], r[{n}], false)"),
    Op::ListConcat(a, b) => format!("list_concat(r[{a}], r[{b}])"),
    Op::GrowList(xs, item) => format!("grow(r[{xs}], r[{item}])"),
    Op::Index(a, i) => format!("list_item(r[{a}], r[{i}])"),
    Op::ByteIndex(a, i) => format!("byte_at(r[{a}], r[{i}])"),
    Op::Length(a) => format!("data(r[{a}])[0]"),
    Op::BytesFromList(a) | Op::ArrayFromList(a) => format!("from_octets(r[{a}])"),
    Op::Concat(a, b) => format!("concat(r[{a}], r[{b}], false)"),
    Op::ConcatView(a, b) => format!("concat(r[{a}], r[{b}], true)"),
    Op::JoinScalars {
      separator,
      text,
      size,
    } => format!("join_scalars(r[{separator}], r[{text}], r[{size}])"),
    Op::StrEqual(a, b) => format!("text_equal(r[{a}], r[{b}])"),
    Op::StrLength(a) => format!("text_length(r[{a}])"),
    Op::StrIndex(a, i) => format!("scalar(r[{a}], seek(r[{a}], 0, 0, r[{i}]))"),
    Op::StrOffset(a, i) => format!("seek(r[{a}], 0, 0, r[{i}])"),
    Op::PrevCursor(a, i) => format!("previous(data(r[{a}]), r[{i}])"),
    Op::SeekCursor {
      source,
      offset,
      from,
      to,
    } => format!("seek(r[{source}], r[{offset}], r[{from}], r[{to}])"),
    Op::ReadScalar(a, i) => format!("scalar(r[{a}], r[{i}])"),
    Op::IntToStr(a) => format!("decimal(r[{a}])"),
    Op::Sorted {
      items,
      keys,
      kind,
      reverse,
    } => evaluate(
      kind.sort_code(),
      &[*items, keys.unwrap_or(*items), *reverse],
    ),
    Op::Apply(p, a, b) => match b {
      Some(b) => evaluate(p.encode(), &[*a, *b]),
      None => evaluate(p.encode(), &[*a]),
    },
    Op::Keyed(table, access, a, b) => match b {
      Some(b) => evaluate(table.encode(*access), &[*a, *b]),
      None => evaluate(table.encode(*access), &[*a]),
    },
    Op::GenericKey(operation, kind, a, b) => {
      let (base, stride) = operation.encoding();
      let second = b.map_or_else(|| "0".to_owned(), |r| format!("r[{r}]"));
      format!("eval({base}u + r[{kind}] * {stride}u, r[{a}], {second}, 0, INT32_MAX)")
    }
    Op::Divmod(p, a, b) => evaluate(p.encode(), &[*a, *b]),
    Op::ModularPower(p, args) => evaluate(p.encode(), args),
    Op::Sequence(p, args) => evaluate(p.encode(), args),
    Op::Text(p, args) => evaluate(p.encode(), args),
    Op::Hex(p, args) => evaluate(p.encode(), args),
    Op::IntegerBytes(p, args) => evaluate(p.encode(), args),
    Op::Classify(test, source, a) => evaluate(test.encode(*source), &[*a]),
    Op::Format(fmt, r) => {
      let [op, fill, width, precision] = fmt.encode();
      format!("eval({op}u, r[{r}], {fill}u, {width}u, {precision}u)")
    }
  }
}
