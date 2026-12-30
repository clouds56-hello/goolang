//! Reuse local slots for temporaries with disjoint live intervals. Slot zero
//! and arguments keep their ABI positions. Never reuse a slot in the same
//! instruction, since packing a record writes its pointer before its fields.

use crate::ir::{Function, Inst, Op, PythonOp, Reg};
use std::{cmp::Reverse, collections::BinaryHeap};

// Keep operand order identical across SSA construction, verification
// and local allocation. Walk shared inputs without cloning variable-size
// operations or Python argument lists.
macro_rules! input_visitor {
  ($name:ident, $iter:ident $(, $access:tt)?) => {
    fn $name(op: &$($access)? Op, visit: &mut dyn FnMut(&$($access)? Reg)) {
      match op {
        Op::Python(op) => match &$($access)? **op {
          PythonOp::BoxValue { value, .. } => visit(&$($access)? value.reg),
          PythonOp::Dictionary { entries, .. } => visit(entries),
          PythonOp::Imported(_) | PythonOp::Subclass { .. } | PythonOp::IterEnd | PythonOp::Positional | PythonOp::Keywords => {}
          PythonOp::CallKeywords { function, mapping } => {
            visit(function);
            visit(&$($access)? mapping.reg);
          }
          PythonOp::PushArgument { list, value, .. } => {
            visit(list);
            visit(&$($access)? value.reg);
          }
          PythonOp::MergeKeywords {
            function,
            dict,
            value,
            ..
          } => {
            visit(function);
            visit(dict);
            visit(&$($access)? value.reg);
          }
          PythonOp::CallExpanded {
            function,
            list,
            dict,
          } => {
            visit(function);
            visit(list);
            visit(dict);
          }
          PythonOp::Attribute(r, _)
          | PythonOp::Iter(r)
          | PythonOp::Unpack(r, _)
          | PythonOp::UnpackRest(r, ..)
          | PythonOp::Unary(_, r)
          | PythonOp::Convert(_, r)
          | PythonOp::RequireCallable(r)
          | PythonOp::Matches { value: r, .. }
          | PythonOp::RequireOverload { choice: r, .. }
          | PythonOp::Checked { value: r, .. }
          | PythonOp::Repr(r) => visit(r),
          PythonOp::Callback {
            closure, defaults, ..
          } => {
            visit(closure);
            for arg in defaults {
              visit(&$($access)? arg.reg);
            }
          }
          PythonOp::Next(r, end) | PythonOp::IsEnd(r, end) => {
            visit(r);
            visit(end);
          }
          PythonOp::Binary(_, left, right) | PythonOp::Slice(left, right) => {
            visit(&$($access)? left.reg);
            visit(&$($access)? right.reg);
          }
          PythonOp::Index(base, value)
          | PythonOp::Contains(base, value)
          | PythonOp::Identical(base, value)
          | PythonOp::SetAttribute(base, _, value) => {
            visit(base);
            visit(&$($access)? value.reg);
          }
          PythonOp::SetItem(base, key, value) => {
            visit(base);
            visit(&$($access)? key.reg);
            visit(&$($access)? value.reg);
          }
          PythonOp::Call { function, args, .. } => {
            visit(function);
            for arg in args {
              visit(&$($access)? arg.reg);
            }
          }
        },
        Op::Unit | Op::Int(_) | Op::Bool(_) | Op::Str(_) | Op::TilePlan(_) | Op::Scalar(_) => (),
        Op::Sorted {
          items,
          keys,
          reverse,
          ..
        } => {
          visit(items);
          if let Some(keys) = keys {
            visit(keys);
          }
          visit(reverse);
        }
        Op::ModularPower(_, args) => args.$iter().for_each(visit),
        Op::GenericKey(_, kind, a, b) => {
          visit(kind);
          visit(a);
          if let Some(b) = b {
            visit(b);
          }
        }
        Op::Apply(_, a, b) | Op::Keyed(_, _, a, b) => {
          visit(a);
          if let Some(b) = b {
            visit(b);
          }
        }
        Op::Copy(a)
        | Op::MakeResult { payload: a, .. }
        | Op::ResultTag(a)
        | Op::Unary(_, a)
        | Op::Field(a, _)
        | Op::TakePayload(a)
        | Op::TupleFields { source: a, .. }
        | Op::TupleRepeat { source: a, .. }
        | Op::Format(_, a)
        | Op::Classify(_, _, a)
        | Op::Entries(_, a)
        | Op::BytesFromList(a)
        | Op::ArrayFromList(a)
        | Op::FinishBytes(a)
        | Op::FinishText(a)
        | Op::Length(a)
        | Op::ListWithCapacity(a)
        | Op::StrLength(a)
        | Op::ExceptionIs(a, _)
        | Op::ExceptionName(a)
        | Op::ExceptionMessage(a)
        | Op::IntToStr(a) => visit(a),
        Op::Binary(_, a, b)
        | Op::Divmod(_, a, b)
        | Op::GrowList(a, b)
        | Op::ListWithPrefix(a, b)
        | Op::ArrayWithPrefix(a, b)
        | Op::Index(a, b)
        | Op::TupleIndex(a, b, _)
        | Op::TupleConcat {
          left: a, right: b, ..
        }
        | Op::ByteIndex(a, b)
        | Op::Concat(a, b)
        | Op::ConcatView(a, b)
        | Op::ListConcat(a, b)
        | Op::ListRepeat(a, b)
        | Op::StrEqual(a, b)
        | Op::StrIndex(a, b)
        | Op::StrOffset(a, b)
        | Op::PrevCursor(a, b)
        | Op::ReadScalar(a, b) => {
          visit(a);
          visit(b);
        }
        Op::JoinScalars {
          separator,
          text,
          size,
        } => {
          visit(separator);
          visit(text);
          visit(size);
        }
        Op::SeekCursor {
          source,
          offset,
          from,
          to,
        } => {
          visit(source);
          visit(offset);
          visit(from);
          visit(to);
        }
        Op::Invoke(f, args) => {
          visit(f);
          args.$iter().for_each(visit);
        }
        Op::Host(_, args)
        | Op::Native(_, args)
        | Op::Call(_, args)
        | Op::Closure(_, args)
        | Op::Pack(args)
        | Op::Sequence(_, args)
        | Op::Text(_, args)
        | Op::Hex(_, args)
        | Op::IntegerBytes(_, args) => {
          args.$iter().for_each(visit);
        }
      }
    }
  };
}

input_visitor!(read_inputs, iter);
input_visitor!(edit_inputs, iter_mut, mut);

pub(crate) fn inputs(op: &Op, mut visit: impl FnMut(Reg)) {
  read_inputs(op, &mut |&reg| visit(reg));
}

pub(crate) fn visit_inputs(op: &mut Op, mut visit: impl FnMut(&mut Reg)) {
  edit_inputs(op, &mut visit);
}

pub(super) fn registers(inst: &mut Inst, mut visit: impl FnMut(&mut Reg)) {
  match inst {
    Inst::Set(dest, op) => {
      visit(dest);
      visit_inputs(op, visit);
    }
    Inst::Catch { error, .. } => visit(error),
    Inst::If(test, ..) | Inst::Return(test) | Inst::Write(test) | Inst::RequirePosition(test) => {
      visit(test)
    }
    Inst::With(manager, binding, _) => {
      visit(manager);
      if let Some(reg) = binding {
        visit(reg);
      }
    }
    Inst::Push(a, b)
    | Inst::PushByte(a, b)
    | Inst::PushBuffer(a, b, _)
    | Inst::CheckIndex(a, b) => {
      visit(a);
      visit(b);
    }
    Inst::Finally(..)
    | Inst::Loop(_)
    | Inst::Continue
    | Inst::Break
    | Inst::ContinueTo(_)
    | Inst::BreakTo(_)
    | Inst::Trap(_) => (),
  }
}

#[derive(Default)]
struct Interval<'a> {
  first: usize,
  last: usize,
  // Only an actual read can release a value. A cleanup or loop back
  // edge can keep it live through the final instruction of a block.
  payload: Option<&'a mut Op>,
}

struct Scan<'a> {
  clock: usize,
  first_temp: Reg,
  intervals: Vec<Interval<'a>>,
  order: Vec<Reg>,
}

impl<'a> Scan<'a> {
  fn block(&mut self, code: &'a mut [Inst], entered: usize, inputs: &mut Vec<Reg>) {
    for inst in code {
      self.clock += 1;
      registers(inst, |&mut reg| {
        if reg < self.first_temp {
          return;
        }
        let interval = &mut self.intervals[reg as usize];
        if interval.first == 0 {
          interval.first = self.clock;
          self.order.push(reg);
        } else if interval.last < entered {
          inputs.push(reg);
        }
        interval.last = self.clock;
        interval.payload = None;
      });
      match inst {
        Inst::Set(_, op) => {
          if let Op::Field(reg, 1) = *op {
            self.intervals[reg as usize].payload = Some(op);
          }
        }
        Inst::With(_, _, body) => self.block(body, entered, inputs),
        Inst::Finally(body, cleanup) => {
          // An exit can run at any transfer in the body. Keep the receiver
          // and cleanup temporaries separate from every pending result.
          let mut retained = Vec::new();
          super::walk(cleanup, &mut |inst| {
            registers(inst, |reg| retained.push(*reg));
          });
          self.block(cleanup, entered, inputs);
          self.block(body, entered, inputs);
          for reg in retained {
            let interval = &mut self.intervals[reg as usize];
            interval.last = self.clock;
            interval.payload = None;
          }
        }
        Inst::If(_, yes, no)
        | Inst::Catch {
          body: yes,
          handler: no,
          ..
        } => {
          self.block(yes, entered, inputs);
          self.block(no, entered, inputs);
        }
        Inst::Loop(body) => {
          let mut loop_inputs = Vec::new();
          self.block(body, self.clock, &mut loop_inputs);
          for reg in loop_inputs {
            // A value defined outside a loop can be read again on every
            // back edge, including continue from an inner conditional.
            let interval = &mut self.intervals[reg as usize];
            interval.last = self.clock;
            interval.payload = None;
            if interval.first < entered {
              inputs.push(reg);
            }
          }
        }
        _ => (),
      }
    }
  }
}

pub(super) fn rename(code: &mut [Inst], slots: &[Reg]) {
  super::walk(code, &mut |inst| {
    registers(inst, |r| *r = slots[*r as usize])
  });
}

pub(super) fn compact(function: &mut Function) {
  let first_temp = 1 + function.params.len() as Reg;
  let mut scan = Scan {
    clock: 0,
    first_temp,
    intervals: (0..function.locals).map(|_| Interval::default()).collect(),
    order: Vec::new(),
  };
  scan.block(&mut function.body, 0, &mut Vec::new());

  // Each heap entry records the last instruction using this slot.
  // A slot has one storage layout throughout a function. In particular,
  // an unrelated tuple cannot inherit the tag of an earlier Result.
  let mut pools = [const { BinaryHeap::<Reverse<(usize, Reg)>>::new() }; 2];
  let mut slots = (0..function.locals).collect::<Vec<_>>();
  let mut next = first_temp;
  for reg in scan.order {
    let split = function.result_slots.binary_search(&reg).is_ok();
    let occupied = &mut pools[usize::from(split)];
    let range = &mut scan.intervals[reg as usize];
    // A reserved Result slot can outlive the last reference to its
    // payload by many calls. Drop that root as soon as the read is final.
    if split && let Some(op) = range.payload.take() {
      *op = Op::TakePayload(reg);
    }
    let slot = if let Some(&Reverse((last, slot))) = occupied.peek()
      && last < range.first
    {
      occupied.pop();
      slot
    } else {
      next += 1;
      next - 1
    };
    slots[reg as usize] = slot;
    occupied.push(Reverse((range.last, slot)));
  }
  for slot in &mut function.result_slots {
    *slot = slots[*slot as usize];
  }
  function.result_slots.sort_unstable();
  function.result_slots.dedup();
  function.locals = next;
  rename(&mut function.body, &slots);
}
