use super::*;
use crate::primitives::{builtin, constructor, integer, integer_hint, operand_hint};
use goo_runtime::{Kind, MAX_SCALAR_BYTES as MAX_DATA, Operation, Primitive};

type Definitions<'a> = BTreeMap<&'a str, (Ty, &'a Expr)>;

pub(super) fn evaluate(
  defs: Definitions<'_>,
  env: &Environment<'_>,
) -> Result<BTreeMap<String, Constant>> {
  let mut dependencies = order::Dependencies::default();
  for (name, (_, expr)) in &defs {
    dependencies.constant(name, expr, env.scopes);
  }
  let mut evaluator = Evaluator {
    values: BTreeMap::new(),
    env,
  };
  let mut total_bytes = 0;
  for name in dependencies.ordered("constant")? {
    let (ty, expr) = &defs[name];
    let value = evaluator.expression(expr, true, Some(ty))?;
    let actual = Ty::from(value.kind());
    if actual != *ty {
      return Err(expr.span.error(format!("expected {ty}, found {actual}")));
    }
    total_bytes += value.size();
    if total_bytes > 4 * MAX_DATA {
      return Err(expr.span.error("package scalar constants exceed 64 MiB"));
    }
    evaluator.values.insert(name.to_owned(), value);
  }
  Ok(evaluator.values)
}

struct Evaluator<'a> {
  env: &'a Environment<'a>,
  values: BTreeMap<String, Constant>,
}

impl Evaluator<'_> {
  fn hex_parse(&self, args: &[Expr], live: bool, span: Span) -> Result<Constant> {
    let [arg] = args else {
      return Err(span.error("`fromhex` expects one argument"));
    };
    let input = match self.expression(arg, live, None)? {
      Constant::Bytes(raw) => raw,
      Constant::Str(s) => s.into_bytes(),
      _ => {
        return Err(
          arg
            .span
            .error("`fromhex` requires str or bytes in a constant"),
        );
      }
    };
    let result = if live {
      goo_runtime::hex::decode(&input).map_err(|e| span.error(format!("{e} in constant")))?
    } else {
      Vec::new()
    };
    Ok(Constant::Bytes(result))
  }

  fn hex_format<'a>(
    &self,
    mut inputs: impl Iterator<Item = &'a Expr>,
    live: bool,
    span: Span,
  ) -> Result<Constant> {
    let Some(input) = inputs.next() else {
      return Err(span.error("`hex` requires bytes in a constant"));
    };
    let Constant::Bytes(raw) = self.expression(input, live, None)? else {
      return Err(input.span.error("`hex` requires bytes in a constant"));
    };
    let separator = if let Some(arg) = inputs.next() {
      Some(match self.expression(arg, live, None)? {
        Constant::Bytes(raw) => raw,
        Constant::Str(s) => s.into_bytes(),
        _ => return Err(arg.span.error("hex separator must be str or bytes")),
      })
    } else {
      None
    };
    let group = if let Some(arg) = inputs.next() {
      let Constant::I32(group) = self.expression(arg, live, Some(&Ty::I32))? else {
        return Err(arg.span.error("hex group size must be i32"));
      };
      group
    } else {
      1
    };
    if inputs.next().is_some() {
      return Err(span.error("`hex` takes at most 3 arguments including the receiver"));
    }
    let result = if live {
      goo_runtime::hex::encode(&raw, separator.as_deref(), group)
        .map_err(|e| span.error(format!("{e} in constant")))?
    } else {
      String::new()
    };
    Ok(Constant::Str(result))
  }

  fn extremum<'a>(
    &self,
    name: &str,
    inputs: impl Iterator<Item = &'a Expr>,
    live: bool,
    expected: Option<&Ty>,
    span: Span,
  ) -> Result<Constant> {
    use std::cmp::Ordering;
    let better = if name == "min" {
      Ordering::Less
    } else {
      Ordering::Greater
    };
    let mut inputs = inputs.peekable();
    let Some(first) = inputs.next().filter(|_| inputs.peek().is_some()) else {
      return Err(span.error(format!(
        "{name} needs at least two scalar values in a constant"
      )));
    };
    let mut best = self.expression(first, live, expected)?;
    let ty = Ty::from(best.kind());
    ty.key_kind(first.span)?;
    for input in inputs {
      let next = self.expression(input, live, Some(&ty))?;
      if next.kind() != best.kind() {
        return Err(
          input
            .span
            .error(format!("expected {ty}, found {}", Ty::from(next.kind()))),
        );
      }
      if live
        && next
          .key_order(&best)
          .map_err(|e| span.error(format!("{e} in constant")))?
          == better
      {
        best = next;
      }
    }
    Ok(best)
  }

  // A short-circuited operand still has to type-check, but operations in
  // it may trap. Only the result type is needed to check its parent.
  fn expression(&self, expr: &Expr, live: bool, expected: Option<&Ty>) -> Result<Constant> {
    use Constant as C;
    use ExprKind as E;
    let span = expr.span;
    let invalid = || span.error("invalid operands in constant expression");
    let apply = |op, a: Constant, b: Option<Constant>| -> Result<Constant> {
      let ty = Primitive::new(op, a.kind(), b.as_ref().map(C::kind))
        .result()
        .ok_or_else(invalid)?;
      if !live {
        return Ok(ty.default_value());
      }
      if ty == Kind::Str
        && op == Operation::Add
        && a.size() + b.as_ref().map_or(0, C::size) > MAX_DATA
      {
        return Err(span.error("string constant exceeds 16 MiB"));
      }
      a.apply(op, b)
        .map_err(|e| span.error(format!("{e} in constant")))
    };
    Ok(match &expr.value {
      E::Int(n) => integer(*n, expected, span)?,
      E::Literal(v) => v.clone(),
      E::Str(s) if s.len() > MAX_DATA => {
        return Err(span.error("string constant exceeds 16 MiB"));
      }
      E::Str(s) => C::Str(s.clone()),
      E::Interpolate(parts) => {
        let mut result = String::new();
        for part in parts {
          let value = self.expression(&part.value, live, None)?;
          let op = if part.quoted {
            Operation::Repr
          } else {
            Operation::ToStr
          };
          let C::Str(text) = apply(op, value, None)? else {
            unreachable!()
          };
          if text.len() > MAX_DATA - result.len() {
            return Err(
              part
                .value
                .span
                .error("interpolated constant exceeds 16 MiB"),
            );
          }
          result.push_str(&text);
        }
        C::Str(result)
      }
      E::Bool(b) => C::Bool(*b),
      E::Var(name) => self
        .env
        .scopes
        .ident(name)
        .and_then(|key| self.values.get(key))
        .cloned()
        .ok_or_else(|| span.error(format!("unknown constant `{}`", name.value)))?,
      E::Unary(Unary::Neg, e)
        if !integer_hint(expected) && matches!(e.value, E::Int(2147483648)) =>
      {
        C::I32(i32::MIN)
      }
      E::Unary(op, e) => {
        let a = self.expression(e, live, operand_hint(e, expected))?;
        if let Some(op) = op.primitive() {
          apply(op, a, None)?
        } else if let C::Bool(b) = a {
          C::Bool(!b)
        } else {
          return Err(invalid());
        }
      }
      E::Binary(op, lhs, rhs) => {
        let a = self.expression(lhs, live, operand_hint(lhs, expected))?;
        let skip = matches!(
          (op, &a),
          (Binary::And, C::Bool(false)) | (Binary::Or, C::Bool(true))
        );
        let b = self.expression(rhs, live && !skip, operand_hint(rhs, expected))?;
        match (op, a, b) {
          (Binary::And, C::Bool(a), C::Bool(b)) => C::Bool(a && b),
          (Binary::Or, C::Bool(a), C::Bool(b)) => C::Bool(a || b),
          (op, a, b) => apply(op.primitive().ok_or_else(invalid)?, a, Some(b))?,
        }
      }
      E::Field(base, field) if matches!(field.value.as_str(), "real" | "imag") => {
        let op = if field.value == "real" {
          Operation::Real
        } else {
          Operation::Imag
        };
        apply(op, self.expression(base, live, None)?, None)?
      }
      E::NamedCall(call) => {
        return Err(
          call
            .named
            .first()
            .map_or(span, |(label, _)| label.span)
            .error("named arguments require a declared function and cannot be used in a constant"),
        );
      }
      E::Call(callee, args) => {
        let (name, prefix) = match &callee.value {
          E::Var(name) => (name.value.as_str(), None),
          E::Field(base, name) => (name.value.as_str(), Some(&**base)),
          E::Variant(path, name) if self.env.hex_result(path, name) == Some(Ty::Bytes) => {
            if !path.args.is_empty() {
              return Err(name.span.error("`fromhex` does not take type arguments"));
            }
            return self.hex_parse(args, live, span);
          }
          _ => return Err(invalid()),
        };
        if self
          .env
          .scopes
          .key(name, callee.span)
          .is_some_and(|key| self.env.by_name.contains_key(key))
        {
          return Err(span.error("expected a scalar constant expression"));
        }
        let mut inputs = prefix.into_iter().chain(args.iter());
        if name == "hex" {
          return self.hex_format(inputs, live, span);
        }
        if let Some((_, false)) = crate::primitives::extremum(name) {
          return self.extremum(name, inputs, live, expected, span);
        }
        let op =
          builtin(name).ok_or_else(|| span.error("expected a scalar constant expression"))?;
        let Some(first) = inputs.next() else {
          return Ok(constructor(name).ok_or_else(invalid)?.default_value());
        };
        let a = self.expression(first, live, None)?;
        let b = inputs
          .next()
          .map(|e| self.expression(e, live, None))
          .transpose()?;
        if inputs.next().is_some() {
          return Err(invalid());
        }
        apply(op, a, b)?
      }
      _ => {
        return Err(
          span
            .error("expected a scalar constant expression")
            .help("Use scalar literals, constant names and pure scalar operations."),
        );
      }
    })
  }
}
