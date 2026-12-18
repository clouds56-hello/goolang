//! Direct consumers keep the traversal plan until they need a row.
//! Callback expressions run before the first item, including on empty inputs.

use super::*;
use crate::check::traversal::{Row, Rows};
use goo_runtime::Kind;

impl Builder<'_, '_> {
  pub(in crate::check) fn query_arity(name: &str) -> Option<(usize, usize)> {
    match name {
      "len" | "first" | "last" | "try_collect" | "unzip" => Some((1, 1)),
      "sum" | "any" | "all" => Some((1, 2)),
      "take" | "drop" | "take_while" | "drop_while" | "step_by" | "find_first" | "position"
      | "find_map" | "filter_map" | "try_map" | "reduce" => Some((2, 2)),
      "fold" | "try_fold" | "scan" => Some((3, 3)),
      _ => Self::outcome_arity(name).map(|count| (count, count)),
    }
  }

  pub(super) fn query_call(&mut self, call: &Call<'_>, context: Hint<'_>) -> Result<Input> {
    let Call {
      name,
      prefix,
      args,
      span,
      ..
    } = *call;
    let expected = context.known();
    let (min, max) = Self::query_arity(&name.value).unwrap();
    let count = args.len() + usize::from(prefix.is_some());
    let check_arity = || {
      if min == max {
        arity(span, count, min)
      } else if (min..=max).contains(&count) {
        Ok(())
      } else {
        Err(span.error(format!(
          "{} expects {min} or {max} arguments, found {count}",
          name.value
        )))
      }
    };
    let method = call.member;
    if !method {
      check_arity()?;
    }
    let (first, args) = match prefix {
      Some(receiver) => (receiver, args),
      None => args.split_first().unwrap(),
    };
    let hint = match (&first.value, name.value.as_str()) {
      (_, "first" | "last" | "find_first" | "reduce") => context::iterable_element(expected, true),
      (_, "take" | "drop" | "take_while" | "drop_while" | "step_by" | "filter") => {
        context::iterable_element(context.shape(), false)
      }
      (ExprKind::List(items), "any" | "all") if items.is_empty() && args.is_empty() => {
        Some(&Ty::Bool)
      }
      (ExprKind::List(items), "sum") if items.is_empty() => Some(&Ty::I32),
      _ => None,
    };
    let input = if let Some(ty) = self.outcome_hint(&name.value, first, args.first(), expected) {
      Input::Value(self.lower_expr(first, Hint::Value(Some(&ty)), false)?)
    } else {
      // Pass a known callback input through the same path as the result
      // context, including into a zip, a reversal or a nested empty list.
      let typed = match (name.value.as_str(), args) {
        (
          "map" | "filter" | "try_map" | "find_first" | "position" | "find_map" | "filter_map"
          | "take_while" | "drop_while" | "any" | "all",
          [arg],
        ) if hint.is_none() => self.callback_input(arg),
        ("try_collect", []) => context::collected_item(expected),
        ("unzip", []) => context::unzip_row(context.shape()),
        ("fold" | "try_fold" | "scan", [_, step]) => self.reducer_input(step, 1),
        ("reduce", [step]) if hint.is_none() => {
          related::Preview::new(self).reduce_item(step, &related::Scope::new())
        }
        _ => None,
      };
      let elem = call.prelude_hint(hint.or(typed.as_ref()));
      self.input(first, elem)?
    };
    if method {
      if let Input::Value(base) = &input
        && let Some(result) = self.member_call(base, call, expected)?
      {
        return Ok(Input::Value(result));
      }
      check_arity()?;
    }
    let name = name.value.as_str();
    let outcome_method = match name {
      "map" | "filter" => matches!(&input, Input::Value(base) if base.ty.outcome().is_some()),
      _ => Self::outcome_arity(name).is_some(),
    };
    if outcome_method {
      return self
        .outcome_call(name, input, args, expected, span)
        .map(Input::Value);
    }
    // Length is available even when the fields have different types.
    if name == "len"
      && let Input::Value(seq) = &input
      && matches!(seq.ty, Ty::Tuple(_) | Ty::Set(..) | Ty::Dict(..))
    {
      return Ok(Input::Value(self.value(Ty::I32, seq.sequence_length())));
    }
    let rows = self.prepare_rows(input, span)?;
    if name == "step_by" {
      return self.sampled_window(rows, &args[0], span);
    }
    if matches!(name, "take" | "drop") {
      return self.counted_window(rows, &args[0], name == "take", span);
    }
    if matches!(name, "take_while" | "drop_while") {
      return self.predicate_window(rows, &args[0], name == "take_while", span);
    }
    self
      .consume_rows(name, rows, args, expected, span)
      .map(Input::Value)
  }

  fn consume_rows(
    &mut self,
    name: &str,
    rows: Rows,
    args: &[Expr],
    expected: Option<&Ty>,
    span: Span,
  ) -> Result<Value> {
    let elem = &rows.elem;
    match name {
      "len" => Ok(Value {
        ty: Ty::I32,
        reg: rows.length,
      }),
      "first" | "last" => self.endpoint(rows, name == "last"),
      "unzip" => self.unzip_rows(rows, span),
      "find_first" | "position" | "find_map" | "filter_map" => {
        self.search_rows(name, rows, &args[0], expected)
      }
      "try_map" | "try_collect" => self.try_collect_rows(rows, args.first(), expected, span),
      "try_fold" => self.try_fold_rows(rows, &args[0], &args[1], expected),
      "map" | "filter" => {
        let predicate = name == "filter";
        let (func, out) = self.callback(
          &args[0],
          std::slice::from_ref(elem),
          if predicate {
            Some(Ty::Bool)
          } else {
            context::iterable_element(expected, false).cloned()
          },
        )?;
        let capacity = if predicate {
          self.op(Op::Int(0))
        } else {
          rows.length
        };
        let dest = self.value(
          Ty::list(if predicate { elem.clone() } else { out }),
          Op::ListWithCapacity(capacity),
        );
        self.for_rows(rows, |b, row| {
          let item = row.register(b);
          let result = b.op(Op::Invoke(func, vec![item]));
          if predicate {
            let save = Inst::Set(dest.reg, Op::GrowList(dest.reg, item));
            b.emit(Inst::If(result, vec![save], vec![]));
          } else {
            b.emit(Inst::Push(dest.reg, result));
          }
          Ok(())
        })?;
        Ok(dest)
      }
      "any" | "all" => self.quantify(name, rows, args.first(), span),
      "reduce" => self.reduce_rows(rows, &args[0]),
      "fold" | "scan" => self.fold_rows(rows, &args[0], &args[1], expected, name == "scan"),
      "sum" => self.sum(rows, args.first(), span),
      _ => unreachable!(),
    }
  }

  fn unzip_rows(&mut self, rows: Rows, span: Span) -> Result<Value> {
    let columns = rows.elem.column_lists().ok_or_else(|| {
      span
        .error(format!(
          "unzip requires tuple elements, found {}",
          rows.elem
        ))
        .help("Pass a sequence of tuples, such as `pairs` or `d.items()`.")
    })?;
    let width = columns.len();
    let ty = Ty::Tuple(columns);
    TypeSize::default().include(&ty, span)?;

    // Reserve space for the complete result before visiting any row.
    // Divide the budget so a large row count cannot overflow a product.
    let limit = self.op(Op::Int(list_ops::MAX_LIST_EXPANSION / width as i32));
    let too_long = self.op(Op::Binary(Binary::Gt, rows.length, limit));
    self.emit(Inst::If(
      too_long,
      vec![Inst::Trap("unzipped columns exceed the list element limit")],
      vec![],
    ));
    let lists: Vec<_> = (0..width)
      .map(|_| self.op(Op::ListWithCapacity(rows.length)))
      .collect();
    self.for_rows(rows, |b, row| {
      // A direct zip or enumerate already exposes each column.
      // A stored tuple needs one read per field.
      for (index, &list) in lists.iter().enumerate() {
        let item = match &row {
          Row::Tuple(_, parts, _) => parts[index].register(b),
          Row::Item(value) => b.op(Op::Field(value.reg, index as u32)),
        };
        b.emit(Inst::Push(list, item));
      }
      Ok(())
    })?;
    Ok(self.value(ty, Op::Pack(lists)))
  }

  fn fold_rows(
    &mut self,
    rows: Rows,
    start: &Expr,
    step: &Expr,
    expected: Option<&Ty>,
    scan: bool,
  ) -> Result<Value> {
    let seed_hint = self.reducer_input(step, 0);
    let seed_ty = seed_hint.as_ref().or_else(|| {
      if scan {
        context::iterable_element(expected, false)
      } else {
        expected.filter(|ty| !matches!(ty, Ty::Union(_)))
      }
    });
    let init = self.expr(start, seed_ty)?;
    let (func, _) = self.callback(
      step,
      &[init.ty.clone(), rows.elem.clone()],
      Some(init.ty.clone()),
    )?;
    let acc = self.value(init.ty, Op::Copy(init.reg));
    let history = scan.then(|| self.scan_list(rows.length, &acc));
    self.for_rows(rows, |b, row| {
      let item = row.register(b);
      b.emit(Inst::Set(acc.reg, Op::Invoke(func, vec![acc.reg, item])));
      if let Some(list) = &history {
        b.emit(Inst::Push(list.reg, acc.reg));
      }
      Ok(())
    })?;
    Ok(history.unwrap_or(acc))
  }

  fn scan_list(&mut self, length: Reg, seed: &Value) -> Value {
    // Reserve the seed slot only after checking the original length.
    // A compact range may already have i32::MAX items.
    let limit = self.op(Op::Int(list_ops::MAX_LIST_EXPANSION));
    let too_long = self.op(Op::Binary(Binary::Ge, length, limit));
    self.emit(Inst::If(
      too_long,
      vec![Inst::Trap("scan result exceeds the list element limit")],
      vec![],
    ));
    let one = self.op(Op::Int(1));
    let capacity = self.op(Op::Binary(Binary::Add, length, one));
    let list = self.value(Ty::list(seed.ty.clone()), Op::ListWithCapacity(capacity));
    self.emit(Inst::Push(list.reg, seed.reg));
    list
  }

  fn reduce_rows(&mut self, rows: Rows, step: &Expr) -> Result<Value> {
    let elem = rows.elem.clone();
    let (combine, _) = self.callback(step, &[elem.clone(), elem.clone()], Some(elem.clone()))?;
    // Give the accumulator a root before entering the loop. Even unit,
    // false and None are valid first items, so track presence separately.
    let acc = self.op(Op::Unit);
    let seen = self.op(Op::Bool(false));
    self.for_rows(rows, |b, row| {
      let item = row.register(b);
      b.emit(Inst::If(
        seen,
        vec![Inst::Set(acc, Op::Invoke(combine, vec![acc, item]))],
        vec![
          Inst::Set(acc, Op::Copy(item)),
          Inst::Set(seen, Op::Bool(true)),
        ],
      ));
      Ok(())
    })?;
    self.optional(seen, elem, |_| Ok(acc))
  }

  fn quantify(
    &mut self,
    name: &str,
    rows: Rows,
    predicate: Option<&Expr>,
    span: Span,
  ) -> Result<Value> {
    let all = name == "all";
    if predicate.is_none() {
      // The source and all its arguments have run. Each tuple row
      // is nonempty, regardless of the values in its fields.
      if matches!(rows.elem, Ty::Tuple(_)) {
        return Ok(if all {
          self.value(Ty::Bool, Op::Bool(true))
        } else {
          self.nonempty(rows.length)
        });
      }
      if let Some(seq) = rows.range() {
        return Ok(self.range_truth(seq, &rows, all));
      }
    }
    let func = predicate
      .map(|expr| self.callback(expr, std::slice::from_ref(&rows.elem), Some(Ty::Bool)))
      .transpose()?;
    let result = self.value(Ty::Bool, Op::Bool(all));
    self.for_rows(rows, |b, row| {
      let test = match func {
        Some((f, _)) => Op::Invoke(f, vec![row.register(b)]),
        None => {
          let item = row.into_value(b);
          let ty = item.ty.clone();
          let value = b.truth(item, span).map_err(|_| {
            span
              .error(format!(
                "{name} needs a predicate for elements of type {ty}"
              ))
              .help("Supply a function that returns bool.")
          })?;
          Op::Copy(value.reg)
        }
      };
      b.emit(Inst::Set(result.reg, test));
      let done = if all {
        b.op(Op::Unary(Unary::Not, result.reg))
      } else {
        result.reg
      };
      b.emit(Inst::If(done, vec![Inst::Break], vec![]));
      Ok(())
    })?;
    Ok(result)
  }

  fn sum(&mut self, rows: Rows, start: Option<&Expr>, span: Span) -> Result<Value> {
    let Some(kind) = rows.elem.scalar().filter(|k| k.numeric()) else {
      return Err(span.error("sum requires numeric elements"));
    };
    let acc = if let Some(start) = start {
      let initial = self.expr(start, None)?;
      let Some(seed) = initial.ty.scalar().filter(|k| k.numeric()) else {
        return Err(
          start
            .span
            .error(format!("sum needs a numeric start, found {}", initial.ty)),
        );
      };
      let promoted = Primitive::new(Operation::Add, seed, Some(kind))
        .result()
        .unwrap();
      // Widen before visiting the first item so empty and nonempty
      // inputs have the same representation. Never overwrite a binding.
      if promoted == seed {
        self.value(initial.ty, Op::Copy(initial.reg))
      } else {
        let convert = match promoted {
          Kind::Int => Operation::ToInt,
          Kind::Float => Operation::ToFloat,
          Kind::Complex => Operation::ToComplex,
          _ => unreachable!("numeric promotion never narrows"),
        };
        self.primitive(convert, initial, None, start.span)?
      }
    } else {
      self.literal(kind.default_value())
    };
    if let Some(seq) = rows.range() {
      match acc.ty {
        Ty::I32 => return Ok(self.fixed_range_sum(seq, &rows, acc)),
        Ty::Int => return self.wide_range_sum(seq, &rows, acc, span),
        _ => {}
      }
    }
    self.for_rows(rows, |b, row| {
      let item = row.into_value(b);
      let next = b.binary(Binary::Add, acc.clone(), item, span)?;
      b.emit(Inst::Set(acc.reg, Op::Copy(next.reg)));
      Ok(())
    })?;
    Ok(acc)
  }
}
