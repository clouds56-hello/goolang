//! Read-only evidence from related data expressions. A sketch uses the
//! bottom type for a position with no evidence yet. Only a fully known,
//! validated type can return to the ordinary checker as an expected type.

use super::*;
use crate::types::{Substitution, infer, substitute};
use std::borrow::Cow;

mod arguments;
mod callbacks;
mod collections;
mod contextual;
mod loops;
mod outcomes;
mod peers;
mod receivers;
mod scopes;

pub(super) use arguments::{ArgumentHints, SharedHints};
pub(super) use contextual::ContextualCall;
pub(super) use peers::{missing, shared_tuple};

use receivers::{Alternatives, NO_OWNER, OVERLOADED, UNRESOLVED, opaque};

const EVIDENCE_LIMIT: usize = 65_536;

pub(super) enum LookupContext {
  Independent,
  Sequence,
  Key,
  Values(Ty),
  Incomplete(Ty),
}

pub(super) enum ItemContext {
  Independent,
  Element(Ty),
  ResolveArgument(Ty),
}

// A preview may follow an immutable union through a successful type
// test. Preserve mutability when copying the visible lexical scope.
pub(super) struct LocalType<'s> {
  ty: Cow<'s, Ty>,
  mutable: bool,
}

impl<'s> LocalType<'s> {
  pub(super) fn borrowed(ty: &'s Ty, mutable: bool) -> Self {
    Self {
      ty: Cow::Borrowed(ty),
      mutable,
    }
  }

  pub(super) fn owned(ty: Ty, mutable: bool) -> Self {
    Self {
      ty: Cow::Owned(ty),
      mutable,
    }
  }

  pub(super) fn into_type(self) -> Ty {
    self.ty.into_owned()
  }

  fn view(&self) -> LocalType<'_> {
    LocalType::borrowed(&self.ty, self.mutable)
  }
}

pub(super) type Scope<'s> = BTreeMap<Cow<'s, str>, LocalType<'s>>;
pub(super) type Bindings<'s> = Vec<(Cow<'s, str>, LocalType<'s>)>;

pub(super) struct Preview<'b, 'p, 'a> {
  pub(super) builder: &'b Builder<'p, 'a>,
  remaining: usize,
  checking_receiver: bool,
  looking_for_column: bool,
  resolve_callback_overloads: bool,
  mark_overloads: bool,
  alternatives: Alternatives,
  first_only: bool,
  // Octets and binary chunks can have more than one concrete type.
  // Keep the contextual default separate from independent evidence.
  default_result: Option<&'b Ty>,
  // A later constructor field supplies an argument missing from an earlier field.
  shared: bool,
}

pub(super) fn hole(ty: &Ty) -> bool {
  *ty == Ty::Never || opaque(ty)
}

fn obscured(ty: &Ty) -> bool {
  opaque(ty) || ty.parts().any(obscured)
}

pub(super) fn incomplete(ty: &Ty) -> bool {
  hole(ty) || ty.parts().any(incomplete)
}

pub(super) fn usable_hint(ty: &Ty) -> bool {
  !incomplete(ty)
    && TypeSize::default().include(ty, Span::default()).is_ok()
    && ty.validate(false, Span::default()).is_ok()
}

// Only fill missing positions. Ordinary checking handles any disagreement
// between the evidence and the actual expressions, with their source spans.
fn merge(left: &mut Ty, right: Ty) -> Option<()> {
  fill(left, right, Evidence::Agree)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Evidence {
  Agree,
  PreferLeft,
  LiteralDefaults,
}

// A search key can take context from each known field of its receiver.
// For example, in zip([], [1n]).count(("a", 1)) the first field supplies
// str and the second takes int. Peer literals still have to agree.
fn fill(left: &mut Ty, right: Ty, evidence: Evidence) -> Option<()> {
  fill_with(left, right, evidence, None)
}

fn fill_with(
  left: &mut Ty,
  right: Ty,
  evidence: Evidence,
  mut receiver: Option<&mut Preview<'_, '_, '_>>,
) -> Option<()> {
  if *left == Ty::Never {
    *left = right;
    return Some(());
  }
  if right == Ty::Never || *left == right {
    return Some(());
  }
  // An unexamined value cannot supply an argument type.
  if opaque(left) || opaque(&right) {
    if let Some(preview) = receiver {
      return preview.merge_owners(left, &right);
    }
    *left = UNRESOLVED;
    return Some(());
  }
  // Only a collection operator can use the default type of a
  // literal as a placeholder. The ordinary checker still enforces
  // the actual type of every binding, signature and stored value.
  if evidence == Evidence::LiteralDefaults {
    match (&*left, &right) {
      (Ty::I32, Ty::Int) | (Ty::Bytes, Ty::ByteArray) => {
        *left = right;
        return Some(());
      }
      (Ty::Int, Ty::I32) | (Ty::ByteArray, Ty::Bytes) => return Some(()),
      _ => {}
    }
  }
  let mut merge = |a: &mut Ty, b| fill_with(a, b, evidence, receiver.as_deref_mut());
  // An explicit absence contributes nullability but no payload evidence.
  // Rebuild the canonical union after merging holes in the present type.
  if *left == Ty::NoneType {
    *left = Ty::option(right);
    return Some(());
  }
  if right == Ty::NoneType {
    *left = Ty::option(left.clone());
    return Some(());
  }
  if left.present_members().is_some() || right.present_members().is_some() {
    let mut present = left.present_type().unwrap_or_else(|| left.clone());
    merge(&mut present, right.present_type().unwrap_or(right))?;
    *left = Ty::option(present);
    return Some(());
  }
  let (left, right) = match (left, right) {
    (Ty::List(a), Ty::List(b)) => return merge(a, *b),
    (Ty::Set(a, k), Ty::Set(b, l)) if *k == l => return merge(a, *b),
    (Ty::Dict(ak, av), Ty::Dict(bk, bv)) => {
      merge(ak, *bk)?;
      return merge(av, *bv);
    }
    (Ty::Enum(n, a), Ty::Enum(m, b))
    | (Ty::Struct(n, a), Ty::Struct(m, b))
    | (Ty::Interface(n, a), Ty::Interface(m, b))
      if *n == m =>
    {
      (a, b)
    }
    (Ty::Function(a, output), Ty::Function(b, result)) => {
      merge(output, *result)?;
      (a, b)
    }
    (Ty::Tuple(a), Ty::Tuple(b)) => (a, b),
    _ => return (evidence == Evidence::PreferLeft).then_some(()),
  };
  if left.len() != right.len() {
    return None;
  }
  for (slot, value) in left.iter_mut().zip(right) {
    merge(slot, value)?;
  }
  Some(())
}

impl<'b, 'p, 'a> Preview<'b, 'p, 'a> {
  pub(super) fn new(builder: &'b Builder<'p, 'a>) -> Self {
    Self {
      builder,
      remaining: EVIDENCE_LIMIT,
      checking_receiver: false,
      looking_for_column: false,
      resolve_callback_overloads: false,
      mark_overloads: false,
      alternatives: Alternatives::default(),
      first_only: false,
      default_result: None,
      shared: false,
    }
  }

  // A direct call and a receiver lookup establish a type independently.
  // Related arguments can still have stronger contextual evidence.
  pub(super) fn for_call(builder: &'b Builder<'p, 'a>) -> Self {
    Self {
      resolve_callback_overloads: true,
      ..Self::new(builder)
    }
  }

  // A computed call can return either integer width. When no width
  // can be established, try the previous i32 default for missing
  // results along this path. Both reads share the preview budget.
  pub(super) fn byte_hint(mut self, expr: &Expr) -> Option<&'static Ty> {
    let locals = Scope::new();
    let mut ty = self.receiver_in(expr, Some(&locals));
    if ty.is_none() || ty == Some(Ty::Never) {
      self.default_result = Some(&Ty::I32);
      ty = self.receiver_in(expr, Some(&locals)).or(ty);
    }
    match ty {
      Some(Ty::Int) => Some(&Ty::Int),
      Some(Ty::I32 | Ty::Never) => Some(&Ty::I32),
      _ => None,
    }
  }

  // A generic result can take the first chunk's type, even inside
  // a callback or a conditional. Do not constrain an independent
  // buffer or guess the result of an overload.
  pub(super) fn chunk_hint<'c: 'b>(mut self, expr: &Expr, first: &'c Ty) -> Option<&'c Ty> {
    if matches!(expr.value, ExprKind::Literal(Constant::Bytes(_))) {
      return (*first == Ty::ByteArray).then_some(first);
    }
    self.default_result = Some(first);
    let ty = self.receiver(expr)?;
    (ty == *first || ty == Ty::Never).then_some(first)
  }

  pub(super) fn receiver(mut self, expr: &Expr) -> Option<Ty> {
    self.receiver_in(expr, Some(&Scope::new()))
  }

  fn unknown_part(&self) -> Option<Ty> {
    (self.checking_receiver && self.remaining != 0).then_some(UNRESOLVED)
  }

  // A conflict can require context, e.g. {1,} | {2n,}. Keep the
  // outer collection visible for method lookup. A projection must
  // still see an unresolved component until both operands are checked.
  fn merge_component(&mut self, slot: &mut Ty, other: Ty, evidence: Evidence) -> Option<()> {
    if self.merge_result(slot, other, evidence).is_none() {
      *slot = self.unknown_part()?;
    }
    Some(())
  }

  pub(super) fn combined_dictionary(&mut self, a: &Ty, b: &Ty) -> Option<Ty> {
    self.charge(a)?;
    self.charge(b)?;
    let mut combined = a.clone();
    fill(&mut combined, b.clone(), Evidence::LiteralDefaults)?;
    self.valid(combined)
  }

  pub(super) fn missing_result(&mut self, expr: &Expr) -> bool {
    self
      .expr(expr, Some(&Scope::new()))
      .is_some_and(|ty| incomplete(&ty))
  }

  // Distinguishing a count from the repeated operand only requires
  // a list shape. Supplying an element type requires a complete result.
  pub(super) fn returns_list(&mut self, expr: &Expr) -> bool {
    matches!(self.expr(expr, Some(&Scope::new())), Some(Ty::List(_)))
  }

  // Inspect the whole operand so that a call in a block tail or loop
  // exit sees local bindings. Only the ordinary checker can change a
  // literal's default kind or reject an incompatible stored value.
  pub(super) fn returns_bytes(&mut self, expr: &Expr) -> bool {
    matches!(self.receiver_in(expr, Some(&Scope::new())), Some(Ty::Bytes))
  }

  pub(super) fn known_list(&mut self, expr: &Expr) -> Option<Ty> {
    let ty @ Ty::List(_) = self.expr(expr, Some(&Scope::new()))? else {
      return None;
    };
    self.valid(ty)
  }

  // Preserve the known parts of a list element when searching or
  // appending. A later value can complete zip([], xs).append(row).
  pub(super) fn item_context(&mut self, mut item: Ty, arg: &Expr, iterable: bool) -> ItemContext {
    if !incomplete(&item) || opaque(&item) {
      return ItemContext::Independent;
    }
    let Some(ty) = self.item_evidence(arg, Some(&Scope::new()), iterable) else {
      // Only ordinary checking can select an overload or computed callback.
      return ItemContext::ResolveArgument(item);
    };
    let computed = incomplete(&ty);
    if fill(&mut item, ty, Evidence::PreferLeft).is_none() {
      return ItemContext::Independent;
    }
    if usable_hint(&item) {
      ItemContext::Element(item)
    } else if computed {
      // An arrow lambda may reveal its result only when checking
      // its body. Keep useful evidence in the other tuple fields.
      ItemContext::ResolveArgument(item)
    } else {
      ItemContext::Independent
    }
  }

  // A nested scope borrows existing types and owns the bindings it
  // discovers. A sequence of lets extends one map in declaration order.
  fn nested_scope<'s>(&mut self, outer: &'s Scope<'_>) -> Option<Scope<'s>> {
    self.remaining = self.remaining.checked_sub(outer.len())?;
    Some(
      outer
        .iter()
        .map(|(name, local)| (Cow::Borrowed(name.as_ref()), local.view()))
        .collect(),
    )
  }

  // Limit each lookahead independently. Running out of evidence always
  // falls back to source-order inference, including its normal diagnostics.
  fn charge(&mut self, ty: &Ty) -> Option<()> {
    self.remaining = self.remaining.checked_sub(1)?;
    for field in ty.parts() {
      self.charge(field)?;
    }
    Some(())
  }

  fn valid(&self, ty: Ty) -> Option<Ty> {
    usable_hint(&ty).then_some(ty)
  }

  pub(super) fn tuple_item(&mut self, source: &Expr) -> Option<Ty> {
    let scope = Scope::new();
    let mut item = Ty::Never;
    let mut missing = false;
    for expr in tuple_ops::literal_fields(source) {
      let ty = self.expr(expr, Some(&scope))?;
      missing |= incomplete(&ty);
      merge(&mut item, ty)?;
    }
    if missing { self.valid(item) } else { None }
  }

  pub(super) fn related<T>(
    &mut self,
    items: impl IntoIterator<Item = T>,
    preview: impl FnMut(&mut Self, T) -> Option<Ty>,
  ) -> Option<Ty> {
    let (ty, needed) = self.combine(items, preview)?;
    if needed { self.valid(ty) } else { None }
  }

  // Nested literals can contribute partial information to an outer one.
  // A complete first value already supplies its own context.
  fn combine<T>(
    &mut self,
    items: impl IntoIterator<Item = T>,
    mut preview: impl FnMut(&mut Self, T) -> Option<Ty>,
  ) -> Option<(Ty, bool)> {
    fn can_be_absent(ty: &Ty) -> bool {
      *ty == Ty::NoneType
        || ty.present_members().is_some()
        || matches!(ty, Ty::Tuple(_) if ty.parts().any(can_be_absent))
    }
    let mut items = items.into_iter();
    self.remaining = self.remaining.checked_sub(1)?;
    let mut ty = preview(self, items.next()?)?;
    while ty == Ty::Never {
      // If every branch needs context, keep the hole visible to the
      // caller. A missing preview could instead hide a concrete method.
      let Some(next) = items.next() else {
        return Some((Ty::Never, true));
      };
      self.remaining = self.remaining.checked_sub(1)?;
      ty = preview(self, next)?;
    }
    // For a shared parameter inspect the first reachable value before
    // merging peers. A later lambda can have typed parameters while
    // the first one still needs the declared callback signature.
    if self.first_only {
      return Some((ty, false));
    }
    if !incomplete(&ty) {
      if self.default_result == Some(&Ty::ByteArray) && ty == Ty::Bytes {
        // The first result may be a byte literal. A later array can
        // require its context through a branch, including in a callback.
        for item in &mut items {
          self.remaining = self.remaining.checked_sub(1)?;
          let other = preview(self, item);
          if other == Some(Ty::NoneType) {
            return Some((Ty::option(Ty::ByteArray), true));
          }
          if other.is_none_or(|t| t == Ty::ByteArray || opaque(&t)) {
            ty = Ty::ByteArray;
            break;
          }
        }
      }
      if ty.present_members().is_none() {
        for item in items {
          self.remaining = self.remaining.checked_sub(1)?;
          let Some(other) = preview(self, item) else {
            continue;
          };
          if other != ty && other != Ty::Never && (can_be_absent(&ty) || can_be_absent(&other)) {
            self.merge_result(&mut ty, other, Evidence::Agree)?;
            return Some((ty, true));
          }
        }
      }
      return Some((ty, false));
    }
    for item in items {
      self.remaining = self.remaining.checked_sub(1)?;
      let Some(other) = preview(self, item) else {
        continue;
      };
      self.charge(&ty)?;
      match (&mut ty, other) {
        // The three collection forms cannot have a user method.
        // Branches can still need the caller to choose the kind of a
        // literal set or to supply missing fields inside the collection.
        (Ty::Set(a, k), Ty::Set(b, l)) => {
          if *k == l {
            self.merge_component(a, *b, Evidence::Agree)?;
          } else {
            **a = self.unknown_part()?;
          }
        }
        (Ty::Dict(ak, av), Ty::Dict(bk, bv)) => {
          self.merge_component(ak, *bk, Evidence::Agree)?;
          self.merge_component(av, *bv, Evidence::Agree)?;
        }
        (Ty::List(a), Ty::List(b)) => self.merge_component(a, *b, Evidence::Agree)?,
        (a, b) => self.merge_result(a, b, Evidence::Agree)?,
      }
      if !incomplete(&ty) {
        break;
      }
    }
    Some((ty, true))
  }

  pub(super) fn expr(&mut self, expr: &Expr, locals: Option<&Scope<'_>>) -> Option<Ty> {
    use ExprKind as E;
    self.remaining = self.remaining.checked_sub(1)?;
    let ty = match &expr.value {
      // A callback has a known outer shape even before the surrounding
      // signature supplies its inputs. Never use these holes as a hint.
      E::Lambda(..) => self.lambda_shape(expr, locals)?,
      E::Ascribe(_, ty) | E::Convert(_, ty) => self.builder.ty(ty).ok()?,
      E::Int(n) => integer(*n, None, expr.span).ok()?.kind().into(),
      E::Literal(value) => value.kind().into(),
      E::Str(_) | E::Interpolate(_) => Ty::Str,
      E::Bool(_) => Ty::Bool,
      E::Range(_) => Ty::Range,
      E::Var(_) | E::Specialize(..) | E::Variant(..) | E::Field(..) => {
        self.reference_expr(expr, locals, None)?
      }
      E::Unary(Unary::Neg, arg) if matches!(arg.value, E::Int(2147483648)) => Ty::I32,
      E::Unary(Unary::Not, _) | E::Is(..) => Ty::Bool,
      E::Unary(op, arg) => {
        let ty = self.expr(arg, locals)?;
        if ty.is_python() {
          Ty::PyObject
        } else if self.tracking_owners() && opaque(&ty) {
          NO_OWNER
        } else {
          Primitive::new(op.primitive()?, ty.scalar()?, None)
            .result()?
            .into()
        }
      }
      E::Binary(Binary::And | Binary::Or | Binary::In, _, _) => Ty::Bool,
      E::Binary(op, left, right) if op.is_comparison() => {
        if self.builder.env.scopes.python_imports.is_none()
          && self.builder.env.declared_operator(*op).is_none()
        {
          return Some(Ty::Bool);
        }
        // A Python comparison can supply the receiver of the next call.
        // Do not select a boolean method while an operand is unresolved.
        let a = self.expr(left, locals);
        if let (Some(a), Some(role)) = (&a, op.operator_role())
          && let Some(method) = self.builder.env.operator(a, role, expr.span).ok()?
        {
          self.charge(&method.result)?;
          return Some(method.result);
        }
        let b = self.expr(right, locals);
        if a.as_ref().is_some_and(Ty::is_python) || b.as_ref().is_some_and(Ty::is_python) {
          Ty::PyObject
        } else if a.as_ref().is_none_or(opaque) || b.as_ref().is_none_or(opaque) {
          return self.unknown_part();
        } else {
          Ty::Bool
        }
      }
      E::Binary(op, left, right) => {
        use Binary::*;
        let operand = |p: &mut Self, expr: &Expr| {
          p.expr(expr, locals)
            .filter(|t| !opaque(t))
            .or_else(|| p.unknown_part())
        };
        let mut a = operand(self, left)?;
        if let Some(role) = self.builder.env.declared_operator(*op) {
          // An overloaded left operand may select a different result
          // type. A literal on the right cannot decide that on its own.
          if opaque(&a) {
            return None;
          }
          if let Some(method) = self.builder.env.operator(&a, role, expr.span).ok()? {
            self.charge(&method.result)?;
            return Some(method.result);
          }
        }
        let b = operand(self, right)?;
        if python::arithmetic(*op, &a, &b) {
          return Some(Ty::PyObject);
        }
        match (op, &mut a, b) {
          // Even if a call on one side is overloaded, the operator
          // still determines the outer shape. Do not guess a projected
          // value's type or use a partial shape to select a method.
          (BitOr | BitAnd | BitXor | Sub, Ty::Set(_, kind), UNRESOLVED) => {
            Ty::set(UNRESOLVED, *kind)
          }
          (BitOr | BitAnd | BitXor | Sub, &mut UNRESOLVED, Ty::Set(..)) => {
            Ty::set(UNRESOLVED, false)
          }
          (BitOr, Ty::Dict(..), UNRESOLVED) | (BitOr, &mut UNRESOLVED, Ty::Dict(..)) => {
            Ty::dict(UNRESOLVED, UNRESOLVED)
          }
          (Add, Ty::List(_), UNRESOLVED) | (Add, &mut UNRESOLVED, Ty::List(_)) => {
            Ty::list(UNRESOLVED)
          }
          (BitOr | BitAnd | BitXor | Sub, Ty::Set(left, _), Ty::Set(right, _)) => {
            // The left operand selects the set kind. Only the item
            // types have to agree, including across nested operations.
            self.merge_component(left, *right, Evidence::LiteralDefaults)?;
            a
          }
          (BitOr, Ty::Dict(ak, av), Ty::Dict(bk, bv)) => {
            self.merge_component(ak, *bk, Evidence::LiteralDefaults)?;
            self.merge_component(av, *bv, Evidence::LiteralDefaults)?;
            a
          }
          (Add, Ty::Tuple(first), Ty::Tuple(second)) => {
            first.extend(second);
            a
          }
          (Add, Ty::List(first), Ty::List(second)) => {
            self.merge_component(first, *second, Evidence::Agree)?;
            a
          }
          // A binary prefix fixes the result kind. Preserve it during
          // member lookup even if the suffix will need a diagnostic.
          (Add, Ty::Bytes | Ty::ByteArray, suffix)
            if self.checking_receiver || text::binary(&suffix) =>
          {
            a
          }
          (Mul, Ty::ByteArray | Ty::Bytes, Ty::I32 | Ty::Int | UNRESOLVED) => a,
          (Mul, Ty::I32 | Ty::Int | &mut UNRESOLVED, b @ (Ty::ByteArray | Ty::Bytes)) => b,
          (Mul, Ty::MemoryView, Ty::I32 | Ty::Int | UNRESOLVED)
          | (Mul, Ty::I32 | Ty::Int | &mut UNRESOLVED, Ty::MemoryView) => Ty::Bytes,
          (Mul, Ty::Tuple(_), Ty::I32 | Ty::Int) => self.repeated_tuple(&a, right, locals)?,
          (Mul, Ty::I32 | Ty::Int, b @ Ty::Tuple(_)) => self.repeated_tuple(&b, left, locals)?,
          (Mul, Ty::List(_), Ty::I32 | Ty::Int) => a,
          (Mul, Ty::I32 | Ty::Int, b @ Ty::List(_)) => b,
          (_, a, b) if self.tracking_owners() && (opaque(a) || opaque(&b)) => NO_OWNER,
          (_, a, b) => Primitive::new(op.primitive()?, a.scalar()?, Some(b.scalar()?))
            .result()?
            .into(),
        }
      }
      E::Index(base, index) => {
        let ty = self.expr(base, locals)?;
        let env = self.builder.env;
        if let Some(signature) = self.python_item_signature(&ty, index, expr.span, locals) {
          self
            .python_item_selection(&signature, expr.span, index, locals)
            .ok()?
            .result
            .clone()
        } else if let Some((_, Ty::Function(_, result))) =
          self.builder.required_index(&ty, expr.span).ok()?
        {
          *result
        } else if let Some(method) = env.operator(&ty, "getitem", expr.span).ok()? {
          method.result
        } else {
          Self::indexed(ty)?
        }
      }
      E::Axes(base, _) => {
        let ty = self.expr(base, locals)?;
        if ty.is_python() {
          Ty::PyObject
        } else {
          self
            .builder
            .env
            .operator(&ty, "getitem", expr.span)
            .ok()??
            .result
        }
      }
      E::Slice(base, ..) => match self.expr(base, locals)? {
        ty if ty.is_python() => Ty::PyObject,
        ty @ Ty::Tuple(_) => Ty::list(Self::row_type(ty)?),
        ty => ty,
      },
      E::Try(value, _) => self.expr(value, locals)?.outcome()?.success,
      E::Catch(value, filter) => Ty::result(
        self.expr(value, locals)?,
        self.builder.exception_filter(filter.as_deref()).ok()?,
      ),
      E::Safe(receiver, access) => {
        let payload = self.expr(receiver, locals)?.present_type()?;
        let binding = [(
          Cow::Borrowed(SAFE_RECEIVER),
          LocalType::owned(payload, false),
        )];
        let scope = self.extend_scope(locals?, &binding)?;
        Ty::option(self.expr(access, Some(&scope))?)
      }
      E::Block(block) => self.block(block, locals)?,
      E::If(cond, yes, Some(no)) => self.branches(cond, yes, no, locals, &Self::expr)?,
      E::Match(subject, arms) => self.match_result(subject, arms, locals, &Self::expr)?,
      E::Loop(head, block) => {
        if let Some((path, fields)) = self.builder.loop_record(head, block) {
          self.record(&path, &fields, None, locals)?
        } else {
          self.loop_values(head, block, locals, Self::expr)?.0
        }
      }
      E::List(items) if items.is_empty() => Ty::list(Ty::Never),
      E::List(items) => {
        let elem = self
          .combine(items, |p, e| p.expr(e, locals))
          .map(|(ty, _)| ty);
        Ty::list(elem.or_else(|| self.unknown_part())?)
      }
      E::Set(items) => {
        let elem = self
          .expr(items.first()?, locals)
          .or_else(|| self.unknown_part())?;
        Ty::set(elem, false)
      }
      E::Dict(items) => {
        let (key, _) = items.first()?;
        let key = self.expr(key, locals).or_else(|| self.unknown_part())?;
        let value = self
          .combine(items, |p, (_, e)| p.expr(e, locals))
          .map(|(ty, _)| ty);
        Ty::dict(key, value.or_else(|| self.unknown_part())?)
      }
      E::Comprehension(output, generators) => self.projection_type(output, generators, locals)?,
      E::Tuple(fields) => {
        let mut size = TypeSize::default();
        let mut types = Vec::new();
        for field in fields {
          let part = self.expr(field, locals).or_else(|| self.unknown_part())?;
          size.include(&part, field.span).ok()?;
          types.push(part);
        }
        Ty::tuple(types)
      }
      E::Record(path, fields, base) => self.record(path, fields, base.as_deref(), locals)?,
      E::Call(..) | E::NamedCall(..) => {
        let result = self.call(expr.value.call_site()?, locals)?;
        if result == Ty::Never
          && let Some(ty) = self.default_result
        {
          ty.clone()
        } else {
          result
        }
      }
      _ => return None,
    };
    self.charge(&ty)?;
    // An overload used in a branch can share a type with an empty
    // list, or with a callback which needs its result type in advance.
    if ty == OVERLOADED && expr.value.call_site().is_none() {
      return Some(UNRESOLVED);
    }
    Some(ty)
  }

  fn repeated_tuple(&self, ty: &Ty, times: &Expr, locals: Option<&Scope<'_>>) -> Option<Ty> {
    if let ExprKind::Var(name) = &times.value
      && locals?.contains_key(name.local_key().as_ref())
    {
      return None;
    }
    let copies = self.builder.tuple_count(times)?;
    if copies == 0 || copies > self.remaining {
      return None;
    }
    tuple_ops::repeated(ty, copies, times.span).ok()
  }

  fn indexed(ty: Ty) -> Option<Ty> {
    match ty {
      ty if ty.is_python() => Some(Ty::PyObject),
      Ty::Dict(_, elem) => Some(*elem),
      _ => ty.sequence_element().cloned(),
    }
  }

  fn variable(&self, name: &Ident, locals: &Scope<'_>) -> Option<Ty> {
    if let Some(local) = locals.get(name.local_key().as_ref()) {
      return Some(local.ty.as_ref().clone());
    }
    if let Some(binding) = self.builder.vars.get(name.local_key().as_ref()) {
      return Some(binding.value.ty.clone());
    }
    if let Some(field) = self.builder.spreads.get(&name.value) {
      return Some(field.value.ty.clone());
    }
    if self.builder.env.scopes.python_name(name).is_some()
      || self
        .builder
        .env
        .python
        .class_key(self.builder.env.scopes, name)
        .is_some()
    {
      return Some(Ty::PyObject);
    }
    Some(self.builder.env.constant(name)?.kind().into())
  }

  fn query_builtin(name: &str) -> bool {
    Builder::query_arity(name).is_some()
      || calls::SetRelation::named(name).is_some()
      || goo_runtime::TextMethod::named(name).is_some()
      || primitives::ordering(name)
      || matches!(
        name,
        "reversed"
          | "enumerate"
          | "pairwise"
          | "zip"
          | "get"
          | "contains"
          | "items"
          | "keys"
          | "values"
          | "hex"
          | "to_bytes"
          | "round"
          | "divmod"
          | "floor_div"
          | "pow"
      )
  }

  fn item_evidence(
    &mut self,
    expr: &Expr,
    locals: Option<&Scope<'_>>,
    iterable: bool,
  ) -> Option<Ty> {
    let arg = self.expr(expr, locals)?;
    if iterable {
      Self::row_type(arg)
    } else {
      Some(arg)
    }
  }

  // An outer tuple can contain lists with different amounts of type
  // evidence. Apply the result item type before checking they agree.
  pub(super) fn flatten_row(&mut self, source: &Expr, item: Option<&Ty>) -> Option<Ty> {
    let ty = self.expr(source, Some(&Scope::new()))?;
    let row = match ty {
      Ty::Tuple(fields) if item.is_some() => fields.into_iter().next()?,
      _ => Self::row_type(ty)?,
    };
    match row {
      Ty::Never | Ty::List(_) => Some(Ty::list(item?.clone())),
      Ty::Set(_, frozen) => Some(Ty::set(item?.clone(), frozen)),
      Ty::Dict(_, value) => Some(Ty::Dict(Box::new(item?.clone()), value)),
      Ty::Tuple(fields) => {
        let width = fields.len();
        let ty = if let Some(item) = item {
          item.clone()
        } else {
          // A flattenable tuple has one field type, so in zip([], [1])
          // the second column can complete the first one.
          if !fields.iter().any(incomplete) {
            return None;
          }
          let mut ty = Ty::Never;
          for field in fields {
            merge(&mut ty, field)?;
          }
          self.valid(ty)?
        };
        tuple_ops::repeated(&Ty::Tuple(vec![ty]), width, source.span).ok()
      }
      _ => None,
    }
  }

  fn row_type(source: Ty) -> Option<Ty> {
    match source {
      Ty::List(elem) | Ty::Set(elem, _) | Ty::Dict(elem, _) => Some(*elem),
      other => other.sequence_element().cloned(),
    }
  }

  fn query_result(
    &mut self,
    name: &Ident,
    source: Ty,
    first: &Expr,
    rest: &[Expr],
    locals: Option<&Scope<'_>>,
  ) -> Option<Ty> {
    if calls::SetRelation::named(&name.value).is_some() {
      return (matches!(source, Ty::Set(..)) && rest.len() == 1).then_some(Ty::Bool);
    }
    if name.value == "round" {
      let precision = match rest {
        [] => None,
        [digits] => Some(self.expr(digits, locals)?.scalar()?),
        _ => return None,
      };
      return Some(
        Primitive::new(Operation::Round, source.scalar()?, precision)
          .result()?
          .into(),
      );
    }
    if name.value == "pow" {
      if !source.scalar()?.integer() || !(1..=2).contains(&rest.len()) {
        return None;
      }
      for arg in rest {
        if !self.expr(arg, locals)?.scalar()?.integer() {
          return None;
        }
      }
      return Some(Ty::Int);
    }
    if name.value == "floor_div" {
      let [rhs] = rest else { return None };
      let rhs = self.expr(rhs, locals)?.scalar()?;
      let op = Primitive::new(Operation::FloorDiv, source.scalar()?, Some(rhs));
      return Some(op.result()?.into());
    }
    if name.value == "divmod" {
      let [divisor] = rest else { return None };
      return Some(primitives::divmod(&source, &self.expr(divisor, locals)?)?.1);
    }
    if name.value == "to_bytes" {
      return (rest.len() <= 3 && matches!(source, Ty::I32 | Ty::Int)).then_some(Ty::Bytes);
    }
    if name.value == "hex" {
      return ((rest.is_empty() && matches!(source, Ty::I32 | Ty::Int | Ty::Float))
        || (rest.len() <= 2 && text::binary(&source)))
      .then_some(Ty::Str);
    }
    let selection = primitives::extremum(&name.value);
    if let Some(method) = goo_runtime::TextMethod::named(&name.value) {
      if !method.arity().contains(&(1 + rest.len())) {
        return None;
      }
      if matches!(
        method,
        goo_runtime::TextMethod::Count | goo_runtime::TextMethod::Index
      ) && matches!(source, Ty::List(_) | Ty::Tuple(_) | Ty::Range)
      {
        return Some(Ty::I32);
      }
      return text::result_type(method, &source);
    }
    if rest.is_empty() && Builder::object_presence(&source, &name.value) {
      return Some(Ty::Bool);
    }
    if source.outcome().is_some() {
      return self.outcome_result(name, source, rest, locals);
    }
    if name.value == "get" {
      let mut item = match source {
        Ty::Dict(_, value) => *value,
        other => Self::row_type(other)?,
      };
      return match rest {
        [_] => Some(Ty::option(item)),
        [_, fallback] => {
          if incomplete(&item) {
            let other = self.expr(fallback, locals)?;
            self.merge_result(&mut item, other, Evidence::PreferLeft)?;
          }
          Some(item)
        }
        _ => None,
      };
    }
    if matches!(selection, Some((_, false))) && !rest.is_empty() {
      return (source.scalar().is_some() || matches!(source, Ty::ByteArray | Ty::MemoryView))
        .then_some(source);
    }
    if let Ty::Dict(key, value) = &source
      && rest.is_empty()
    {
      match name.value.as_str() {
        "items" => {
          return Some(Ty::list(Ty::tuple(vec![
            (**key).clone(),
            (**value).clone(),
          ])));
        }
        "keys" => return Some(Ty::List(key.clone())),
        "values" => return Some(Ty::List(value.clone())),
        _ => (),
      }
    }
    if let ("take_while" | "drop_while", [predicate]) = (name.value.as_str(), rest) {
      let item = locals
        .and_then(|scope| self.callback_parameter(predicate, scope))
        .filter(usable_hint)
        .or_else(|| Self::row_type(source))?;
      return Some(Ty::list(item));
    }
    if let ("reduce", [step]) = (name.value.as_str(), rest) {
      let item = locals
        .and_then(|scope| self.reduce_item(step, scope))
        .or_else(|| Self::row_type(source))?;
      return Some(Ty::option(item));
    }
    let elem = Self::row_type(source)?;
    Some(match name.value.as_str() {
      "enumerate" if rest.len() <= 1 => Ty::list(Ty::tuple(vec![Ty::I32, elem])),
      "pairwise" if rest.is_empty() => Ty::list(Ty::Tuple(vec![elem.clone(), elem])),
      "unzip" if rest.is_empty() => Ty::Tuple(elem.column_lists()?),
      "flatten" if rest.is_empty() => Ty::list(if elem == Ty::Never {
        elem
      } else {
        Self::row_type(elem)?
      }),
      "zip" => {
        let mut size = TypeSize::default();
        size.include(&elem, first.span).ok()?;
        let mut items = vec![elem];
        for arg in rest {
          let ty = Self::row_type(self.expr(arg, locals)?)?;
          size.include(&ty, arg.span).ok()?;
          items.push(ty);
        }
        Ty::list(Ty::tuple(items))
      }
      "any" | "all" | "contains" => Ty::Bool,
      "position" => Ty::option(Ty::I32),
      "filter" | "map" | "find_first" | "filter_map" | "find_map" | "try_map" => {
        self.projection(&name.value, elem, rest.first()?, locals)?
      }
      "try_collect" => {
        let out = elem.outcome()?;
        out.with_success(Ty::list(out.success.clone()))
      }
      "try_fold" => {
        let [start, step] = rest else {
          return None;
        };
        let seed = self.expr(start, locals)?;
        let result = self.callback_with_inputs(step, &[&seed, &elem], locals?)?;
        result.outcome()?.with_success(seed)
      }
      "fold" => self.expr(rest.first()?, locals)?,
      "scan" => {
        let [seed, step] = rest else {
          return None;
        };
        let item = locals
          .and_then(|scope| self.parameter_at(step, scope, 2, 0))
          .filter(usable_hint)
          .or_else(|| self.expr(seed, locals))?;
        Ty::list(item)
      }
      "sum" => {
        let element = if matches!(&first.value, ExprKind::List(items) if items.is_empty()) {
          goo_runtime::Kind::I32
        } else {
          elem.scalar().filter(|k| k.numeric())?
        };
        let Some(start) = rest.first() else {
          return Some(element.into());
        };
        let seed = self.expr(start, locals)?.scalar().filter(|k| k.numeric())?;
        Primitive::new(Operation::Add, seed, Some(element))
          .result()?
          .into()
      }
      "first" | "last" => Ty::option(elem),
      _ if selection.is_some() => Ty::option(elem),
      "reversed" | "take" | "drop" | "step_by" | "sorted" | "sorted_by" => Ty::list(elem),
      _ => return None,
    })
  }

  fn unary_builtin(name: &Ident, ty: Ty) -> Option<Ty> {
    if name.value == "as_integer_ratio" {
      return ty
        .scalar()?
        .real()
        .then(|| Ty::tuple(vec![Ty::Int, Ty::Int]));
    }
    let op = primitives::builtin(&name.value)?;
    if matches!(op, Operation::Repr | Operation::EscapeAscii) {
      return Some(Ty::Str);
    }
    let binary_case = op.case_name().is_some() && op != Operation::CaseFold;
    let operand = match ty {
      Ty::ByteArray | Ty::MemoryView
        if matches!(op, Operation::Ord | Operation::Decode | Operation::IsUtf8)
          || op.character_test().is_some() =>
      {
        goo_runtime::Kind::Bytes
      }
      Ty::ByteArray if binary_case => return Some(ty),
      Ty::MemoryView if binary_case => {
        return Some(Ty::Bytes);
      }
      _ => ty.scalar()?,
    };
    Some(Primitive::new(op, operand, None).result()?.into())
  }

  fn spread_call(&mut self, site: CallSite<'_>, locals: &Scope<'_>) -> Option<Ty> {
    let mut args = Vec::new();
    let mut fields = Vec::new();
    let mut visible = self.nested_scope(locals)?;
    self.after_argument(site.callee, &mut visible)?;
    for arg in site.positional {
      if let ExprKind::Spread(source) = &arg.value {
        let Ty::Tuple(types) = self.expr(source, Some(&visible))? else {
          return None;
        };
        for (index, ty) in types.into_iter().enumerate() {
          let name = calls::field_name(arg.span, index);
          args.push(arg.span.at(ExprKind::Var(name.clone())));
          fields.push((name, ty));
        }
      } else {
        args.push(arg.clone());
      }
      self.after_argument(arg, &mut visible)?;
    }
    let mut scope = self.nested_scope(locals)?;
    scope.extend(
      fields
        .iter()
        .map(|(name, ty)| (name.local_key(), LocalType::borrowed(ty, false))),
    );
    self.call(
      CallSite {
        positional: &args,
        ..site
      },
      Some(&scope),
    )
  }

  // Preview the same first argument and the same overload group in both
  // spellings. Keep its type for field and prelude queries below.
  fn call(&mut self, site: CallSite<'_>, locals: Option<&Scope<'_>>) -> Option<Ty> {
    use ExprKind as E;
    if site.has_spread() {
      return self.spread_call(site, locals?);
    }
    let CallSite {
      callee,
      types,
      positional: args,
      named,
    } = site;
    if types.is_empty()
      && let Some((_, name, owner)) = self.builder.python_static_call(&callee.value, locals)
    {
      let signature = self.python_method_signature(&owner, name, args, named, locals)?;
      return Some(signature.result.clone());
    }
    let CallName {
      name,
      prefix,
      uniform,
    } = match &callee.value {
      E::Variant(path, name) if named.is_empty() => {
        return self.qualified(path, name, types, Some(args), locals, None);
      }
      E::Variant(path, name) => {
        let targets = self.builder.associated_targets(path, name, types).ok()??;
        let inputs = calls::Arguments::new(None, args, named, None);
        return self.target_result(name, targets, inputs, locals?);
      }
      _ if locals.is_some() => callee.value.call_name()?,
      _ => return None,
    };
    let count = args.len() + usize::from(prefix.is_some());
    let input = prefix
      .map(|base| (base, args))
      .or_else(|| args.split_first());
    let env = self.builder.env;
    let local = locals.and_then(|scope| self.variable(name, scope));
    if env.scopes.python_imports.is_some() && types.is_empty() {
      let first = prefix.map(|base| self.expr(base, locals).unwrap_or(Ty::Never));
      let python = if let Some(receiver) = first.as_ref().filter(|ty| uniform && ty.is_python()) {
        if args.is_empty()
          && named.is_empty()
          && local.is_none()
          && env.overloads(name).is_none()
          && Builder::object_presence(receiver, &self.builder.prelude_name(name).value)
        {
          return Some(Ty::Bool);
        }
        let signature = match env.python.attribute(env.scopes, receiver, name) {
          Some(ty) if ty.is_python() => env.python.invoke(env.scopes, &ty, name.span),
          Some(_) => return None,
          None => self.python_method_signature(receiver, name, args, named, locals),
        };
        Some((signature, None))
      } else if let Some(function) = local.as_ref().filter(|ty| ty.is_python()) {
        let signature =
          self.python_function_signature(function, name, first.as_ref(), args, named, locals);
        Some((signature, first.as_ref()))
      } else {
        None
      };
      if let Some((signature, first)) = python {
        let Some(sig) = signature else {
          return Some(Ty::PyObject);
        };
        if !sig.overloaded() {
          return Some(sig.result.clone());
        }
        let selection = self
          .python_selection(&sig, name.span, first, args, named, locals)
          .ok()?;
        return Some(selection.result.clone());
      }
    }
    let declared = env.overloads(name).is_some();
    let field = prefix.is_some()
      && local.is_none()
      && !declared
      && types.is_empty()
      && named.is_empty()
      && (env.has_callable_field(name) || name.value.parse::<usize>().is_ok());
    let mut receiver = None;
    if uniform
      && (env.has_method(name) || field)
      && let Some((base, rest)) = input
    {
      let (ty, dispatch_only) = self.member_input(base, locals, name, field)?;
      if let Some((_, Ty::Function(params, result))) =
        self.builder.required_method(&ty, name).ok()?
      {
        return (params.len() == rest.len() && named.is_empty() && types.is_empty())
          .then_some(*result);
      }
      if let Some(targets) = self.builder.method_targets(&ty, name, types).ok()? {
        let inputs = calls::Arguments::new(Some(base), rest, named, Some(ty));
        return self.target_result(name, targets, inputs, locals?);
      }
      if field && let Some((_, field)) = self.builder.lookup_field(&ty, name).ok()? {
        match field {
          Ty::Function(params, ret) => {
            return (params.len() == args.len() && *ret != Ty::Never).then_some(*ret);
          }
          ty if hole(&ty) => return None,
          _ => {}
        }
      }
      receiver = Some(if dispatch_only { UNRESOLVED } else { ty });
    }
    if let Some(ty) = local {
      return match ty {
        Ty::Function(params, ret)
          if params.len() == count && named.is_empty() && types.is_empty() =>
        {
          (*ret != Ty::Never).then_some(*ret)
        }
        _ => None,
      };
    }
    if declared {
      let targets = self.builder.function_targets(name, types).ok()?;
      let inputs = calls::Arguments::new(prefix, args, named, receiver);
      return self.target_result(name, targets, inputs, locals?);
    }
    if !named.is_empty() {
      return None;
    }
    let operation = self.builder.prelude_name(name);
    let name = &*operation;
    if !types.is_empty() {
      return self.typed_collection_result(name, types, input, receiver, locals);
    }
    if let Some(base) = prefix
      && receiver.is_none()
    {
      let Some(ty) = self.expr(base, locals) else {
        return (name.value == "len" && args.is_empty()).then_some(Ty::I32);
      };
      receiver = Some(ty);
    }
    self.prelude_result(name, input, receiver, locals)
  }

  fn update_component(
    &mut self,
    ty: &mut Ty,
    arg: &Expr,
    locals: Option<&Scope<'_>>,
  ) -> Option<()> {
    if missing(ty) {
      let value = self.expr(arg, locals).or_else(|| self.unknown_part())?;
      self.merge_component(ty, value, Evidence::PreferLeft)?;
    }
    Some(())
  }

  fn typed_collection_result(
    &mut self,
    name: &Ident,
    types: &[Type],
    input: Option<(&Expr, &[Expr])>,
    receiver: Option<Ty>,
    locals: Option<&Scope<'_>>,
  ) -> Option<Ty> {
    let count = input.map_or(0, |(_, rest)| 1 + rest.len());
    let mut ty = self
      .builder
      .collection_type(name, types, count, name.span)
      .ok()?;
    if incomplete(&ty) {
      let inferred = self.prelude_result(name, input, receiver, locals)?;
      fill(&mut ty, inferred, Evidence::PreferLeft)?;
    }
    Some(ty)
  }

  fn prelude_result(
    &mut self,
    name: &Ident,
    input: Option<(&Expr, &[Expr])>,
    receiver: Option<Ty>,
    locals: Option<&Scope<'_>>,
  ) -> Option<Ty> {
    if let Some(kind) = primitives::constructor(&name.value) {
      return Some(kind.into());
    }
    match name.value.as_str() {
      "len" if matches!(input, Some((_, []))) => return Some(Ty::I32),
      "format" if matches!(input, Some((_, [] | [_]))) => return Some(Ty::Str),
      "range" => return Some(Ty::Range),
      "bytearray" => return Some(Ty::ByteArray),
      "print" | "println" => return Some(Ty::NoneType),
      "assert" if matches!(input, Some((_, []))) => return Some(Ty::NoneType),
      "tobytes" if matches!(input, Some((_, []))) => return Some(Ty::Bytes),
      "memoryview" => return Some(Ty::MemoryView),
      _ => {}
    }
    if let Some((first, rest)) = input {
      if receiver == Some(UNRESOLVED) {
        return None;
      }
      let source = receiver.or_else(|| self.expr(first, locals))?;
      if rest.is_empty() {
        match name.value.as_str() {
          "Some" => return Some(Ty::option(source)),
          "list" => return Some(Ty::list(Self::row_type(source)?)),
          "set" | "frozenset" => {
            return Some(Ty::set(Self::row_type(source)?, name.value == "frozenset"));
          }
          "dict" => {
            return match source {
              Ty::Dict(..) => Some(source),
              other => match Self::row_type(other)? {
                Ty::Tuple(mut pair) if pair.len() == 2 => {
                  let value = pair.pop()?;
                  Some(Ty::dict(pair.pop()?, value))
                }
                Ty::Never => Some(Ty::dict(Ty::Never, Ty::Never)),
                _ => None,
              },
            };
          }
          _ => (),
        }
      }
      let mut source =
        if matches!(name.value.as_str(), "insert" | "remove") && calls::empty_braces(first) {
          Ty::dict(Ty::Never, Ty::Never)
        } else {
          source
        };
      match (name.value.as_str(), &mut source, rest) {
        ("insert", Ty::Dict(k, v), [key, item]) => {
          self.update_component(k, key, locals)?;
          self.update_component(v, item, locals)?;
          return Some(source);
        }
        ("add" | "remove", Ty::Set(k, _), [key]) | ("remove", Ty::Dict(k, _), [key]) => {
          self.update_component(k, key, locals)?;
          return Some(source);
        }
        _ => {}
      }
      if let ("append" | "extend" | "remove", [extra]) | ("insert", [_, extra]) =
        (name.value.as_str(), rest)
      {
        return match source {
          Ty::Bytes | Ty::ByteArray => Some(Ty::ByteArray),
          Ty::List(mut item) => {
            if incomplete(&item) {
              let ty = self
                .item_evidence(extra, locals, name.value == "extend")
                .or_else(|| self.unknown_part())?;
              self.merge_component(&mut item, ty, Evidence::PreferLeft)?;
            }
            Some(Ty::List(item))
          }
          _ => None,
        };
      }
      if name.value == "with_byte" && rest.len() == 2 {
        return matches!(source, Ty::Bytes | Ty::ByteArray).then_some(Ty::ByteArray);
      }
      let result = if Self::query_builtin(&name.value) {
        self.query_result(name, source, first, rest, locals)
      } else if rest.is_empty() {
        Self::unary_builtin(name, source)
      } else {
        None
      };
      // A scalar operation cannot return a method owner, even when
      // overload resolution is needed to determine the numeric width.
      return result.or_else(|| {
        (self.tracking_owners()
          && (primitives::builtin(&name.value).is_some() || name.value == "sum"))
          .then_some(NO_OWNER)
      });
    }
    match name.value.as_str() {
      "zip" => Some(Ty::list(Ty::NoneType)),
      "list" => Some(Ty::list(Ty::Never)),
      "dict" => Some(Ty::dict(Ty::Never, Ty::Never)),
      "set" | "frozenset" => Some(Ty::set(Ty::Never, name.value == "frozenset")),
      _ => None,
    }
  }

  fn record(
    &mut self,
    path: &TypePath,
    fields: &[(Ident, Expr)],
    base: Option<&Expr>,
    locals: Option<&Scope<'_>>,
  ) -> Option<Ty> {
    let env = self.builder.env;
    let kind @ Ty::Struct(key, _) = env.lookup_type(&path.name)? else {
      return None;
    };
    let definitions = env.structs.get(key.as_str())?;
    let (kind, slots) = env.expression_template(path, kind).ok()?;
    let kind = kind.as_ref();
    if base.is_none() && definitions.len() != fields.len() {
      return None;
    }
    let mut source = None;
    if kind.has_param()
      && self.builder.open_types(&path.args)
      && let Some(base) = base
      && let Some(ty) = self.expr(base, locals)
      && infer(kind, &ty, &mut Substitution::new())
    {
      if !incomplete(&ty) {
        return Some(ty);
      }
      source = Some(ty);
    }
    let mut pairs = Vec::new();
    for (name, expr) in fields {
      self.remaining = self.remaining.checked_sub(definitions.len())?;
      let (_, ty) = definitions.iter().find(|(n, _)| *n == name.value)?;
      pairs.push((expr, ty));
    }
    let mut ty = self.constructor(path, kind, slots, pairs, locals)?;
    if let Some(source) = source {
      merge(&mut ty, source)?;
    }
    Some(ty)
  }

  fn builtin_result(
    &mut self,
    path: &TypePath,
    builtin: crate::resolve::BuiltinMember<'_>,
    args: &[Expr],
    locals: Option<&Scope<'_>>,
  ) -> Option<Ty> {
    if !builtin.accepts(args.len()) {
      return None;
    }
    match builtin {
      crate::resolve::BuiltinMember::DictFromKeys(template) => {
        self.key_dictionary(path, template, args, locals)
      }
      crate::resolve::BuiltinMember::PythonAttempt => {
        let success = self.callback_value(&args[0], &[], locals)?;
        Some(Ty::result(success, Ty::PyObject))
      }
      _ => Some(builtin.result_template()),
    }
  }

  fn qualified(
    &mut self,
    path: &TypePath,
    name: &Ident,
    types: &[Type],
    args: Option<&[Expr]>,
    locals: Option<&Scope<'_>>,
    inputs: Option<&[&Ty]>,
  ) -> Option<Ty> {
    if args.is_none()
      && path.args.is_empty()
      && types.is_empty()
      && self.builder.python_static_owner(&path.name, name).is_some()
    {
      return Some(Ty::PyObject);
    }
    if let Some(builtin) = self.builder.builtin_member(path, name, types).ok()? {
      return match args {
        Some(args) => self.builtin_result(path, builtin, args, locals),
        None => self.prelude_reference(name, calls::PreludeTarget::Member(path, builtin), inputs),
      };
    }
    if let Some(targets) = self.builder.associated_targets(path, name, types).ok()? {
      return match args {
        None => self.reference_value(name, targets, calls::Reference::Function, inputs),
        Some(args) => {
          let inputs = calls::Arguments::new(None, args, &[], None);
          self.target_result(name, targets, inputs, locals?)
        }
      };
    }
    if !types.is_empty() {
      return None;
    }
    let args = args.unwrap_or_default();
    let (kind, _, types) = self.builder.variant_info(&path.name, name).ok()?;
    if types.len() != args.len() {
      return None;
    }
    let (kind, slots) = self.builder.env.expression_template(path, &kind).ok()?;
    self.constructor(path, &kind, slots, args.iter().zip(&types), locals)
  }

  fn constructor<'e>(
    &mut self,
    path: &TypePath,
    kind: &Ty,
    slots: usize,
    fields: impl IntoIterator<Item = (&'e Expr, &'e Ty)>,
    locals: Option<&Scope<'_>>,
  ) -> Option<Ty> {
    let span = path.name.span;
    let specific = if path.args.is_empty() {
      if slots == 0 {
        return Some(kind.clone());
      }
      Substitution::new()
    } else {
      let bound = self
        .builder
        .type_arguments(&path.name, &path.args, slots)
        .ok()?;
      if bound.len() == slots {
        return substitute(kind, &bound, span).ok()?;
      }
      bound
    };
    let definition = kind.constructor_arguments()?;
    let mut inferred = Substitution::new();
    for (expr, field) in fields {
      let formal = substitute(field, &definition, expr.span).ok()??;
      self.charge(&formal)?;
      if !formal.has_param()
        || (!specific.is_empty() && substitute(&formal, &specific, span).ok()?.is_some())
      {
        continue;
      }
      let actual = self.expr(expr, locals)?;
      let mut evidence = Substitution::new();
      if !infer(&formal, &actual, &mut evidence) {
        return None;
      }
      for (slot, ty) in evidence {
        if specific.contains_key(&slot) {
          continue;
        }
        if let Some(entry) = inferred.get_mut(&slot) {
          self.shared |= incomplete(entry);
          merge(entry, ty)?;
        } else {
          inferred.insert(slot, ty);
        }
      }
    }
    inferred.extend(specific);
    for i in 0..slots {
      inferred.entry(i).or_insert(Ty::Never);
    }
    substitute(kind, &inferred, span).ok()?
  }
}

impl Builder<'_, '_> {
  pub(super) fn literal_evidence<'e>(
    &self,
    hint: Hint<'_>,
    items: impl ExactSizeIterator<Item = &'e Expr> + Clone,
  ) -> Option<Ty> {
    let Some(first) = items.clone().next() else {
      return match hint {
        Hint::Select(Selector::Index, next) => next.known().cloned(),
        _ => None,
      };
    };
    if items.len() <= 1 {
      return None;
    }
    let scope = Scope::new();
    let peer = Preview::new(self).related(items, |p, expr| p.expr(expr, Some(&scope)))?;
    let selected = hint.selected(self, Selector::Index, first);
    selected
      .is_none_or(|context| context.satisfied_by(&peer))
      .then_some(peer)
  }

  // The base is checked last. Preview its known arguments so that an
  // earlier empty list or lambda can still receive a concrete field type.
  pub(super) fn update_arguments(&self, template: &Ty, base: &Expr) -> Substitution {
    let mut preview = Preview::new(self);
    let mut bound = Substitution::new();
    if let Some(ty) = preview.expr(base, Some(&Scope::new()))
      && infer(template, &ty, &mut bound)
    {
      bound.retain(|_, arg| preview.valid(arg.clone()).is_some());
      return bound;
    }
    Substitution::new()
  }

  pub(super) fn shared_fields(&self, expr: &Expr) -> Option<Ty> {
    let path = match &expr.value {
      ExprKind::Record(path, fields, _) if fields.len() > 1 => path,
      ExprKind::Call(callee, args)
        if args.len() > 1 || matches!(args.first()?.value, ExprKind::Spread(_)) =>
      {
        let ExprKind::Variant(path, _) = &callee.value else {
          return None;
        };
        path
      }
      _ => return None,
    };
    if !self.open_types(&path.args) || self.env.type_slots(&path.name) == 0 {
      return None;
    }
    let mut preview = Preview::new(self);
    let ty = preview.expr(expr, Some(&Scope::new()))?;
    if preview.shared {
      preview.valid(ty)
    } else {
      None
    }
  }
}
