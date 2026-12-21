//! Preserve individual field types through tuple addition and repetition.

use super::*;

// A sum of fresh tuple literals can be checked and packed as a single
// literal. A stored tuple, a call or a block ends that context. Unit
// still has zero fields and cannot participate in addition.
pub(super) fn pack_width(expr: &ExprKind) -> Option<usize> {
  match expr {
    ExprKind::Tuple(fields) => Some(fields.len()),
    ExprKind::Binary(Binary::Add, a, b) => {
      let left = pack_width(&a.value)?;
      let right = pack_width(&b.value)?;
      (left > 0 && right > 0).then_some(left + right)
    }
    _ => None,
  }
}

// Visit each run of literal fields in source order. An ordinary tuple
// needs no allocation. Leave every nested tuple inside its own field.
pub(super) fn literal_fields(expr: &Expr) -> impl Iterator<Item = &Expr> {
  let mut current = Some(expr);
  let mut rest = Vec::new();
  std::iter::from_fn(move || {
    let mut part = current.take().or_else(|| rest.pop())?;
    loop {
      match &part.value {
        ExprKind::Tuple(fields) => return Some(fields),
        ExprKind::Binary(Binary::Add, a, b) => {
          rest.push(b.as_ref());
          part = a;
        }
        // A static count is a literal or a name. Only the other
        // operand can be a tuple literal, sum or product.
        ExprKind::Binary(Binary::Mul, a, b) => {
          part = if matches!(a.value, ExprKind::Tuple(_) | ExprKind::Binary(..)) {
            a
          } else {
            b
          };
        }
        _ => unreachable!("expected tuple literals"),
      }
    }
  })
  .flatten()
}

// An overloaded call is resolved independently. Until then its
// contribution to a successful addition is at least one field.
#[derive(Clone, Copy)]
pub(super) enum Width {
  Exact(usize),
  AtLeast(usize),
}

impl Width {
  pub(super) fn plus(self, other: Self) -> Option<Self> {
    use Width::*;
    Some(match (self, other) {
      (Exact(a), Exact(b)) => Exact(a.checked_add(b)?),
      (Exact(a) | AtLeast(a), Exact(b) | AtLeast(b)) => AtLeast(a.checked_add(b)?),
    })
  }

  fn split(self, other: Self, width: usize) -> Option<usize> {
    use Width::*;
    match (self, other) {
      (Exact(a), Exact(b)) if width == a.checked_add(b)? => Some(a),
      (Exact(a), AtLeast(b)) if width >= a.checked_add(b)? => Some(a),
      (AtLeast(a), Exact(b)) if width >= a.checked_add(b)? => Some(width - b),
      _ => None,
    }
  }
}

impl Builder<'_, '_> {
  fn tuple_operands(&self, left: &Expr, right: &Expr, expected: Option<&Ty>) -> Option<(Ty, Ty)> {
    match expected? {
      Ty::Tuple(_) => {}
      Ty::Union(ts) if ts.iter().any(|ty| matches!(ty, Ty::Tuple(_))) => {}
      _ => return None,
    }
    // An unknown expression could exit instead of yielding a tuple.
    // Do not let that change the other operand's default type.
    let a = related::Preview::new(self).tuple_width(left)?;
    let b = related::Preview::new(self).tuple_width(right)?;
    let (fields, split) = context::unique(expected, |ty| {
      let Ty::Tuple(fields) = ty else { return None };
      Some((fields, a.split(b, fields.len())?))
    })?;
    Some((
      Ty::Tuple(fields[..split].to_vec()),
      Ty::Tuple(fields[split..].to_vec()),
    ))
  }

  pub(super) fn concat_tuples(&mut self, a: Value, b: Value, span: Span) -> Result<Value> {
    let (Ty::Tuple(mut fields), Ty::Tuple(suffix)) = (a.ty, b.ty) else {
      unreachable!("two tuple operands")
    };
    let op = Op::TupleConcat {
      left: a.reg,
      right: b.reg,
      left_width: fields.len() as u32,
      right_width: suffix.len() as u32,
    };
    fields.extend(suffix);
    let result = Ty::Tuple(fields);
    TypeSize::default().include(&result, span)?;
    Ok(self.value(result, op))
  }
}

// Repetition is part of the result type. Read constants in the same
// lexical scope as a value expression. A local binding is dynamic.
impl Builder<'_, '_> {
  // Clamp nonpositive counts to zero and oversized counts to the largest
  // machine word. Both remain outside the supported range.
  pub(super) fn tuple_count(&self, count: &Expr) -> Option<usize> {
    use ExprKind as E;
    let value = match &count.value {
      E::Int(n) => return Some(usize::try_from((*n).max(0)).unwrap_or(usize::MAX)),
      E::Literal(value) => value,
      E::Var(name) if !self.vars.contains_key(name.local_key().as_ref()) => {
        self.env.constant(name)?
      }
      E::Unary(Unary::Neg, e) if matches!(e.value, E::Int(_) | E::Literal(Constant::Int(_))) => {
        return Some(0);
      }
      _ => return None,
    };
    match value {
      Constant::I32(n) => Some((*n).max(0) as usize),
      Constant::Int(n) if n < &0.into() => Some(0),
      Constant::Int(n) => Some(usize::try_from(n).unwrap_or(usize::MAX)),
      _ => None,
    }
  }

  pub(super) fn static_product<'e>(
    &self,
    left: &'e Expr,
    right: &'e Expr,
  ) -> Option<(&'e Expr, &'e Expr, usize)> {
    if let Some(n) = self.tuple_count(right) {
      Some((left, right, n))
    } else {
      Some((right, left, self.tuple_count(left)?))
    }
  }

  // A consumer sees one field per output position. A product copies
  // references, so only its source fields are checked.
  pub(super) fn tuple_literal_width(&self, expr: &Expr) -> Option<usize> {
    use ExprKind as E;
    match &expr.value {
      E::Tuple(fields) => Some(fields.len()),
      E::Binary(Binary::Add, a, b) => {
        let a = self.tuple_literal_width(a)?;
        let b = self.tuple_literal_width(b)?;
        if a == 0 || b == 0 {
          return None;
        }
        a.checked_add(b)
      }
      E::Binary(Binary::Mul, a, b) => {
        let (source, _, count) = self.static_product(a, b)?;
        let width = self.tuple_literal_width(source)?;
        if width == 0 || count == 0 {
          return None;
        }
        width.checked_mul(count)
      }
      _ => None,
    }
  }

  pub(super) fn tuple_addition(
    &mut self,
    left: &Expr,
    right: &Expr,
    hint: Hint<'_>,
    span: Span,
  ) -> Option<Result<Value>> {
    let (prefix, suffix);
    let (first, second) = match hint {
      Hint::TupleItems(_) | Hint::Select(..) | Hint::Shape(Ty::Tuple(_)) => {
        let a = self.tuple_literal_width(left)?;
        let b = self.tuple_literal_width(right)?;
        if a == 0 || b == 0 {
          return None;
        }
        match hint {
          Hint::Select(Selector::Field(i), next) if i < a => {
            (Hint::Select(Selector::Field(i), next), Hint::Value(None))
          }
          Hint::Select(Selector::Field(i), next) if i - a < b => (
            Hint::Value(None),
            Hint::Select(Selector::Field(i - a), next),
          ),
          Hint::Select(Selector::Index, _) | Hint::TupleItems(_) => (hint, hint),
          Hint::Shape(Ty::Tuple(fields)) if a.checked_add(b)? == fields.len() => {
            prefix = Ty::Tuple(fields[..a].to_vec());
            suffix = Ty::Tuple(fields[a..].to_vec());
            (Hint::data(&prefix), Hint::data(&suffix))
          }
          _ => return None,
        }
      }
      _ => {
        (prefix, suffix) = self.tuple_operands(left, right, hint.known())?;
        (Hint::Value(Some(&prefix)), Hint::Value(Some(&suffix)))
      }
    };
    // A call of unknown width can return a receiver whose `add` method
    // produces this tuple. Keep the hint for literal fields, but check
    // the actual receiver before requiring a tuple prefix.
    let prefix_hint = matches!(first, Hint::Value(Some(Ty::Tuple(_))));
    let lhs = if prefix_hint {
      self.lower_expr(left, first, false)
    } else {
      self.expr_at(left, first, false)
    };
    Some(lhs.and_then(|mut a| {
      if prefix_hint {
        if let Some(add) = self.env.operator(&a.ty, "add", span)? {
          return add.call(self, &a, right);
        }
        a = self.coerce(a, first.known(), left.span)?;
      }
      let b = self.expr_at(right, second, false)?;
      self.binary(Binary::Add, a, b, span)
    }))
  }

  // Context for a product goes to the written source only. Each
  // position needs the same type in every copy, even in a union.
  pub(super) fn tuple_product(
    &mut self,
    left: &Expr,
    right: &Expr,
    hint: Hint<'_>,
  ) -> Option<Result<Value>> {
    if !matches!(
      hint,
      Hint::Value(Some(Ty::Tuple(_) | Ty::Union(_)))
        | Hint::Shape(Ty::Tuple(_))
        | Hint::Select(..)
        | Hint::TupleItems(_)
    ) {
      return None;
    }
    let (source, times, count) = self.static_product(left, right)?;
    if count == 0 {
      return None;
    }
    let width = match hint {
      Hint::Value(_) => {
        let Width::Exact(width) = related::Preview::new(self).tuple_width(source)? else {
          return None;
        };
        width
      }
      _ => self.tuple_literal_width(source)?,
    };
    if width == 0 {
      return None;
    }
    let total = width.checked_mul(count)?;
    let prefix;
    let hint = match hint {
      Hint::Select(Selector::Field(i), next) if i < total => {
        Hint::Select(Selector::Field(i % width), next)
      }
      Hint::Select(Selector::Index, _) | Hint::TupleItems(_) => hint,
      Hint::Value(Some(ty)) | Hint::Shape(ty) => {
        let fields = context::unique(Some(ty), |ty| {
          let Ty::Tuple(fields) = ty else {
            return None;
          };
          if fields.len() != total {
            return None;
          }
          let first = &fields[..width];
          fields[width..]
            .chunks(width)
            .all(|copy| copy == first)
            .then_some(first)
        })?;
        prefix = Ty::Tuple(fields.to_vec());
        if matches!(hint, Hint::Shape(_)) {
          Hint::data(&prefix)
        } else {
          Hint::Value(Some(&prefix))
        }
      }
      _ => return None,
    };
    Some(self.expr_at(source, hint, false).and_then(|value| {
      if value.ty == Ty::Never {
        Ok(value)
      } else {
        self.repeat_tuple(value, times, None)
      }
    }))
  }

  pub(super) fn repeat_tuple(
    &mut self,
    value: Value,
    times: &Expr,
    load: Option<(usize, Reg)>,
  ) -> Result<Value> {
    let count = match self.tuple_count(times) {
      None => return Err(times.span.error("tuple repetition needs an integer literal or a named constant")
        .help("The count fixes the tuple width. Try `[pair] * n` or, for fields of one type, `list(pair) * n`.")),
      Some(0) => return Err(times.span.error("tuple repetition needs a positive count")
        .help("Empty parentheses are unit. Use a list when the result may be empty.")),
      Some(n) => n,
    };
    if load.is_none()
      && let Some(facts) = &mut self.generated.inspection
    {
      let ty = match &times.value {
        ExprKind::Var(name) => Ty::from(self.env.constant(name).unwrap().kind()),
        ExprKind::Literal(value) => Ty::from(value.kind()),
        ExprKind::Int(n) => Ty::from(integer(*n, None, times.span)?.kind()),
        _ => unreachable!("positive static tuple count"),
      };
      facts.typed(times, &ty, self.generics);
    }
    // A literal or a constant has exactly one pure load. If the type
    // was discovered by checking both operands, discard that load now.
    if let Some((index, reg)) = load
      && let Some(Inst::Set(target, Op::Int(_) | Op::Scalar(Constant::Int(_)))) =
        self.code.get(index)
      && *target == reg
    {
      self.code.remove(index);
    }
    if count == 1 {
      return Ok(value);
    }
    let Ty::Tuple(fields) = &value.ty else {
      unreachable!("tuple operand")
    };
    let result = repeated(&value.ty, count, times.span)?;
    let op = Op::TupleRepeat {
      source: value.reg,
      width: fields.len() as u32,
      count: count as u32,
    };
    Ok(self.value(result, op))
  }
}

// Check the full expanded type before allocating any repeated fields.
// This also bounds the type preview for expressions with huge counts.
pub(super) fn repeated(source: &Ty, count: usize, span: Span) -> Result<Ty> {
  let Ty::Tuple(fields) = source else {
    unreachable!("tuple operand")
  };
  TypeSize::tuple_copies(source, count, span)?;
  let mut result = Vec::with_capacity(fields.len() * count);
  for _ in 0..count {
    result.extend_from_slice(fields);
  }
  Ok(Ty::Tuple(result))
}
