mod binary;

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
    defs: &defs,
    // Qualified uses and imports of std::core::None are ordinary
    // constant references. The unqualified keyword is a literal.
    values: BTreeMap::from([("None".to_owned(), Constant::None)]),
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
  defs: &'a Definitions<'a>,
  env: &'a Environment<'a>,
  values: BTreeMap<String, Constant>,
}

impl Environment<'_> {
  // The same presentation can be named once for an entire package.
  // A local that shadows a constant must never supply its global value.
  pub(crate) fn call_format<'a>(
    &self,
    spec: Option<&Expr>,
    ty: &Ty,
    constant: impl FnOnce(&Ident) -> Result<Option<&'a Constant>>,
  ) -> Result<Option<goo_runtime::FieldFormat>> {
    let Some(spec) = spec else { return Ok(None) };
    let invalid = || {
      spec
        .span
        .error("format specification must be a string literal or a `str` constant")
        .help("Use `\".2f\"` or declare a constant such as `const PRICE: str = \".2f\";`.")
    };
    let (text, cache) = match &spec.value {
      ExprKind::Str(s) | ExprKind::Literal(Constant::Str(s)) => (s, None),
      ExprKind::Var(name) => match constant(name)? {
        Some(Constant::Str(s)) => (
          s,
          self
            .scopes
            .ident(name)
            .and_then(|key| self.formats.get(key)),
        ),
        Some(other) => {
          return Err(spec.span.error(format!(
            "expected a `str` format constant, found {}",
            Ty::from(other.kind())
          )));
        }
        None => return Err(invalid()),
      },
      _ => return Err(invalid()),
    };
    if text.is_empty() {
      return Ok(None);
    }
    // A short expression can expand to a 16 MiB string. Parse its
    // grammar once per declaration, then resolve the kind at each use.
    let parse = || goo_runtime::FormatSpec::parse(text);
    let options = cache
      .map_or_else(parse, |cell| *cell.get_or_init(parse))
      .map_err(|e| spec.span.error(e))?;
    if *ty == Ty::Never {
      return Ok(None);
    }
    let Some(kind @ (Kind::Str | Kind::I32 | Kind::Int | Kind::Float | Kind::Complex)) =
      ty.scalar()
    else {
      return Err(
        spec
          .span
          .error(format!(
            "a nonempty format requires text or a number, found {ty}"
          ))
          .help("Use `format(str(value), spec)` to format the display as text."),
      );
    };
    options
      .resolve(kind)
      .map(Some)
      .map_err(|e| spec.span.error(e.replace("`!s`", "`str(value)`")))
  }
}

impl Evaluator<'_> {
  fn constant(&self, name: &Ident) -> Result<&Constant> {
    self
      .env
      .scopes
      .ident(name)
      .and_then(|key| self.values.get(key))
      .ok_or_else(|| {
        self
          .env
          .unknown_constant(name, |key| self.defs.contains_key(key))
      })
  }

  fn width_method(
    &self,
    method: goo_runtime::TextMethod,
    prefix: Option<&Expr>,
    args: &[Expr],
    live: bool,
    span: Span,
  ) -> Result<Constant> {
    crate::primitives::check_text_arity(method, args.len() + usize::from(prefix.is_some()), span)?;
    let (input, rest) = match prefix {
      Some(base) => (base, args),
      None => (&args[0], &args[1..]),
    };
    let data = self.expression(input, live, None)?;
    if !matches!(data, Constant::Str(_) | Constant::Bytes(_)) {
      return Err(input.span.error(format!(
        "`{}` requires str or bytes in a constant",
        method.name()
      )));
    }
    let width = match rest.first() {
      None => crate::primitives::DEFAULT_TAB_SIZE,
      Some(arg) => {
        let Constant::I32(n) = self.expression(arg, live, Some(&Ty::I32))? else {
          return Err(
            arg
              .span
              .error(format!("`{}` width must be i32", method.name())),
          );
        };
        n
      }
    };
    let fill = if let Some(arg) = rest.get(1) {
      let value = self.expression(arg, live, None)?;
      if value.kind() != data.kind() {
        return Err(
          arg
            .span
            .error("fill must have the same type as the padded constant"),
        );
      }
      Some(value)
    } else {
      None
    };
    if !live {
      return Ok(data.kind().default_value());
    }
    if method == goo_runtime::TextMethod::ExpandTabs {
      data.expand_tabs(width)
    } else {
      data.padded(method, width, fill)
    }
    .map_err(|e| span.error(format!("{e} in constant")))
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
      // ASCII conversion first produces the same representation used
      // by an ordinary quoted field. Do no conversion on a skipped path.
      let a = if op == Operation::EscapeAscii && b.is_none() {
        if !live {
          return Ok(Kind::Str.default_value());
        }
        a.apply(Operation::Repr, None)
          .map_err(|e| span.error(format!("{e} in constant")))?
      } else {
        a
      };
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
      E::Ascribe(inner, annotation) => {
        let target = self.env.ty(annotation, &[])?;
        let result = self.expression(inner, live, Some(&target))?;
        let actual = Ty::from(result.kind());
        if actual != target {
          return Err(span.error(format!("expected {target}, found {actual}")));
        }
        result
      }
      E::Convert(inner, annotation) => {
        let target = self.env.ty(annotation, &[])?;
        let (_, op) = crate::primitives::conversion(&target, annotation.span)?;
        apply(op, self.expression(inner, live, None)?, None)?
      }
      E::Int(n) => integer(*n, expected, span)?,
      E::Literal(v) => v.clone(),
      E::Tuple(fields) if fields.is_empty() => C::None,
      E::Str(s) if s.len() > MAX_DATA => {
        return Err(span.error("string constant exceeds 16 MiB"));
      }
      E::Str(s) => C::Str(s.clone()),
      E::Interpolate(parts) => {
        let mut result = String::new();
        for part in parts {
          let mut value = self.expression(&part.value, live, None)?;
          let format = crate::primitives::field_format(part, Some(value.kind()))?;
          if !live {
            continue;
          }
          if format.is_none() || part.conversion.is_some() {
            value = apply(crate::primitives::field_conversion(part), value, None)?;
          }
          if let Some(format) = format {
            value = format
              .render(value)
              .map_err(|e| part.value.span.error(format!("{e} in constant")))?;
          }
          let C::Str(text) = value else { unreachable!() };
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
      E::Var(name) => self.constant(name)?.clone(),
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
      E::Field(base, field) => {
        let op = crate::primitives::numeric_field(&field.value).ok_or_else(invalid)?;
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
          E::Selector(base, name) => (name.value.as_str(), base.as_deref()),
          E::Variant(path, name) => {
            let Some(builtin) = self.env.builtin_member(path, name) else {
              let owner = &path.name;
              return Err(self.env.scopes.suggest_import(
                owner.span.error("invalid operands in constant expression"),
                &owner.value,
                |key| {
                  self
                    .env
                    .types
                    .get(key)
                    .and_then(|ty| Environment::builtin_on(ty, name))
                    .is_some_and(|m| m.result_template().scalar().is_some())
                },
              ));
            };
            if !path.args.is_empty() {
              return Err(
                name
                  .span
                  .error(format!("`{}` does not take type arguments", name.value)),
              );
            }
            return match builtin {
              BuiltinMember::FloatFromHex => {
                let [arg] = args.as_slice() else {
                  return Err(span.error("`float::fromhex` expects one argument"));
                };
                let input = self.expression(arg, live, Some(&Ty::Str))?;
                if input.kind() != Kind::Str {
                  return Err(arg.span.error("`float::fromhex` requires str"));
                }
                apply(Operation::FloatFromHex, input, None)
              }
              BuiltinMember::BytesFromHex => self.hex_parse(args, live, span),
              BuiltinMember::IntFromBytes => self.read_integer(args, live, span),
              BuiltinMember::ByteMap => self.byte_map(args, live, span),
              BuiltinMember::ArrayFromHex
              | BuiltinMember::TextMap
              | BuiltinMember::PythonAttempt
              | BuiltinMember::PythonCallback
              | BuiltinMember::PythonNamedCallback
              | BuiltinMember::DictFromKeys(_) => Err(invalid()),
            };
          }
          _ => return Err(invalid()),
        };
        if let Some(key) = self.env.scopes.key(name, callee.span) {
          // Use the declarations, including later constants whose values
          // have not been computed yet. Either call spelling sees them.
          if let Some((ty, _)) = self.defs.get(key) {
            return Err(
              callee
                .span
                .error(format!("cannot call a value of type {ty}")),
            );
          }
          if self.env.by_name.contains_key(key) {
            return Err(span.error("expected a scalar constant expression"));
          }
        }
        let name = self.env.scopes.operation(name, callee.span);
        if name == "translate" {
          return self.translate_bytes(prefix, args, live, span);
        }
        if let Some(method) = goo_runtime::TextMethod::named(name)
          && method.takes_width()
        {
          return self.width_method(method, prefix, args, live, span);
        }
        if name == "round" {
          crate::primitives::round_arity(args.len() + usize::from(prefix.is_some()), span)?;
        }
        if name == "pow" {
          crate::primitives::power_arity(args.len() + usize::from(prefix.is_some()), span)?;
        }
        let mut inputs = prefix.into_iter().chain(args.iter());
        if name == "format" {
          crate::primitives::format_arity(args.len() + usize::from(prefix.is_some()), span)?;
          let first = inputs.next().unwrap();
          let value = self.expression(first, live, None)?;
          let format = self
            .env
            .call_format(inputs.next(), &value.kind().into(), |ident| {
              self.constant(ident).map(Some)
            })?;
          if !live {
            return Ok(Kind::Str.default_value());
          }
          return match format {
            Some(options) => options
              .render(value)
              .map_err(|e| first.span.error(format!("{e} in constant"))),
            None => apply(Operation::ToStr, value, None),
          };
        }
        if name == "to_bytes" {
          return self.write_integer(inputs, live, span);
        }
        if name == "hex" {
          let Some(input) = inputs.next() else {
            return Err(span.error("`hex` requires a receiver"));
          };
          return match self.expression(input, live, None)? {
            C::Bytes(bytes) => self.hex_format(bytes, inputs, live, span),
            value @ (C::I32(_) | C::Int(_) | C::Float(_)) => {
              if inputs.next().is_some() {
                return Err(span.error("numeric `hex` takes no separator or group size"));
              }
              apply(Operation::Hex, value, None)
            }
            _ => Err(
              input
                .span
                .error("`hex` requires i32, int, float or bytes in a constant"),
            ),
          };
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
        if matches!(
          op,
          Operation::BitLength | Operation::BitCount | Operation::Bin | Operation::Oct
        ) && !a.kind().integer()
        {
          return Err(first.span.error(format!("`{name}` requires i32 or int")));
        }
        if op == Operation::Round {
          crate::primitives::round_operand(&a.kind().into(), first.span)?;
        }
        let b = if let Some(second) = inputs.next() {
          let value = self.expression(second, live, None)?;
          if op == Operation::Round {
            crate::primitives::round_precision(&value.kind().into(), second.span)?;
          }
          Some(value)
        } else {
          None
        };
        if let Some(third) = inputs.next() {
          let (Operation::Pow, Some(exponent)) = (op, b) else {
            return Err(invalid());
          };
          let modulus = self.expression(third, live, None)?;
          if goo_runtime::ModularPower::new(a.kind(), exponent.kind(), modulus.kind()).is_none() {
            return Err(span.error("`pow` with a modulus requires three integers"));
          }
          if !live {
            return Ok(Kind::Int.default_value());
          }
          return a
            .modular_power(exponent, modulus)
            .map_err(|e| span.error(format!("{e} in constant")));
        }
        if let Some(base) = &b
          && matches!(op, Operation::ToI32 | Operation::ToInt)
        {
          if !matches!(a, C::Str(_) | C::Bytes(_)) {
            return Err(first.span.error(format!(
              "`{name}` with a base requires str or bytes in a constant"
            )));
          }
          if !base.kind().integer() {
            return Err(span.error("integer base requires i32 or int"));
          }
        }
        apply(op, a, b)?
      }
      _ => {
        if let E::Variant(path, member) = &expr.value
          && let Some(error) = self
            .env
            .scopes
            .dependency_member_error(&path.name, member, |key| self.defs.contains_key(key))
        {
          return Err(error);
        }
        return Err(
          span
            .error("expected a scalar constant expression")
            .help("Use scalar literals, constant names and pure scalar operations."),
        );
      }
    })
  }
}
