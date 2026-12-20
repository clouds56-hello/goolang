//! A choice shares the tests outside it and merges bindings by name.
//! In particular, independent sibling choices produce consecutive tests,
//! without duplicating code for their Cartesian product.

use super::*;

impl<'a> Checked<'a> {
  pub(super) fn bindings(&self) -> Vec<&Local<'a>> {
    let mut result: Vec<_> = self.locals.iter().collect();
    for group in &self.groups {
      // All branches of a checked group expose the same names and types.
      result.extend(group[0].bindings());
    }
    result.sort_unstable_by_key(|local| local.name.span.start);
    result
  }

  // Called only after proving exhaustiveness. A group such as
  // Ok(n) | Err(n) binds n at slot one in either case. Project it once
  // without a tag test. Nested groups stay under their enclosing tests.
  pub(super) fn common_projections(&mut self) {
    self.groups.retain_mut(|choices| {
      // A nested choice may filter only one branch of this group.
      // Its tests still decide whether to try the next alternative.
      let (first, rest) = choices.split_first_mut().unwrap();
      if !first.groups.is_empty()
        || rest.iter().any(|branch| {
          !branch.groups.is_empty()
            || first.locals.len() != branch.locals.len()
            || first
              .locals
              .iter()
              .zip(&branch.locals)
              .any(|(a, b)| a.name.value != b.name.value || a.path != b.path)
        })
      {
        return true;
      }
      self.locals.append(&mut first.locals);
      false
    });
  }

  fn named_bindings(&self) -> BTreeMap<&'a str, &Local<'a>> {
    self
      .bindings()
      .into_iter()
      .map(|binding| (binding.name.value.as_str(), binding))
      .collect()
  }
}

pub(super) fn check_bindings(group: &[Checked<'_>]) -> Result<()> {
  let expected = group[0].named_bindings();
  for branch in &group[1..] {
    let actual = branch.named_bindings();
    for (&name, first) in &expected {
      let Some(local) = actual.get(name) else {
        return Err(
          branch
            .span
            .error(format!("pattern alternative does not bind `{name}`"))
            .previous(first.name.span)
            .help("Bind the same names in every alternative, or use `_` to ignore a value."),
        );
      };
      if first.ty != local.ty {
        return Err(
          local
            .name
            .span
            .error(format!(
              "pattern binding `{name}` has type {}, expected {} in every alternative",
              local.ty, first.ty
            ))
            .previous(first.name.span),
        );
      }
      if first.mutable != local.mutable {
        return Err(
          local
            .name
            .span
            .error(format!(
              "pattern binding `{name}` must have the same mutability in every alternative"
            ))
            .previous(first.name.span),
        );
      }
    }
    if let Some((&name, local)) = actual
      .iter()
      .find(|(name, _)| !expected.contains_key(*name))
    {
      return Err(
        local
          .name
          .span
          .error(format!("first pattern alternative does not bind `{name}`"))
          .previous(group[0].span),
      );
    }
  }
  Ok(())
}

impl Builder<'_, '_> {
  pub(super) fn test_checked<'a>(
    &mut self,
    subject: &Subject,
    checked: Checked<'a>,
  ) -> (Option<Reg>, PendingBindings<'a>) {
    let mut pending = PendingBindings {
      subject: subject.clone(),
      locals: checked.locals,
      fields: Projections::default(),
      selected: Vec::new(),
    };
    for path in &checked.unpacks {
      self.project_subject(subject, path, &mut pending.fields);
    }
    let mut success = self.test_pattern(subject, &checked.tests, &mut pending.fields);
    for group in checked.groups {
      let start = self.code.len();
      let (matched, selected) = self.select_alternative(subject, group);
      pending.selected.extend(selected);
      if let Some(previous) = success {
        self.emit(Inst::Set(previous, Op::Copy(matched)));
        let code = self.code.split_off(start);
        self.emit(Inst::If(previous, code, vec![]));
      } else {
        success = Some(matched);
      }
    }
    (success, pending)
  }

  fn select_alternative<'a>(
    &mut self,
    subject: &Subject,
    group: Vec<Checked<'a>>,
  ) -> (Reg, Vec<Selected<'a>>) {
    let matched = self.op(Op::Bool(false));
    let slots: BTreeMap<_, _> = group[0]
      .named_bindings()
      .into_iter()
      .map(|(name, binding)| {
        let value = Value {
          reg: self.new_reg(),
          ty: binding.ty.clone(),
        };
        (
          name,
          Selected {
            name: binding.name,
            value,
            mutable: binding.mutable,
          },
        )
      })
      .collect();
    for (index, branch) in group.into_iter().enumerate() {
      let start = self.code.len();
      let (test, pending) = self.test_checked(subject, branch);
      let on_success = self.code.len();
      for local in pending.resolve(self) {
        let slot = &slots[local.name.value.as_str()];
        self.emit(Inst::Set(slot.value.reg, Op::Copy(local.value.reg)));
      }
      self.emit(Inst::Set(matched, Op::Bool(true)));
      if let Some(test) = test {
        let code = self.code.split_off(on_success);
        self.emit(Inst::If(test, code, vec![]));
      }
      if index > 0 {
        let code = self.code.split_off(start);
        self.emit(Inst::If(matched, vec![], code));
      }
    }
    (matched, slots.into_values().collect())
  }
}
