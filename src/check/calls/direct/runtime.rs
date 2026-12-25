//! Python values can match declarations that a static signature cannot
//! prove applicable. Test objects once per operand and class at this call.
//! Neither the type of a previous object nor a stub proves instance identity.

use super::*;
use specificity::Coverage;

// A live handle can already carry an item contract. Preserve it even
// across a class change such as List<int> to Sequence<int>. A raw handle
// can adopt a contract, with the checks deferred to element reads.
pub(super) fn compatible_items(actual: &Ty, target: &Ty) -> bool {
  if let (Some(a), Some(b)) = (actual.python_item(), target.python_item())
    && a != b
  {
    return false;
  }
  match (actual, target) {
    (
      Ty::PythonDict(_, a) | Ty::PythonMapping(_, a),
      Ty::PythonDict(_, b) | Ty::PythonMapping(_, b),
    ) => a == b,
    _ => true,
  }
}

// A Python integer never advertises an i32 width. Snapshot collections,
// views and TypedDicts also need explicit evidence. An actual Goo dictionary
// does carry its contract in its private CPython class.
pub(super) fn testable(actual: &Ty, target: &Ty) -> bool {
  if !actual.is_python() || target.has_param() {
    return false;
  }
  match target {
    Ty::Bool
    | Ty::Int
    | Ty::Float
    | Ty::Complex
    | Ty::Str
    | Ty::Bytes
    | Ty::NoneType
    | Ty::Exception(_)
    | Ty::PythonClass(_) => true,
    Ty::Dict(..) => target.shared_dictionary(),
    Ty::Union(members) => {
      target.checked_python_value() && members.iter().all(|m| testable(actual, m))
    }
    Ty::PythonTypedDict(_) | Ty::PythonView { .. } => false,
    _ if target.python_class().is_some() => compatible_items(actual, target),
    _ => false,
  }
}

// One table per argument position, shared by all overloads and by the
// decoding of a winning union. Multiple contracts may use the same class.
type Tests = BTreeMap<Ty, Reg>;

fn test_key(ty: &Ty) -> Ty {
  ty.python_class()
    .map_or_else(|| ty.clone(), |path| Ty::PythonClass(path.clone()))
}

impl Builder<'_, '_> {
  fn matched_input(&mut self, value: Value, ty: &Ty) -> Value {
    if ty.python_reference() {
      // Already checked. Repeating an instance hook can run user code
      // again and can even give a different answer.
      return self.value(ty.clone(), Op::Copy(value.reg));
    }
    // Decode the winning scalar or recover a native shared dictionary
    // handle only after dispatch has committed to its signature.
    self.check_python_result(value.reg, ty, format!("expected {ty}"))
  }

  fn python_test(&mut self, test: PythonOp) -> Reg {
    self.value(Ty::Bool, Op::Python(Box::new(test))).reg
  }

  fn match_argument(&mut self, value: Reg, ty: &Ty, tests: &mut Tests) -> Reg {
    let key = test_key(ty);
    if let Some(&reg) = tests.get(&key) {
      return reg;
    }
    let reg = if let Ty::Union(members) = ty {
      let mut any = self.match_argument(value, &members[0], tests);
      for member in &members[1..] {
        let next = self.match_argument(value, member, tests);
        any = self.op(Op::Binary(Binary::BitOr, any, next));
      }
      any
    } else {
      self.python_test(PythonOp::Matches {
        value,
        ty: ty.clone(),
      })
    };
    tests.insert(key, reg);
    reg
  }

  fn runtime_coverage(&mut self, coverage: Coverage) -> Reg {
    match coverage {
      Coverage::Never => self.op(Op::Bool(false)),
      Coverage::Always => self.op(Op::Bool(true)),
      Coverage::Classes(pairs) => {
        let mut result = None;
        for alternatives in pairs {
          let mut any = None;
          for (child, parent) in alternatives {
            let test = self.python_test(PythonOp::Subclass { child, parent });
            any = Some(match any {
              None => test,
              Some(left) => self.op(Op::Binary(Binary::BitOr, left, test)),
            });
          }
          let test = any.unwrap();
          result = Some(match result {
            None => test,
            Some(left) => self.op(Op::Binary(Binary::BitAnd, left, test)),
          });
        }
        result.unwrap()
      }
    }
  }

  pub(super) fn emit_python_dispatch(
    &mut self,
    site: &Site<'_>,
    calls: &[Candidate<'_>],
    values: &[Value],
    output: &Value,
  ) -> Result<()> {
    let mut tests = vec![Tests::new(); values.len()];
    let mut applicable = vec![None; calls.len()];
    for (slot, value) in values.iter().enumerate() {
      for (call, flag) in calls.iter().zip(&mut applicable) {
        if call.guards.contains(&slot) {
          let test = self.match_argument(value.reg, &call.params[slot], &mut tests[slot]);
          *flag = Some(match *flag {
            None => test,
            Some(prev) => self.op(Op::Binary(Binary::BitAnd, prev, test)),
          });
        }
      }
    }
    let mut invoke = |b: &mut Self, index: usize| {
      let call = &calls[index];
      let mut inputs = values.to_vec();
      for &slot in &call.guards {
        let ty = &call.params[slot];
        inputs[slot] = if let Ty::Union(members) = ty {
          b.matched_union(site, &values[slot], members, &tests[slot])?
        } else {
          b.matched_input(values[slot].clone(), ty)
        };
      }
      b.emit_choice(site, call, &inputs, output)
    };

    // The common specialization + catch-all case needs only one branch.
    if let [a, b] = calls {
      for (first, other, i) in [(a, b, 0), (b, a, 1)] {
        if let Some(test) = applicable[i]
          && applicable[1 - i].is_none()
          && first.better_than(other, self, site.span)?
        {
          let (yes, ()) = self.region(|b| invoke(b, i))?;
          let (no, ()) = self.region(|b| invoke(b, 1 - i))?;
          self.emit(Inst::If(test, yes, no));
          return Ok(());
        }
      }
    }

    let applicable = applicable
      .into_iter()
      .map(|flag| flag.unwrap_or_else(|| self.op(Op::Bool(true))))
      .collect::<Vec<_>>();
    let best = self.best_matches(site, calls, &applicable)?;
    let choice = self.unique_match(&site.name.value, &best);
    self.case_tree(choice, 0, calls.len(), &mut invoke)
  }

  fn matched_union(
    &mut self,
    site: &Site<'_>,
    value: &Value,
    members: &[Ty],
    tests: &Tests,
  ) -> Result<Value> {
    // Use the same precedence as checked Python union inputs. An exact
    // scalar wins over a class, and two class matches are ambiguous.
    let mut flags = members
      .iter()
      .map(|m| tests[&test_key(m)])
      .collect::<Vec<_>>();
    let mut exact = None;
    for (ty, &flag) in members.iter().zip(&flags) {
      if !ty.python_reference() {
        exact = Some(match exact {
          None => flag,
          Some(prev) => self.op(Op::Binary(Binary::BitOr, prev, flag)),
        });
      }
    }
    if let Some(hit) = exact {
      for (ty, flag) in members.iter().zip(&mut flags) {
        if ty.python_reference() {
          let guarded = self.op(Op::Copy(*flag));
          self.emit(Inst::If(
            hit,
            vec![Inst::Set(guarded, Op::Bool(false))],
            vec![],
          ));
          *flag = guarded;
        }
      }
    }
    let choice = self.unique_match(&site.name.value, &flags);
    let ty = Ty::Union(members.to_vec());
    let reg = self.new_reg();
    self.hints.record(reg, &ty);
    self.case_tree(choice, 0, members.len(), &mut |b, i| {
      let payload = b.matched_input(value.clone(), &members[i]);
      let result = b.coerce(payload, Some(&ty), site.span)?;
      b.emit(Inst::Set(reg, Op::Copy(result.reg)));
      Ok(())
    })?;
    Ok(Value { reg, ty })
  }

  fn best_matches(
    &mut self,
    site: &Site<'_>,
    calls: &[Candidate<'_>],
    applicable: &[Reg],
  ) -> Result<Vec<Reg>> {
    // Clear every strictly dominated candidate. Keep the original
    // applicability bits so a third candidate cannot make declaration
    // order observable by eliminating the winner of an earlier pair.
    let best = applicable
      .iter()
      .map(|&flag| self.op(Op::Copy(flag)))
      .collect::<Vec<_>>();
    for (i, a) in calls.iter().enumerate() {
      for (j, b) in calls.iter().enumerate().take(i) {
        let ab = a.covers(b, self, site.span)?;
        let ba = b.covers(a, self, site.span)?;
        let defaults = a.layout.omitted.len().cmp(&b.layout.omitted.len());
        let reject = |slot| Inst::Set(best[slot], Op::Bool(false));
        match (&ab, &ba) {
          (Coverage::Never, Coverage::Never) => continue,
          (Coverage::Always, Coverage::Never) => {
            self.emit(Inst::If(applicable[j], vec![reject(i)], vec![]));
          }
          (Coverage::Never, Coverage::Always) => {
            self.emit(Inst::If(applicable[i], vec![reject(j)], vec![]));
          }
          _ => {
            let both = self.op(Op::Binary(Binary::BitAnd, applicable[i], applicable[j]));
            let (compare, ()) = self.scoped(|builder| {
              let ab = builder.runtime_coverage(ab);
              let ba = builder.runtime_coverage(ba);
              let tie = match defaults {
                std::cmp::Ordering::Equal => vec![],
                std::cmp::Ordering::Less => vec![reject(j)],
                std::cmp::Ordering::Greater => vec![reject(i)],
              };
              builder.emit(Inst::If(
                ab,
                vec![Inst::If(ba, tie, vec![reject(i)])],
                vec![Inst::If(ba, vec![reject(j)], vec![])],
              ));
            });
            self.emit(Inst::If(both, compare, vec![]));
          }
        }
      }
    }
    Ok(best)
  }

  fn unique_match(&mut self, name: &str, flags: &[Reg]) -> Reg {
    let choice = self.op(Op::Int(-1));
    let missing = self.op(Op::Int(-1));
    for (index, &flag) in flags.iter().enumerate() {
      let empty = self.op(Op::Binary(Binary::Eq, choice, missing));
      self.emit(Inst::If(
        flag,
        vec![Inst::If(
          empty,
          vec![Inst::Set(choice, Op::Int(index as i32))],
          vec![Inst::Set(choice, Op::Int(-2))],
        )],
        vec![],
      ));
    }
    let check = PythonOp::RequireOverload {
      choice,
      name: name.to_owned(),
    };
    self.op(Op::Python(Box::new(check)))
  }
}
