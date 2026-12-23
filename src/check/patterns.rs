use super::*;
use crate::resolve::{refutable, unique};
use crate::types::{Substitution, infer, substitute};

use related::LocalType;
use std::rc::Rc;

mod alternatives;
mod coverage;
mod integers;
mod lists;
mod projections;
use coverage::Coverage;
use integers::{Edge, Interval};
use lists::Shape;
use projections::{Projections, Subject};

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Case {
  Tag(usize),
  Exception(goo_runtime::ExceptionKind),
  Transparent(usize, usize),
  Nullable(usize, usize),
  Bool(bool),
  Int(i32),
  Range(Rc<Interval>),
  Str(Rc<str>),
  Literal(Rc<Constant>),
  Length(Shape),
}

// Literal storage preserves the sign of zero for arithmetic and display.
// Pattern coverage uses numeric equality, just like the generated test.
fn literal_case(value: &Constant) -> Case {
  fn canonical(bits: u64) -> u64 {
    if f64::from_bits(bits) == 0.0 { 0 } else { bits }
  }

  Case::Literal(Rc::new(match *value {
    Constant::Float(x) => Constant::Float(canonical(x)),
    Constant::Complex(r, i) => Constant::Complex(canonical(r), canonical(i)),
    _ => value.clone(),
  }))
}

// Parent tests precede projections. Tagged fields reserve index zero
// for the discriminant. List suffixes count from one at the right edge.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Step {
  Field(u32),
  Transparent(usize),
  Absent,
  Present(usize),
  // Width and binding site. A repeated input must be unpacked again
  // at a separate site even when both positions use the same register.
  Unpack(u32, usize),
  UnpackRest(u8, u32, usize),
  Item(u32),
  FromEnd(u32),
  Rest(u32, u32),
  // Starting field and number of fields in a tuple binding.
  TupleRest(u32, u32),
}

type Tests = Vec<Rc<Test>>;

#[derive(Clone)]
struct Test {
  path: Vec<Step>,
  case: Case,
  // Zero denotes an open domain such as integers or strings.
  choices: usize,
}

struct Local<'a> {
  path: Vec<Step>,
  name: &'a Ident,
  mutable: bool,
  ty: Ty,
}

// Projections from tests are safe to reuse only in the successful branch.
pub(super) struct PendingBindings<'a> {
  subject: Subject,
  locals: Vec<Local<'a>>,
  fields: Projections,
  selected: Vec<Selected<'a>>,
}

struct Selected<'a> {
  name: &'a Ident,
  value: Value,
  mutable: bool,
}

impl<'a> PendingBindings<'a> {
  pub(super) fn types(&self) -> related::Scope<'_> {
    self
      .locals
      .iter()
      .map(|local| {
        (
          local.name.local_key(),
          LocalType::borrowed(&local.ty, local.mutable),
        )
      })
      .chain(self.selected.iter().map(|local| {
        (
          local.name.local_key(),
          LocalType::borrowed(&local.value.ty, local.mutable),
        )
      }))
      .collect()
  }

  fn resolve(mut self, builder: &mut Builder<'_, '_>) -> Vec<Selected<'a>> {
    for Local {
      path,
      name,
      mutable,
      ty,
    } in self.locals
    {
      let reg = builder.project_subject(&self.subject, &path, &mut self.fields);
      self.selected.push(Selected {
        name,
        value: Value { reg, ty },
        mutable,
      });
    }
    self.selected
  }

  pub(super) fn bind(self, builder: &mut Builder<'_, '_>) {
    for Selected {
      name,
      value,
      mutable,
    } in self.resolve(builder)
    {
      builder.bind_local(name, value, mutable);
    }
  }
}

struct Checked<'a> {
  span: Span,
  conditional: bool,
  tests: Tests,
  locals: Vec<Local<'a>>,
  groups: Vec<Vec<Checked<'a>>>,
  unpacks: Vec<Vec<Step>>,
}

fn child(path: &[Step], index: usize) -> Vec<Step> {
  extend(path, Step::Field(index as u32))
}

fn union_case(subject: &Ty, tag: usize) -> Case {
  match subject.present_members() {
    Some([Ty::Param(slot)]) => Case::Nullable(*slot, tag),
    _ => Case::Tag(tag),
  }
}

fn union_payload(path: &[Step], subject: &Ty) -> Vec<Step> {
  match subject.present_members() {
    Some([Ty::Param(slot)]) => extend(path, Step::Present(*slot)),
    _ => child(path, 1),
  }
}

fn extend(path: &[Step], step: Step) -> Vec<Step> {
  let mut projection = path.to_vec();
  projection.push(step);
  projection
}

fn tuple_fields(subject: &Ty, span: Span) -> Result<&[Ty]> {
  match subject {
    Ty::Tuple(fields) => Ok(fields),
    Ty::NoneType => Ok(&[]),
    other => Err(span.error(format!("expected a tuple, found {other}"))),
  }
}

impl Builder<'_, '_> {
  pub(super) fn consumes_python(&self, ty: &Ty, pattern: &Pattern) -> Result<bool> {
    Ok(
      !self
        .check_pattern(&[], ty, pattern, false)?
        .unpacks
        .is_empty(),
    )
  }

  // An initializer called inside a binding prologue receives the
  // already projected fields. It must never iterate a parameter again.
  pub(super) fn initializer_bindings<'a>(
    &self,
    ty: &Ty,
    pattern: &'a Pattern,
  ) -> Result<Vec<(&'a Ident, Ty)>> {
    let plan = self.check_pattern(&[], ty, pattern, false)?;
    Ok(
      plan
        .bindings()
        .iter()
        .map(|local| (local.name, local.ty.clone()))
        .collect(),
    )
  }

  // Reuse ordinary pattern validation when a type preview needs the
  // local names of an earlier binding, without emitting tests or projections.
  pub(super) fn pattern_types<'a>(
    &self,
    subject: &Ty,
    pattern: &'a Pattern,
    conditional: bool,
  ) -> Option<related::Bindings<'a>> {
    let plan = self
      .check_pattern(&[], subject, pattern, conditional)
      .ok()?;
    Some(
      plan
        .bindings()
        .into_iter()
        .map(|local| {
          (
            local.name.local_key(),
            LocalType::owned(local.ty.clone(), local.mutable),
          )
        })
        .collect(),
    )
  }

  fn check_pattern<'a>(
    &self,
    path: &[Step],
    subject: &Ty,
    pattern: &'a Pattern,
    conditional: bool,
  ) -> Result<Checked<'a>> {
    let mut plan = Checked {
      span: pattern.span,
      conditional,
      tests: Vec::new(),
      locals: Vec::new(),
      groups: Vec::new(),
      unpacks: Vec::new(),
    };
    self.collect_pattern(&mut plan, path, subject, pattern)?;
    unique(
      plan.bindings().iter().map(|local| local.name),
      "pattern binding",
    )?;
    if !conditional && !plan.always_matches()? {
      let mut error = refutable(pattern);
      if let [choices] = plan.groups.as_slice() {
        error.span = choices[0].span.through(choices.last().unwrap().span);
      }
      return Err(error);
    }
    Ok(plan)
  }

  fn pattern_matches(&self, path: &TypePath, template: &Ty, subject: &Ty) -> Result<bool> {
    if path.args.is_empty() {
      return Ok(infer(template, subject, &mut Substitution::new()));
    }
    // Self in an impl binds the owner's parameters to the current
    // function's types. A plain name can match any instantiation.
    let (template, slots) = self.env.expression_template(path, template)?;
    let bound = self.type_arguments(&path.name, &path.args, slots)?;
    Ok(substitute(&template, &bound, path.name.span)?.as_ref() == Some(subject))
  }

  fn python_tuple<'a>(
    &self,
    plan: &mut Checked<'a>,
    path: &[Step],
    span: Span,
    prefix: &'a [Pattern],
    rest: Option<&'a PatternRest>,
    suffix: &'a [Pattern],
  ) -> Result<()> {
    // The rest occupies one slot regardless of how many items it collects.
    let width = prefix.len() + usize::from(rest.is_some()) + suffix.len();
    TypeSize::tuple_copies(&Ty::Tuple(vec![Ty::PyObject]), width, span)?;
    let site = plan.unpacks.len();
    let step = if let Some(rest) = rest {
      let before = u8::try_from(prefix.len()).map_err(|_| {
        rest
          .span
          .error("at most 255 fields may precede a Python tuple rest")
      })?;
      Step::UnpackRest(before, suffix.len() as u32, site)
    } else {
      Step::Unpack(width as u32, site)
    };
    let unpacked = extend(path, step);
    plan.unpacks.push(unpacked.clone());
    for (i, part) in prefix.iter().enumerate() {
      self.collect_pattern(plan, &child(&unpacked, i), &Ty::PyObject, part)?;
    }
    if let Some((name, mutable)) = rest.and_then(|r| r.binding.as_ref())
      && name.value != "_"
    {
      plan.locals.push(Local {
        path: child(&unpacked, prefix.len()),
        name,
        mutable: *mutable,
        ty: Ty::PyObject,
      });
    }
    for (i, part) in suffix.iter().enumerate() {
      let field = child(&unpacked, width - suffix.len() + i);
      self.collect_pattern(plan, &field, &Ty::PyObject, part)?;
    }
    Ok(())
  }

  fn collect_pattern<'a>(
    &self,
    plan: &mut Checked<'a>,
    path: &[Step],
    subject: &Ty,
    pattern: &'a Pattern,
  ) -> Result<()> {
    use PatternKind as P;
    let case = match &pattern.value {
      P::Bind(name, mutable) | P::At(name, mutable, _) => {
        if name.value != "_" {
          plan.locals.push(Local {
            path: path.to_vec(),
            name,
            mutable: *mutable,
            ty: subject.clone(),
          });
        }
        // The alias and its test refer to the same projection. Only
        // the inner pattern adds restrictions to the coverage plan.
        if let P::At(_, _, inner) = &pattern.value {
          return self.collect_pattern(plan, path, subject, inner);
        }
        return Ok(());
      }
      P::Tuple(parts) if subject.is_python() && !parts.is_empty() && !plan.conditional => {
        return self.python_tuple(plan, path, pattern.span, parts, None, &[]);
      }
      P::TupleRest(parts) if subject.is_python() && !plan.conditional => {
        return self.python_tuple(
          plan,
          path,
          pattern.span,
          &parts.prefix,
          parts.rest.as_ref(),
          &parts.suffix,
        );
      }
      P::Tuple(patterns) if patterns.is_empty() && subject.present_members().is_some() => {
        if !plan.conditional {
          return Err(refutable(pattern));
        }
        union_case(subject, subject.present_members().unwrap().len())
      }
      P::Tuple(patterns) => {
        let fields = tuple_fields(subject, pattern.span)?;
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
      P::TupleRest(parts) => {
        let fields = tuple_fields(subject, pattern.span)?;
        let start = parts.prefix.len();
        let required = start + parts.suffix.len();
        if fields.len() < required {
          return Err(pattern.span.error(format!(
            "tuple has {} {}, pattern needs at least {required}",
            fields.len(),
            if fields.len() == 1 { "field" } else { "fields" },
          )));
        }
        let end = fields.len() - parts.suffix.len();
        for (i, field) in parts.prefix.iter().enumerate() {
          self.collect_pattern(plan, &child(path, i), &fields[i], field)?;
        }
        if let Some((name, mutable)) = parts.rest.as_ref().and_then(|r| r.binding.as_ref())
          && name.value != "_"
        {
          // A rest binds fixed fields. It adds no test and a whole
          // tuple binding can reuse the input, including unit.
          let path = if required == 0 {
            path.to_vec()
          } else {
            extend(path, Step::TupleRest(start as u32, (end - start) as u32))
          };
          plan.locals.push(Local {
            path,
            name,
            mutable: *mutable,
            ty: Ty::tuple(fields[start..end].to_vec()),
          });
        }
        for (i, field) in parts.suffix.iter().enumerate() {
          self.collect_pattern(plan, &child(path, end + i), &fields[end + i], field)?;
        }
        return Ok(());
      }
      P::Struct {
        path: ty_path,
        fields,
        rest,
      } => {
        let name = &ty_path.name;
        unique(fields.iter().map(|(name, _)| name), "field")?;
        let Some(template @ Ty::Struct(key, _)) = self.env.lookup_type(name) else {
          return Err(self.env.unknown_item(name, "struct"));
        };
        if !self.pattern_matches(ty_path, template, subject)? {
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
          && let Some((missing, _)) = self.env.structs[key.as_str()]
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
      P::List(parts) if plan.conditional || Shape::of(parts).unconditional() => {
        return self.collect_list_pattern(plan, path, subject, parts, pattern.span);
      }
      P::Or(branches) => {
        let group = branches
          .iter()
          .map(|branch| self.check_pattern(path, subject, branch, true))
          .collect::<Result<Vec<_>>>()?;
        alternatives::check_bindings(&group)?;
        plan.groups.push(group);
        return Ok(());
      }
      P::Variant(ty_path, variant, params) => {
        let name = &ty_path.name;
        // Resolve a qualified shorthand like core::Some in its own
        // module. A user enum's ordinary variant keeps its spelling.
        let variant = if variant.value.contains("::") {
          self.prelude_name(variant)
        } else {
          std::borrow::Cow::Borrowed(variant)
        };
        let (ty, tag, fields) = self.variant_info(name, &variant)?;
        if !self.pattern_matches(ty_path, &ty, subject)? {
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
        if ty.present_members().is_some() {
          if !plan.conditional && *subject != Ty::NoneType {
            return Err(refutable(pattern));
          }
          return self.nullable_pattern(plan, path, subject, params.first(), pattern.span);
        }
        let Ty::Enum(key, args) = subject else {
          unreachable!()
        };
        let choices = self.env.enums[key.as_str()].len();
        let projection = self
          .env
          .transparent
          .get(subject)
          .map(|layout| layout.first + tag);
        if plan.conditional {
          plan.tests.push(Rc::new(Test {
            path: path.to_vec(),
            case: match projection {
              Some(index) => Case::Transparent(tag, index),
              None => Case::Tag(tag),
            },
            choices,
          }));
        } else if choices != 1 {
          return Err(refutable(pattern));
        }
        let bound = args.iter().cloned().enumerate().collect();
        for (i, (param, field)) in params.iter().zip(&fields).enumerate() {
          let ty = substitute(field, &bound, param.span)?
            .ok_or_else(|| param.span.error("unresolved enum arguments"))?;
          let field_path = match projection {
            Some(index) => extend(path, Step::Transparent(index)),
            None => child(path, i + 1),
          };
          self.collect_pattern(plan, &field_path, &ty, param)?;
        }
        return Ok(());
      }
      P::Literal(Constant::None) if *subject == Ty::NoneType => return Ok(()),
      P::Range(parts) => {
        let range = Interval::check(subject, parts, pattern.span)?;
        if range == Interval::all() {
          return Ok(());
        }
        if !plan.conditional {
          return Err(refutable(pattern));
        }
        Case::Range(Rc::new(range))
      }
      _ if !plan.conditional => return Err(refutable(pattern)),
      P::Typed(part, ty) if let Ty::Exception(base) = subject => {
        let member = self.ty(ty)?;
        let Ty::Exception(kind) = member else {
          return Err(ty.span.error("expected an exception type"));
        };
        if !kind.accepts(*base) {
          if !base.accepts(kind) {
            return Err(ty.span.error(format!("{member} cannot match {subject}")));
          }
          // Python subclasses form an open set. Require a fallback for
          // the remaining values, even if all known subclasses appear.
          plan.tests.push(Rc::new(Test {
            path: path.to_vec(),
            case: Case::Exception(kind),
            choices: 0,
          }));
        }
        return self.collect_pattern(plan, path, &member, part);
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
        plan.tests.push(Rc::new(Test {
          path: path.to_vec(),
          case: union_case(subject, tag),
          choices: members.len(),
        }));
        let projection = if member == Ty::NoneType {
          // The singleton may have no storage at all in an erased T?.
          extend(path, Step::Absent)
        } else {
          union_payload(path, subject)
        };
        return self.collect_pattern(plan, &projection, &member, part);
      }
      P::Int(n) if *subject == Ty::I32 => Case::Int(
        i32::try_from(*n).map_err(|_| pattern.span.error("integer outside the i32 range"))?,
      ),
      P::Int(n) if *subject == Ty::Int => Case::Literal(Rc::new(Constant::Int((*n).into()))),
      P::Literal(Constant::None) if let Ty::Union(members) = subject => union_case(
        subject,
        members.binary_search(&Ty::NoneType).map_err(|_| {
          pattern
            .span
            .error(format!("None is not a member of {subject}"))
        })?,
      ),
      P::Literal(value) if subject.scalar() == Some(value.kind()) => literal_case(value),
      P::Str(s) if *subject == Ty::Str => Case::Str(s.as_str().into()),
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
    plan.tests.push(Rc::new(Test {
      path: path.to_vec(),
      case,
      choices,
    }));
    Ok(())
  }

  fn nullable_pattern<'a>(
    &self,
    plan: &mut Checked<'a>,
    path: &[Step],
    subject: &Ty,
    part: Option<&'a Pattern>,
    span: Span,
  ) -> Result<()> {
    if part.is_none() && *subject == Ty::NoneType {
      return Ok(());
    }
    let Some(present) = subject.present_members() else {
      return Err(span.error(format!("expected a nullable value, found {subject}")));
    };
    let test = |tag| {
      Rc::new(Test {
        path: path.to_vec(),
        case: union_case(subject, tag),
        choices: present.len() + 1,
      })
    };
    let Some(part) = part else {
      plan.tests.push(test(present.len()));
      return Ok(());
    };
    if let PatternKind::Typed(_, ty) = &part.value
      && self.ty(ty)? != Ty::NoneType
    {
      return self.collect_pattern(plan, path, subject, part);
    }
    if let [ty] = present {
      plan.tests.push(test(0));
      return self.collect_pattern(plan, &union_payload(path, subject), ty, part);
    }
    // Every present tag is also a valid tag of the smaller union. Keep
    // the original register and cover exactly those alternatives.
    let branches = (0..present.len())
      .map(|tag| Checked {
        span,
        conditional: true,
        tests: vec![test(tag)],
        groups: Vec::new(),
        locals: Vec::new(),
        unpacks: Vec::new(),
      })
      .collect();
    plan.groups.push(branches);
    self.collect_pattern(plan, path, &Ty::Union(present.to_vec()), part)
  }

  fn bind_local(&mut self, name: &Ident, mut value: Value, mutable: bool) {
    if mutable {
      value.reg = self.op(Op::Copy(value.reg));
    }
    self.bind(name, value, mutable);
  }

  pub(super) fn bind_pattern(&mut self, pattern: &Pattern, row: traversal::Row) -> Result<()> {
    let mut checked = self.check_pattern(&[], row.ty(), pattern, false)?;
    // Exhaustive alternatives need a runtime choice only if they
    // read different parts of the subject.
    checked.common_projections();
    if !checked.groups.is_empty() {
      let subject = Subject::Value(row.register(self));
      let (_, pending) = self.test_checked(&subject, checked);
      pending.bind(self);
      return Ok(());
    }
    let mut fields = BTreeMap::new();
    // Unpacking consumes input even when every field is discarded.
    // Cache the result before selecting individual bindings.
    for path in &checked.unpacks {
      self.project_row(&row, path, &mut fields);
    }
    for Local {
      path,
      name,
      ty,
      mutable,
    } in checked.locals
    {
      let reg = self.project_row(&row, &path, &mut fields);
      self.bind_local(name, Value { reg, ty }, mutable);
    }
    Ok(())
  }

  pub(super) fn pattern_condition<'a>(
    &mut self,
    pattern: &'a Pattern,
    expr: &Expr,
  ) -> Result<(Reg, PendingBindings<'a>)> {
    let (subject_ty, subject) = self.pattern_subject(expr)?;
    let checked = self.check_pattern(&[], &subject_ty, pattern, true)?;
    if checked.always_matches()? {
      return Err(pattern.span.error("this pattern always matches")
        .help("Use a `let` declaration for an unconditional binding, or test a field or variant that can differ."));
    }
    let (success, pending) = self.test_checked(&subject, checked);
    Ok((success.expect("a refutable pattern has a test"), pending))
  }

  fn length_test(&mut self, len: Reg, shape: Shape) -> Reg {
    let needed = self.op(Op::Int(shape.width() as i32));
    let op = if shape.exact { Binary::Eq } else { Binary::Ge };
    self.op(Op::Binary(op, len, needed))
  }

  fn case_test(&mut self, subject: Reg, case: Case) -> Reg {
    let (a, b) = match case {
      Case::Tag(tag) => (self.op(Op::Field(subject, 0)), self.op(Op::Int(tag as i32))),
      Case::Exception(kind) => return self.op(Op::ExceptionIs(subject, kind)),
      Case::Transparent(_, index) => return self.transparent_case(subject, index),
      Case::Nullable(slot, tag) => {
        let missing = self.option_missing(subject, &Ty::Param(slot));
        return if tag == 0 {
          self.op(Op::Unary(Unary::Not, missing))
        } else {
          missing
        };
      }
      Case::Length(shape) => {
        let len = self.op(Op::Length(subject));
        return self.length_test(len, shape);
      }
      Case::Bool(b) => (subject, self.op(Op::Bool(b))),
      Case::Int(n) => (subject, self.op(Op::Int(n))),
      Case::Range(range) => return self.range_test(subject, &range),
      Case::Literal(value) => {
        let kind = value.kind();
        let literal = self.literal((*value).clone());
        let eq = Primitive::new(Operation::Eq, kind, Some(kind));
        return self.op(Op::Apply(eq, subject, Some(literal.reg)));
      }
      Case::Str(s) => {
        let literal = self.op(Op::Str(s.to_string()));
        return self.op(Op::StrEqual(subject, literal));
      }
    };
    self.op(Op::Binary(Binary::Eq, a, b))
  }

  // Each later test runs only if every earlier test succeeded. In
  // particular a missing payload is never read, even for a failed guard.
  fn test_pattern(
    &mut self,
    subject: &Subject,
    tests: &[Rc<Test>],
    fields: &mut Projections,
  ) -> Option<Reg> {
    let mut success = None;
    for test in tests {
      let start = self.code.len();
      let result = match (subject, test.path.as_slice(), &test.case) {
        (Subject::Rows(rows), [], Case::Length(shape)) => self.length_test(rows.length, *shape),
        _ => {
          let field = self.project_subject(subject, &test.path, fields);
          self.case_test(field, test.case.clone())
        }
      };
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
    expected: Hint<'_>,
    tail: bool,
  ) -> Result<Value> {
    let (subject_ty, subject) = self.pattern_subject(expr)?;
    let hint = if matches!(expected, Hint::Value(None)) && arms.len() > 1 {
      related::Preview::new(self).related(arms, |preview, arm| {
        let plan = self
          .check_pattern(&[], &subject_ty, &arm.pattern, true)
          .ok()?;
        let names = plan
          .bindings()
          .into_iter()
          .map(|local| {
            (
              local.name.local_key(),
              LocalType::borrowed(&local.ty, local.mutable),
            )
          })
          .collect();
        let visible = preview.guard_scope(arm, Some(names));
        preview.expr(&arm.body, visible.as_ref())
      })
    } else {
      None
    };
    let expected = expected.or(hint.as_ref());
    let result = self.new_reg();
    let matched = (!tail).then(|| self.op(Op::Bool(false)));
    let mut ty = Ty::Never;
    let mut covered = Coverage::default();
    for arm in arms {
      let checked = self.check_pattern(&[], &subject_ty, &arm.pattern, true)?;
      covered.add(&checked, !arm.guard.is_empty())?;
      let (code, arm_ty) = self.region(|b| {
        let (take, pending) = b.test_checked(&subject, checked);
        let (code, arm_ty) = b.region(|b| {
          pending.bind(b);
          b.guarded_arm(arm, |b| {
            let hint = expected.or((ty != Ty::Never).then_some(&ty));
            let value = b.expr_at(&arm.body, hint, tail)?;
            if value.ty != Ty::Never {
              if let Some(matched) = matched {
                b.emit(Inst::Set(result, Op::Copy(value.reg)));
                b.emit(Inst::Set(matched, Op::Bool(true)));
              } else {
                // A successful tail arm is done. Returning here also exposes
                // recursive calls to the shared tail-call pass.
                b.transfer(Transfer::Return(value.reg));
              }
            }
            Ok(value.ty)
          })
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
    if let Some(missing) = covered.missing(self.env, &subject_ty, expr.span)? {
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
