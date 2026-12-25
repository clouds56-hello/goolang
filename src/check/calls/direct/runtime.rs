//! Python values can match declarations that a static signature cannot
//! prove applicable. Test objects once per operand and class at this call.
//! Neither the type of a previous object nor a stub proves instance identity.

use super::*;
use specificity::{ClassPair, Coverage, Preference};
use std::collections::BTreeSet;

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
type Hierarchy = BTreeMap<ClassPair, Reg>;
// Each user contributes its current applicability flag. None means a
// candidate needs this test regardless of any previous arguments.
type Requests<T> = BTreeMap<T, BTreeSet<Option<Reg>>>;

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

  fn fold_flags(&mut self, op: Binary, flags: impl Iterator<Item = Reg>) -> Reg {
    flags
      .reduce(|a, b| {
        if a == b {
          a
        } else {
          self.op(Op::Binary(op, a, b))
        }
      })
      .expect("nonempty dispatch test")
  }

  // Python hooks are observable. Never run a check for a candidate that
  // already failed an earlier argument, or compare two unrelated matches.
  fn requested_test(&mut self, users: BTreeSet<Option<Reg>>, test: PythonOp) -> Reg {
    let op = Op::Python(Box::new(test));
    if users.contains(&None) {
      return self.value(Ty::Bool, op).reg;
    }
    let needed = self.fold_flags(Binary::BitOr, users.into_iter().flatten());
    let flag = self.value(Ty::Bool, Op::Bool(false)).reg;
    self.emit(Inst::If(needed, vec![Inst::Set(flag, op)], vec![]));
    flag
  }

  fn match_slot(
    &mut self,
    slot: usize,
    value: Reg,
    calls: &[Candidate<'_>],
    applicable: &mut [Option<Reg>],
  ) -> Tests {
    let mut requests = Requests::new();
    let mut pending = Vec::new();
    for (call, flag) in calls.iter().zip(applicable) {
      if call.guards.binary_search(&slot).is_err() {
        continue;
      }
      let ty = &call.params[slot];
      let members = match ty {
        Ty::Union(items) => items.as_slice(),
        _ => std::slice::from_ref(ty),
      };
      for member in members {
        requests.entry(test_key(member)).or_default().insert(*flag);
      }
      pending.push((flag, ty));
    }
    let mut tests = Tests::new();
    for (ty, users) in requests {
      let test = self.requested_test(
        users,
        PythonOp::Matches {
          value,
          ty: ty.clone(),
        },
      );
      tests.insert(ty, test);
    }
    for (flag, ty) in pending {
      let key = test_key(ty);
      let test = if let Some(&test) = tests.get(&key) {
        test
      } else {
        let Ty::Union(items) = ty else { unreachable!() };
        let combined = self.fold_flags(Binary::BitOr, items.iter().map(|t| tests[&test_key(t)]));
        tests.insert(key, combined);
        combined
      };
      *flag = Some(match *flag {
        None => test,
        Some(prev) => self.op(Op::Binary(Binary::BitAnd, prev, test)),
      });
    }
    tests
  }

  fn runtime_coverage(&mut self, coverage: Coverage, hierarchy: &Hierarchy) -> Reg {
    match coverage {
      Coverage::Never => self.op(Op::Bool(false)),
      Coverage::Always => self.op(Op::Bool(true)),
      Coverage::Classes(checks) => {
        let mut required = Vec::new();
        for options in checks {
          required.push(self.fold_flags(Binary::BitOr, options.iter().map(|pair| hierarchy[pair])));
        }
        self.fold_flags(Binary::BitAnd, required.into_iter())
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
    let mut applicable = vec![None; calls.len()];
    let tests: Vec<_> = values
      .iter()
      .enumerate()
      .map(|(slot, value)| self.match_slot(slot, value.reg, calls, &mut applicable))
      .collect();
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
          && matches!(first.compare(other, self, site.span)?, Preference::First)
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
    let mut requests = Requests::new();
    let mut comparisons = Vec::new();
    let reject = |slot| Inst::Set(best[slot], Op::Bool(false));
    for (i, a) in calls.iter().enumerate() {
      for (j, b) in calls.iter().enumerate().take(i) {
        match a.compare(b, self, site.span)? {
          Preference::Neither => continue,
          Preference::Second => {
            self.emit(Inst::If(applicable[j], vec![reject(i)], vec![]));
          }
          Preference::First => {
            self.emit(Inst::If(applicable[i], vec![reject(j)], vec![]));
          }
          Preference::Runtime(ab, ba) => {
            let both = if a.guards.is_empty() {
              applicable[j]
            } else if b.guards.is_empty() {
              applicable[i]
            } else {
              self.op(Op::Binary(Binary::BitAnd, applicable[i], applicable[j]))
            };
            for relation in [&ab, &ba] {
              if let Coverage::Classes(checks) = relation {
                for pair in checks.iter().flatten() {
                  requests.entry(pair.clone()).or_default().insert(Some(both));
                }
              }
            }
            comparisons.push((i, j, both, ab, ba));
          }
        }
      }
    }

    // Repeated positions and crossed signatures can ask the same class
    // question many times. Share only within this call, after matching.
    let mut hierarchy = Hierarchy::new();
    for (pair, users) in requests {
      let (child, parent) = pair.clone();
      let flag = self.requested_test(users, PythonOp::Subclass { child, parent });
      hierarchy.insert(pair, flag);
    }
    for (i, j, both, ab, ba) in comparisons {
      let defaults = calls[i]
        .layout
        .omitted
        .len()
        .cmp(&calls[j].layout.omitted.len());
      let (compare, ()) = self.scoped(|builder| {
        let ab = builder.runtime_coverage(ab, &hierarchy);
        let ba = builder.runtime_coverage(ba, &hierarchy);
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
    Ok(best)
  }

  fn unique_match(&mut self, name: &str, flags: &[Reg]) -> Reg {
    let choice = self.op(Op::Int(-1));
    let missing = self.op(Op::Int(-1));
    for (index, &flag) in flags.iter().enumerate() {
      if index == 0 {
        self.emit(Inst::If(flag, vec![Inst::Set(choice, Op::Int(0))], vec![]));
        continue;
      }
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
