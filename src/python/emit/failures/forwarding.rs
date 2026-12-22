//! Prove that a checked failure can leave a block unchanged. A caller
//! that inspects a tag, widens the error or enters a manager still uses
//! the two separate fields. Only a whole-value use requires a tuple.
use super::*;

enum Action {
  TailCall,
  PayloadCall(Reg),
  Call { delayed: bool },
  Guard { delayed: bool },
  Success { skip_payload: bool },
  Tail { delayed: bool },
  Construct { failed: bool, payload: Reg },
  Omit,
}

#[derive(Default)]
pub(in crate::python::emit) struct Plan(BTreeMap<usize, Action>);

impl Plan {
  pub(in crate::python::emit) fn new(f: &Builder, code: &[Inst]) -> Self {
    let mut plan = Self::default();
    // Leaving a protected scope can change a pending return. The manager
    // must run before an error becomes an exception in the caller.
    if !f.returns_result || f.asm.has_handler() {
      return plan;
    }
    for (i, inst) in code.iter().enumerate() {
      match inst {
        Inst::Set(value, Op::Call(id, _))
          if f.fallible[*id] && f.result_tags.contains_key(value) =>
        {
          plan.forward(f, code, i, *value);
        }
        Inst::Return(value) => plan.constructor(code, i, *value),
        _ => (),
      }
    }
    plan
  }

  // The common tail is a fresh Ok/Err with a constant discriminator.
  // The operands have already been evaluated in source order.
  fn constructor(&mut self, code: &[Inst], end: usize, value: Reg) {
    let [before @ .., Inst::Set(dest, Op::Pack(fields))] = &code[..end] else {
      return;
    };
    let [tag, payload] = fields.as_slice() else {
      return;
    };
    if *dest != value {
      return;
    }
    for (i, inst) in before.iter().enumerate().rev() {
      let Inst::Set(reg, op) = inst else { return };
      if reg != tag {
        continue;
      }
      if let Op::Int(n @ (0 | 1)) = op {
        if tag != payload
          && before[i + 1..].iter().all(|op| {
            matches!(
              op,
              Inst::Set(
                _,
                Op::Unit | Op::Str(_) | Op::Int(_) | Op::Bool(_) | Op::Scalar(_)
              )
            )
          })
        {
          self.0.insert(i, Action::Omit);
        }
        self.0.insert(end - 1, Action::Omit);
        self.0.insert(
          end,
          Action::Construct {
            failed: *n == 1,
            payload: *payload,
          },
        );
      }
      return;
    }
  }

  fn forward(&mut self, f: &Builder, code: &[Inst], start: usize, mut value: Reg) {
    let mut at = start + 1;
    if matches!(code.get(at), Some(Inst::Return(r)) if *r == value) {
      self.0.insert(start, Action::TailCall);
      self.0.insert(at, Action::Omit);
      return;
    }
    // Stop at any control-flow edge, another fallible call, or a read
    // or write of the pending value. No expression moves across the call.
    while let Some(inst) = code.get(at) {
      match inst {
        Inst::Set(_, Op::Call(id, _)) if f.fallible[*id] => break,
        Inst::Set(dest, op) if *dest != value => {
          let mut reads = false;
          crate::link::inputs(op, |r| reads |= r == value);
          if reads {
            break;
          }
        }
        Inst::Write(r) if *r != value => (),
        _ => break,
      }
      at += 1;
    }
    let delayed = at > start + 1;
    let mut steps = vec![(start, Action::Call { delayed })];
    loop {
      let pending = delayed && steps.len() == 1;
      if matches!(code.get(at), Some(Inst::Return(r)) if *r == value) {
        steps.push((at, Action::Tail { delayed: pending }));
        break;
      }
      let Some(Inst::Set(test, Op::Field(r, 0))) = code.get(at) else {
        return;
      };
      if *r != value {
        return;
      }
      let immediate = !delayed && steps.len() == 1;
      steps.push((at, Action::Guard { delayed: pending }));
      at += 1;
      // A factory call must run even for an Err input to map.
      let mut closure = None;
      if let Some(Inst::Set(out, Op::Closure(_, captures))) = code.get(at) {
        if out == test || *out == value || captures.contains(test) {
          return;
        }
        closure = Some((out, captures));
        at += 1;
      }
      let Some(Inst::If(condition, failure, success)) = code.get(at) else {
        return;
      };
      if test != condition {
        return;
      }
      // A final payload read can take its input straight from CALL.
      // For ! the read follows the guard. A map reads inside its
      // success arm. Never overwrite an input to the mapper closure.
      let read = success.first().or_else(|| code.get(at + 1));
      let mut skip_payload = false;
      if immediate
        && let Some(Inst::Set(out, Op::TakePayload(source))) = read
        && *source == value
        && closure.is_none_or(|(dest, captures)| {
          dest != out && !captures.contains(out) && !captures.contains(source)
        })
      {
        steps[0].1 = Action::PayloadCall(*out);
        if success.is_empty() {
          steps.push((at + 1, Action::Omit));
        } else {
          skip_payload = true;
        }
      }
      steps.push((at, Action::Success { skip_payload }));
      match failure.as_slice() {
        [Inst::Return(r)] if *r == value => break,
        // A success-only map forwards its error by copy. Prove the
        // mapped value also propagates before discarding either guard.
        [Inst::Set(out, Op::Copy(r))] if *r == value && packs_success(success, *out) => {
          value = *out;
          at += 1;
        }
        _ => return,
      }
    }
    self.0.extend(steps);
  }

  pub(in crate::python::emit) fn emit<'a>(
    &self,
    f: &mut Builder,
    index: usize,
    inst: &'a Inst,
    flow: &mut Flow<'a>,
  ) -> bool {
    let Some(action) = self.0.get(&index) else {
      return false;
    };
    match (action, inst) {
      (Action::Omit, _) => (),
      (Action::TailCall, Inst::Set(_, Op::Call(id, args))) => {
        f.direct_call(*id, args);
        f.asm.op(ReturnValue, 0);
      }
      (Action::PayloadCall(dest), Inst::Set(_, Op::Call(id, args))) => {
        f.direct_call(*id, args);
        f.asm.op(StoreFast, *dest);
      }
      (Action::Construct { failed, payload }, _) => {
        if *failed {
          f.global(FAILURE, true);
          f.load(*payload);
          f.asm.op(Call, 1);
          f.asm.op(RaiseVarargs, 1);
        } else {
          f.load(*payload);
          f.asm.op(ReturnValue, 0);
        }
      }
      (Action::Call { delayed }, Inst::Set(dest, Op::Call(id, args))) => {
        let call = |f: &mut Builder| f.direct_call(*id, args);
        let tag = f.result_tags[dest];
        let save = |f: &mut Builder, failed| {
          f.asm.op(StoreFast, *dest);
          f.int(failed);
          f.asm.op(StoreFast, tag);
        };
        if *delayed {
          // A typed finally. Both paths run the intervening statements
          // once, with the original exception saved on the failure path.
          f.checked_call(false, call, |f| save(f, 0), |f| save(f, 1));
        } else {
          call(f);
          save(f, 0);
        }
      }
      (Action::Guard { delayed }, Inst::Set(_, Op::Field(r, 0))) => {
        if *delayed {
          resume(f, *r);
        }
      }
      (Action::Tail { delayed }, Inst::Return(r)) => {
        if *delayed {
          resume(f, *r);
        }
        f.field(*r, 1);
        f.asm.op(ReturnValue, 0);
      }
      (Action::Success { skip_payload }, Inst::If(_, _, success)) => {
        f.block(&success[usize::from(*skip_payload)..], flow);
      }
      _ => unreachable!("invalid Result forwarding plan"),
    }
    true
  }
}

fn packs_success(code: &[Inst], value: Reg) -> bool {
  matches!(code, [.., Inst::Set(tag, Op::Int(0)), Inst::Set(out, Op::Pack(fields))]
    if *out == value && fields.len() == 2 && fields[0] == *tag)
}

fn resume(f: &mut Builder, value: Reg) {
  let success = f.asm.label();
  f.field(value, 0);
  f.asm.op(ToBool, 0);
  f.asm.jump(PopJumpIfFalse, success);
  f.field(value, 1);
  f.asm.op(DeleteFast, value);
  f.asm.op(Reraise, 0);
  f.asm.mark(success);
}
