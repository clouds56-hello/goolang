//! Plan one call after evaluating the supplied operands. Only the leaves
//! perform coercions, materialize defaults or invoke user code.

use super::*;
use std::collections::BTreeSet;

// Bound the product, including when each argument has only two choices.
const MAX_CASES: usize = 256;

pub(super) enum Plan<'a> {
  Direct(Candidate<'a>),
  Union { slot: usize, arms: Vec<Self> },
  Python(Vec<Candidate<'a>>),
}

impl Plan<'_> {
  pub(super) fn result(&self, span: Span) -> Result<Ty> {
    let mut leaves = Vec::new();
    self.leaves(&mut leaves);
    let result = Ty::union(leaves.iter().map(|call| call.result.clone()).collect());
    result.validate(false, span)?;
    Ok(result)
  }

  fn leaves<'a>(&'a self, out: &mut Vec<&'a Candidate<'a>>) {
    match self {
      Self::Direct(call) => out.push(call),
      Self::Python(calls) => out.extend(calls),
      Self::Union { arms, .. } => {
        for arm in arms {
          arm.leaves(out);
        }
      }
    }
  }
}

impl Site<'_> {
  fn selection_error(&self, actual: &[Ty], ambiguous: bool) -> Diagnostic {
    let reason = if ambiguous {
      "ambiguous call to"
    } else {
      "no matching overload of"
    };
    self.span.error(format!(
      "{reason} `{}` for ({})",
      self.name.value,
      format_types(&actual[self.implicit..], ", ")
    ))
  }
}

impl Builder<'_, '_> {
  pub(super) fn dispatch_call(
    &mut self,
    site: &Site<'_>,
    layouts: &[Layout<'_>],
    mut values: Vec<Value>,
  ) -> Result<Value> {
    let mut actual: Vec<_> = values.iter().map(|v| v.ty.clone()).collect();
    let plan = self.plan_call(site, layouts, &mut actual)?;
    if let Plan::Direct(call) = plan {
      return self.selected_call(site, &call, &values, true);
    }
    let result = plan.result(site.span)?;
    let dest = self.new_reg();
    self.hints.record(dest, &result);
    let output = Value {
      reg: dest,
      ty: result,
    };
    self.emit_plan(site, &plan, &mut values, &output)?;
    if let Some(facts) = &mut self.generated.inspection {
      let mut leaves = Vec::new();
      plan.leaves(&mut leaves);
      let mut choices = BTreeSet::new();
      for call in leaves {
        let types = site.targets.declaration_types(&call.bound, site.span)?;
        choices.insert((call.layout.id, types));
      }
      facts.multi(site.span, choices.into_iter(), self.env, self.generics);
    }
    Ok(output)
  }

  pub(super) fn plan_call<'a>(
    &mut self,
    site: &Site<'_>,
    layouts: &'a [Layout<'a>],
    actual: &mut [Ty],
  ) -> Result<Plan<'a>> {
    let mut slots = Vec::new();
    let mut count = 1;
    for (slot, ty) in actual.iter().enumerate() {
      let Ty::Union(members) = ty else { continue };
      // A common fixed input never changes applicability or inference.
      let first = &layouts[0].formal[slot];
      if (layouts.len() == 1
        && (!self.env.functions[layouts[0].id].source.is_multi()
          || !runtime::testable(&Ty::PyObject, first)))
        || (!first.has_param()
          && crate::types::accepts(first, ty, &mut Substitution::new())
          && layouts.iter().all(|l| l.formal[slot] == *first))
      {
        continue;
      }
      if members.len() > MAX_CASES / count {
        return Err(
          site
            .span
            .error(format!(
              "more than {MAX_CASES} combinations of union arguments to `{}`",
              site.name.value
            ))
            .help("Narrow an input with `is` or `match` before the call."),
        );
      }
      count *= members.len();
      slots.push(slot);
    }
    self.dispatch_plan(site, layouts, actual, &slots)
  }

  fn dispatch_plan<'a>(
    &mut self,
    site: &Site<'_>,
    layouts: &'a [Layout<'a>],
    actual: &mut [Ty],
    slots: &[usize],
  ) -> Result<Plan<'a>> {
    if let Some((&slot, rest)) = slots.split_first() {
      let original = actual[slot].clone();
      let Ty::Union(members) = &original else {
        unreachable!()
      };
      let mut arms = Vec::with_capacity(members.len());
      for member in members {
        actual[slot] = member.clone();
        arms.push(self.dispatch_plan(site, layouts, actual, rest)?);
      }
      actual[slot] = original;
      // Preserve the direct call when every tag selected the same
      // specialization and the original union already fits the input.
      if let Plan::Direct(first) = &arms[0]
        && arms.iter().all(|p| {
          matches!(p, Plan::Direct(c)
          if c.layout.id == first.layout.id && c.bound == first.bound)
        })
        && crate::types::accepts(&first.params[slot], &actual[slot], &mut Substitution::new())
      {
        return Ok(arms.swap_remove(0));
      }
      return Ok(Plan::Union { slot, arms });
    }
    let mut viable = self.applicable(site, layouts, actual)?;
    // A guaranteed match rules out strictly less specific implementations,
    // including their result types. Use the same ordering for static and
    // runtime calls. No declaration order tie-break is permitted.
    let mut dominated = BTreeSet::new();
    for (i, a) in viable.iter().enumerate() {
      for b in &viable[..i] {
        if !a.guards.is_empty() && !b.guards.is_empty() {
          continue;
        }
        match a.compare(b, self, site.span)? {
          specificity::Preference::First if a.guards.is_empty() => {
            dominated.insert(b.layout.id);
          }
          specificity::Preference::Second if b.guards.is_empty() => {
            dominated.insert(a.layout.id);
          }
          _ => (),
        }
      }
    }
    viable.retain(|c| !dominated.contains(&c.layout.id));
    if viable.iter().any(|c| !c.guards.is_empty()) {
      return Ok(Plan::Python(viable));
    }
    if viable.len() != 1 {
      return Err(site.selection_error(actual, !viable.is_empty()));
    }
    Ok(Plan::Direct(viable.pop().unwrap()))
  }

  fn emit_plan(
    &mut self,
    site: &Site<'_>,
    plan: &Plan<'_>,
    values: &mut [Value],
    output: &Value,
  ) -> Result<()> {
    match plan {
      Plan::Direct(call) => self.emit_choice(site, call, values, output)?,
      Plan::Python(calls) => self.emit_python_dispatch(site, calls, values, output)?,
      Plan::Union { slot, arms } => {
        let input = values[*slot].clone();
        let Ty::Union(members) = &input.ty else {
          unreachable!()
        };
        let generic = matches!(input.ty.present_members(), Some([Ty::Param(_)]));
        let tag = if generic {
          self.option_missing(input.reg, &members[0])
        } else {
          self.op(Op::Field(input.reg, 0))
        };
        self.case_tree(tag, 0, arms.len(), &mut |b, index| {
          let ty = members[index].clone();
          let reg = if ty == Ty::NoneType {
            b.op(Op::Unit)
          } else if generic {
            b.option_payload(input.reg, &ty)
          } else {
            b.op(Op::Field(input.reg, 1))
          };
          b.hints.record(reg, &ty);
          values[*slot] = Value { reg, ty };
          b.emit_plan(site, &arms[index], values, output)
        })?;
        values[*slot] = input;
      }
    }
    Ok(())
  }

  pub(super) fn emit_choice(
    &mut self,
    site: &Site<'_>,
    call: &Candidate<'_>,
    values: &[Value],
    output: &Value,
  ) -> Result<()> {
    let result = self.selected_call(site, call, values, false)?;
    let value = self.coerce(result, Some(&output.ty), site.span)?;
    self.emit(Inst::Set(output.reg, Op::Copy(value.reg)));
    Ok(())
  }

  // Balanced tests keep deeply populated overload groups out of the
  // recursion limits of the checker, CFG builder and bytecode emitters.
  pub(super) fn case_tree(
    &mut self,
    tag: Reg,
    lo: usize,
    hi: usize,
    leaf: &mut impl FnMut(&mut Self, usize) -> Result<()>,
  ) -> Result<()> {
    if hi == lo + 1 {
      return leaf(self, lo);
    }
    let mid = (lo + hi) / 2;
    let pivot = self.op(Op::Int(mid as i32));
    let left = self.op(Op::Binary(Binary::Lt, tag, pivot));
    let (yes, ()) = self.region(|b| b.case_tree(tag, lo, mid, leaf))?;
    let (no, ()) = self.region(|b| b.case_tree(tag, mid, hi, leaf))?;
    self.emit(Inst::If(left, yes, no));
    Ok(())
  }
}
