use super::*;

impl Builder<'_, '_> {
    pub(super) fn builtin(name: &str) -> bool {
        matches!(
            name,
            "print"
                | "println"
                | "str"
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
        )
    }

    pub(super) fn builtin_call(
        &mut self,
        name: &str,
        args: &[Expr],
        prefix: Option<Value>,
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
        let count = match name {
            "get" | "map" | "filter" | "any" | "all" | "append" => 2,
            "fold" => 3,
            _ => 1,
        };
        arity(span, args.len() + usize::from(prefix.is_some()), count)?;
        let (value, rest) = match prefix {
            Some(v) => (v, args),
            None => (self.expr(&args[0], None)?, &args[1..]),
        };
        match name {
            "str" => self.stringify(value, span),
            "assert" => {
                let test = self.coerce(value, Some(&Ty::Bool), span)?;
                self.emit(Inst::If(
                    test.reg,
                    vec![],
                    vec![Inst::Trap("assertion failed")],
                ));
                Ok(self.unit())
            }
            "len" => Ok(Value {
                reg: self.sequence(&value, span)?.1,
                ty: Ty::I32,
            }),
            _ => self.collection(name, value, rest, span),
        }
    }

    fn stringify(&mut self, v: Value, span: Span) -> Result<Value> {
        Ok(match v.ty {
            Ty::Str => v,
            Ty::I32 => self.value(Ty::Str, Op::IntToStr(v.reg)),
            Ty::Unit => self.value(Ty::Str, Op::Str("()".into())),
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
                return Err(span
                    .error(format!("cannot display {}", v.ty))
                    .help("Select a scalar field or use a match to format each case."));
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
                self.for_indices(len, |b, index| {
                    let v = b.element(&seq, elem, index);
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
                let (func, _) =
                    self.callback(&args[0], std::slice::from_ref(&elem), Some(Ty::Bool))?;
                let all = name == "all";
                let result = self.value(Ty::Bool, Op::Bool(all));
                self.for_indices(len, |b, index| {
                    let v = b.element(&seq, elem, index);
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
                self.for_indices(len, |b, index| {
                    let v = b.element(&seq, elem, index);
                    b.emit(Inst::Set(acc.reg, Op::Invoke(func, vec![acc.reg, v.reg])));
                    Ok(())
                })?;
                Ok(acc)
            }
            "sum" => {
                if elem != Ty::I32 {
                    return Err(span.error("sum requires a list of i32"));
                }
                let acc = self.value(Ty::I32, Op::Int(0));
                self.for_indices(len, |b, index| {
                    let v = b.element(&seq, elem, index);
                    b.emit(Inst::Set(acc.reg, Op::Binary(Binary::Add, acc.reg, v.reg)));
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
                self.for_indices(len, |b, index| {
                    let v = b.element(&seq, elem, index);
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
