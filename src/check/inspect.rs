//! An optional side table for the actual lowering pass. Join these facts
//! to the expanded syntax before linking replaces or removes declarations.

mod tree;

use super::*;
use crate::{
  hir::{self, Dispatch, Node},
  ir::TypeRequirements,
  types::Substitution,
};
use std::collections::HashMap;

#[derive(Default)]
struct Typed {
  ty: String,
  coerced_to: Option<String>,
  dispatch: Option<Dispatch>,
  target: Option<hir::Target>,
  alternatives: Vec<hir::Target>,
}

struct ContextHook {
  input: Option<String>,
  result: String,
  dispatch: Dispatch,
  target: Option<hir::Target>,
}

// Expression identities belong to the immutable, borrowed syntax tree.
// The keys are never dereferenced or serialized. Two occurrences spliced
// from the same macro argument can have identical source coordinates.
#[derive(Default)]
pub(super) struct Facts {
  expressions: HashMap<*const Expr, Typed>,
  blocks: HashMap<*const Block, String>,
  hooks: HashMap<(*const Expr, &'static str), ContextHook>,
  // A prelude candidate can still yield to a method or callable field
  // once the receiver has been checked. Keep the source occurrence as key.
  builtins: HashMap<*const Ident, String>,
  // The call or operator records its choice after checking its operands.
  // Consume it as soon as that occurrence finishes lowering. A second
  // splice of the same argument can choose different type arguments.
  pending_target: Option<(Span, hir::Target)>,
  pending_multi: Option<(Span, Vec<hir::Target>)>,
}

fn value_type(ty: &Ty, generics: &[Ident]) -> String {
  if *ty == Ty::PythonDynamic {
    return "PyObject".into();
  }
  ty.named(generics).to_string()
}

impl Facts {
  // Both implicit calls share the manager's span. Keep their choices
  // separate from the expression that produced the manager itself.
  pub(super) fn context_hook(
    &mut self,
    manager: &Expr,
    method: &'static str,
    status: Option<&Value>,
    result: &Ty,
    generics: &[Ident],
    last: Option<&Inst>,
  ) {
    let target = self.pending_target.take().map(|(_, target)| target);
    let dispatch = match (&target, last) {
      (Some(_), _) => Dispatch::Function,
      (_, Some(Inst::Set(_, Op::Python(_)))) => Dispatch::Python,
      _ => Dispatch::Indirect,
    };
    self.hooks.insert(
      (manager, method),
      ContextHook {
        input: status.map(|v| value_type(&v.ty, generics)),
        result: value_type(result, generics),
        dispatch,
        target,
      },
    );
  }

  pub(super) fn builtin(&mut self, name: &Ident, operation: &Ident) {
    let module = prelude_module(&operation.value).expect("selected prelude operation");
    self
      .builtins
      .insert(name, format!("std::{module}::{}", operation.value));
  }

  pub(super) fn receiver(&mut self, name: &Ident) {
    self.builtins.remove(&std::ptr::from_ref(name));
  }

  pub(super) fn typed(&mut self, expr: &Expr, ty: &Ty, generics: &[Ident]) {
    self.expressions.entry(expr).or_insert_with(|| Typed {
      ty: value_type(ty, generics),
      ..Typed::default()
    });
  }

  // The checker updates these places without reading the source element.
  pub(super) fn access(&mut self, access: &Expr, base: &Expr, ty: &Ty, generics: &[Ident]) {
    self.typed(base, ty, generics);
    let item = match (&access.value, ty) {
      (ExprKind::Slice(..), _) => Some(ty),
      (_, Ty::Dict(_, item)) => Some(item.as_ref()),
      _ => ty.sequence_element(),
    };
    if let Some(item) = item {
      self.typed(access, item, generics);
    }
  }

  // A sum of tuple literals is checked as one pack. Partition its checked
  // fields back into the original operands, including nested additions.
  fn packed_tuple(&mut self, expr: &Expr, fields: &[Ty], generics: &[Ident]) -> usize {
    let (width, dispatch) = match &expr.value {
      ExprKind::Tuple(items) => (items.len(), None),
      ExprKind::Binary(Binary::Add, left, right) => {
        let n = self.packed_tuple(left, fields, generics);
        let m = self.packed_tuple(right, &fields[n..], generics);
        (n + m, Some(Dispatch::Concatenation))
      }
      _ => unreachable!("tuple literal pack"),
    };
    self.expressions.insert(
      expr,
      Typed {
        ty: value_type(&Ty::Tuple(fields[..width].to_vec()), generics),
        dispatch,
        ..Typed::default()
      },
    );
    width
  }

  pub(super) fn expression(
    &mut self,
    expr: &Expr,
    value: &Value,
    generics: &[Ident],
    last: Option<&Inst>,
  ) {
    use ExprKind as E;
    let alternatives = self
      .pending_multi
      .take()
      .filter(|(span, _)| *span == expr.span)
      .map_or_else(Vec::new, |(_, targets)| targets);
    let target = self
      .pending_target
      .take()
      .filter(|(span, _)| *span == expr.span)
      .map(|(_, target)| target);
    if matches!(expr.value, E::Binary(Binary::Add, ..))
      && let Ty::Tuple(fields) = &value.ty
      && tuple_ops::pack_width(&expr.value).is_some()
    {
      self.packed_tuple(expr, fields, generics);
      return;
    }
    // Only inspect an operation defining this expression's own result.
    // A block or variable can reuse a previous expression's register.
    let dispatch = match (&expr.value, last) {
      (
        E::Binary(..) | E::Unary(..) | E::Call(..) | E::NamedCall(..) | E::Index(..) | E::Field(..),
        Some(Inst::Set(dest, op)),
      ) if *dest == value.reg => match op {
        Op::Python(_) => Some(Dispatch::Python),
        Op::Binary(Binary::Add | Binary::Sub | Binary::Mul | Binary::Shl, ..) => {
          Some(Dispatch::WrappingI32)
        }
        Op::Binary(..) | Op::Unary(..) | Op::Apply(..) => Some(Dispatch::Primitive),
        Op::Concat(..) | Op::ConcatView(..) | Op::ListConcat(..) | Op::TupleConcat { .. } => {
          Some(Dispatch::Concatenation)
        }
        Op::Invoke(..) => Some(Dispatch::Indirect),
        _ => None,
      },
      _ => None,
    };
    self.expressions.insert(
      expr,
      Typed {
        ty: value_type(&value.ty, generics),
        coerced_to: None,
        dispatch: if !alternatives.is_empty() {
          Some(Dispatch::Multi)
        } else if target.is_some() {
          Some(Dispatch::Function)
        } else {
          dispatch
        },
        target,
        alternatives,
      },
    );
  }

  pub(super) fn coercion(&mut self, expr: &Expr, to: &Ty, generics: &[Ident]) {
    if let Some(info) = self.expressions.get_mut(&std::ptr::from_ref(expr)) {
      let result = value_type(to, generics);
      if result != info.ty {
        info.coerced_to = Some(result);
      }
    }
  }

  pub(super) fn block(&mut self, block: &Block, ty: &Ty, generics: &[Ident]) {
    self.blocks.insert(block, value_type(ty, generics));
  }

  pub(super) fn target(
    &mut self,
    span: Span,
    declaration: usize,
    types: &Substitution,
    env: &Environment<'_>,
    generics: &[Ident],
  ) {
    self.pending_target = Some((span, Self::destination(declaration, types, env, generics)));
  }

  pub(super) fn multi(
    &mut self,
    span: Span,
    targets: impl Iterator<Item = (usize, Substitution)>,
    env: &Environment<'_>,
    generics: &[Ident],
  ) {
    let alternatives = targets
      .map(|(id, types)| Self::destination(id, &types, env, generics))
      .collect();
    self.pending_multi = Some((span, alternatives));
  }

  fn destination(
    declaration: usize,
    types: &Substitution,
    env: &Environment<'_>,
    generics: &[Ident],
  ) -> hir::Target {
    let params = env.functions[declaration].generics;
    let type_arguments = types
      .iter()
      .filter_map(|(&slot, ty)| Some((params.get(slot)?.value.clone(), value_type(ty, generics))))
      .collect();
    hir::Target {
      declaration,
      type_arguments,
    }
  }

  pub(super) fn program(
    &self,
    package: &Package,
    env: &Environment<'_>,
    contracts: &[TypeRequirements],
  ) -> hir::Program {
    let mut tree = Tree {
      tile: None,
      facts: self,
      package,
      files: BTreeMap::new(),
    };
    let signatures: BTreeMap<_, _> = contracts
      .iter()
      .filter_map(|c| c.function.map(|id| (id, &c.signature)))
      .collect();
    let mut functions = Vec::with_capacity(env.functions.len());
    for (id, sig) in env.functions.iter().enumerate() {
      let signature = signatures
        .get(&id)
        .map_or_else(|| contracts::function(sig), |s| (*s).clone());
      tree.file(sig.name.span);
      let params = sig
        .patterns
        .iter()
        .zip(&sig.params)
        .enumerate()
        .map(|(slot, (p, ty))| hir::Parameter {
          pattern: tree.text(p.span),
          span: p.span,
          ty: if *ty == Ty::PythonDynamic {
            "dynamic".into()
          } else {
            value_type(ty, sig.generics)
          },
          default: sig.default_at(slot).map(|init| match init {
            ParameterDefault::Expression(expr) => tree.expr(expr),
            ParameterDefault::Using(name) => {
              tree.node("Using", name.span, Some(name.value.clone()))
            }
          }),
        })
        .collect();
      functions.push(hir::Function {
        name: sig.name.value.clone(),
        target: sig.target,
        signature,
        span: sig.name.span,
        params,
        result: value_type(&sig.result, sig.generics),
        implicit_python_result: sig.implicit_python_result,
        linked_function: None,
        body: match env.tiles.get(&sig.name.value) {
          Some(kernel) => tree.tile_kernel(kernel, sig.body.span),
          None => tree.block(sig.body),
        },
      });
    }
    hir::Program {
      files: tree.files,
      functions,
      type_requirements: contracts.to_vec(),
    }
  }
}

struct Tree<'a> {
  tile: Option<&'a crate::tilelang::Facts>,
  package: &'a Package,
  facts: &'a Facts,
  files: BTreeMap<usize, String>,
}
