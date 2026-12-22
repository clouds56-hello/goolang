//! Each loop owns its exits. Only an explicit loop expression has a
//! result register. Iteration constructs use the same branch instructions.

use super::*;
use std::rc::Rc;

pub(super) struct LoopFrame {
  label: Option<String>,
  output: Option<LoopOutput>,
}

#[derive(Clone)]
enum PartialHint {
  Returning,
  InferReturn,
  Ascribe,
  Octet,
  Shape(Rc<Ty>),
  Callback(Rc<[Option<Ty>]>),
  Column(Column, Rc<Ty>),
}

#[derive(Clone)]
struct LoopOutput {
  reg: Reg,
  partial: Option<PartialHint>,
  ty: Option<Rc<Ty>>,
  reached: bool,
  probing: bool,
}

impl LoopOutput {
  fn new(reg: Reg, hint: Hint<'_>) -> Self {
    let (partial, ty) = match hint {
      Hint::Value(ty) => (None, ty),
      Hint::Returning(ty) => (Some(PartialHint::Returning), Some(ty)),
      Hint::InferReturn => (Some(PartialHint::InferReturn), None),
      Hint::Ascribe(ty) => (Some(PartialHint::Ascribe), Some(ty)),
      Hint::Select(..) | Hint::TupleItems(_) => {
        unreachable!("only direct literals receive item hints")
      }
      Hint::Octet => (Some(PartialHint::Octet), None),
      Hint::Shape(ty) => (Some(PartialHint::Shape(Rc::new(ty.clone()))), None),
      Hint::Callback(args, ty) => (Some(PartialHint::Callback(Rc::from(args))), ty),
      Hint::Column(field, ty) => (Some(PartialHint::Column(field, Rc::new(ty.clone()))), None),
    };
    Self {
      reg,
      partial,
      ty: ty.cloned().map(Rc::new),
      reached: false,
      probing: false,
    }
  }

  fn hint(&self) -> Hint<'_> {
    match &self.partial {
      Some(PartialHint::Returning) => Hint::Returning(self.ty.as_deref().unwrap()),
      Some(PartialHint::InferReturn) => Hint::InferReturn,
      Some(PartialHint::Ascribe) => Hint::Ascribe(self.ty.as_deref().unwrap()),
      Some(PartialHint::Octet) => Hint::Octet,
      Some(PartialHint::Shape(ty)) => Hint::Shape(ty),
      Some(PartialHint::Callback(inputs)) => Hint::Callback(inputs, self.ty.as_deref()),
      Some(PartialHint::Column(field, ty)) => Hint::Column(*field, ty),
      None => Hint::Value(self.ty.as_deref()),
    }
  }
}

impl Builder<'_, '_> {
  fn loop_body<T>(
    &mut self,
    output: Option<LoopOutput>,
    f: impl FnOnce(&mut Self) -> T,
  ) -> (Option<LoopOutput>, T) {
    self.loops.push(LoopFrame {
      label: None,
      output,
    });
    let (body, value) = self.scoped(f);
    let output = self.loops.pop().unwrap().output;
    self.emit(Inst::Loop(body));
    (output, value)
  }

  pub(super) fn loop_region<T>(&mut self, f: impl FnOnce(&mut Self) -> T) -> T {
    self.loop_body(None, f).1
  }

  pub(super) fn name_loop(&mut self, label: Option<&Ident>) {
    if let Some(label) = label {
      self.loops.last_mut().unwrap().label = Some(label.local_key().into_owned());
    }
  }

  fn target_loop(&self, label: Option<&Ident>, span: Span) -> Result<usize> {
    if let Some(label) = label {
      let key = label.local_key();
      return self
        .loops
        .iter()
        .rposition(|frame| frame.label.as_deref() == Some(key.as_ref()))
        .ok_or_else(|| {
          label
            .span
            .error(format!("unknown loop label '{}'", label.value))
        });
    }
    self
      .loops
      .len()
      .checked_sub(1)
      .ok_or_else(|| span.error("loop control outside a loop"))
  }

  pub(super) fn continue_loop(&mut self, label: Option<&Ident>, span: Span) -> Result<()> {
    let index = self.target_loop(label, span)?;
    let skip = self.loops.len() - 1 - index;
    self.emit(if skip == 0 {
      Inst::Continue
    } else {
      Inst::ContinueTo(skip)
    });
    Ok(())
  }

  pub(super) fn loop_expression(
    &mut self,
    head: &LoopHead,
    block: &Block,
    hint: Hint<'_>,
  ) -> Result<Value> {
    if let Some((path, fields)) = self.loop_record(head, block) {
      return self.record(&path, &fields, None, hint.known());
    }
    let inferred = if matches!(hint, Hint::Value(None)) {
      related::Preview::new(self).loop_context(head, block)
    } else {
      None
    };
    let output = LoopOutput::new(self.new_reg(), hint.or(inferred.as_ref()));
    let (output, body) = self.loop_body(Some(output), |b| {
      b.name_loop(head.label());
      b.block(block, Hint::Value(Some(&Ty::NoneType)), false)
    });
    body?;
    let output = output.unwrap();
    if !output.reached {
      return Ok(Value::never());
    }
    Ok(Value {
      reg: output.reg,
      ty: Rc::unwrap_or_clone(output.ty.unwrap()),
    })
  }

  // A spread needs a width before earlier arguments are checked. If
  // one of its exits could establish an enclosing loop's result, defer
  // that spread until any earlier break has supplied its context.
  pub(super) fn probe_exits<T>(&mut self, check: impl FnOnce(&mut Self) -> T) -> (T, bool) {
    let mut targets = Vec::new();
    for (index, frame) in self.loops.iter_mut().enumerate() {
      if let Some(output) = &mut frame.output
        && output.ty.is_none()
        && !output.probing
      {
        output.probing = true;
        targets.push(index);
      }
    }
    let result = check(self);
    let mut deferred = false;
    for index in targets {
      let output = self.loops[index].output.as_mut().unwrap();
      output.probing = false;
      deferred |= std::mem::take(&mut output.reached);
    }
    (result, deferred)
  }

  pub(super) fn break_loop(
    &mut self,
    label: Option<&Ident>,
    expr: Option<&Expr>,
    span: Span,
  ) -> Result<()> {
    let index = self.target_loop(label, span)?;
    let skip = self.loops.len() - 1 - index;
    let branch = if skip == 0 {
      Inst::Break
    } else {
      Inst::BreakTo(skip)
    };
    let Some(target) = self.loops[index].output.clone() else {
      if let Some(e) = expr {
        return Err(e.span.error("a break value requires a `loop` expression"));
      }
      self.emit(branch);
      return Ok(());
    };

    if target.probing {
      self.loops[index].output.as_mut().unwrap().reached = true;
      return Ok(());
    }
    let value = if let Some(e) = expr {
      self.expr_at(e, target.hint(), false)?
    } else {
      let unit = self.unit();
      self.finish_value(unit, target.hint(), span)?
    };
    if value.ty == Ty::Never {
      return Ok(());
    }

    // The operand may itself contain a break for this loop. Read the
    // current result type again before committing the outer value.
    let output = self.loops[index].output.as_mut().unwrap();
    if !output.reached {
      output.ty = Some(Rc::new(value.ty.clone()));
      if !matches!(
        output.partial,
        Some(PartialHint::Ascribe | PartialHint::Returning)
      ) {
        output.partial = None;
      }
      output.reached = true;
    }
    let ty = output.ty.clone();
    let value = self.coerce(value, ty.as_deref(), span)?;
    self.emit(Inst::Set(target.reg, Op::Copy(value.reg)));
    self.emit(branch);
    Ok(())
  }

  // A visible struct or alias named loop keeps its zero-field and
  // single-shorthand constructors. Explicit fields parse as records.
  pub(super) fn loop_record(
    &self,
    head: &LoopHead,
    block: &Block,
  ) -> Option<(TypePath, Vec<(Ident, Expr)>)> {
    let LoopHead::Word(name) = head else {
      return None;
    };
    if !block.stmts.is_empty() || !matches!(self.env.lookup_type(name), Some(Ty::Struct(..))) {
      return None;
    }
    let fields = match block.tail.as_deref() {
      None => Vec::new(),
      Some(e) => {
        let ExprKind::Var(field) = &e.value else {
          return None;
        };
        vec![(field.clone(), e.clone())]
      }
    };
    Some((
      TypePath {
        name: name.clone(),
        args: vec![],
      },
      fields,
    ))
  }
}
