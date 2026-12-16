//! Direct consumers keep the traversal plan until they need a row.
//! Callback expressions run before the first item, including on empty inputs.

use super::*;

impl Builder<'_, '_> {
  pub(super) fn query_arity(name: &str) -> Option<usize> {
    match name {
      "len" | "sum" => Some(1),
      "get" | "map" | "filter" | "any" | "all" => Some(2),
      "fold" => Some(3),
      _ => None,
    }
  }

  pub(super) fn query_call(
    &mut self,
    name: &Ident,
    method: bool,
    prefix: Option<&Expr>,
    args: &[Expr],
    span: Span,
  ) -> Result<Value> {
    let required = Self::query_arity(&name.value).unwrap();
    let count = args.len() + usize::from(prefix.is_some());
    if !method {
      arity(span, count, required)?;
    }
    let (first, args) = match prefix {
      Some(receiver) => (receiver, args),
      None => args.split_first().unwrap(),
    };
    let input = self.input(first, None)?;
    if method {
      if let Input::Value(base) = &input
        && let Some(field) = self.callable_field(base, name)
      {
        return self.invoke(field, vec![], name.span, None, args, span);
      }
      arity(span, count, required)?;
    }
    let name = name.value.as_str();
    let input = match (name, input) {
      ("len", Input::Value(seq)) if matches!(seq.ty, Ty::Set(..) | Ty::Dict(..)) => {
        return Ok(self.value(Ty::I32, Op::Length(seq.reg)));
      }
      ("get", Input::Value(seq)) if matches!(seq.ty, Ty::Dict(..)) => {
        return self.collection_method(name, seq, args, span);
      }
      (_, input) => input,
    };
    let rows = self.prepare_rows(input, span)?;
    let elem = &rows.elem;
    match name {
      "len" => Ok(Value {
        ty: Ty::I32,
        reg: rows.length,
      }),
      "get" => {
        let idx = self.expr(&args[0], Some(&Ty::I32))?;
        self.row_at(rows, idx.reg, true)
      }
      "map" | "filter" => {
        let predicate = name == "filter";
        let (func, out) = self.callback(
          &args[0],
          std::slice::from_ref(elem),
          predicate.then_some(Ty::Bool),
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
      "any" | "all" => {
        let (func, _) = self.callback(&args[0], std::slice::from_ref(elem), Some(Ty::Bool))?;
        let all = name == "all";
        let result = self.value(Ty::Bool, Op::Bool(all));
        self.for_rows(rows, |b, row| {
          let item = row.register(b);
          b.emit(Inst::Set(result.reg, Op::Invoke(func, vec![item])));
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
      "fold" => {
        let init = self.expr(&args[0], None)?;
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
      "sum" => {
        let Some(kind) = elem.scalar().filter(|k| k.numeric()) else {
          return Err(span.error("sum requires numeric elements"));
        };
        let acc = self.literal(kind.default_value());
        self.for_rows(rows, |b, row| {
          let item = row.into_value(b);
          let next = b.binary(Binary::Add, acc.clone(), item, span)?;
          b.emit(Inst::Set(acc.reg, Op::Copy(next.reg)));
          Ok(())
        })?;
        Ok(acc)
      }
      _ => unreachable!(),
    }
  }
}
