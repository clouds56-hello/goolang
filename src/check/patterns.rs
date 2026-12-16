use super::*;
use crate::resolve::unique;
use std::collections::BTreeSet;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Case {
  All,
  Tag(usize),
  Bool(bool),
  Int(i32),
  Str(String),
  Literal(Constant),
}

// Literal storage preserves the sign of zero for arithmetic and display.
// Pattern coverage uses numeric equality, just like the generated test.
fn literal_case(value: &Constant) -> Case {
  fn canonical(bits: u64) -> u64 {
    if f64::from_bits(bits) == 0.0 { 0 } else { bits }
  }

  Case::Literal(match *value {
    Constant::Float(x) => Constant::Float(canonical(x)),
    Constant::Complex(r, i) => Constant::Complex(canonical(r), canonical(i)),
    _ => value.clone(),
  })
}

struct PatternTest<'a> {
  case: Case,
  bindings: Vec<(&'a Pattern, Ty)>,
}

// Names have to be unique across the entire pattern, even across
// different fields of a tuple, struct or enum payload.
fn check_names(pattern: &Pattern) -> Result<()> {
  fn gather<'a>(pattern: &'a Pattern, names: &mut Vec<&'a Ident>) -> Result<()> {
    use PatternKind as P;
    match &pattern.value {
      P::Bind(name, _) if name.value != "_" => names.push(name),
      P::Tuple(ps) | P::Variant(_, _, ps) => {
        for p in ps {
          gather(p, names)?;
        }
      }
      P::Struct { fields, .. } => {
        unique(fields.iter().map(|(name, _)| name), "field")?;
        for (_, p) in fields {
          gather(p, names)?;
        }
      }
      P::Typed(p, _) => gather(p, names)?,
      _ => (),
    }
    Ok(())
  }
  let mut names = vec![];
  gather(pattern, &mut names)?;
  unique(names, "pattern binding")
}

impl Builder<'_, '_> {
  pub(super) fn bind_pattern(&mut self, pattern: &Pattern, value: Value) -> Result<()> {
    check_names(pattern)?;
    self.unpack(pattern, value)
  }

  // A binding only projects fields guaranteed to exist. Values that
  // need a tag test are handled by the enclosing match first.
  fn unpack(&mut self, pattern: &Pattern, mut value: Value) -> Result<()> {
    use PatternKind as P;
    match &pattern.value {
      P::Bind(name, mutable) => {
        if *mutable {
          value.reg = self.op(Op::Copy(value.reg));
        }
        self.bind(name, value, *mutable);
      }
      P::Tuple(patterns) => {
        let fields = match value.ty {
          Ty::Tuple(fields) => fields,
          Ty::Unit => Vec::new(),
          other => {
            return Err(
              pattern
                .span
                .error(format!("expected a tuple, found {other}")),
            );
          }
        };
        if fields.len() != patterns.len() {
          return Err(pattern.span.error(format!(
            "tuple has {} {}, pattern has {}",
            fields.len(),
            if fields.len() == 1 { "field" } else { "fields" },
            patterns.len()
          )));
        }
        for (i, (part, ty)) in patterns.iter().zip(fields).enumerate() {
          let field = self.value(ty, Op::Field(value.reg, i as u32));
          self.unpack(part, field)?;
        }
      }
      P::Struct { name, fields, rest } => {
        let Some(template @ Ty::Struct(key, _)) = self.env.types.get(&name.value) else {
          return Err(name.span.error(format!("unknown struct `{}`", name.value)));
        };
        if !crate::types::infer(template, &value.ty, &mut crate::types::Substitution::new()) {
          return Err(
            name
              .span
              .error(format!("pattern for {template} cannot unpack {}", value.ty)),
          );
        }
        for (field, part) in fields {
          let projected = self.project_field(&value, field)?;
          self.unpack(part, projected)?;
        }
        if !rest
          && let Some((missing, _)) = self.env.structs[key]
            .iter()
            .find(|(n, _)| !fields.iter().any(|(field, _)| field.value == *n))
        {
          return Err(
            pattern
              .span
              .error(format!("missing field `{missing}` in pattern"))
              .help("Include all fields or end the pattern with `..`."),
          );
        }
      }
      _ => {
        return Err(
          pattern
            .span
            .error("this pattern can fail to match")
            .help("Use a match expression to handle the other cases."),
        );
      }
    }
    Ok(())
  }

  fn pattern<'a>(&self, subject: &Ty, pattern: &'a Pattern) -> Result<PatternTest<'a>> {
    use PatternKind as P;
    let mut bindings = vec![];
    let case = match &pattern.value {
      P::Bind(..) | P::Tuple(_) | P::Struct { .. } => Case::All,
      P::Int(n) if *subject == Ty::I32 => Case::Int(
        i32::try_from(*n).map_err(|_| pattern.span.error("integer outside the i32 range"))?,
      ),
      P::Int(n) if *subject == Ty::Int => Case::Literal(Constant::Int((*n).into())),
      P::Literal(Constant::None) if *subject == Ty::NoneType => Case::All,
      P::Literal(Constant::None) if let Ty::Union(members) = subject => {
        Case::Tag(members.binary_search(&Ty::NoneType).map_err(|_| {
          pattern
            .span
            .error(format!("None is not a member of {subject}"))
        })?)
      }
      P::Literal(value) if subject.scalar() == Some(value.kind()) => literal_case(value),
      P::Str(s) if *subject == Ty::Str => Case::Str(s.clone()),
      P::Bool(b) if *subject == Ty::Bool => Case::Bool(*b),
      P::Variant(name, variant, params) => {
        let (ty, tag, fields) = self.variant_info(name, variant)?;
        let mut bound = crate::types::Substitution::new();
        if !crate::types::infer(&ty, subject, &mut bound) {
          return Err(name.span.error(format!("expected {subject}, found {ty}")));
        }
        if fields.len() != params.len() {
          return Err(pattern.span.error(format!(
            "expected {} bindings for `{}`",
            fields.len(),
            variant.value
          )));
        }
        if let Ty::Enum(_, args) = subject {
          bound.extend(args.iter().cloned().enumerate());
        }
        for (param, field) in params.iter().zip(&fields) {
          let ty = crate::types::substitute(field, &bound, param.span)?
            .ok_or_else(|| param.span.error("unresolved enum arguments"))?;
          bindings.push((param, ty));
        }
        Case::Tag(tag)
      }
      P::Typed(name, ty) => {
        let Ty::Union(members) = subject else {
          return Err(ty.span.error("a typed pattern requires a union value"));
        };
        let member = self.ty(ty)?;
        let Some(i) = members.iter().position(|t| *t == member) else {
          return Err(
            ty.span
              .error(format!("{member} is not a member of {subject}")),
          );
        };
        bindings.push((name.as_ref(), member));
        Case::Tag(i)
      }
      _ => {
        return Err(
          pattern
            .span
            .error(format!("incompatible pattern for {subject}")),
        );
      }
    };
    Ok(PatternTest { case, bindings })
  }

  fn case_test(&mut self, subject: Reg, case: Case) -> Reg {
    let (a, b) = match case {
      Case::All => return self.op(Op::Bool(true)),
      Case::Tag(tag) => (self.op(Op::Field(subject, 0)), self.op(Op::Int(tag as i32))),
      Case::Bool(b) => (subject, self.op(Op::Bool(b))),
      Case::Int(n) => (subject, self.op(Op::Int(n))),
      Case::Literal(value) => {
        let kind = value.kind();
        let literal = self.literal(value);
        let eq = Primitive::new(Operation::Eq, kind, Some(kind));
        return self.op(Op::Apply(eq, subject, Some(literal.reg)));
      }
      Case::Str(s) => {
        let literal = self.op(Op::Str(s));
        return self.op(Op::StrEqual(subject, literal));
      }
    };
    self.op(Op::Binary(Binary::Eq, a, b))
  }

  fn missing(&self, ty: &Ty, covered: &BTreeSet<Case>) -> Option<String> {
    if covered.contains(&Case::All) {
      return None;
    }
    match ty {
      Ty::Bool => [true, false]
        .into_iter()
        .find(|b| !covered.contains(&Case::Bool(*b)))
        .map(|b| b.to_string()),
      Ty::Enum(name, _) => self.env.enums[name]
        .iter()
        .enumerate()
        .find(|(i, _)| !covered.contains(&Case::Tag(*i)))
        .map(|(_, (n, _))| format!("{name}::{n}")),
      Ty::Union(members) => members
        .iter()
        .enumerate()
        .find(|(i, _)| !covered.contains(&Case::Tag(*i)))
        .map(|(_, t)| format!("_: {t}")),
      _ => Some("_".into()),
    }
  }

  pub(super) fn match_expr(
    &mut self,
    expr: &Expr,
    arms: &[Arm],
    expected: Option<&Ty>,
    tail: bool,
  ) -> Result<Value> {
    let subject = self.expr(expr, None)?;
    let result = self.new_reg();
    let matched = (!tail).then(|| self.op(Op::Bool(false)));
    let mut ty = Ty::Never;
    let mut covered = BTreeSet::new();
    for arm in arms {
      check_names(&arm.pattern)?;
      let test = self.pattern(&subject.ty, &arm.pattern)?;
      if covered.contains(&test.case) || self.missing(&subject.ty, &covered).is_none() {
        return Err(arm.pattern.span.error("unreachable match arm"));
      }
      if arm.guard.is_none() {
        covered.insert(test.case.clone());
      }
      let case = self.case_test(subject.reg, test.case);
      let take = if let Some(matched) = matched {
        let open = self.op(Op::Unary(Unary::Not, matched));
        self.op(Op::Binary(Binary::BitAnd, open, case))
      } else {
        case
      };
      let (code, arm_ty) = self.region(|b| {
        if matches!(
          arm.pattern.value,
          PatternKind::Bind(..) | PatternKind::Tuple(_) | PatternKind::Struct { .. }
        ) {
          b.unpack(&arm.pattern, subject.clone())?;
        }
        // Read payloads only after checking the tag.
        for (i, (part, ty)) in test.bindings.into_iter().enumerate() {
          let value = b.value(ty, Op::Field(subject.reg, i as u32 + 1));
          b.unpack(part, value)?;
        }
        let guard = if let Some(e) = &arm.guard {
          Some(b.expr(e, Some(&Ty::Bool))?)
        } else {
          None
        };
        let (body, arm_ty) = b.region(|b| {
          let hint = expected.or((ty != Ty::Never).then_some(&ty));
          let value = b.expr_at(&arm.body, hint, tail)?;
          if value.ty != Ty::Never {
            if let Some(matched) = matched {
              b.emit(Inst::Set(result, Op::Copy(value.reg)));
              b.emit(Inst::Set(matched, Op::Bool(true)));
            } else {
              // A successful tail arm is done. Returning here also exposes
              // recursive calls to the shared tail-call pass.
              b.emit(Inst::Return(value.reg));
            }
          }
          Ok(value.ty)
        })?;
        if let Some(guard) = guard {
          b.emit(Inst::If(guard.reg, body, vec![]));
        } else {
          b.code.extend(body);
        }
        Ok(arm_ty)
      })?;
      self.emit(Inst::If(take, code, vec![]));
      if ty == Ty::Never {
        ty = arm_ty;
      }
    }
    if let Some(missing) = self.missing(&subject.ty, &covered) {
      return Err(
        expr
          .span
          .error(format!("non-exhaustive match, missing `{missing}`"))
          .help("Add an unguarded arm for the missing case or a final `_` pattern."),
      );
    }
    if tail {
      // Also reject malformed discriminants supplied through a host ABI.
      self.emit(Inst::Trap("invalid match subject"));
      Ok(Value::never())
    } else {
      Ok(Value { reg: result, ty })
    }
  }
}
