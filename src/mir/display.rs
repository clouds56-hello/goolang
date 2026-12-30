//! The CLI and the browser use the same listing. Keep operands distinct
//! from literals, field indices and function addresses.

use super::*;
use crate::ir::PythonOp;
use std::fmt::{self, Display, Write};

impl Display for Type {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    match self {
      Type::Environment => f.write_str("env"),
      Type::Word => f.write_str("word"),
      Type::Goo(ty) => ty.fmt(f),
    }
  }
}

impl Display for Program {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    for index in 0..self.functions.len() {
      if index != 0 {
        writeln!(f)?;
      }
      writeln!(f, "{}", self.listing(index))?;
    }
    Ok(())
  }
}

impl Program {
  /// Render one linked function, including named call targets.
  pub fn listing(&self, index: usize) -> String {
    let func = &self.functions[index];
    let typed = |v: ValueId| format!("%{v}: {}", func.values[v as usize].ty);
    let params = |args: &[ValueId]| {
      args
        .iter()
        .copied()
        .map(typed)
        .collect::<Vec<_>>()
        .join(", ")
    };
    let entry = &func.blocks[0].params;
    let mut text = String::new();
    if let Some(target) = func.target {
      writeln!(text, "#[target({})]", target.name()).unwrap();
    }
    writeln!(
      text,
      "fn {}({}) -> {} {{",
      func.name,
      params(&entry[1..]),
      func.result
    )
    .unwrap();
    for (id, block) in func.blocks.iter().enumerate() {
      write!(text, "  bb{id}").unwrap();
      if let Some(value) = block.input {
        write!(text, "[{}]", typed(value)).unwrap();
      }
      let args = if id == 0 {
        &entry[..1]
      } else {
        &block.params[..]
      };
      if !args.is_empty() {
        write!(text, "({})", params(args)).unwrap();
      }
      text.push_str(":\n");
      for inst in &block.instructions {
        text.push_str("    ");
        if let Some(v) = inst.result {
          write!(text, "{} = ", typed(v)).unwrap();
        }
        writeln!(text, "{}", self.operation(&inst.operation)).unwrap();
      }
      writeln!(text, "    {}", self.terminator(&block.terminator)).unwrap();
    }
    text.push('}');
    text
  }

  fn terminator(&self, term: &Terminator) -> String {
    use Terminator::*;
    let unwind =
      |target: &Option<Edge>| target.as_ref().map_or("caller".into(), ToString::to_string);
    match term {
      Goto(edge) => format!("goto {edge}"),
      Branch { condition, yes, no } => format!("branch %{condition}, {yes}, {no}"),
      BranchResult {
        result,
        test,
        err,
        ok,
      } => {
        let via = test.map_or_else(String::new, |v| format!(" via %{v}"));
        format!("branch_result %{result}{via}, ok {ok}, err {err}")
      }
      Propagate { result, cleanup } => {
        let via = cleanup
          .as_ref()
          .map_or_else(String::new, |pad| format!(" via {pad}"));
        format!("propagate_err %{result}{via}")
      }
      Break { target, .. } => format!("break {target}"),
      Continue { target, .. } => format!("continue {target}"),
      Return {
        value,
        cleanup: Some(pad),
      } => format!("return %{value} via {pad}"),
      Return {
        value,
        cleanup: None,
      } => format!("return %{value}"),
      Trap {
        message,
        unwind: Some(pad),
      } => format!("trap {message:?} unwind {pad}"),
      Trap {
        message,
        unwind: None,
      } => format!("trap {message:?}"),
      Invoke {
        operation,
        normal,
        unwind,
      } => format!(
        "invoke {} to {normal} unwind {unwind}",
        self.operation(operation)
      ),
      EnterPython {
        manager,
        body,
        unwind: outer,
      } => format!("enter_python %{manager} to {body} unwind {}", unwind(outer)),
      Catch {
        filter,
        handler,
        unwind: outer,
      } => {
        let name = if *filter == Ty::PyObject {
          "catch_python".to_owned()
        } else {
          format!("catch {filter}")
        };
        format!("{name} {handler} unwind {}", unwind(outer))
      }
      ExitPython(routes) | Resume(routes) => {
        let action = if matches!(term, ExitPython(_)) {
          "exit_python"
        } else {
          "resume"
        };
        let routes = routes
          .iter()
          .map(|route| {
            let reason = match route.reason {
              Exit::Normal => "normal".into(),
              Exit::Return => "return".into(),
              Exit::Break(n) => format!("break[{n}]"),
              Exit::Continue(n) => format!("continue[{n}]"),
              Exit::Unwind => "unwind".into(),
            };
            format!("{reason} {}", unwind(&route.edge))
          })
          .collect::<Vec<_>>()
          .join(", ");
        format!("{action} {routes}")
      }
      Unreachable => "unreachable".into(),
    }
  }

  fn operation(&self, op: &Operation) -> String {
    let mnemonic = match op {
      Operation::Eval(Op::Call(id, args)) => {
        let name = self.functions[*id].name.trim_start_matches('@');
        return format!("call @{name}({})", operands(args));
      }
      Operation::Eval(Op::Closure(id, args)) => {
        let name = self.functions[*id].name.trim_start_matches('@');
        return format!("closure @{name}({})", operands(args));
      }
      Operation::Eval(Op::Invoke(f, args)) => {
        return format!("call_indirect %{f}({})", operands(args));
      }
      Operation::Eval(op) => mnemonic(op),
      Operation::ResultPayload { failed: false, .. } => "ok_payload".into(),
      Operation::ResultPayload { failed: true, .. } => "err_payload".into(),
      Operation::ForwardResult { failed: false, .. } => "forward_ok".into(),
      Operation::ForwardResult { failed: true, .. } => "forward_err".into(),
      Operation::Push(..) => "push".into(),
      Operation::PushByte(..) => "push_byte".into(),
      Operation::PushBuffer(_, _, source) => format!("push_buffer.{source:?}"),
      Operation::CheckIndex(..) => "check_index".into(),
      Operation::RequirePosition(_) => "require_position".into(),
      Operation::Write(_) => "write".into(),
      Operation::Inactive => "inactive".into(),
    };
    let mut text = mnemonic;
    let mut first = true;
    op.inputs(|v| {
      text.push_str(if first { " " } else { ", " });
      write!(text, "%{v}").unwrap();
      first = false;
    });
    text
  }
}

fn operands(values: &[ValueId]) -> String {
  values
    .iter()
    .map(|v| format!("%{v}"))
    .collect::<Vec<_>>()
    .join(", ")
}

impl Display for Edge {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    write!(f, "bb{}", self.target)?;
    if !self.args.is_empty() {
      write!(f, "({})", operands(&self.args))?;
    }
    Ok(())
  }
}

fn opcode(code: impl fmt::Debug) -> String {
  let mut name = String::new();
  for c in format!("{code:?}").chars() {
    if c.is_ascii_uppercase() && !name.is_empty() {
      name.push('_');
    }
    name.push(c.to_ascii_lowercase());
  }
  name
}

fn mnemonic(op: &Op) -> String {
  use Op::*;
  match op {
    Host(host, _) => format!("host.{}", host.name()),
    Native(call, _) => format!("native.{}::{}", call.library, call.symbol),
    Python(op) => format!("python.{}", python(op)),
    ExceptionIs(_, kind) => format!("exception_is[{}]", kind.name()),
    ExceptionName(_) => "exception_name".into(),
    ExceptionMessage(_) => "exception_message".into(),
    Unit => "const None".into(),
    Int(n) => format!("const {n}"),
    Bool(b) => format!("const {b}"),
    Str(s) => format!("const {s:?}"),
    TilePlan(name) => format!("tile.plan @{name}"),
    Scalar(goo_runtime::Scalar::Int(n)) => format!("const {n}"),
    Scalar(s) => format!("const {s:?}"),
    Apply(op, ..) => opcode(op.op),
    Unary(op, _) => opcode(*op),
    Binary(op, ..) => opcode(*op),
    Divmod(..) => "divmod".into(),
    ModularPower(..) => "modular_power".into(),
    ByteIndex(..) => "byte_index".into(),
    BytesFromList(_) => "bytes_from_list".into(),
    ArrayFromList(_) => "array_from_list".into(),
    FinishBytes(_) => "finish_bytes".into(),
    FinishText(_) => "finish_text".into(),
    Keyed(table, access, ..) => format!("{}.{}", opcode(table.form), opcode(access)),
    GenericKey(kind, ..) => format!("generic_key[{kind:?}]"),
    Entries(form, _) => format!("{}.entries", opcode(form)),
    Sorted { kind, .. } => format!("sorted.{}", opcode(kind)),
    Sequence(op, _) => format!("sequence.{}", opcode(op)),
    Text(op, _) => format!("text.{}", opcode(op.method)),
    Hex(kind, _) => format!("hex.{}", opcode(kind.output)),
    IntegerBytes(op, _) => format!("integer_bytes.{}", opcode(op)),
    Format(field, _) => format!("format[{field:?}]"),
    Classify(test, ..) => format!("classify.{}", test.name),
    Copy(_) => "copy".into(),
    Call(..) | Closure(..) | Invoke(..) => unreachable!(),
    Pack(_) => "pack".into(),
    MakeResult { failed: true, .. } => "err".into(),
    MakeResult { failed: false, .. } => "ok".into(),
    ResultTag(_) => "result_tag".into(),
    Field(_, index) => format!("field[{index}]"),
    TakePayload(_) => "take_payload".into(),
    TupleIndex(_, _, width) => format!("tuple_index[{width}]"),
    TupleConcat {
      left_width,
      right_width,
      ..
    } => format!("tuple_concat[{left_width}, {right_width}]"),
    TupleFields { start, width, .. } => format!("tuple_fields[{start}, {width}]"),
    TupleRepeat { width, count, .. } => format!("tuple_repeat[{width}, {count}]"),
    ListWithCapacity(_) => "list_with_capacity".into(),
    ListWithPrefix(..) => "list_with_prefix".into(),
    ArrayWithPrefix(..) => "array_with_prefix".into(),
    GrowList(..) => "grow_list".into(),
    Index(..) => "index".into(),
    Length(_) => "length".into(),
    Concat(..) => "concat".into(),
    ConcatView(..) => "concat_view".into(),
    ListConcat(..) => "list_concat".into(),
    ListRepeat(..) => "list_repeat".into(),
    StrEqual(..) => "str_equal".into(),
    StrLength(_) => "str_length".into(),
    JoinScalars { .. } => "join_scalars".into(),
    StrIndex(..) => "str_index".into(),
    StrOffset(..) => "str_offset".into(),
    PrevCursor(..) => "prev_cursor".into(),
    SeekCursor { .. } => "seek_cursor".into(),
    ReadScalar(..) => "read_scalar".into(),
    IntToStr(_) => "int_to_str".into(),
  }
}

fn python(op: &PythonOp) -> String {
  use PythonOp::*;
  match op {
    BoxValue {
      snapshot_dictionaries: true,
      ..
    } => "box_snapshot".into(),
    BoxValue { .. } => "box".into(),
    Dictionary { ty, .. } => format!("dictionary[{ty}]"),
    Imported(name) => format!("import {name:?}"),
    Attribute(_, name) => format!("get_attr {name:?}"),
    Index(..) => "index".into(),
    Contains(..) => "contains".into(),
    Identical(..) => "identical".into(),
    Slice(..) => "slice".into(),
    SetAttribute(_, name, _) => format!("set_attr {name:?}"),
    SetItem(..) => "set_item".into(),
    Iter(_) => "iter".into(),
    Unpack(_, n) => format!("unpack[{n}]"),
    UnpackRest(_, prefix, suffix) => format!("unpack_rest[{prefix}, {suffix}]"),
    IterEnd => "iter_end".into(),
    Next(..) => "next".into(),
    IsEnd(..) => "is_end".into(),
    Unary(op, _) => opcode(op),
    Binary(op, ..) => opcode(op),
    Call { keywords, .. } if keywords.is_empty() => "call".into(),
    Call { keywords, .. } => format!("call{keywords:?}"),
    CallKeywords { .. } => "call_keywords".into(),
    Positional => "new_list".into(),
    Keywords => "new_dict".into(),
    PushArgument { expand, .. } => if *expand { "extend" } else { "append" }.into(),
    MergeKeywords { label, .. } => format!("merge_keywords{label:?}"),
    CallExpanded { .. } => "call_expanded".into(),
    Convert(kind, _) => format!("convert.{}", opcode(kind)),
    Callback { adapter, .. } => format!("callback[{adapter}]"),
    RequireCallable(_) => "require_callable".into(),
    Matches { ty, .. } => format!("matches[{ty}]"),
    Subclass { child, parent } => format!("issubclass[{child}, {parent}]"),
    RequireOverload { name, .. } => format!("require_overload[{name}]"),
    Checked { ty, .. } => format!("check[{ty}]"),
    Repr(_) => "repr".into(),
  }
}
