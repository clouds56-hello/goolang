//! Discover obligations while checking real expressions and selected
//! calls. A preliminary lowering is reusable when no runtime evidence is
//! needed. Otherwise lower again with the solved closure layouts.

use super::*;
use crate::{
  resolve::{
    Signature,
    requirements::{Graph, Requirements},
  },
  types::Substitution,
};
use generated::Derived;

pub(super) struct Inference {
  current: usize,
  graph: Graph,
  helpers: BTreeMap<(Derived, Ty), usize>,
}

#[derive(Clone, Copy)]
pub(super) enum Evidence {
  Key(usize),
  Layout(usize),
}

impl Evidence {
  fn name(self, span: Span) -> Ident {
    let key = match self {
      Self::Key(slot) => format!("$key{slot}"),
      Self::Layout(slot) => format!("$layout{slot}"),
    };
    Ident::from_local_key(key, span)
  }
}

impl Requirements {
  fn needs_evidence(&self) -> bool {
    !(self.keys.is_empty() && self.layouts.is_empty())
  }

  fn evidence(&self) -> impl Iterator<Item = Evidence> {
    self
      .keys
      .keys()
      .copied()
      .map(Evidence::Key)
      .chain(self.layouts.iter().copied().map(Evidence::Layout))
  }
}

pub(super) type HelperEvidence = BTreeMap<(Derived, Ty), Vec<Evidence>>;

impl Inference {
  pub(super) fn new(env: &Environment<'_>) -> Self {
    let mut graph = Graph::new(env.functions.len());
    for (needs, sig) in graph.direct.iter_mut().zip(&env.functions) {
      *needs = sig.inferred.clone();
    }
    Self {
      current: 0,
      graph,
      helpers: BTreeMap::new(),
    }
  }

  pub(super) fn derive(&mut self, key: &(Derived, Ty), span: Span) {
    let id = *self
      .helpers
      .entry(key.clone())
      .or_insert_with(|| self.graph.helper());
    self.graph.derive(self.current, id, span);
  }

  pub(super) fn begin_helper(&mut self, key: &(Derived, Ty)) {
    self.current = self.helpers[key];
  }

  pub(super) fn solve(self, env: &mut Environment<'_>) -> Result<Option<HelperEvidence>> {
    let mut solved = self
      .graph
      .solve(|id| env.functions.get(id).map_or(&[], |sig| sig.generics))?;
    if !solved.iter().any(Requirements::needs_evidence) {
      return Ok(None);
    }
    let mut helpers = BTreeMap::new();
    for (key, id) in self.helpers {
      if solved[id].needs_evidence() {
        helpers.insert(key, solved[id].evidence().collect());
      }
    }
    for (sig, needs) in env.functions.iter_mut().zip(solved.drain(..)) {
      if needs.needs_evidence() {
        // A source caller supplies the layout or key kind. A host has no such
        // argument, just as it cannot supply an interface method table.
        sig.public = false;
        sig.inferred = needs;
      }
    }
    Ok(Some(helpers))
  }
}

impl Generated {
  pub(super) fn source(&mut self, id: usize) {
    if let Some(inference) = &mut self.inference {
      inference.current = id;
    }
  }
}

impl Builder<'_, '_> {
  // Built-in functions used as values and collection interface methods
  // run in private closures. Capture only evidence used by the body.
  pub(super) fn inherit_evidence(&mut self, outer: &BTreeMap<String, Binding>) {
    for (name, binding) in outer {
      if name.starts_with("$key") || name.starts_with("$layout") {
        self.vars.insert(
          name.clone(),
          Binding {
            outer: true,
            ..binding.clone()
          },
        );
      }
    }
  }

  pub(super) fn require_type(&mut self, ty: &Ty, span: Span) -> Result<()> {
    if let Some(inference) = &mut self.generated.inference {
      let needs = &mut inference.graph.direct[inference.current];
      needs.observe(&self.env.data_requirements, ty, span, self.generics)?;
    }
    Ok(())
  }

  // Use the same capture machinery as interface bounds. The scalar
  // tag follows the method tables, in declaration parameter order.
  pub(super) fn bind_evidence(&mut self, sig: &Signature<'_>, tables: &mut Vec<Reg>) {
    if self.generated.inference.is_some() {
      return;
    }
    self.bind_evidence_slots(sig.inferred.evidence(), sig.name.span, tables);
  }

  pub(super) fn bind_evidence_slots(
    &mut self,
    slots: impl IntoIterator<Item = Evidence>,
    span: Span,
    tables: &mut Vec<Reg>,
  ) {
    for slot in slots {
      let tag = self.value(Ty::I32, Op::Field(0, tables.len() as Reg + 1));
      tables.push(tag.reg);
      self.bind(&slot.name(span), tag, false);
    }
  }

  pub(super) fn key_tag(&mut self, slot: usize, span: Span) -> Result<Reg> {
    if self.generated.inference.is_some() || self.generated.result_probe.is_some() {
      // A preliminary body that mentions a generic key will be rebuilt.
      return Ok(0);
    }
    self.evidence(Evidence::Key(slot), span)
  }

  pub(super) fn evidence(&mut self, slot: Evidence, span: Span) -> Result<Reg> {
    Ok(self.read(&slot.name(span))?.reg)
  }

  pub(super) fn parameter_layout(&mut self, slot: usize) -> Reg {
    if self.generated.result_probe.is_some() {
      return 0;
    }
    if let Some(inference) = &mut self.generated.inference {
      inference.graph.direct[inference.current]
        .layouts
        .insert(slot);
      return 0;
    }
    self
      .evidence(Evidence::Layout(slot), Span::default())
      .expect("nullable layout resolved in the first pass")
  }

  pub(super) fn call_evidence(
    &mut self,
    id: usize,
    types: &Substitution,
    span: Span,
    tables: &mut Vec<Reg>,
  ) -> Result<()> {
    let sig = &self.env.functions[id];
    if let Some(probe) = &mut self.generated.result_probe {
      return probe.call(id, sig, span);
    }
    if sig.generics.is_empty() {
      return Ok(());
    }
    if let Some(inference) = &mut self.generated.inference {
      let needs = &mut inference.graph.direct[inference.current];
      for ty in types.values() {
        needs.observe(&self.env.data_requirements, ty, span, self.generics)?;
      }
      inference
        .graph
        .call(inference.current, id, types.clone(), span);
    } else {
      for slot in sig.inferred.keys.keys() {
        let key = types
          .get(slot)
          .ok_or_else(|| span.error("cannot infer the key type for a collection requirement"))?;
        let reg = match key {
          Ty::Param(index) => self.key_tag(*index, span)?,
          _ => self.op(Op::Int(key.key_kind(span)? as i32)),
        };
        tables.push(reg);
      }
      for slot in &sig.inferred.layouts {
        let ty = types
          .get(slot)
          .ok_or_else(|| span.error("cannot infer a nullable type argument"))?;
        tables.push(self.value_layout(ty));
      }
    }
    Ok(())
  }
}
