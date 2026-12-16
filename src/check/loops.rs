//! Each loop owns its exits. Only an explicit loop expression has a
//! result register. Iteration constructs use the same branch instructions.

use super::*;
use std::rc::Rc;

#[derive(Clone)]
pub(super) struct LoopOutput {
  reg: Reg,
  inputs: Option<Rc<[Option<Ty>]>>,
  ty: Option<Rc<Ty>>,
  reached: bool,
}

impl LoopOutput {
  fn new(reg: Reg, hint: Hint<'_>) -> Self {
    let (inputs, ty) = match hint {
      Hint::Value(ty) => (None, ty),
      Hint::Callback(args, ty) => (Some(Rc::from(args)), ty),
    };
    Self {
      reg,
      inputs,
      ty: ty.cloned().map(Rc::new),
      reached: false,
    }
  }

  fn hint(&self) -> Hint<'_> {
    match &self.inputs {
      Some(inputs) => Hint::Callback(inputs, self.ty.as_deref()),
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
    self.loops.push(output);
    let (body, value) = self.scoped(f);
    let output = self.loops.pop().unwrap();
    self.emit(Inst::Loop(body));
    (output, value)
  }

  pub(super) fn loop_region<T>(&mut self, f: impl FnOnce(&mut Self) -> T) -> T {
    self.loop_body(None, f).1
  }

  pub(super) fn loop_expression(
    &mut self,
    name: &Ident,
    block: &Block,
    hint: Hint<'_>,
  ) -> Result<Value> {
    if let Some((path, fields)) = self.loop_record(name, block) {
      return self.record(&path, &fields, None, hint.known());
    }
    let inferred = if matches!(hint, Hint::Value(None)) {
      related::Preview::new(self).loop_context(block)
    } else {
      None
    };
    let output = LoopOutput::new(self.new_reg(), hint.or(inferred.as_ref()));
    let (output, body) = self.loop_body(Some(output), |b| {
      b.block(block, Hint::Value(Some(&Ty::Unit)), false)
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

  pub(super) fn break_loop(&mut self, expr: Option<&Expr>, span: Span) -> Result<()> {
    let Some(target) = self.loops.last().cloned() else {
      return Err(span.error("loop control outside a loop"));
    };
    let Some(target) = target else {
      if let Some(e) = expr {
        return Err(e.span.error("a break value requires a `loop` expression"));
      }
      self.emit(Inst::Break);
      return Ok(());
    };

    let value = if let Some(e) = expr {
      self.expr_at(e, target.hint(), false)?
    } else {
      let unit = self.unit();
      self.coerce(unit, target.hint().known(), span)?
    };
    if value.ty == Ty::Never {
      return Ok(());
    }

    // The operand may itself contain a break for this loop. Read the
    // current result type again before committing the outer value.
    let output = self.loops.last_mut().unwrap().as_mut().unwrap();
    if !output.reached {
      output.ty = Some(Rc::new(value.ty.clone()));
      output.inputs = None;
      output.reached = true;
    }
    let ty = output.ty.clone();
    let value = self.coerce(value, ty.as_deref(), span)?;
    self.emit(Inst::Set(target.reg, Op::Copy(value.reg)));
    self.emit(Inst::Break);
    Ok(())
  }

  // A visible struct or alias named loop keeps its zero-field and
  // single-shorthand constructors. Explicit fields parse as records.
  pub(super) fn loop_record(
    &self,
    name: &Ident,
    block: &Block,
  ) -> Option<(TypePath, Vec<(Ident, Expr)>)> {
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
