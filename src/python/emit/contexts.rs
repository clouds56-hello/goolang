//! Synchronous Python context managers. While the body runs, CPython
//! retains a bound exit callable (3.12 and 3.13) or a callable pair
//! (3.14) on the evaluation stack. All other operands live in locals.
use super::*;

impl Builder {
  fn exit_slots(&self) -> u32 {
    if self.asm.version == Version::Py314 {
      2
    } else {
      1
    }
  }

  pub(super) fn protect_contexts(&mut self, managers: &[Label]) {
    self.asm.protect(
      managers.last().copied(),
      managers.len() as u32 * self.exit_slots(),
    );
  }

  pub(super) fn leave_contexts(&mut self, flow: &Flow, depth: usize) {
    for i in (depth..flow.managers.len()).rev() {
      // An error in __exit__ belongs to the next outer manager.
      self.protect_contexts(&flow.managers[..i]);
      for _ in 0..3 {
        self.literal(Literal::None);
      }
      self.asm.op(Call, 1 + self.exit_slots());
      self.asm.op(PopTop, 0);
    }
  }

  pub(super) fn context(
    &mut self,
    manager: Reg,
    binding: Option<Reg>,
    body: &[Inst],
    flow: &mut Flow,
  ) {
    let handler = self.asm.label();
    let suppressed = self.asm.label();
    let cleanup = self.asm.label();
    let end = self.asm.label();
    self.load(manager);
    if self.asm.version == Version::Py314 {
      self.asm.op(Copy, 1);
      self.asm.op(LoadSpecial, 1);
      self.asm.op(Swap, 2);
      self.asm.op(Swap, 3);
      self.asm.op(LoadSpecial, 0);
      self.asm.op(Call, 0);
    } else {
      self.asm.op(BeforeWith, 0);
    }

    flow.managers.push(handler);
    self.protect_contexts(&flow.managers);
    if let Some(reg) = binding {
      self.asm.op(StoreFast, reg);
    } else {
      self.asm.op(PopTop, 0);
    }
    self.block(body, flow);
    self.leave_contexts(flow, flow.managers.len() - 1);
    flow.managers.pop();
    self.asm.jump(JumpForward, end);

    // The exception table supplies lasti and the exception. The second
    // handler restores the previous exception if exit itself raises.
    self.asm.mark(handler);
    let slots = self.exit_slots();
    self
      .asm
      .protect(Some(cleanup), (flow.managers.len() as u32 + 1) * slots + 2);
    self.asm.op(PushExcInfo, 0);
    self.asm.op(WithExceptStart, 0);
    self.asm.op(ToBool, 0);
    self.asm.jump(PopJumpIfTrue, suppressed);
    self.asm.op(Reraise, 2);
    self.asm.mark(suppressed);
    self.asm.op(PopTop, 0);
    self.protect_contexts(&flow.managers);
    self.asm.op(PopExcept, 0);
    for _ in 0..=slots {
      self.asm.op(PopTop, 0);
    }
    self.asm.jump(JumpForward, end);

    self.asm.mark(cleanup);
    self.asm.op(Copy, 3);
    self.asm.op(PopExcept, 0);
    self.asm.op(Reraise, 1);
    self.asm.mark(end);
  }
}
