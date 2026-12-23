//! Only Python managers retain exit operands on the CPython stack.
//! Goo scopes instead run a checked call on all exits, like a finally
//! block. Both use the same exception stack and transfer order.
use super::*;

pub(super) struct Manager<'code> {
  handler: Label,
  depth: u32,
  context: Option<Context<'code>>,
}

impl Manager<'_> {
  pub(super) fn is_catch(&self) -> bool {
    self.context.is_none()
  }
}

impl Builder {
  pub(super) fn try_python<'code>(
    &mut self,
    filter: &Ty,
    body: &'code [Inst],
    error: Reg,
    handler: &'code [Inst],
    flow: &mut Flow<'code>,
  ) {
    let failed = self.asm.label();
    let caught = self.asm.label();
    let end = self.asm.label();
    let depth = flow.managers.last().map_or(0, |m| m.depth);
    // Nested contexts and loop transfers restore the top protection
    // entry. Keep this handler on that stack for the entire body.
    flow.managers.push(Manager {
      handler: failed,
      depth,
      context: None,
    });
    self.protect_contexts(&flow.managers);
    self.block(body, flow);
    flow.managers.pop();
    self.protect_contexts(&flow.managers);
    self.asm.jump(JumpForward, end);

    // The stack holds lasti and the exception. CHECK_EXC_MATCH uses
    // the actual exception class. No user code runs in the handler, so
    // the caller's handled exception can stay in place throughout.
    self.asm.mark(failed);
    let kinds = filter.exception_kinds();
    if *filter == Ty::PyObject {
      self.global("$Exception", false);
    } else {
      for kind in &kinds {
        self.global(&format!("${}", kind.name()), false);
      }
      if kinds.len() > 1 {
        self.asm.op(BuildTuple, kinds.len() as u32);
      }
    }
    self.asm.op(CheckExcMatch, 0);
    self.asm.jump(PopJumpIfTrue, caught);
    self.asm.op(Reraise, 1);
    self.asm.mark(caught);
    self.asm.op(StoreFast, error);
    self.asm.op(PopTop, 0);
    self.block(handler, flow);
    self.asm.mark(end);
  }

  fn exit_slots(&self) -> u32 {
    if self.asm.version == Version::Py314 {
      2
    } else {
      1
    }
  }

  pub(super) fn protect_contexts(&mut self, managers: &[Manager<'_>]) {
    let active = managers.last();
    self
      .asm
      .protect(active.map(|m| m.handler), active.map_or(0, |m| m.depth));
  }

  pub(super) fn leave_contexts(&mut self, flow: &Flow<'_>, keep: usize) {
    for i in (keep..flow.managers.len()).rev() {
      // An error in an exit belongs to the next outer manager.
      self.protect_contexts(&flow.managers[..i]);
      match flow.managers[i].context {
        None => (),
        Some(Context::Goo(cleanup)) => self.block(cleanup, &mut Flow::default()),
        Some(Context::Python(..)) => {
          for _ in 0..3 {
            self.literal(Literal::None);
          }
          self.asm.op(Call, 1 + self.exit_slots());
          self.asm.op(PopTop, 0);
        }
      }
    }
  }

  fn enter_python(&mut self, manager: Reg) {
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
  }

  pub(super) fn context<'code>(
    &mut self,
    body: &'code [Inst],
    context: Context<'code>,
    flow: &mut Flow<'code>,
  ) {
    let handler = self.asm.label();
    let restore = self.asm.label();
    let end = self.asm.label();
    let mut depth = flow.managers.last().map_or(0, |m| m.depth);
    if let Context::Python(manager, _) = context {
      self.enter_python(manager);
      depth += self.exit_slots();
    }
    flow.managers.push(Manager {
      handler,
      depth,
      context: Some(context),
    });
    self.protect_contexts(&flow.managers);
    if let Context::Python(_, binding) = context {
      if let Some(reg) = binding {
        self.asm.op(StoreFast, reg);
      } else {
        self.asm.op(PopTop, 0);
      }
    }
    self.block(body, flow);
    self.leave_contexts(flow, flow.managers.len() - 1);
    flow.managers.pop();
    self.asm.jump(JumpForward, end);

    // The exception table supplies lasti and the exception. PushExcInfo
    // puts the previous handled exception between them. Restore it on
    // both a rethrow and a new exception raised during cleanup.
    self.asm.mark(handler);
    self.asm.protect(Some(restore), depth + 2);
    self.asm.op(PushExcInfo, 0);
    match context {
      Context::Goo(cleanup) => {
        self.block(
          cleanup,
          &mut Flow {
            pending_exception: true,
            ..Flow::default()
          },
        );
        self.asm.op(Reraise, 2);
        self.protect_contexts(&flow.managers);
      }
      Context::Python(..) => {
        let suppressed = self.asm.label();
        self.asm.op(WithExceptStart, 0);
        self.asm.op(ToBool, 0);
        self.asm.jump(PopJumpIfTrue, suppressed);
        self.asm.op(Reraise, 2);
        self.asm.mark(suppressed);
        self.asm.op(PopTop, 0);
        self.protect_contexts(&flow.managers);
        self.asm.op(PopExcept, 0);
        for _ in 0..=self.exit_slots() {
          self.asm.op(PopTop, 0);
        }
        self.asm.jump(JumpForward, end);
      }
    }
    self.asm.mark(restore);
    self.asm.op(Copy, 3);
    self.asm.op(PopExcept, 0);
    self.asm.op(Reraise, 1);
    self.asm.mark(end);
  }
}
