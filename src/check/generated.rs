//! Private functions for closures and type-directed operations. Reserving
//! an index before inspecting fields permits recursive records and enums.

use super::*;
use crate::types::substitute;

#[derive(Default)]
pub(super) struct Generated {
  pub(super) functions: Vec<Function>,
  equality: BTreeMap<Ty, usize>,
  pending: Vec<usize>,
}

impl Generated {
  pub(super) fn equality(&mut self, ty: Ty, span: Span) -> usize {
    if let Some(&index) = self.equality.get(&ty) {
      return index;
    }
    let index = self.functions.len();
    self.equality.insert(ty.clone(), index);
    self.functions.push(Function {
      name: format!("$equal{index}"),
      span,
      public: false,
      params: vec![ty.clone(), ty],
      result: Ty::Bool,
      locals: 0,
      body: vec![],
    });
    self.pending.push(index);
    index
  }

  pub(super) fn finish(mut self, env: &Environment<'_>) -> Result<Vec<Function>> {
    // Each use can request further helpers. Work iteratively so even long
    // chains of nominal declarations do not consume the checker stack.
    for root in std::mem::take(&mut self.pending) {
      let mut size = TypeSize::default();
      self.pending.push(root);
      while let Some(index) = self.pending.pop() {
        let span = self.functions[index].span;
        let ty = self.functions[index].params[0].clone();
        size.include(&ty, span)?;
        let mut b = Builder::new(env, &mut self, &[], None);
        b.equality_body(&ty, span)?;
        let locals = b.next;
        let body = b.code;
        self.functions[index].locals = locals;
        self.functions[index].body = body;
      }
    }
    Ok(self.functions)
  }
}

pub(super) fn fields<'a>(
  params: &[Ty],
  fields: impl IntoIterator<Item = &'a Ty>,
  span: Span,
) -> Result<Vec<Ty>> {
  let bindings = params.iter().cloned().enumerate().collect();
  let mut size = TypeSize::default();
  fields
    .into_iter()
    .map(|field| {
      let ty =
        substitute(field, &bindings, span)?.ok_or_else(|| span.error("unresolved field type"))?;
      size.include(&ty, span)?;
      Ok(ty)
    })
    .collect()
}
