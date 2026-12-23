//! A status hook is a local failure destination. Jump out of the protected
//! body on failure. Save an outward return or loop transfer until exit
//! succeeds. Loop targets are indices in the source loop stack, so a
//! nested handler can simply forward the same transfer to its parent.

use super::*;

#[derive(Clone, Copy, PartialEq)]
pub(in crate::check) enum Transfer {
  Return(Reg),
  Break(usize),
  Continue(usize),
}

#[derive(Clone, Copy)]
pub(super) struct Status {
  reg: Reg,
  separate: bool,
}

impl Status {
  pub(super) fn initial(b: &mut Builder<'_, '_>, ty: Ty) -> Value {
    let reg = b.new_reg();
    let value = Value { reg, ty };
    Self::from(&value).success(b);
    b.hints.record(reg, &value.ty);
    value
  }

  fn from(value: &Value) -> Self {
    Self {
      reg: value.reg,
      separate: value.ty.status_error().is_none(),
    }
  }

  fn success(self, b: &mut Builder<'_, '_>) {
    let success = if self.separate {
      Op::Pack(vec![b.op(Op::Int(0))])
    } else {
      Op::MakeResult {
        failed: false,
        payload: b.op(Op::Unit),
      }
    };
    b.emit(Inst::Set(self.reg, success));
  }

  fn failure(self, b: &mut Builder<'_, '_>, result: Reg) {
    if self.separate {
      let payload = b.op(Op::Field(result, 1));
      self.failure_payload(b, payload);
    } else {
      b.emit(Inst::Set(self.reg, Op::Copy(result)));
    }
  }

  fn failure_payload(self, b: &mut Builder<'_, '_>, payload: Reg) {
    let failure = if self.separate {
      Op::Pack(vec![b.op(Op::Int(1)), payload])
    } else {
      Op::MakeResult {
        failed: true,
        payload,
      }
    };
    b.emit(Inst::Set(self.reg, failure));
  }
}

pub(in crate::check) struct Handler {
  depth: usize,
  status: Status,
  selector: Reg,
  returned: Reg,
  transfers: Vec<Transfer>,
  pub(in crate::check) propagates: bool,
  pub(in crate::check) returns_result: bool,
}

fn leave(skip: usize) -> Inst {
  if skip == 0 {
    Inst::Break
  } else {
    Inst::BreakTo(skip)
  }
}

impl Handler {
  pub(super) fn new(b: &mut Builder<'_, '_>, status: &Value) -> Box<Self> {
    Box::new(Self {
      depth: b.loops.len(),
      status: Status::from(status),
      selector: b.new_reg(),
      returned: b.new_reg(),
      transfers: Vec::new(),
      propagates: false,
      returns_result: false,
    })
  }

  fn crosses(&self, transfer: Transfer) -> bool {
    match transfer {
      Transfer::Return(_) => true,
      Transfer::Break(i) | Transfer::Continue(i) => i < self.depth,
    }
  }

  fn remember(&mut self, transfer: Transfer) -> i32 {
    if let Some(i) = self.transfers.iter().position(|&item| item == transfer) {
      return i as i32 + 1;
    }
    self.transfers.push(transfer);
    self.transfers.len() as i32
  }

  fn selected(&self, b: &mut Builder<'_, '_>, index: usize) -> Reg {
    let id = b.op(Op::Int(index as i32 + 1));
    b.op(Op::Binary(Binary::Eq, self.selector, id))
  }

  pub(super) fn resume(self, b: &mut Builder<'_, '_>) {
    for (i, &transfer) in self.transfers.iter().enumerate() {
      let active = self.selected(b, i);
      let (code, ()) = b.scoped(|b| b.transfer(transfer));
      b.emit(Inst::If(active, code, vec![]));
    }
  }

  // A one-pass loop gives every exit from the body a common target.
  // A propagated Err is already the right status. Only an explicit
  // return of an existing Result still needs to inspect its tag.
  pub(super) fn protect(&self, b: &mut Builder<'_, '_>, mut body: Code) -> Code {
    if !self.transfers.is_empty() {
      b.emit(Inst::Set(self.selector, Op::Int(0)));
    }
    if self.transfers.is_empty() && !self.propagates {
      return body;
    }
    body.push(Inst::Break);
    b.scoped(|b| {
      b.emit(Inst::Loop(body));
      // A returned loop can receive an Err from a break that crossed
      // a nested handler. Inspect the saved return here, after the
      // intervening hooks have completed.
      if let Some(i) = self
        .transfers
        .iter()
        .position(|t| matches!(t, Transfer::Return(_)))
      {
        let returning = self.selected(b, i);
        let failed = b.new_reg();
        let (cancel, ()) = b.scoped(|b| {
          self.status.failure(b, self.returned);
          b.emit(Inst::Set(self.selector, Op::Int(0)));
        });
        b.emit(Inst::If(
          returning,
          vec![
            Inst::Set(failed, Op::Field(self.returned, 0)),
            Inst::If(failed, cancel, vec![]),
          ],
          vec![],
        ));
      }
    })
    .0
  }

  pub(super) fn catch_exceptions(
    &self,
    b: &mut Builder<'_, '_>,
    body: Code,
    filter: Ty,
    error: &Ty,
    span: Span,
  ) -> Result<()> {
    let caught = b.new_reg();
    let (handler, ()) = b.region(|b| {
      let outcome = if self.status.separate {
        Op::Pack(vec![b.op(Op::Int(2)), caught])
      } else {
        let value = Value {
          ty: filter.clone(),
          reg: b.exception_payload(caught, &filter),
        };
        let value = b.coerce(value, Some(error), span)?;
        Op::MakeResult {
          failed: true,
          payload: value.reg,
        }
      };
      b.emit(Inst::Set(self.status.reg, outcome));
      if !self.transfers.is_empty() {
        b.emit(Inst::Set(self.selector, Op::Int(0)));
      }
      Ok(())
    })?;
    b.emit(Inst::Catch {
      filter,
      body,
      error: caught,
      handler,
    });
    Ok(())
  }
}

impl Builder<'_, '_> {
  pub(in crate::check) fn transfer(&mut self, mut transfer: Transfer) {
    let depth = self.loops.len();
    if let Some(handler) = &mut self.handler
      && handler.crosses(transfer)
    {
      if let Transfer::Return(reg) = transfer {
        self.code.push(Inst::Set(handler.returned, Op::Copy(reg)));
        transfer = Transfer::Return(handler.returned);
      }
      let id = handler.remember(transfer);
      self.code.push(Inst::Set(handler.selector, Op::Int(id)));
      self.code.push(leave(depth - handler.depth));
      return;
    }
    self.emit(match transfer {
      Transfer::Return(reg) => Inst::Return(reg),
      Transfer::Break(i) => leave(depth - 1 - i),
      Transfer::Continue(i) if depth == i + 1 => Inst::Continue,
      Transfer::Continue(i) => Inst::ContinueTo(depth - 1 - i),
    });
  }

  pub(in crate::check) fn fail(&mut self, reg: Reg) {
    if let Some(handler) = &self.handler {
      let depth = handler.depth;
      handler.status.failure(self, reg);
      self.code.push(leave(self.loops.len() - depth));
    } else {
      self.emit(Inst::Return(reg));
    }
  }

  pub(in crate::check) fn fail_payload(&mut self, payload: Reg, ret: &Ty) {
    if let Some(handler) = &self.handler {
      let depth = handler.depth;
      handler.status.failure_payload(self, payload);
      self.emit(leave(self.loops.len() - depth));
    } else {
      let failed = self.value(
        ret.clone(),
        Op::MakeResult {
          failed: true,
          payload,
        },
      );
      self.emit(Inst::Return(failed.reg));
    }
  }

  // A Python manager or #try can catch an exception raised while an
  // inner cleanup is unwinding a transfer. Resuming cancels that transfer
  // and any checked status it had already saved for the enclosing hook.
  pub(in crate::check) fn resume_after_exception(&mut self) {
    let Some(handler) = &self.handler else { return };
    if !handler.transfers.is_empty() {
      self.code.push(Inst::Set(handler.selector, Op::Int(0)));
    }
    if handler.propagates {
      handler.status.success(self);
    }
  }
}
