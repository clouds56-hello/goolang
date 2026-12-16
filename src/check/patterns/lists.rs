//! A length test protects all element accesses, including tests nested in
//! alternatives. A rest slice is a binding, never part of the test itself.

use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Shape {
  pub(super) prefix: u32,
  pub(super) suffix: u32,
  pub(super) exact: bool,
}

impl Shape {
  pub(super) fn of(parts: &ListPattern) -> Self {
    Self {
      prefix: parts.prefix.len() as u32,
      suffix: parts.suffix.len() as u32,
      exact: parts.rest.is_none(),
    }
  }

  pub(super) fn width(self) -> u32 {
    self.prefix + self.suffix
  }

  pub(super) fn unconditional(self) -> bool {
    !self.exact && self.width() == 0
  }

  pub(super) fn accepts(self, len: u32) -> bool {
    len == self.width() || !self.exact && len > self.width()
  }
}

impl Builder<'_, '_> {
  pub(super) fn collect_list_pattern<'a>(
    &self,
    plan: &mut Checked<'a>,
    path: &[Step],
    subject: &Ty,
    parts: &'a ListPattern,
    span: Span,
  ) -> Result<()> {
    let Ty::List(elem) = subject else {
      return Err(span.error(format!("expected a list, found {subject}")));
    };
    let shape = Shape::of(parts);
    if !shape.unconditional() {
      plan.tests.push(Rc::new(Test {
        path: path.to_vec(),
        case: Case::Length(shape),
        choices: 0,
      }));
    }
    for (i, pattern) in parts.prefix.iter().enumerate() {
      self.collect_pattern(plan, &extend(path, Step::Item(i as u32)), elem, pattern)?;
    }
    if let Some(PatternRest {
      binding: Some((name, mutable)),
      ..
    }) = &parts.rest
      && name.value != "_"
    {
      plan.locals.push(Local {
        path: extend(path, Step::Rest(shape.prefix, shape.suffix)),
        name,
        mutable: *mutable,
        ty: subject.clone(),
      });
    }
    for (i, pattern) in parts.suffix.iter().enumerate() {
      let at = Step::FromEnd(shape.suffix - i as u32);
      self.collect_pattern(plan, &extend(path, at), elem, pattern)?;
    }
    Ok(())
  }
}
