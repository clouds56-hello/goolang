//! Set predicates accept any iterable with the same key type. Keep
//! dictionaries and compact ranges available for direct lookups.
use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::check) enum SetRelation {
  Subset,
  Superset,
  Disjoint,
}

impl SetRelation {
  pub(in crate::check) fn named(name: &str) -> Option<Self> {
    match name {
      "issubset" => Some(Self::Subset),
      "issuperset" => Some(Self::Superset),
      "isdisjoint" => Some(Self::Disjoint),
      _ => None,
    }
  }
}

fn element(input: &Input, span: Span) -> Result<&Ty> {
  match input {
    Input::Rows(rows) => Ok(&rows.elem),
    Input::Value(value) if value.ty == Ty::Never => Ok(&value.ty),
    Input::Value(value) => value
      .ty
      .key_hint()
      .or_else(|| value.ty.sequence_element())
      .ok_or_else(|| span.error(format!("expected an iterable, found {}", value.ty))),
  }
}

impl Builder<'_, '_> {
  pub(super) fn set_predicate(
    &mut self,
    call: &Call<'_>,
    relation: SetRelation,
    expected: Option<&Ty>,
  ) -> Result<Value> {
    let Call {
      name,
      prefix,
      args,
      span,
      ..
    } = *call;
    let Some((first, rest)) = call.split() else {
      return Err(span.error("expected 2 arguments, found 0"));
    };
    let member = self.may_have_member(first, name, Lookup::Prelude, prefix.is_some());
    if !member {
      arity(span, 1 + rest.len(), 2)?;
    }
    // Only an incomplete set needs evidence from the second argument.
    // Check that argument once, but run it after the receiver.
    let mut saved = None;
    let hint = if !member
      && let [other] = rest
      && let Some(Ty::Set(item, frozen)) = related::Preview::new(self).receiver(first)
      && *item == Ty::Never
    {
      let (code, input) = self.region(|b| b.input(other, None))?;
      let elem = element(&input, other.span)?;
      let hint = (*elem != Ty::Never).then(|| Ty::set(elem.clone(), frozen));
      saved = Some((code, input));
      hint
    } else {
      None
    };
    let set = self.expr(first, hint.as_ref())?;
    if member {
      if let Some(result) = self.member_call(&set, prefix, name, args, expected, span)? {
        return Ok(result);
      }
      arity(span, 1 + rest.len(), 2)?;
    }
    let other = &rest[0];
    if set.ty == Ty::Never {
      if saved.is_none() {
        self.input(other, None)?;
      }
      return Ok(set);
    }
    let Ty::Set(key, _) = &set.ty else {
      return Err(first.span.error(format!(
        "`{}` requires a set or frozenset, found {}",
        name.value, set.ty
      )));
    };
    let input = match saved {
      Some((code, input)) => {
        self.code.extend(code);
        input
      }
      None => self.key_input(other, Some(key))?,
    };
    let elem = element(&input, other.span)?;
    if *elem == Ty::Never {
      return Ok(Value::never());
    }
    if elem != key.as_ref() {
      return Err(other.span.error(format!(
        "`{}` expected elements of type {key}, found {elem}",
        name.value
      )));
    }
    self.compare_members(relation, set, input, span)
  }

  fn compare_members(
    &mut self,
    relation: SetRelation,
    set: Value,
    input: Input,
    span: Span,
  ) -> Result<Value> {
    use SetRelation::*;
    let distinct_len = match &input {
      Input::Value(other) if matches!(other.ty, Ty::Set(..)) && relation != Disjoint => {
        let op = if relation == Subset {
          Binary::Le
        } else {
          Binary::Ge
        };
        return self.collection_binary(op, set, other.clone(), span);
      }
      Input::Value(other) if matches!(other.ty, Ty::Dict(..) | Ty::Set(..) | Ty::Range) => {
        Some(self.op(Op::Length(other.reg)))
      }
      Input::Rows(other) if other.range().is_some() => Some(other.length),
      _ => None,
    };
    if let Some(length) = distinct_len {
      return self.compare_distinct(relation, set, input, length, span);
    }

    // A sequence may repeat a key. Its length gives no lower bound on
    // distinct elements. For a subset test, index the sequence once.
    if relation == Subset {
      let list = match input {
        Input::Value(value) => self.collect_list(value, span)?,
        traversal => self.materialize(traversal),
      };
      let other = self.collect_table(set.ty.clone(), list.reg, span)?;
      return self.collection_binary(Binary::Le, set, other, span);
    }

    let result = self.value(Ty::Bool, Op::Bool(true));
    self.test_members(relation, result.reg, &input, &Input::Value(set), span)?;
    Ok(result)
  }

  // Sets, dictionary keys and progressions have no duplicates and
  // support direct lookup. Scan the shorter input for disjointness.
  // For containment, reject impossible sizes before preparing a loop.
  fn compare_distinct(
    &mut self,
    relation: SetRelation,
    set: Value,
    other: Input,
    length: Reg,
    span: Span,
  ) -> Result<Value> {
    let left = self.op(Op::Length(set.reg));
    let set = Input::Value(set);
    let (scan, target, op) = if relation == SetRelation::Superset {
      (&other, &set, Binary::Ge)
    } else {
      (&set, &other, Binary::Le)
    };
    let fits = self.op(Op::Binary(op, left, length));
    let disjoint = relation == SetRelation::Disjoint;
    let result = if disjoint {
      self.op(Op::Bool(true))
    } else {
      fits
    };
    let (yes, ()) = self.region(|b| b.test_members(relation, result, scan, target, span))?;
    let no = if disjoint {
      self
        .region(|b| b.test_members(relation, result, target, scan, span))?
        .0
    } else {
      vec![]
    };
    self.emit(Inst::If(fits, yes, no));
    Ok(Value {
      ty: Ty::Bool,
      reg: result,
    })
  }

  fn test_members(
    &mut self,
    relation: SetRelation,
    result: Reg,
    scan: &Input,
    target: &Input,
    span: Span,
  ) -> Result<()> {
    let rows = self.prepare_rows(scan.clone(), span)?;
    self.for_rows(rows, |b, row| {
      let key = row.into_value(b);
      let found = match target {
        Input::Value(other) => b.contains(other.clone(), key, span)?,
        Input::Rows(other) => b.contains_row(other.clone(), key, span)?,
      };
      let fail = vec![Inst::Set(result, Op::Bool(false)), Inst::Break];
      let (yes, no) = if relation == SetRelation::Disjoint {
        (fail, vec![])
      } else {
        (vec![], fail)
      };
      b.emit(Inst::If(found.reg, yes, no));
      Ok(())
    })
  }
}
