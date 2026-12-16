use super::*;
use crate::resolve::unique;
use crate::types::{Substitution, infer, substitute};

mod coverage;
use coverage::Coverage;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Case {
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

// Paths are physical field indices. Tagged values reserve index zero for
// their discriminant. A test of that discriminant always precedes tests
// on the payload, regardless of the order of fields in a struct pattern.
struct Test {
  path: Vec<u32>,
  case: Case,
  // Zero denotes an open domain such as integers or strings.
  choices: usize,
}

struct Local<'a> {
  path: Vec<u32>,
  name: &'a Ident,
  mutable: bool,
  ty: Ty,
}

// Projections from tests are safe to reuse only in the successful branch.
pub(super) struct PendingBindings<'a> {
  subject: Reg,
  locals: Vec<Local<'a>>,
  fields: BTreeMap<(Reg, u32), Reg>,
}

impl PendingBindings<'_> {
  pub(super) fn bind(mut self, builder: &mut Builder<'_, '_>) {
    builder.bind_locals(self.subject, self.locals, &mut self.fields);
  }
}

struct Checked<'a> {
  conditional: bool,
  tests: Vec<Test>,
  locals: Vec<Local<'a>>,
}

fn child(path: &[u32], index: usize) -> Vec<u32> {
  let mut projection = path.to_vec();
  projection.push(index as u32);
  projection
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
  fn check_pattern<'a>(
    &self,
    subject: &Ty,
    pattern: &'a Pattern,
    conditional: bool,
  ) -> Result<Checked<'a>> {
    check_names(pattern)?;
    let mut plan = Checked {
      conditional,
      tests: Vec::new(),
      locals: Vec::new(),
    };
    self.collect_pattern(&mut plan, &[], subject, pattern)?;
    Ok(plan)
  }

  fn collect_pattern<'a>(
    &self,
    plan: &mut Checked<'a>,
    path: &[u32],
    subject: &Ty,
    pattern: &'a Pattern,
  ) -> Result<()> {
    use PatternKind as P;
    let case = match &pattern.value {
      P::Bind(name, mutable) => {
        if name.value != "_" {
          plan.locals.push(Local {
            path: path.to_vec(),
            name,
            mutable: *mutable,
            ty: subject.clone(),
          });
        }
        return Ok(());
      }
      P::Tuple(patterns) => {
        let fields: &[Ty] = match subject {
          Ty::Tuple(fields) => fields,
          Ty::Unit => &[],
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
          self.collect_pattern(plan, &child(path, i), ty, part)?;
        }
        return Ok(());
      }
      P::Struct { name, fields, rest } => {
        let Some(template @ Ty::Struct(key, _)) = self.env.types.get(&name.value) else {
          return Err(name.span.error(format!("unknown struct `{}`", name.value)));
        };
        if !infer(template, subject, &mut Substitution::new()) {
          return Err(
            name
              .span
              .error(format!("pattern for {template} cannot unpack {subject}")),
          );
        }
        for (field, part) in fields {
          let (i, ty) = self.field_info(subject, field)?;
          self.collect_pattern(plan, &child(path, i), &ty, part)?;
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
        return Ok(());
      }
      _ if !plan.conditional => {
        return Err(
          pattern
            .span
            .error("this pattern can fail to match")
            .help("Use `if let`, `while let` or a `match` expression to handle the other cases."),
        );
      }
      P::Variant(name, variant, params) => {
        let (ty, tag, fields) = self.variant_info(name, variant)?;
        let mut bound = Substitution::new();
        if !infer(&ty, subject, &mut bound) {
          return Err(name.span.error(format!("expected {subject}, found {ty}")));
        }
        if fields.len() != params.len() {
          return Err(pattern.span.error(format!(
            "expected {} {} for `{}`, found {}",
            fields.len(),
            if fields.len() == 1 {
              "binding"
            } else {
              "bindings"
            },
            variant.value,
            params.len()
          )));
        }
        let Ty::Enum(key, args) = subject else {
          unreachable!()
        };
        bound.extend(args.iter().cloned().enumerate());
        plan.tests.push(Test {
          path: path.to_vec(),
          case: Case::Tag(tag),
          choices: self.env.enums[key].len(),
        });
        for (i, (param, field)) in params.iter().zip(&fields).enumerate() {
          let ty = substitute(field, &bound, param.span)?
            .ok_or_else(|| param.span.error("unresolved enum arguments"))?;
          self.collect_pattern(plan, &child(path, i + 1), &ty, param)?;
        }
        return Ok(());
      }
      P::Typed(part, ty) => {
        let Ty::Union(members) = subject else {
          return Err(ty.span.error("a typed pattern requires a union value"));
        };
        let member = self.ty(ty)?;
        let Some(tag) = members.iter().position(|t| *t == member) else {
          return Err(
            ty.span
              .error(format!("{member} is not a member of {subject}")),
          );
        };
        plan.tests.push(Test {
          path: path.to_vec(),
          case: Case::Tag(tag),
          choices: members.len(),
        });
        return self.collect_pattern(plan, &child(path, 1), &member, part);
      }
      P::Int(n) if *subject == Ty::I32 => Case::Int(
        i32::try_from(*n).map_err(|_| pattern.span.error("integer outside the i32 range"))?,
      ),
      P::Int(n) if *subject == Ty::Int => Case::Literal(Constant::Int((*n).into())),
      P::Literal(Constant::None) if *subject == Ty::NoneType => return Ok(()),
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
      _ => {
        return Err(
          pattern
            .span
            .error(format!("incompatible pattern for {subject}")),
        );
      }
    };
    let choices = match subject {
      Ty::Bool => 2,
      Ty::Union(members) => members.len(),
      _ => 0,
    };
    plan.tests.push(Test {
      path: path.to_vec(),
      case,
      choices,
    });
    Ok(())
  }

  pub(super) fn bind_pattern(&mut self, pattern: &Pattern, value: Value) -> Result<()> {
    let checked = self.check_pattern(&value.ty, pattern, false)?;
    self.bind_locals(value.reg, checked.locals, &mut BTreeMap::new());
    Ok(())
  }

  pub(super) fn pattern_condition<'a>(
    &mut self,
    pattern: &'a Pattern,
    expr: &Expr,
  ) -> Result<(Reg, PendingBindings<'a>)> {
    let subject = self.expr(expr, None)?;
    let checked = self.check_pattern(&subject.ty, pattern, true)?;
    if checked.tests.iter().all(|test| test.choices == 1) {
      return Err(pattern.span.error("this pattern always matches")
        .help("Use a `let` declaration for an unconditional binding, or test a field or variant that can differ."));
    }
    let mut pending = PendingBindings {
      subject: subject.reg,
      locals: checked.locals,
      fields: BTreeMap::new(),
    };
    let success = self
      .test_pattern(subject.reg, &checked.tests, &mut pending.fields)
      .expect("a refutable pattern has at least one test");
    Ok((success, pending))
  }

  fn project_path(
    &mut self,
    root: Reg,
    path: &[u32],
    fields: &mut BTreeMap<(Reg, u32), Reg>,
  ) -> Reg {
    path.iter().fold(root, |base, &i| {
      *fields
        .entry((base, i))
        .or_insert_with(|| self.op(Op::Field(base, i)))
    })
  }

  fn bind_locals(
    &mut self,
    subject: Reg,
    locals: Vec<Local<'_>>,
    fields: &mut BTreeMap<(Reg, u32), Reg>,
  ) {
    for Local {
      path,
      name,
      mutable,
      ty,
    } in locals
    {
      let mut reg = self.project_path(subject, &path, fields);
      if mutable {
        reg = self.op(Op::Copy(reg));
      }
      self.bind(name, Value { ty, reg }, mutable);
    }
  }

  fn case_test(&mut self, subject: Reg, case: Case) -> Reg {
    let (a, b) = match case {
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

  // Each later test runs only if every earlier test succeeded. In
  // particular a missing payload is never read, even for a failed guard.
  fn test_pattern(
    &mut self,
    subject: Reg,
    tests: &[Test],
    fields: &mut BTreeMap<(Reg, u32), Reg>,
  ) -> Option<Reg> {
    let mut success = None;
    for test in tests {
      let start = self.code.len();
      let field = self.project_path(subject, &test.path, fields);
      let result = self.case_test(field, test.case.clone());
      if let Some(previous) = success {
        self.emit(Inst::Set(previous, Op::Copy(result)));
        let code = self.code.split_off(start);
        self.emit(Inst::If(previous, code, vec![]));
      } else {
        success = Some(result);
      }
    }
    success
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
    let mut covered = Coverage::default();
    for arm in arms {
      let checked = self.check_pattern(&subject.ty, &arm.pattern, true)?;
      let (code, arm_ty) = self.region(|b| {
        let mut fields = BTreeMap::new();
        let take = b.test_pattern(subject.reg, &checked.tests, &mut fields);
        covered.add(checked.tests, arm.guard.is_some(), arm.pattern.span)?;
        let (code, arm_ty) = b.region(|b| {
          b.bind_locals(subject.reg, checked.locals, &mut fields);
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
        if let Some(take) = take {
          b.emit(Inst::If(take, code, vec![]));
        } else {
          b.code.extend(code);
        }
        Ok(arm_ty)
      })?;
      if let Some(matched) = matched {
        self.emit(Inst::If(matched, vec![], code));
      } else {
        self.code.extend(code);
      }
      if ty == Ty::Never {
        ty = arm_ty;
      }
    }
    if let Some(missing) = covered.missing(self.env, &subject.ty, expr.span)? {
      return Err(
        expr
          .span
          .error(format!("non-exhaustive match, missing `{missing}`"))
          .help("Add an unguarded arm for the missing case or a final `_` pattern."),
      );
    }
    if tail {
      // Trap on invalid host tags only when a fall-through path remains.
      // Preserve a final unconditional return for the tail-call pass.
      if !matches!(self.code.last(), Some(Inst::Return(_) | Inst::Trap(_))) {
        self.emit(Inst::Trap("invalid match subject"));
      }
      Ok(Value::never())
    } else {
      Ok(Value { reg: result, ty })
    }
  }
}
