//! Shared contracts for buffer operations in both views of a tile launch.
//! Geometry belongs to the view. The contract specifies which operands
//! must be initialized on entry and which become initialized on return.
use super::*;
use crate::types::Ty;
use Access::{Read, ReadWrite, Write};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Rule {
  Copy,
  Clear,
  Fill,
  Gemm,
  Reduce,
  Fold,
}

#[derive(Clone, Copy)]
pub(super) struct Contract {
  pub name: &'static str,
  pub rule: Rule,
  pub effects: &'static [Access],
}

impl Contract {
  pub const COPY: Self = Self {
    name: "tile::copy",
    rule: Rule::Copy,
    effects: &[Read, Write],
  };

  pub fn block(name: &str) -> Option<Self> {
    let (name, rule, effects): (_, _, &[_]) = match name {
      "copy" => return Some(Self::COPY),
      "clear" => ("tile::clear", Rule::Clear, &[Write]),
      "fill" => ("tile::fill", Rule::Fill, &[Write]),
      "gemm" => ("tile::gemm", Rule::Gemm, &[Read, Read, ReadWrite]),
      "reduce_sum" => ("tile::reduce_sum", Rule::Reduce, &[Read, Write]),
      "reduce_max" => ("tile::reduce_max", Rule::Reduce, &[Read, Write]),
      _ => return None,
    };
    Some(Self {
      name,
      rule,
      effects,
    })
  }

  pub fn fold(name: &str) -> Option<Self> {
    let name = match name {
      "reduce_sum" => "tile::reduce_sum",
      "reduce_max" => "tile::reduce_max",
      "reduce_min" => "tile::reduce_min",
      "reduce_mean" => "tile::reduce_mean",
      _ => return None,
    };
    Some(Self {
      name,
      rule: Rule::Fold,
      effects: &[Read],
    })
  }
}

#[derive(Default, Debug)]
struct Fact {
  ty: Option<String>,
  effects: Vec<Effect>,
}

/// Per-declaration facts. A specialization's concrete sizes must never
/// replace the author's dimension names in the source tree.
#[derive(Default, Debug)]
pub(crate) struct Facts {
  expressions: BTreeMap<Span, Fact>,
  bindings: BTreeMap<String, String>,
}

impl Facts {
  pub(super) fn typed(&mut self, span: Span, ty: impl Into<String>) {
    self.expressions.entry(span).or_default().ty = Some(ty.into());
  }

  pub(super) fn shape(&mut self, span: Span, rank: usize) {
    self.typed(span, Ty::Tuple(vec![Ty::I32; rank]).to_string());
  }

  pub(super) fn buffer(&mut self, buf: &Buffer, init: Option<Span>) {
    let ty = buf.ty();
    if let Some(span) = init {
      self.typed(span, &ty);
    }
    for axis in &buf.shape {
      if let Extent::Dim(name) = axis {
        self.bindings.insert(name.clone(), "i32".into());
      }
    }
    self.bindings.insert(buf.name.clone(), ty);
  }

  pub(crate) fn annotate(&self, expr: &Expr, node: &mut crate::hir::Node) {
    if let Some(fact) = self.expressions.get(&expr.span) {
      node.ty.clone_from(&fact.ty);
      node.effects.clone_from(&fact.effects);
    }
    if let Some((name, _)) = intrinsic(expr) {
      node.label = Some(format!("tile::{name}"));
    }
    if node.ty.is_none()
      && let ExprKind::Var(name) = &expr.value
    {
      node.ty = self.bindings.get(&name.value).cloned();
    }
  }
}

#[derive(Default)]
pub(super) struct Memory {
  pub buffers: Vec<Buffer>,
  pub facts: Facts,
  indices: BTreeMap<String, usize>,
  pub writes: BTreeMap<String, Span>,
}

impl Memory {
  pub fn declare(&mut self, buf: Buffer, span: Span) -> Result<usize> {
    let slot = self.buffers.len();
    if self.indices.insert(buf.name.clone(), slot).is_some() {
      return Err(span.error(format!(
        "expected a fresh tile binding, found `{}`",
        buf.name
      )));
    }
    self.buffers.push(buf);
    Ok(slot)
  }

  fn check(&self, name: &str, access: Access, span: Span) -> Result<()> {
    let buf = &self.buffers[self.indices[name]];
    if access != Write {
      match buf.space {
        Space::Output => return Err(span.error("the output tensor is write-only")),
        Space::Shared | Space::Fragment if !self.writes.contains_key(name) => {
          return Err(span.error(format!("fill `{name}` before reading it")).help(
            "Initialize every element with a copy or a complete parallel store before this read.",
          ));
        }
        _ => (),
      }
    }
    if access != Read {
      match buf.space {
        Space::Input => return Err(span.error("tile inputs are read-only")),
        Space::Output if let Some(first) = self.writes.get(name) => {
          return Err(
            span
              .error(format!(
                "write each output exactly once, found a second write to `{name}`"
              ))
              .previous(*first),
          );
        }
        _ => (),
      }
    }
    Ok(())
  }

  /// Indexed accesses have the same initialization rules as whole tiles.
  /// The caller first proves lane coverage and checks the RHS of a store.
  pub fn access(&mut self, name: &str, access: Access, span: Span) -> Result<()> {
    self.check(name, access, span)?;
    if access != Read {
      self.writes.insert(name.into(), span);
      let element = self.buffers[self.indices[name]].element;
      self.facts.typed(span, element.to_string());
    }
    self
      .facts
      .expressions
      .entry(span)
      .or_default()
      .effects
      .push(Effect {
        buffer: name.into(),
        access,
      });
    Ok(())
  }

  /// Check every incoming value before publishing *any* writes. GEMM
  /// consumes the old accumulator, even on the first loop iteration.
  pub fn call<const N: usize>(
    &mut self,
    contract: Contract,
    operands: [Spanned<Region>; N],
    span: Span,
  ) -> Result<Call> {
    assert_eq!(contract.effects.len(), N);
    for (arg, &mode) in operands.iter().zip(contract.effects) {
      self.check(&arg.value.name, mode, arg.span).map_err(|err| {
        if mode == ReadWrite {
          err.help(format!(
            "`{}` accumulates into `{}`. Initialize it with `tile::clear({})` or an earlier write.",
            contract.name, arg.value.name, arg.value.name
          ))
        } else {
          err
        }
      })?;
    }
    let args = operands
      .into_iter()
      .zip(contract.effects)
      .map(|(arg, &access)| {
        if access != Read {
          self.writes.insert(arg.value.name.clone(), arg.span);
        }
        Operand {
          region: arg.value,
          access,
        }
      })
      .collect();
    let call = Call {
      intrinsic: contract.name,
      args,
    };
    self.facts.expressions.insert(
      span,
      Fact {
        ty: Some(if contract.rule == Rule::Fold {
          "f32".into()
        } else {
          Ty::NoneType.to_string()
        }),
        effects: call.effects().collect(),
      },
    );
    Ok(call)
  }
}
