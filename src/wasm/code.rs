use super::*;
use crate::{
  ir::{self, Reg},
  syntax::{Binary, Unary},
};
use goo_runtime::ExceptionKind;
use wasm_encoder::BlockType::Empty;

pub(super) fn function(func: &ir::Function, layout: &Layout, types: &mut Types) -> Function {
  // Each live call gets a stable frame of roots parallel to its locals.
  let frame = func.locals;
  let packed = func.params.len() > DIRECT_ARGS;
  let nlocals = func.locals - internal_arity(func.params.len()) as u32
    + 1
    + if layout.exceptions { 2 } else { 0 };
  let mut body = Function::new([(nlocals, ValType::I32)]);
  let w = &mut body.instructions();
  if packed {
    // Local 1 still holds the argument pointer. Overwrite it last.
    for i in (0..func.params.len()).rev() {
      w.local_get(1)
        .i32_load(MemArg {
          offset: 4 * i as u64,
          ..WORD
        })
        .local_set(1 + i as u32);
    }
  }
  w.i32_const(func.locals as i32)
    .call(layout.runtime["gc_enter"])
    .local_set(frame);
  for r in 0..=func.params.len() as u32 {
    w.local_get(frame).local_get(r).i32_store(slot(r));
  }
  let mut emitter = Codegen {
    layout,
    types,
    frame,
    loops: vec![],
    cleanups: vec![],
  };
  if layout.exceptions {
    exceptions::protect(w);
  }
  emitter.block(w, &func.body, 0);
  if layout.exceptions {
    // A throw from a callee bypasses the normal return instruction.
    w.unreachable();
    exceptions::caught(w);
    w.call(layout.runtime["gc_leave"]).throw(0);
  }
  // All well-typed paths return explicitly, including both arms of a
  // diverging conditional. The validator still needs a polymorphic tail.
  w.unreachable().end();
  body
}

fn slot(reg: Reg) -> MemArg {
  MemArg {
    offset: u64::from(reg) * 4,
    ..WORD
  }
}

struct Codegen<'a, 'code> {
  layout: &'a Layout,
  types: &'a mut Types,
  frame: Reg,
  loops: Vec<(u32, usize)>,
  cleanups: Vec<Option<&'code [Inst]>>,
}

impl<'code> Codegen<'_, 'code> {
  fn leave(&mut self, w: &mut InstructionSink<'_>, depth: u32, keep: usize) {
    for i in (keep..self.cleanups.len()).rev() {
      if let Some(cleanup) = self.cleanups[i] {
        // The emitted cleanup is still physically inside the try tables
        // being left. A failure in the hook must skip those handlers.
        w.i32_const((self.cleanups.len() - i) as i32)
          .local_set(self.frame + 1);
        self.block(w, cleanup, depth);
        w.i32_const(0).local_set(self.frame + 1);
      }
    }
  }

  fn protected(
    &mut self,
    w: &mut InstructionSink<'_>,
    body: &'code [Inst],
    cleanup: Option<&'code [Inst]>,
    depth: u32,
    error: Reg,
  ) {
    exceptions::protect(w);
    self.cleanups.push(cleanup);
    self.block(w, body, depth + 2);
    self.cleanups.pop();
    if cleanup.is_some() {
      // Zero is the success sentinel. Both paths share one cleanup.
      w.i32_const(0).br(1);
    } else {
      w.br(2);
    }
    exceptions::caught(w);
    let skip = self.frame + 1;
    w.local_set(error)
      .local_get(skip)
      .if_(Empty)
      .local_get(skip)
      .i32_const(1)
      .i32_sub()
      .local_set(skip)
      .local_get(error)
      .throw(0)
      .end();
  }

  fn block(&mut self, w: &mut InstructionSink<'_>, code: &'code [Inst], depth: u32) {
    for inst in code {
      match inst {
        Inst::With(..) => {
          unreachable!("Python imports require a Python host")
        }
        Inst::Catch {
          body,
          error,
          filter,
          handler,
        } => {
          w.block(Empty);
          self.protected(w, body, None, depth + 1, *error);
          let kinds = filter.exception_kinds();
          if !kinds.contains(&ExceptionKind::Exception) {
            exceptions::matches(w, *error, &kinds);
            w.i32_eqz().if_(Empty).local_get(*error).throw(0).end();
          }
          self.block(w, handler, depth + 1);
          w.end();
        }
        Inst::Finally(body, cleanup) => {
          let error = self.frame + 2;
          self.protected(w, body, Some(cleanup), depth, error);
          w.local_get(error);
          self.block(w, cleanup, depth);
          w.local_tee(error)
            .if_(Empty)
            .local_get(error)
            .throw(0)
            .end();
        }
        Inst::Set(dest, op) => {
          w.local_get(self.frame);
          self.expression(w, *dest, op);
          w.local_tee(*dest).i32_store(slot(*dest));
        }
        Inst::If(test, yes, no) => {
          w.local_get(*test).if_(Empty);
          self.block(w, yes, depth + 1);
          if !no.is_empty() {
            w.else_();
            self.block(w, no, depth + 1);
          }
          w.end();
        }
        Inst::Loop(body) => {
          // break targets the outer block, continue the inner loop.
          w.block(Empty).loop_(Empty);
          self.loops.push((depth + 2, self.cleanups.len()));
          self.block(w, body, depth + 2);
          self.loops.pop();
          w.br(0).end().end();
        }
        Inst::Break | Inst::Continue | Inst::BreakTo(_) | Inst::ContinueTo(_) => {
          let skip = match inst {
            Inst::BreakTo(n) | Inst::ContinueTo(n) => *n,
            _ => 0,
          };
          let (header, keep) = self.loops[self.loops.len() - 1 - skip];
          self.leave(w, depth, keep);
          // Wasm counts conditional blocks as well as loops.
          let done = matches!(inst, Inst::Break | Inst::BreakTo(_));
          w.br(depth - header + u32::from(done));
        }
        Inst::Return(r) => {
          self.leave(w, depth, 0);
          w.call(self.layout.runtime["gc_leave"]);
          w.local_get(*r).return_();
        }
        Inst::Push(list, item) => {
          w.local_get(*list)
            .local_get(*item)
            .call(self.layout.helpers[&Helper::Push]);
        }
        Inst::PushByte(array, item) => {
          w.local_get(*array)
            .local_get(*item)
            .call(self.layout.helpers[&Helper::PushByte]);
        }
        Inst::PushBuffer(array, part, source) => {
          w.local_get(*array)
            .local_get(*part)
            .call(self.layout.helpers[&Helper::push_buffer(*source)]);
        }
        Inst::Write(s) => {
          w.local_get(*s).call(self.layout.helpers[&Helper::Write]);
        }
        Inst::CheckIndex(index, len) => {
          w.local_get(*index).local_get(*len).i32_ge_u();
          self.fail_if(w, ExceptionKind::IndexError);
        }
        Inst::RequirePosition(index) => {
          w.local_get(*index).i32_const(0).i32_lt_s();
          self.fail_if(w, ExceptionKind::ValueError);
        }
        Inst::Trap(_) => {
          exceptions::fail(w, self.layout.exceptions, ExceptionKind::AssertionError);
        }
      }
    }
  }

  fn fail_if(&self, w: &mut InstructionSink<'_>, kind: ExceptionKind) {
    w.if_(Empty);
    exceptions::fail(w, self.layout.exceptions, kind);
    w.end();
  }

  fn pack(&self, w: &mut InstructionSink<'_>, dest: Reg, tag: Option<i32>, fields: &[Reg]) {
    let offset = u64::from(tag.is_some());
    let words = fields.len() as i32 + offset as i32;
    w.i32_const(4 * words.max(1))
      .call(self.layout.runtime["gc_object"])
      .local_set(dest);
    if let Some(tag) = tag {
      w.local_get(dest).i32_const(tag).i32_store(WORD);
    }
    for (i, field) in fields.iter().enumerate() {
      w.local_get(dest).local_get(*field).i32_store(MemArg {
        offset: (offset + i as u64) * 4,
        ..WORD
      });
    }
    w.local_get(dest);
  }

  fn arguments(&self, w: &mut InstructionSink<'_>, dest: Reg, args: &[Reg]) {
    if args.len() > DIRECT_ARGS {
      self.pack(w, dest, None, args);
    } else {
      for &arg in args {
        w.local_get(arg);
      }
    }
  }

  fn expression(&mut self, w: &mut InstructionSink<'_>, dest: Reg, op: &Op) {
    let helpers = &self.layout.helpers;
    match op {
      Op::Native(..) => unreachable!("native binding in WebAssembly"),
      Op::Host(kind, args) => {
        self.arguments(w, dest, args);
        w.call(helpers[&Helper::Host(*kind)]);
      }
      Op::TilePlan(_) => unreachable!("tile kernels require a CPython host"),
      Op::Python(_) => unreachable!("Python imports were rejected before Wasm emission"),
      Op::ExceptionIs(error, kind) => exceptions::matches(w, *error, &[*kind]),
      Op::ExceptionName(error) | Op::ExceptionMessage(error) => {
        exceptions::describe(w, self.layout, *error, op)
      }
      Op::Unit => {
        w.i32_const(0);
      }
      Op::Int(n) => {
        w.i32_const(*n);
      }
      Op::Bool(b) => {
        w.i32_const(i32::from(*b));
      }
      Op::Str(s) => {
        w.i32_const(self.layout.literals[&Constant::Str(s.clone())]);
      }
      Op::Scalar(value) => {
        w.i32_const(self.layout.literals[value]);
      }
      Op::Sorted {
        items,
        keys,
        kind,
        reverse,
      } => {
        w.i32_const(kind.sort_code() as i32)
          .local_get(*items)
          .local_get(keys.unwrap_or(*items))
          .local_get(*reverse)
          .call(helpers[&Helper::Eval]);
      }
      Op::Format(format, value) => {
        let [op, fill, width, precision] = format.encode();
        w.i32_const(op as i32)
          .local_get(*value)
          .i32_const(fill as i32)
          .i32_const(width as i32)
          .i32_const(precision as i32)
          .call(helpers[&Helper::Eval4]);
      }
      Op::Classify(test, source, data) => {
        w.i32_const(test.encode(*source) as i32)
          .local_get(*data)
          .i32_const(0)
          .i32_const(0)
          .call(helpers[&Helper::Eval]);
      }
      Op::ModularPower(operation, [base, exponent, modulus]) => {
        w.i32_const(operation.encode() as i32)
          .local_get(*base)
          .local_get(*exponent)
          .local_get(*modulus)
          .call(helpers[&Helper::Eval]);
      }
      Op::Divmod(operation, a, b) => {
        w.i32_const(operation.encode() as i32)
          .local_get(*a)
          .local_get(*b)
          .i32_const(0)
          .call(helpers[&Helper::Eval]);
      }
      Op::Apply(_, a, b) | Op::Keyed(_, _, a, b) | Op::GenericKey(_, _, a, b) => {
        match op {
          Op::Apply(primitive, ..) => w.i32_const(primitive.encode() as i32),
          Op::Keyed(table, access, ..) => w.i32_const(table.encode(*access) as i32),
          Op::GenericKey(operation, kind, ..) => {
            let (base, stride) = operation.encoding();
            w.local_get(*kind)
              .i32_const(stride as i32)
              .i32_mul()
              .i32_const(base as i32)
              .i32_add()
          }
          _ => unreachable!(),
        };
        w.local_get(*a);
        if let Some(b) = b {
          w.local_get(*b);
        } else {
          w.i32_const(0);
        }
        w.i32_const(0).call(helpers[&Helper::Eval]);
      }
      Op::Sequence(_, operands)
      | Op::Text(_, operands)
      | Op::Hex(_, operands)
      | Op::IntegerBytes(_, operands) => {
        let operation = match op {
          Op::Sequence(seq, _) => seq.encode(),
          Op::Text(text, _) => text.encode(),
          Op::Hex(hex, _) => hex.encode(),
          Op::IntegerBytes(op, _) => op.encode(),
          _ => unreachable!(),
        };
        let helper = Helper::evaluator(operands.len());
        w.i32_const(operation as i32);
        for &r in operands {
          w.local_get(r);
        }
        for _ in (1 + operands.len())..helper.arity() {
          w.i32_const(0);
        }
        w.call(helpers[&helper]);
      }
      Op::BytesFromList(list) | Op::ArrayFromList(list) => {
        w.local_get(*list).call(helpers[&Helper::Bytes]);
      }
      Op::ByteIndex(data, i) => {
        w.local_get(*i).local_get(*data).i32_load(WORD).i32_ge_u();
        self.fail_if(w, ExceptionKind::IndexError);
        w.local_get(*data)
          .local_get(*i)
          .i32_add()
          .i32_load8_u(MemArg { offset: 4, ..BYTE });
      }
      // A freshly built array already has the byte string layout.
      // Freezing an existing array still copies it for host isolation.
      Op::Copy(r) | Op::FinishBytes(r) | Op::FinishText(r) | Op::Entries(_, r) => {
        w.local_get(*r);
      }
      Op::Unary(Unary::Neg, r) => {
        w.i32_const(0).local_get(*r).i32_sub();
      }
      Op::Unary(Unary::Not, r) => {
        w.local_get(*r).i32_eqz();
      }
      Op::Unary(Unary::BitNot, r) => {
        w.local_get(*r).i32_const(-1).i32_xor();
      }
      Op::Binary(op, a, b) => {
        if self.layout.exceptions && matches!(op, Binary::Div | Binary::Rem) {
          w.local_get(*b).i32_eqz();
          self.fail_if(w, ExceptionKind::ZeroDivisionError);
          if *op == Binary::Div {
            w.local_get(*a)
              .i32_const(i32::MIN)
              .i32_eq()
              .local_get(*b)
              .i32_const(-1)
              .i32_eq()
              .i32_and();
            self.fail_if(w, ExceptionKind::OverflowError);
          }
        }
        w.local_get(*a).local_get(*b);
        match op {
          Binary::Add => w.i32_add(),
          Binary::Sub => w.i32_sub(),
          Binary::Mul => w.i32_mul(),
          Binary::Div => w.i32_div_s(),
          Binary::Rem => w.i32_rem_s(),
          Binary::BitAnd => w.i32_and(),
          Binary::BitOr => w.i32_or(),
          Binary::BitXor => w.i32_xor(),
          Binary::Shl => w.i32_shl(),
          Binary::Shr => w.i32_shr_s(),
          Binary::Eq => w.i32_eq(),
          Binary::Ne => w.i32_ne(),
          Binary::Lt => w.i32_lt_s(),
          Binary::Gt => w.i32_gt_s(),
          Binary::Le => w.i32_le_s(),
          Binary::Ge => w.i32_ge_s(),
          Binary::In | Binary::Pow | Binary::And | Binary::Or => {
            unreachable!("desugared in the checker")
          }
        };
      }
      Op::Call(id, args) => {
        w.i32_const(0);
        self.arguments(w, dest, args);
        w.call(self.layout.user(*id));
      }
      Op::Closure(id, fields) => self.pack(
        w,
        dest,
        Some((self.layout.table_base + *id as u32) as i32),
        fields,
      ),
      Op::Invoke(closure, args) => {
        w.local_get(*closure);
        self.arguments(w, dest, args);
        w.local_get(*closure)
          .i32_load(WORD)
          .call_indirect(0, self.types.id(internal_arity(args.len()), true));
      }
      Op::Pack(fields) => self.pack(w, dest, None, fields),
      Op::MakeResult { failed, payload } => {
        self.pack(w, dest, Some(i32::from(*failed)), &[*payload])
      }
      Op::TupleFields {
        source,
        start,
        width,
      } => {
        let bytes = *width as i32 * 4;
        w.i32_const(bytes)
          .call(self.layout.runtime["gc_object"])
          .local_set(dest);
        w.local_get(dest)
          .local_get(*source)
          .i32_const(*start as i32 * 4)
          .i32_add()
          .i32_const(bytes)
          .memory_copy(0, 0)
          .local_get(dest);
      }
      Op::TupleRepeat {
        source,
        width,
        count,
      } => {
        // Allocate one traced block, copy the original tuple once,
        // then double the initialized prefix up to the final width.
        let mut filled = 4 * *width as i32;
        let total = filled * *count as i32;
        w.i32_const(total)
          .call(self.layout.runtime["gc_object"])
          .local_set(dest);
        w.local_get(dest)
          .local_get(*source)
          .i32_const(filled)
          .memory_copy(0, 0);
        while filled < total {
          let n = filled.min(total - filled);
          w.local_get(dest)
            .i32_const(filled)
            .i32_add()
            .local_get(dest)
            .i32_const(n)
            .memory_copy(0, 0);
          filled += n;
        }
        w.local_get(dest);
      }
      Op::TupleConcat {
        left,
        right,
        left_width,
        right_width,
      } => {
        // Tuples are traced blocks of four-byte slots with no header.
        // Both sources stay rooted across the single allocation.
        let first = 4 * *left_width as i32;
        let second = 4 * *right_width as i32;
        w.i32_const(first + second)
          .call(self.layout.runtime["gc_object"])
          .local_set(dest);
        w.local_get(dest)
          .local_get(*left)
          .i32_const(first)
          .memory_copy(0, 0);
        w.local_get(dest)
          .i32_const(first)
          .i32_add()
          .local_get(*right)
          .i32_const(second)
          .memory_copy(0, 0);
        w.local_get(dest);
      }
      Op::ResultTag(r) => {
        w.local_get(*r).i32_load(WORD);
      }
      Op::Field(r, field) => {
        w.local_get(*r).i32_load(MemArg {
          offset: *field as u64 * 4,
          ..WORD
        });
      }
      Op::TakePayload(r) => {
        w.local_get(*r).i32_load(MemArg { offset: 4, ..WORD });
        w.local_get(self.frame).i32_const(0).i32_store(slot(*r));
      }
      Op::TupleIndex(tuple, index, width) => {
        // Unlike a list, a packed tuple has no leading length word.
        // The unsigned comparison also rejects negative indexes.
        w.local_get(*index).i32_const(*width as i32).i32_ge_u();
        self.fail_if(w, ExceptionKind::IndexError);
        w.local_get(*tuple)
          .local_get(*index)
          .i32_const(2)
          .i32_shl()
          .i32_add()
          .i32_load(WORD);
      }
      Op::Length(r) => {
        w.local_get(*r).i32_load(WORD);
      }
      Op::ListWithCapacity(r) => {
        w.local_get(*r).call(helpers[&Helper::List]);
      }
      Op::JoinScalars {
        separator,
        text,
        size,
      } => {
        w.local_get(*separator)
          .local_get(*text)
          .local_get(*size)
          .call(helpers[&Helper::JoinScalars]);
      }
      Op::StrLength(r) => {
        w.local_get(*r).call(helpers[&Helper::StrLength]);
      }
      Op::IntToStr(r) => {
        w.local_get(*r).call(helpers[&Helper::ToStr]);
      }
      Op::SeekCursor {
        source,
        offset,
        from,
        to,
      } => {
        w.local_get(*source)
          .local_get(*to)
          .local_get(*from)
          .i32_sub()
          .local_get(*offset)
          .call(helpers[&Helper::SeekCursor]);
      }
      Op::ReadScalar(s, cursor) => {
        w.local_get(*s)
          .i32_const(4)
          .i32_add()
          .local_get(*cursor)
          .i32_add()
          .call(helpers[&Helper::Scalar]);
      }
      Op::GrowList(a, b)
      | Op::ListWithPrefix(a, b)
      | Op::ArrayWithPrefix(a, b)
      | Op::Index(a, b)
      | Op::StrIndex(a, b)
      | Op::StrOffset(a, b)
      | Op::PrevCursor(a, b)
      | Op::StrEqual(a, b)
      | Op::ListConcat(a, b)
      | Op::ListRepeat(a, b)
      | Op::Concat(a, b)
      | Op::ConcatView(a, b) => {
        let helper = match op {
          Op::GrowList(..) => Helper::GrowList,
          Op::ListWithPrefix(..) => Helper::ListWithPrefix,
          Op::ArrayWithPrefix(..) => Helper::ArrayWithPrefix,
          Op::ConcatView(..) => Helper::ConcatView,
          Op::ListConcat(..) => Helper::ListConcat,
          Op::ListRepeat(..) => Helper::ListRepeat,
          Op::Index(..) => Helper::Index,
          Op::StrIndex(..) => Helper::StrIndex,
          Op::StrOffset(..) => Helper::StrOffset,
          Op::PrevCursor(..) => Helper::PrevCursor,
          Op::StrEqual(..) => Helper::Equal,
          _ => Helper::Concat,
        };
        w.local_get(*a).local_get(*b).call(helpers[&helper]);
      }
    }
  }
}
