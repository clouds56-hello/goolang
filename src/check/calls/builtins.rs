use super::*;

impl Builder<'_, '_> {
  pub(super) fn builtin(name: &str) -> bool {
    primitives::builtin(name).is_some()
      || matches!(
        name,
        "print"
          | "println"
          | "assert"
          | "len"
          | "get"
          | "map"
          | "filter"
          | "fold"
          | "any"
          | "all"
          | "sum"
          | "append"
          | "dict"
          | "set"
          | "frozenset"
          | "list"
          | "keys"
          | "items"
          | "values"
          | "contains"
          | "insert"
          | "add"
          | "remove"
      )
  }

  pub(super) fn builtin_call(
    &mut self,
    name: &str,
    args: &[Expr],
    prefix: Option<Value>,
    expected: Option<&Ty>,
    span: Span,
  ) -> Result<Value> {
    if matches!(name, "print" | "println") {
      let mut values: Vec<_> = prefix.into_iter().collect();
      for arg in args {
        values.push(self.expr(arg, None)?);
      }
      for (index, value) in values.into_iter().enumerate() {
        if index > 0 {
          let space = self.op(Op::Str(" ".into()));
          self.emit(Inst::Write(space));
        }
        let text = self.stringify(value, span)?;
        self.emit(Inst::Write(text.reg));
      }
      if name == "println" {
        let newline = self.op(Op::Str("\n".into()));
        self.emit(Inst::Write(newline));
      }
      return Ok(self.unit());
    }
    let argc = args.len() + usize::from(prefix.is_some());
    if matches!(name, "list" | "dict" | "set" | "frozenset") {
      if argc > 1 {
        return Err(span.error(format!("{name} takes zero or one argument")));
      }
      return self.construct_collection(name, args.first(), prefix, expected, span);
    }
    if let Some(op) = primitives::builtin(name) {
      if argc == 0
        && let Some(kind) = primitives::constructor(name)
      {
        return Ok(self.literal(kind.default_value()));
      }
      let required = match op {
        Operation::ToComplex if argc == 2 => 2,
        Operation::FloorDiv | Operation::Pow => 2,
        _ => 1,
      };
      arity(span, argc, required)?;
      let mut args = args.iter();
      let a = match prefix {
        Some(value) => value,
        None => {
          let arg = args.next().unwrap();
          let empty = matches!(&arg.value, ExprKind::List(xs) if xs.is_empty());
          let hint = (op == Operation::ToBytes && empty).then(|| Ty::list(Ty::I32));
          self.expr(arg, hint.as_ref())?
        }
      };
      if op == Operation::ToBytes
        && let Ty::List(elem) = &a.ty
      {
        let items = match **elem {
          Ty::I32 => a.reg,
          Ty::Int => {
            let len = self.op(Op::Length(a.reg));
            let dest = self.op(Op::ListWithCapacity(len));
            self.for_elements(&a, Ty::Int, len, |b, x| {
              let byte = b.primitive(Operation::ToI32, x, None, span)?;
              b.emit(Inst::Push(dest, byte.reg));
              Ok(())
            })?;
            dest
          }
          _ => return Err(span.error("bytes requires integer elements")),
        };
        return Ok(self.value(Ty::Bytes, Op::BytesFromList(items)));
      }
      if op == Operation::ToStr {
        return self.stringify(a, span);
      }
      if op == Operation::ToBool && matches!(a.ty, Ty::List(_) | Ty::Dict(..) | Ty::Set(..)) {
        let len = self.op(Op::Length(a.reg));
        let zero = self.op(Op::Int(0));
        return Ok(self.value(Ty::Bool, Op::Binary(Binary::Ne, len, zero)));
      }
      let b = args.next().map(|e| self.expr(e, None)).transpose()?;
      return self.primitive(op, a, b, span);
    }
    let count = match name {
      "get" | "map" | "filter" | "any" | "all" | "append" => 2,
      "contains" | "add" | "remove" => 2,
      "fold" | "insert" => 3,
      _ => 1,
    };
    arity(span, argc, count)?;
    let (value, rest) = match prefix {
      Some(v) => (v, args),
      None => (self.expr(&args[0], None)?, &args[1..]),
    };
    match name {
      "assert" => {
        let test = self.coerce(value, Some(&Ty::Bool), span)?;
        self.emit(Inst::If(
          test.reg,
          vec![],
          vec![Inst::Trap("assertion failed")],
        ));
        Ok(self.unit())
      }
      "len" if matches!(value.ty, Ty::Set(..) | Ty::Dict(..)) => {
        Ok(self.value(Ty::I32, Op::Length(value.reg)))
      }
      "keys" | "values" | "items" | "contains" | "insert" | "remove" | "add" => {
        self.collection_method(name, value, rest, span)
      }
      "get" if matches!(value.ty, Ty::Dict(..)) => self.collection_method(name, value, rest, span),
      "len" => Ok(Value {
        reg: self.sequence(&value, span)?.1,
        ty: Ty::I32,
      }),
      _ => {
        let sequence = self.iterable(value, span)?;
        self.collection(name, sequence, rest, span)
      }
    }
  }

  fn stringify(&mut self, v: Value, span: Span) -> Result<Value> {
    Ok(match v.ty {
      Ty::Str => v,
      Ty::I32 => self.value(Ty::Str, Op::IntToStr(v.reg)),
      Ty::Unit => self.value(Ty::Str, Op::Str("()".into())),
      Ty::NoneType => self.value(Ty::Str, Op::Str("None".into())),
      Ty::Int | Ty::Float | Ty::Complex | Ty::Bytes => {
        return self.primitive(Operation::ToStr, v, None, span);
      }
      Ty::Bool => {
        let reg = self.new_reg();
        self.emit(Inst::If(
          v.reg,
          vec![Inst::Set(reg, Op::Str("true".into()))],
          vec![Inst::Set(reg, Op::Str("false".into()))],
        ));
        Value { reg, ty: Ty::Str }
      }
      _ => {
        return Err(
          span
            .error(format!("cannot display {}", v.ty))
            .help("Select a scalar field or use a match to format each case."),
        );
      }
    })
  }

  fn callback(&mut self, expr: &Expr, params: &[Ty], ret: Option<Ty>) -> Result<(Reg, Ty)> {
    let value = if let ExprKind::Lambda(names, body) = &expr.value {
      self.lift(names, body, Some(params), ret.clone(), expr.span)?
    } else {
      self.expr(expr, None)?
    };
    if let Ty::Function(args, result) = &value.ty
      && args == params
      && ret.as_ref().is_none_or(|ty| ty == result.as_ref())
    {
      return Ok((value.reg, (**result).clone()));
    }
    Err(expr.span.error(format!(
      "expected ({}) => {}, found {}",
      format_types(params, ", "),
      ret.map_or("_".to_owned(), |ty| ty.to_string()),
      value.ty
    )))
  }

  fn collection(&mut self, name: &str, seq: Value, args: &[Expr], span: Span) -> Result<Value> {
    let (elem, len) = self.sequence(&seq, span)?;
    match name {
      "get" => {
        let idx = self.expr(&args[0], Some(&Ty::I32))?.reg;
        let zero = self.op(Op::Int(0));
        let nonnegative = self.op(Op::Binary(Binary::Ge, idx, zero));
        let below = self.op(Op::Binary(Binary::Lt, idx, len));
        let valid = self.op(Op::Binary(Binary::BitAnd, nonnegative, below));
        let reg = self.new_reg();
        let (some, _) = self.region(|b| {
          let value = b.element(&seq, elem.clone(), idx);
          b.emit(Inst::Set(reg, Op::Pack(vec![zero, value.reg])));
          Ok(())
        })?;
        let one = self.op(Op::Int(1));
        self.emit(Inst::If(
          valid,
          some,
          vec![Inst::Set(reg, Op::Pack(vec![one]))],
        ));
        Ok(Value {
          reg,
          ty: Ty::Enum("Option".into(), vec![elem]),
        })
      }
      "map" | "filter" => {
        let predicate = name == "filter";
        let (func, out) = self.callback(
          &args[0],
          std::slice::from_ref(&elem),
          predicate.then_some(Ty::Bool),
        )?;
        let dest = self.value(
          Ty::list(if predicate { elem.clone() } else { out }),
          Op::ListWithCapacity(len),
        );
        self.for_elements(&seq, elem, len, |b, v| {
          let result = b.op(Op::Invoke(func, vec![v.reg]));
          if predicate {
            b.emit(Inst::If(result, vec![Inst::Push(dest.reg, v.reg)], vec![]));
          } else {
            b.emit(Inst::Push(dest.reg, result));
          }
          Ok(())
        })?;
        Ok(dest)
      }
      "any" | "all" => {
        let (func, _) = self.callback(&args[0], std::slice::from_ref(&elem), Some(Ty::Bool))?;
        let all = name == "all";
        let result = self.value(Ty::Bool, Op::Bool(all));
        self.for_elements(&seq, elem, len, |b, v| {
          b.emit(Inst::Set(result.reg, Op::Invoke(func, vec![v.reg])));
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
        self.for_elements(&seq, elem, len, |b, v| {
          b.emit(Inst::Set(acc.reg, Op::Invoke(func, vec![acc.reg, v.reg])));
          Ok(())
        })?;
        Ok(acc)
      }
      "sum" => {
        let Some(kind) = elem.scalar().filter(|k| k.numeric()) else {
          return Err(span.error("sum requires numeric elements"));
        };
        let acc = self.literal(kind.default_value());
        self.for_elements(&seq, elem, len, |b, v| {
          let next = b.binary(Binary::Add, acc.clone(), v, span)?;
          b.emit(Inst::Set(acc.reg, Op::Copy(next.reg)));
          Ok(())
        })?;
        Ok(acc)
      }
      "append" => {
        if !matches!(seq.ty, Ty::List(_)) {
          return Err(span.error("append requires a list"));
        }
        let extra = self.expr(&args[0], Some(&elem))?;
        let one = self.op(Op::Int(1));
        let cap = self.op(Op::Binary(Binary::Add, len, one));
        let dest = self.value(seq.ty.clone(), Op::ListWithCapacity(cap));
        self.for_elements(&seq, elem, len, |b, v| {
          b.emit(Inst::Push(dest.reg, v.reg));
          Ok(())
        })?;
        self.emit(Inst::Push(dest.reg, extra.reg));
        Ok(dest)
      }
      _ => unreachable!(),
    }
  }
}
