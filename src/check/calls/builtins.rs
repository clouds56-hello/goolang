use super::*;

impl Builder<'_, '_> {
  pub(in crate::check) fn builtin(name: &str) -> bool {
    Self::operation_module(name).is_some()
  }

  // A prelude entry has exactly one public home. Both qualified calls
  // and the HIR inspector use this same mapping.
  pub(in crate::check) fn operation_module(name: &str) -> Option<&'static str> {
    Some(match name {
      "print" | "println" => "io",
      "assert" | "bool" | "Some" => "core",
      "bytes" | "bytearray" | "memoryview" | "to_bytes" | "tobytes" | "with_byte" => "buffer",
      "enumerate" | "pairwise" | "zip" | "reversed" | "range" | "map" | "filter" => "iter",
      "append" | "extend" | "dict" | "set" | "frozenset" | "list" | "get" | "keys" | "items"
      | "values" | "contains" | "insert" | "add" | "remove" | "len" | "count" | "index" => {
        "collections"
      }
      "i32" | "int" | "float" | "complex" | "as_integer_ratio" | "divmod" | "abs" | "round"
      | "floor_div" | "pow" | "bit_count" | "bit_length" | "is_integer" | "conjugate" | "hex"
      | "bin" | "oct" => "num",
      "format" => "text",
      _ if Self::outcome_arity(name).is_some() => "core",
      _ if Self::query_arity(name).is_some() || primitives::ordering(name) => "iter",
      _ if SetRelation::named(name).is_some() => "collections",
      _ if goo_runtime::TextMethod::named(name).is_some()
        || primitives::builtin(name).is_some() =>
      {
        "text"
      }
      _ => return None,
    })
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
      return self.print_values(name, args, prefix, span);
    }
    let argc = args.len() + usize::from(prefix.is_some());
    if name == "Some" {
      arity(span, argc, 1)?;
      let hint = expected.filter(|ty| ty.present_members().is_some());
      let value = match prefix {
        Some(value) => self.coerce(value, hint, span)?,
        None => self.expr(&args[0], hint)?,
      };
      let ty = Ty::option(value.ty.clone());
      return self.coerce(value, Some(&ty), span);
    }
    if name == "as_integer_ratio" {
      arity(span, argc, 1)?;
      return self.integer_ratio(prefix, args, span);
    }
    if name == "to_bytes" {
      return self.write_integer(args, prefix, span);
    }
    if name == "hex" {
      return self.hex_format(args, prefix, span);
    }
    if let Some(method) = goo_runtime::TextMethod::named(name) {
      return self.text_method(method, args, prefix, span);
    }
    if name == "range" {
      return self.range(args, prefix, span);
    }
    if matches!(name, "list" | "dict" | "set" | "frozenset") {
      if argc > 1 {
        return Err(span.error(format!("{name} takes zero or one argument")));
      }
      return self.construct_collection(name, args.first(), prefix, expected, span);
    }
    if let Some(op) = primitives::builtin(name) {
      return self.scalar_call(name, op, args, prefix, span);
    }
    self.value_call(name, args, prefix, span)
  }

  fn print_values(
    &mut self,
    name: &str,
    args: &[Expr],
    prefix: Option<Value>,
    span: Span,
  ) -> Result<Value> {
    let mut values: Vec<_> = prefix.into_iter().collect();
    for arg in args {
      values.push(self.expr(arg, None)?);
    }
    let mut diverges = false;
    for (index, value) in values.into_iter().enumerate() {
      if value.ty == Ty::Never {
        // No value exists here. Still check the other arguments.
        diverges = true;
        continue;
      }
      if index > 0 {
        let space = self.op(Op::Str(" ".into()));
        self.emit(Inst::Write(space));
      }
      let text = self.render_value(value, false, span)?;
      self.emit(Inst::Write(text.reg));
    }
    if diverges {
      return Ok(Value::never());
    }
    if name == "println" {
      let newline = self.op(Op::Str("\n".into()));
      self.emit(Inst::Write(newline));
    }
    Ok(self.unit())
  }

  // Nested scalar arguments recurse through this function. Keep the
  // operation-specific work outside the stack frame used to evaluate them.
  fn scalar_call(
    &mut self,
    name: &str,
    op: Operation,
    args: &[Expr],
    prefix: Option<Value>,
    span: Span,
  ) -> Result<Value> {
    let argc = args.len() + usize::from(prefix.is_some());
    if argc == 0
      && let Some(kind) = primitives::constructor(name)
    {
      return Ok(self.literal(kind.default_value()));
    }
    let parse = matches!(op, Operation::ToI32 | Operation::ToInt) && argc >= 2;
    if parse && argc > 2 {
      return Err(span.error(format!("`{name}` expects at most 2 arguments, got {argc}")));
    }
    let required = match op {
      Operation::ToComplex | Operation::ToI32 | Operation::ToInt if argc == 2 => 2,
      Operation::FloorDiv => 2,
      Operation::Pow => primitives::power_arity(argc, span)?,
      Operation::Round => primitives::round_arity(argc, span)?,
      _ => 1,
    };
    arity(span, argc, required)?;
    let mut args = args.iter();
    let a = match prefix {
      Some(value) => value,
      None => self.expr(args.next().unwrap(), None)?,
    };
    if op == Operation::Round {
      return self.round_value(a, args.next(), span);
    }
    if op == Operation::Pow && argc == 3 {
      return self.modular_power(a, args.as_slice(), span);
    }
    if parse {
      let a = self.freeze(a);
      let base = args.next().unwrap();
      let value = self.expr(base, None)?;
      if !matches!(a.ty, Ty::Str | Ty::Bytes | Ty::Never) {
        return Err(span.error(format!(
          "`{name}` with a base requires str, bytes, bytearray or memoryview, found {}",
          a.ty
        )));
      }
      if !matches!(value.ty, Ty::I32 | Ty::Int | Ty::Never) {
        return Err(base.span.error(format!(
          "integer base requires i32 or int, found {}",
          value.ty
        )));
      }
      if a.ty == Ty::Never {
        return Ok(a);
      }
      if value.ty == Ty::Never {
        return Ok(value);
      }
      return self.primitive(op, a, Some(value), span);
    }
    if let Some(arg) = args.next() {
      let b = self.expr(arg, None)?;
      return self.primitive(op, a, Some(b), span);
    }
    self.unary_builtin(name, op, a, span)
  }

  pub(in crate::check) fn explicit_conversion(
    &mut self,
    inner: &Expr,
    annotation: &Type,
    span: Span,
  ) -> Result<Value> {
    let target = self.ty(annotation)?;
    let (name, op) = primitives::conversion(&target, annotation.span)?;
    if target == Ty::Bytes {
      // Preserve the byte constructor's iterable handling and literal hints.
      let call = Call {
        name: &annotation.span.at(name.to_owned()),
        args: std::slice::from_ref(inner),
        prefix: None,
        types: &[],
        labels: &[],
        member: None,
        span,
      };
      return self.buffer_call(&call, None);
    }
    let value = self.expr(inner, None)?;
    self.unary_builtin(name, op, value, span)
  }

  fn unary_builtin(&mut self, name: &str, op: Operation, a: Value, span: Span) -> Result<Value> {
    if a.ty.is_python()
      && let Some(kind) = primitives::constructor(name)
    {
      return Ok(self.python_convert(kind, a.reg));
    }
    if op == Operation::IsInteger {
      return match a.ty {
        Ty::Never => Ok(a),
        Ty::I32 | Ty::Int | Ty::Float => self.primitive(op, a, None, span),
        _ => Err(span.error(format!(
          "`is_integer` requires i32, int or float, found {}",
          a.ty
        ))),
      };
    }
    if matches!(
      op,
      Operation::BitLength | Operation::BitCount | Operation::Bin | Operation::Oct
    ) {
      match a.ty {
        Ty::Never => return Ok(a),
        Ty::I32 | Ty::Int => return self.primitive(op, a, None, span),
        _ => return Err(span.error(format!("`{name}` requires i32 or int, found {}", a.ty))),
      }
    }
    if let Some(test) = op.character_test() {
      use goo_runtime::{Kind, TextSource};
      let binary = test.accepts(Kind::Bytes);
      if a.ty == Ty::Never {
        return Ok(a);
      }
      let source = text::source(&a.ty)
        .filter(|s| binary || *s == TextSource::Str)
        .ok_or_else(|| {
          let types = if binary {
            "str, bytes, bytearray or memoryview"
          } else {
            "str"
          };
          span.error(format!("`{name}` requires {types}, found {}", a.ty))
        })?;
      return Ok(self.value(Ty::Bool, Op::Classify(test, source, a.reg)));
    }
    if op.case_name().is_some() {
      if a.ty == Ty::Never {
        return Ok(a);
      }
      if op == Operation::CaseFold && a.ty != Ty::Str {
        return Err(span.error(format!("`casefold` requires str, found {}", a.ty)));
      }
      let array = a.ty == Ty::ByteArray;
      let input = self.freeze(a);
      let result = self.primitive(op, input, None, span)?;
      return if array {
        self.build_buffer(result, true, span)
      } else {
        Ok(result)
      };
    }
    if matches!(
      op,
      Operation::ToStr | Operation::Repr | Operation::EscapeAscii
    ) {
      return self.convert_display(a, op, span);
    }
    if let Some(role) = match op {
      Operation::ToFloat => Some("float"),
      Operation::ToInt => Some("int"),
      Operation::ToI32 => Some("i32"),
      _ => None,
    } && let Some(method) = self.env.operator(&a.ty, role, span)?
    {
      return method.emit(self, vec![a.reg]);
    }
    if op == Operation::ToBool {
      return self.truth(a, span);
    }
    let a = if matches!(
      op,
      Operation::Ord
        | Operation::Decode
        | Operation::IsUtf8
        | Operation::ToInt
        | Operation::ToI32
        | Operation::ToFloat
    ) {
      self.freeze(a)
    } else {
      a
    };
    self.primitive(op, a, None, span)
  }

  fn value_call(
    &mut self,
    name: &str,
    args: &[Expr],
    prefix: Option<Value>,
    span: Span,
  ) -> Result<Value> {
    let argc = args.len() + usize::from(prefix.is_some());
    let count = match name {
      "format" => primitives::format_arity(argc, span)?,
      "divmod" => 2,
      _ => 1,
    };
    arity(span, argc, count)?;
    let (value, rest) = match prefix {
      Some(v) => (v, args),
      None => (self.expr(&args[0], None)?, &args[1..]),
    };
    match name {
      "format" => {
        let format = self.env.call_format(rest.first(), &value.ty, |name| {
          if self.vars.contains_key(name.local_key().as_ref())
            || self.spreads.contains_key(&name.value)
          {
            return Ok(None);
          }
          if let Some(value) = self.env.constant(name) {
            return Ok(Some(value));
          }
          Err(
            self
              .env
              .unknown_constant(name, |key| self.env.constants.contains_key(key)),
          )
        })?;
        if let Some(facts) = &mut self.generated.inspection
          && let Some(spec) = rest.first()
        {
          facts.typed(spec, &Ty::Str, self.generics);
        }
        match format {
          Some(options) => Ok(self.value(Ty::Str, Op::Format(options, value.reg))),
          None => self.convert_display(value, Operation::ToStr, span),
        }
      }
      "divmod" => {
        let rhs = self.expr(&rest[0], None)?;
        if let (Ty::Never, ty) | (ty, Ty::Never) = (&value.ty, &rhs.ty)
          && (*ty == Ty::Never || ty.scalar().is_some_and(goo_runtime::Kind::real))
        {
          return Ok(Value::never());
        }
        let (op, ty) = primitives::divmod(&value.ty, &rhs.ty).ok_or_else(|| {
          span.error(format!(
            "`divmod` requires two real numbers, found {} and {}",
            value.ty, rhs.ty
          ))
        })?;
        Ok(self.value(ty, Op::Divmod(op, value.reg, rhs.reg)))
      }
      "memoryview" => self.view(value, span),
      "tobytes" if matches!(value.ty, Ty::Bytes | Ty::ByteArray | Ty::MemoryView) => {
        Ok(self.freeze(value))
      }
      "tobytes" => Err(span.error("tobytes requires a byte buffer")),
      "assert" => {
        let test = self.coerce(value, Some(&Ty::Bool), span)?;
        self.emit(Inst::If(
          test.reg,
          vec![],
          vec![Inst::Trap("assertion failed")],
        ));
        Ok(self.unit())
      }
      _ => unreachable!("unknown built-in {name}"),
    }
  }

  fn round_value(&mut self, value: Value, digits: Option<&Expr>, span: Span) -> Result<Value> {
    primitives::round_operand(&value.ty, span)?;
    let precision = if let Some(expr) = digits {
      let b = self.expr(expr, None)?;
      primitives::round_precision(&b.ty, expr.span)?;
      if b.ty == Ty::Never {
        return Ok(b);
      }
      Some(b)
    } else {
      None
    };
    if value.ty == Ty::Never {
      return Ok(value);
    }
    self.primitive(Operation::Round, value, precision, span)
  }

  fn modular_power(&mut self, base: Value, args: &[Expr], span: Span) -> Result<Value> {
    let exponent = self.expr(&args[0], None)?;
    let modulus = self.expr(&args[1], None)?;
    let types = [&base.ty, &exponent.ty, &modulus.ty];
    if let [Some(a), Some(b), Some(c)] = types.map(Ty::scalar)
      && let Some(op) = goo_runtime::ModularPower::new(a, b, c)
    {
      let regs = [base.reg, exponent.reg, modulus.reg];
      return Ok(self.value(Ty::Int, Op::ModularPower(op, regs)));
    }
    if types
      .into_iter()
      .all(|ty| matches!(ty, Ty::I32 | Ty::Int | Ty::Never))
    {
      return Ok(Value::never());
    }
    Err(span.error(format!(
      "`pow` with a modulus requires three integers, found {}, {} and {}",
      base.ty, exponent.ty, modulus.ty
    )))
  }

  fn integer_ratio(&mut self, prefix: Option<Value>, args: &[Expr], span: Span) -> Result<Value> {
    let x = match prefix {
      Some(v) => v,
      None => self.expr(&args[0], None)?,
    };
    let op = match x.ty {
      Ty::Never => return Ok(x),
      Ty::I32 | Ty::Int => {
        let numerator = self.primitive(Operation::Numerator, x, None, span)?.reg;
        let one = self.op(Op::Scalar(Constant::Int(1.into())));
        Op::Pack(vec![numerator, one])
      }
      Ty::Float => Op::Sequence(Sequence::FloatRatio, vec![x.reg]),
      _ => {
        return Err(span.error(format!(
          "`as_integer_ratio` requires i32, int or float, found {}",
          x.ty
        )));
      }
    };
    Ok(self.value(Ty::tuple(vec![Ty::Int, Ty::Int]), op))
  }

  pub(super) fn nonempty(&mut self, length: Reg) -> Value {
    let zero = self.op(Op::Int(0));
    self.value(Ty::Bool, Op::Binary(Binary::Ne, length, zero))
  }

  pub(super) fn truth(&mut self, value: Value, span: Span) -> Result<Value> {
    match value.ty {
      Ty::Bool => Ok(value),
      Ty::NoneType => Ok(self.value(Ty::Bool, Op::Bool(false))),
      // The empty product is unit. Every tuple has at least one field.
      Ty::Tuple(_) => Ok(self.value(Ty::Bool, Op::Bool(true))),
      Ty::List(_)
      | Ty::Dict(..)
      | Ty::Set(..)
      | Ty::ByteArray
      | Ty::Range
      | Ty::MemoryView
      | Ty::Str
      | Ty::Bytes => {
        // Native string length suffices for emptiness on either backend.
        let len = self.op(Op::Length(value.reg));
        Ok(self.nonempty(len))
      }
      _ => self.primitive(Operation::ToBool, value, None, span),
    }
  }

  pub(super) fn callback(
    &mut self,
    expr: &Expr,
    params: &[Ty],
    ret: Option<Ty>,
  ) -> Result<(Reg, Ty)> {
    let value = if let Some(result) = &ret {
      self.expr(expr, Some(&Ty::function(params.to_vec(), result.clone())))?
    } else {
      let inputs = params.iter().cloned().map(Some).collect::<Vec<_>>();
      self.expr_at(expr, Hint::Callback(&inputs, None), false)?
    };
    if let Ty::Function(args, result) = &value.ty
      && Ty::callback_inputs(args, params)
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
}
