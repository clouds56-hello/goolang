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
  bindings: Vec<(&'a Ident, Ty)>,
}

impl Builder<'_, '_> {
  fn pattern<'a>(&self, subject: &Ty, pattern: &'a Pattern) -> Result<PatternTest<'a>> {
    use PatternKind as P;
    let mut bindings = vec![];
    let case = match &pattern.value {
      P::Bind(_) => Case::All,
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
        unique(params.iter().filter(|p| p.value != "_"), "pattern binding")?;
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
        bindings.push((name, member));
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
        if let PatternKind::Bind(name) = &arm.pattern.value {
          b.bind(name, subject.clone(), false);
        }
        // Read payloads only after checking the tag.
        for (i, (name, ty)) in test.bindings.into_iter().enumerate() {
          let value = b.value(ty, Op::Field(subject.reg, i as u32 + 1));
          b.bind(name, value, false);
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
