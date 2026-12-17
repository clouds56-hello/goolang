//! Direct consumers keep the traversal plan until they need a row.
//! Callback expressions run before the first item, including on empty inputs.

use super::*;
use crate::check::traversal::Rows;
use goo_runtime::Kind;

impl Builder<'_, '_> {
  pub(in crate::check) fn query_arity(name: &str) -> Option<(usize, usize)> {
    match name {
      "len" | "first" | "last" | "try_collect" => Some((1, 1)),
      "sum" | "any" | "all" => Some((1, 2)),
      "get" | "take" | "drop" | "step_by" | "find_first" | "position" | "find_map"
      | "filter_map" | "try_map" => Some((2, 2)),
      "fold" | "try_fold" => Some((3, 3)),
      _ => Self::outcome_arity(name).map(|count| (count, count)),
    }
  }

  pub(super) fn query_call(
    &mut self,
    name: &Ident,
    prefix: Option<&Expr>,
    args: &[Expr],
    expected: Option<&Ty>,
    span: Span,
  ) -> Result<Input> {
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
    let method = prefix.is_some() || (!args.is_empty() && self.env.has_method(name));
    if !method {
      check_arity()?;
    }
    let written = args;
    let (first, args) = match prefix {
      Some(receiver) => (receiver, args),
      None => args.split_first().unwrap(),
    };
    let hint = match (&first.value, name.value.as_str()) {
      (_, "first" | "last" | "get" | "find_first") => context::iterable_element(expected, true),
      (_, "take" | "drop" | "step_by" | "filter") => context::iterable_element(expected, false),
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
          | "any" | "all",
          [arg],
        ) if hint.is_none() => self.callback_input(arg),
        ("try_collect", []) => context::collected_item(expected),
        ("fold" | "try_fold", [_, step]) => self.reducer_input(step, 1),
        _ => None,
      };
      let elem = self.prelude_hint(first, name, prefix, hint.or(typed.as_ref()));
      self.input(first, elem)?
    };
    if method {
      if let Input::Value(base) = &input
        && let Some(result) = self.member_call(base, prefix, name, written, expected, span)?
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
    let input = match (name, input) {
      ("len", Input::Value(seq)) if matches!(seq.ty, Ty::Set(..) | Ty::Dict(..)) => {
        return Ok(Input::Value(self.value(Ty::I32, Op::Length(seq.reg))));
      }
      ("get", Input::Value(seq)) if matches!(seq.ty, Ty::Dict(..)) => {
        return self
          .collection_method(name, seq, args, span)
          .map(Input::Value);
      }
      (_, input) => input,
    };
    let rows = self.prepare_rows(input, span)?;
    if name == "step_by" {
      return self.sampled_window(rows, &args[0], span);
    }
    if matches!(name, "take" | "drop") {
      return self.counted_window(rows, &args[0], name == "take", span);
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
      "get" => {
        let idx = self.expr(&args[0], Some(&Ty::I32))?;
        self.row_at(rows, idx.reg, true)
      }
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
      "fold" => {
        let seed_hint = self.reducer_input(&args[1], 0);
        let seed_ty = seed_hint
          .as_ref()
          .or_else(|| expected.filter(|ty| !matches!(ty, Ty::Union(_))));
        let init = self.expr(&args[0], seed_ty)?;
        let (func, _) = self.callback(
          &args[1],
          &[init.ty.clone(), elem.clone()],
          Some(init.ty.clone()),
        )?;
        let acc = self.value(init.ty, Op::Copy(init.reg));
        self.for_rows(rows, |b, row| {
          let item = row.register(b);
          b.emit(Inst::Set(acc.reg, Op::Invoke(func, vec![acc.reg, item])));
          Ok(())
        })?;
        Ok(acc)
      }
      "sum" => self.sum(rows, args.first(), span),
      _ => unreachable!(),
    }
  }

  fn quantify(
    &mut self,
    name: &str,
    rows: Rows,
    predicate: Option<&Expr>,
    span: Span,
  ) -> Result<Value> {
    let all = name == "all";
    if predicate.is_none()
      && let Some(seq) = rows.range()
    {
      return Ok(self.range_truth(seq, &rows, all));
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
