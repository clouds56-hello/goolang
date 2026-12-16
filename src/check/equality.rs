//! Structural equality is lowered to ordinary typed functions. Both
//! targets see the same field order and short-circuit branches.

use super::*;
use crate::types::fits_union;

// Ordered by how much context an expression can use. A literal container
// inherits the needs of its elements. A named value can therefore supply
// a type to either `[b"x"]` or a whole list of mixed union members.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Form {
  Typed,
  Aggregate,
  Literal,
  Incomplete,
}

impl related::Preview<'_, '_, '_> {
  fn form(&mut self, expr: &Expr) -> Form {
    use ExprKind as E;
    match &expr.value {
      E::Binary(Binary::Add, a, b) if list_ops::list_form(expr) => self.form(a).min(self.form(b)),
      E::Binary(Binary::Mul, a, b) if list_ops::list_form(expr) => {
        self.form(if list_ops::list_form(a) { a } else { b })
      }
      E::Block(block)
        if let Some(tail) = &block.tail
          && list_ops::list_form(tail) =>
      {
        self.form(tail)
      }
      E::If(_, yes, Some(no)) if list_ops::list_form(expr) => yes
        .tail
        .as_deref()
        .map(|item| self.form(item))
        .unwrap_or(Form::Incomplete)
        .min(self.form(no)),
      E::Match(_, arms) if list_ops::list_form(expr) => arms
        .iter()
        .map(|arm| self.form(&arm.body))
        .min()
        .unwrap_or(Form::Incomplete),
      E::Lambda(params, _) if params.iter().any(|(_, ty)| ty.is_none()) => Form::Incomplete,
      E::List(items) if items.is_empty() => Form::Incomplete,
      E::List(items) | E::Set(items) | E::Tuple(items) => items
        .iter()
        .map(|item| self.form(item))
        .max()
        .unwrap_or(Form::Typed)
        .max(Form::Aggregate),
      E::Dict(entries) => entries
        .iter()
        .map(|(key, val)| self.form(key).max(self.form(val)))
        .max()
        .unwrap_or(Form::Incomplete)
        .max(Form::Aggregate),
      E::Block(block) if block.stmts.is_empty() && block.tail.is_none() => Form::Incomplete,
      E::Variant(path, _) if path.args.is_empty() => Form::Incomplete,
      E::Call(f, args)
        if args.is_empty()
          && matches!(&f.value, E::Var(name) if matches!(
            name.value.as_str(), "list" | "set" | "frozenset" | "dict"
          )) =>
      {
        Form::Incomplete
      }
      E::Call(f, _) if matches!(&f.value, E::Variant(path, _) if path.args.is_empty()) => {
        Form::Literal
      }
      E::Loop(..) if self.missing_result(expr) => Form::Incomplete,
      E::Loop(head, block) => {
        // A result from a typed local can supply context to the other
        // operand. A literal result can instead take context from it.
        let mut best = None;
        self.visit_exits(head, block, None, &mut |preview, value, _| {
          let form = value.map_or(Form::Typed, |e| preview.form(e));
          best = Some(best.unwrap_or(Form::Incomplete).min(form));
          best != Some(Form::Typed)
        });
        best.unwrap_or(Form::Literal)
      }
      E::Record(path, ..) if path.args.is_empty() => Form::Literal,
      E::Comprehension(..) | E::Int(_) | E::Literal(Constant::Bytes(_)) => Form::Literal,
      // A generic result may need more context than a literal.
      E::Call(..) | E::NamedCall(..) | E::Binary(Binary::Pipe, ..) if self.missing_result(expr) => {
        Form::Incomplete
      }
      _ => Form::Typed,
    }
  }

  pub(super) fn priority(&mut self, left: &Expr, right: &Expr) -> std::cmp::Ordering {
    self.form(left).cmp(&self.form(right))
  }
}

impl Builder<'_, '_> {
  pub(super) fn equality_expr(
    &mut self,
    op: Binary,
    left: &Expr,
    right: &Expr,
    span: Span,
  ) -> Result<Value> {
    // A typed operand can supply missing literal or constructor arguments.
    // Delay right-hand instructions when it supplies the hint to the left.
    let (a, b) = match related::Preview::new(self).priority(left, right) {
      std::cmp::Ordering::Greater => {
        let (code, b) = self.region(|b| b.expr(right, None))?;
        let a = self.equality_operand(left, &b.ty)?;
        self.code.extend(code);
        (a, b)
      }
      std::cmp::Ordering::Less => {
        let a = self.expr(left, None)?;
        let b = self.equality_operand(right, &a.ty)?;
        (a, b)
      }
      std::cmp::Ordering::Equal => (self.expr(left, None)?, self.expr(right, None)?),
    };
    self.binary(op, a, b, span)
  }

  pub(super) fn equality_operand(&mut self, expr: &Expr, other: &Ty) -> Result<Value> {
    let hint = matches!(
      other,
      Ty::List(_)
        | Ty::Dict(..)
        | Ty::Set(..)
        | Ty::Tuple(_)
        | Ty::Enum(..)
        | Ty::Struct(..)
        | Ty::Union(_)
    )
    .then_some(other);
    self.lower_expr(expr, Hint::Value(hint), false)
  }

  pub(super) fn structural_equality(
    &mut self,
    op: Binary,
    mut a: Value,
    mut b: Value,
    span: Span,
  ) -> Result<Value> {
    if a.ty != b.ty {
      if matches!(&a.ty, Ty::Union(ts) if fits_union(&b.ty, ts)) {
        b = self.coerce(b, Some(&a.ty), span)?;
      } else if matches!(&b.ty, Ty::Union(ts) if fits_union(&a.ty, ts)) {
        a = self.coerce(a, Some(&b.ty), span)?;
      } else {
        return Err(span.error(format!("cannot compare {} and {}", a.ty, b.ty)));
      }
    }
    if a.ty == Ty::Unit {
      return Ok(self.value(Ty::Bool, Op::Bool(op == Binary::Eq)));
    }
    let equal = self.derived_call(generated::Derived::Equal, a.ty, vec![a.reg, b.reg], span);
    Ok(if op == Binary::Ne {
      self.value(Ty::Bool, Op::Unary(Unary::Not, equal.reg))
    } else {
      equal
    })
  }
}

#[derive(Clone, Copy)]
struct Pair {
  left: Reg,
  right: Reg,
  mismatch: Reg,
  span: Span,
}

impl Builder<'_, '_> {
  pub(super) fn equality_body(&mut self, ty: &Ty, span: Span) -> Result<()> {
    let pair = Pair {
      left: self.new_reg(),
      right: self.new_reg(),
      mismatch: self.op(Op::Bool(false)),
      span,
    };
    match ty {
      Ty::List(item) => self.equal_list(pair, item)?,
      Ty::Tuple(fields) => self.equal_fields(pair, fields, 0)?,
      Ty::Struct(name, args) => {
        let fields =
          generated::fields(args, self.env.structs[name].iter().map(|(_, ty)| ty), span)?;
        self.equal_fields(pair, &fields, 0)?;
      }
      Ty::Enum(name, args) => {
        let tag = self.equal_tags(pair);
        for (id, (_, fields)) in self.env.enums[name].iter().enumerate() {
          let fields = generated::fields(args, fields, span)?;
          self.equal_case(pair, tag, id as i32, &fields)?;
        }
        self.emit(Inst::Trap("invalid enum tag"));
      }
      Ty::Union(members) => {
        let tag = self.equal_tags(pair);
        for (id, member) in members.iter().enumerate() {
          self.equal_case(pair, tag, id as i32, std::slice::from_ref(member))?;
        }
        self.emit(Inst::Trap("invalid union tag"));
      }
      _ => unreachable!(),
    }
    Ok(())
  }

  fn equal_tags(&mut self, pair: Pair) -> Reg {
    let left = self.op(Op::Field(pair.left, 0));
    let right = self.op(Op::Field(pair.right, 0));
    let same = self.op(Op::Binary(Binary::Eq, left, right));
    self.require_equal(same, pair.mismatch);
    left
  }

  fn equal_case(&mut self, pair: Pair, tag: Reg, id: i32, fields: &[Ty]) -> Result<()> {
    let id = self.op(Op::Int(id));
    let active = self.op(Op::Binary(Binary::Eq, tag, id));
    let (body, ()) = self.region(|b| b.equal_fields(pair, fields, 1))?;
    self.emit(Inst::If(active, body, vec![]));
    Ok(())
  }

  fn equal_fields(&mut self, pair: Pair, fields: &[Ty], offset: u32) -> Result<()> {
    for (i, ty) in fields.iter().enumerate() {
      let slot = offset + i as u32;
      let a = self.value(ty.clone(), Op::Field(pair.left, slot));
      let b = self.value(ty.clone(), Op::Field(pair.right, slot));
      let equal = self.equal_component(a, b, pair.span)?;
      if i + 1 == fields.len() {
        // Preserve the tail call for a recursive final field.
        self.emit(Inst::Return(equal));
        return Ok(());
      }
      self.require_equal(equal, pair.mismatch);
    }
    let yes = self.op(Op::Bool(true));
    self.emit(Inst::Return(yes));
    Ok(())
  }

  fn equal_list(&mut self, pair: Pair, elem: &Ty) -> Result<()> {
    let a = self.op(Op::Length(pair.left));
    let b = self.op(Op::Length(pair.right));
    let same = self.op(Op::Binary(Binary::Eq, a, b));
    self.require_equal(same, pair.mismatch);
    let index = self.op(Op::Int(0));
    let one = self.op(Op::Int(1));
    let (body, ()) = self.region(|builder| {
      let end = builder.op(Op::Binary(Binary::Eq, index, a));
      builder.emit(Inst::If(end, vec![Inst::Break], vec![]));
      let left = builder.value(elem.clone(), Op::Index(pair.left, index));
      let right = builder.value(elem.clone(), Op::Index(pair.right, index));
      let same = builder.equal_component(left, right, pair.span)?;
      builder.require_equal(same, pair.mismatch);
      builder.emit(Inst::Set(index, Op::Binary(Binary::Add, index, one)));
      Ok(())
    })?;
    self.emit(Inst::Loop(body));
    self.emit(Inst::Return(same));
    Ok(())
  }

  fn equal_component(&mut self, a: Value, b: Value, span: Span) -> Result<Reg> {
    if matches!(a.ty, Ty::Function(..) | Ty::Param(_)) {
      return Err(
        span
          .error(format!("cannot compare a component of type {}", a.ty))
          .help("Compare selected fields or supply an explicit comparison function."),
      );
    }
    Ok(self.binary(Binary::Eq, a, b, span)?.reg)
  }

  fn require_equal(&mut self, same: Reg, mismatch: Reg) {
    self.emit(Inst::If(same, vec![], vec![Inst::Return(mismatch)]));
  }
}
