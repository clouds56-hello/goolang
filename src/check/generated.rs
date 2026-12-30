//! Private functions for closures and type-directed operations. Reserving
//! an index before inspecting fields permits recursive records and enums.

use super::*;
use crate::types::substitute;

mod defaults;
mod python_errors;
pub(super) use python_errors::python_errors;
pub(super) mod references;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Derived {
  Equal(usize),
  Display,
  RangeSum,
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct Adapter {
  name: String,
  ty: Ty,
  labels: Vec<Option<String>>,
}

#[derive(Default)]
pub(super) struct Generated {
  pub(super) result_probe: Option<returns::Probe>,
  pub(super) inspection: Option<Box<inspect::Facts>>,
  pub(super) inference: Option<requirements::Inference>,
  helper_evidence: requirements::HelperEvidence,
  pub(super) functions: Vec<Function>,
  pub(super) native_symbols: BTreeMap<(std::path::PathBuf, String), usize>,
  defaults: BTreeMap<(usize, usize), defaults::Initializer>,
  bound_entries: BTreeMap<usize, usize>,
  methods: BTreeMap<usize, usize>,
  tile_functions: BTreeMap<(usize, Vec<Option<u32>>), usize>,
  pub(super) tile_specializations: BTreeMap<String, crate::tilelang::Kernel>,
  // Recover a method signature when exposing its bound value to Python.
  pub(super) method_sources: BTreeMap<usize, usize>,
  prelude: BTreeMap<Adapter, usize>,
  helpers: BTreeMap<(Derived, Ty), usize>,
  pending: Vec<(Derived, usize)>,
}

impl Builder<'_, '_> {
  /// Check a tile adapter once per declaration and explicit argument list.
  /// Direct calls and function references share its private function ID.
  pub(super) fn tile_specialization(
    &mut self,
    id: usize,
    sizes: &[Option<u32>],
    span: Span,
  ) -> Result<usize> {
    if sizes.is_empty() {
      return Ok(id);
    }
    let key = (id, sizes.to_vec());
    if let Some(&fixed) = self.generated.tile_functions.get(&key) {
      return Ok(fixed);
    }
    let sig = &self.env.functions[id];
    let kernel = &self.env.tiles[&sig.name.value];
    let runtime = self.env.scopes.tile_runtime.expect("tile adapter");
    let (key_name, plan, body) = kernel.specialize(sig.source, runtime, sizes, span)?;
    self.generated.tile_specializations.insert(key_name, plan);
    let mut b = Builder::new(self.env, self.generated, &[], Some(sig.result.clone()));
    b.bind_inputs(id, sig)?;
    let result = b.block(&body, Hint::returning(Some(&sig.result)), true)?;
    b.emit(Inst::Return(result.reg));
    let fixed = b.env.functions.len() + b.generated.functions.len();
    let suffix = sizes
      .iter()
      .map(|size| size.map_or_else(|| "auto".to_owned(), |n| n.to_string()))
      .collect::<Vec<_>>()
      .join("_");
    b.generated.functions.push(Function {
      name: format!("{}$tile_{suffix}$", sig.name.value),
      span: sig.name.span,
      public: false,
      target: None,
      kernel: false,
      kernel_options: Default::default(),
      parameter_labels: vec![],
      python_defaults: Default::default(),
      python_method: false,
      python_error_formats: vec![],
      result_slots: vec![],
      hints: b.hints,
      params: sig.params.clone(),
      result: sig.result.clone(),
      locals: b.next,
      body: b.code,
    });
    b.generated.tile_functions.insert(key, fixed);
    Ok(fixed)
  }
}

impl Generated {
  pub(super) fn for_results() -> Self {
    Self {
      result_probe: Some(returns::Probe::default()),
      ..Self::default()
    }
  }

  // Bind one closure body per operation and concrete signature. A caller
  // may have supplied the result or learned it from the checked operation.
  pub(super) fn prelude_adapter(&mut self, ty: Ty, body: Function) -> usize {
    *self
      .prelude
      .entry(Adapter {
        name: body.name.clone(),
        ty,
        labels: body.parameter_labels.clone(),
      })
      .or_insert_with(|| {
        let index = self.functions.len();
        self.functions.push(body);
        index
      })
  }

  // A closure takes its environment in register zero. A method takes
  // an ordinary receiver argument instead. One private function per
  // declaration bridges the two conventions for every specialization.
  pub(super) fn method_adapter(
    &mut self,
    method: usize,
    sig: &crate::resolve::Signature<'_>,
  ) -> usize {
    *self.methods.entry(method).or_insert_with(|| {
      let index = self.functions.len();
      self.method_sources.insert(index, method);
      let receiver = sig.params.len() as Reg;
      let result = receiver + 1;
      let args = std::iter::once(receiver).chain(1..receiver).collect();
      self.functions.push(Function {
        name: "$bound".into(),
        span: sig.name.span,
        public: false,
        target: None,
        kernel: false,
        kernel_options: Default::default(),
        parameter_labels: vec![],
        python_defaults: Default::default(),
        python_method: false,
        python_error_formats: vec![],
        result_slots: vec![],
        hints: Default::default(),
        params: sig.params[1..].to_vec(),
        result: sig.result.clone(),
        locals: result + 1,
        body: vec![
          Inst::Set(receiver, Op::Field(0, 1)),
          Inst::Set(result, Op::Call(method, args)),
          Inst::Return(result),
        ],
      });
      index
    })
  }

  fn request(&mut self, kind: Derived, ty: Ty, span: Span) -> usize {
    let key = (kind, ty);
    if let Some(&index) = self.helpers.get(&key) {
      return index;
    }
    let index = self.functions.len();
    let (name, params, result) = match kind {
      Derived::Equal(_) => ("$equal", vec![key.1.clone(); 2], Ty::Bool),
      Derived::Display => ("$display", vec![key.1.clone()], Ty::Str),
      Derived::RangeSum => (
        "$range_sum",
        vec![Ty::Int, Ty::I32, Ty::I32, Ty::I32],
        Ty::Int,
      ),
    };
    self.functions.push(Function {
      name: name.into(),
      span,
      public: false,
      target: None,
      kernel: false,
      kernel_options: Default::default(),
      parameter_labels: vec![],
      python_defaults: Default::default(),
      python_method: false,
      python_error_formats: vec![],
      result_slots: vec![],
      hints: Default::default(),
      params,
      result,
      locals: 0,
      body: vec![],
    });
    self.helpers.insert(key, index);
    self.pending.push((kind, index));
    index
  }

  pub(super) fn finish(&mut self, env: &Environment<'_>) -> Result<()> {
    // Each use can request further helpers. Work iteratively so even long
    // chains of nominal declarations do not consume the checker stack.
    for root in std::mem::take(&mut self.pending) {
      let mut size = TypeSize::default();
      self.pending.push(root);
      while let Some((kind, index)) = self.pending.pop() {
        let span = self.functions[index].span;
        let ty = self.functions[index].params[0].clone();
        size.include(&ty, span)?;
        let key = (kind, ty.clone());
        if let Some(inference) = &mut self.inference {
          inference.begin_helper(&key);
        }
        let slots = self.helper_evidence.get(&key).cloned().unwrap_or_default();
        let arity = self.functions[index].params.len();
        let mut b = Builder::new(env, self, &[], None);
        b.next = arity as Reg + 1;
        b.bind_evidence_slots(slots, span, &mut vec![]);
        match kind {
          Derived::Equal(_) => b.equality_body(&ty, span)?,
          Derived::Display => b.display_body(&ty, span)?,
          Derived::RangeSum => b.wide_range_sum_body(span)?,
        }
        let locals = b.next;
        let body = b.code;
        let hints = b.hints;
        self.functions[index].locals = locals;
        self.functions[index].hints = hints;
        self.functions[index].body = body;
      }
    }
    Ok(())
  }
}

impl Builder<'_, '_> {
  pub(super) fn derived_call(
    &mut self,
    kind: Derived,
    ty: Ty,
    args: Vec<Reg>,
    span: Span,
  ) -> Result<Value> {
    let key = (kind, ty);
    let mut captures = vec![];
    if let Some(inference) = &mut self.generated.inference {
      inference.derive(&key, span);
    } else if let Some(slots) = self.generated.helper_evidence.get(&key).cloned() {
      for slot in slots {
        captures.push(self.evidence(slot, span)?);
      }
    }
    let index = self.generated.request(kind, key.1, span);
    let helper = &self.generated.functions[index];
    debug_assert_eq!(args.len(), helper.params.len());
    let result = helper.result.clone();
    let op = self.call_with_tables(self.env.functions.len() + index, &captures, args);
    Ok(self.value(result, op))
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
