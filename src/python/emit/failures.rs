//! A fallible function returns its success value directly and raises a
//! private exception on failure. Ordinary Python exceptions bypass this
//! channel, even when their eventual public exception type is identical.
use super::*;

mod forwarding;
pub(super) use forwarding::Plan;

const FAILURE: &str = "$GooFailure";

pub(in crate::python) fn value_entry(id: usize, fallible: &[bool]) -> String {
  if fallible[id] {
    format!("$value{id}")
  } else {
    format!("$f{id}")
  }
}

impl Builder {
  pub(in crate::python) fn define_failure(&mut self) {
    // One identity per module. A Python attempt catches Exception and
    // must never mistake a compiler transfer for a host failure.
    self.callable(|f| f.load_name("$type"));
    self.text(FAILURE);
    self.load_name("$BaseException");
    self.asm.op(BuildTuple, 1);
    self.asm.op(BuildMap, 0);
    self.asm.op(Call, 3);
    self.store_name(FAILURE);
  }

  pub(in crate::python) fn split_results(&mut self, function: &Function) {
    for &reg in &function.result_slots {
      self.result_tags.insert(reg, self.code.locals);
      self.code.locals += 1;
    }
  }

  // A closure stored as data has the ordinary value convention. Its
  // caller may be polymorphic and know nothing about the return type.
  pub(in crate::python) fn define_result_adapter(
    &mut self,
    function: &Function,
    id: usize,
  ) -> Result<()> {
    let name = format!("$value{id}");
    let count = function.params.len() as u32 + 1;
    let mut f = Builder::new(self.asm.version, &name, count, count, false);
    f.capture_call(None, false, |f| {
      f.global(&format!("$f{id}"), true);
      for arg in 0..count {
        f.load(arg);
      }
      f.asm.op(Call, count);
    });
    f.asm.op(ReturnValue, 0);
    self.define(&name, f.finish()?);
    Ok(())
  }

  // Protect the operand loads together with CALL. Newer interpreters
  // can attribute an inlined frame's unwind to the preceding code unit.
  // Defaults and argument expressions were already evaluated outside.
  // The failure continuation receives the exception itself. Propagation
  // through intervening work need never read its error payload.
  fn checked_call(
    &mut self,
    pending_exception: bool,
    call: impl FnOnce(&mut Self),
    success: impl FnOnce(&mut Self),
    failure: impl FnOnce(&mut Self),
  ) {
    let (outer, depth) = self.asm.protection();
    let failed = self.asm.label();
    let caught = self.asm.label();
    let done = self.asm.label();
    self
      .asm
      .protect(Some(failed), depth + u32::from(pending_exception));
    call(self);
    self.asm.protect(outer, depth);
    success(self);
    self.asm.jump(JumpForward, done);
    self.asm.mark(failed);
    self.global(FAILURE, false);
    self.asm.op(CheckExcMatch, 0);
    self.asm.jump(PopJumpIfTrue, caught);
    self.asm.op(Reraise, 1);
    self.asm.mark(caught);
    // Drop lasti. Do not install the private signal as sys.exception().
    self.asm.op(Swap, 2);
    self.asm.op(PopTop, 0);
    failure(self);
    self.asm.mark(done);
  }

  fn failure_payload(&mut self) {
    self.attr("args");
    self.int(0);
    self.asm.op(BinarySubscript, 0);
  }

  pub(in crate::python) fn call_export(
    &mut self,
    function: &Function,
    error: &Ty,
    call: impl FnOnce(&mut Self),
  ) {
    self.checked_call(
      false,
      call,
      |_| (),
      |f| {
        f.failure_payload();
        f.raise_export(function, error);
      },
    );
  }

  fn capture_call(
    &mut self,
    tag: Option<Reg>,
    pending_exception: bool,
    call: impl FnOnce(&mut Self),
  ) {
    let save = |f: &mut Self, failed| {
      f.int(failed);
      if let Some(tag) = tag {
        f.asm.op(StoreFast, tag);
      } else {
        f.asm.op(Swap, 2);
        f.asm.op(BuildTuple, 2);
      }
    };
    self.checked_call(
      pending_exception,
      call,
      |f| save(f, 0),
      |f| {
        f.failure_payload();
        save(f, 1);
      },
    );
  }

  // Split values use the original local for the active payload. Only a
  // whole-value load (e.g. a call argument or list element) builds a pair.
  pub(super) fn set_result(&mut self, dest: Reg, op: &Op, flow: &Flow<'_>) -> bool {
    let tag = self.result_tags.get(&dest).copied();
    match op {
      Op::Call(id, args) if self.fallible[*id] => {
        self.capture_call(tag, flow.pending_exception, |f| {
          f.direct_call(*id, args);
        });
      }
      Op::Pack(fields) if let Some(tag) = tag => {
        self.load(fields[0]);
        self.load(fields[1]);
        self.asm.op(StoreFast, dest);
        self.asm.op(StoreFast, tag);
        return true;
      }
      Op::MakeResult { failed, payload } if let Some(tag) = tag => {
        self.int(i64::from(*failed));
        self.asm.op(StoreFast, tag);
        self.load(*payload);
      }
      Op::Copy(value) if let Some(tag) = tag => {
        self.field(*value, 0);
        self.field(*value, 1);
        self.asm.op(StoreFast, dest);
        self.asm.op(StoreFast, tag);
        return true;
      }
      _ => return false,
    }
    self.asm.op(StoreFast, dest);
    true
  }

  pub(super) fn return_result(&mut self, value: Reg) {
    let success = self.asm.label();
    self.field(value, 0);
    self.asm.op(ToBool, 0);
    self.asm.jump(PopJumpIfFalse, success);
    self.global(FAILURE, true);
    self.field(value, 1);
    self.asm.op(Call, 1);
    self.asm.op(RaiseVarargs, 1);
    self.asm.mark(success);
    self.field(value, 1);
  }
}
