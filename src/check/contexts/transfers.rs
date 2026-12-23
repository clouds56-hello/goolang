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

pub(in crate::check) struct Handler {
  depth: usize,
  status: Reg,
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
  pub(super) fn new(b: &mut Builder<'_, '_>, status: Reg) -> Box<Self> {
    Box::new(Self {
      depth: b.loops.len(),
      status,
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
        let cancel = vec![
          Inst::Set(self.status, Op::Copy(self.returned)),
          Inst::Set(self.selector, Op::Int(0)),
        ];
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

  pub(super) fn catch_python(
    &self,
    b: &mut Builder<'_, '_>,
    body: Code,
    error: &Ty,
    span: Span,
  ) -> Result<Code> {
    let caught = b.new_reg();
    let (handler, ()) = b.region(|b| {
      let value = b.coerce(
        Value {
          ty: Ty::PyObject,
          reg: caught,
        },
        Some(error),
        span,
      )?;
      let tag = b.op(Op::Int(1));
      b.emit(Inst::Set(self.status, Op::Pack(vec![tag, value.reg])));
      if !self.transfers.is_empty() {
        b.emit(Inst::Set(self.selector, Op::Int(0)));
      }
      Ok(())
    })?;
    Ok(vec![Inst::Catch {
      filter: Ty::PyObject,
      body,
      error: caught,
      handler,
    }])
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
      self.code.push(Inst::Set(handler.status, Op::Copy(reg)));
      self.code.push(leave(self.loops.len() - handler.depth));
    } else {
      self.emit(Inst::Return(reg));
    }
  }

  // A Python manager can suppress an exception raised by an inner
  // cleanup during a transfer. Resuming past it cancels that transfer.
  pub(super) fn resumed_python(&mut self) {
    let Some(handler) = &self.handler else { return };
    if !handler.transfers.is_empty() {
      self.code.push(Inst::Set(handler.selector, Op::Int(0)));
    }
    if handler.propagates {
      let status = handler.status;
      let ok = self.op(Op::Int(0));
      let unit = self.op(Op::Unit);
      self.emit(Inst::Set(status, Op::Pack(vec![ok, unit])));
    }
  }
}
