//! Method lookup can sometimes exclude a name even when several
//! overloads remain. Keep their possible owners inside this preview.
//! They provide no evidence about an argument's concrete type.

use super::*;
use crate::resolve::MemberAccess;
use crate::types::TypeName;

// Private parameter indices stand for unresolved results, values with
// no owner, overloads checked without a result hint and sets of possible
// owners. Each set costs a step of the preview budget. No declaration
// can have this many generic parameters.
pub(super) const UNRESOLVED: Ty = Ty::Param(usize::MAX);
pub(super) const NO_OWNER: Ty = Ty::Param(usize::MAX - 1);
pub(super) const OVERLOADED: Ty = Ty::Param(usize::MAX - 2);
const FIRST_ALTERNATIVE: usize = usize::MAX - EVIDENCE_LIMIT - 2;

pub(super) fn opaque(ty: &Ty) -> bool {
  matches!(ty, Ty::Param(i) if *i >= FIRST_ALTERNATIVE)
}

#[derive(Default)]
pub(super) struct Alternatives {
  active: bool,
  owners: Vec<Vec<TypeName>>,
}

impl Alternatives {
  fn names<'t>(&'t self, ty: &'t Ty) -> Option<&'t [TypeName]> {
    match ty {
      &UNRESOLVED | &OVERLOADED => None,
      &NO_OWNER => Some(&[]),
      Ty::Param(i) => self
        .owners
        .get(i.checked_sub(FIRST_ALTERNATIVE)?)
        .map(Vec::as_slice),
      Ty::Struct(name, _) | Ty::Enum(name, _) => Some(std::slice::from_ref(name)),
      _ => Some(&[]),
    }
  }
}

impl Preview<'_, '_, '_> {
  pub(super) fn tracking_owners(&self) -> bool {
    self.checking_receiver && self.alternatives.active
  }

  pub(super) fn overloaded(&mut self, mut names: Vec<TypeName>) -> Option<Ty> {
    if names.is_empty() {
      return Some(NO_OWNER);
    }
    self.remaining = self.remaining.checked_sub(1)?;
    names.sort_unstable();
    names.dedup();
    let slot = FIRST_ALTERNATIVE + self.alternatives.owners.len();
    self.alternatives.owners.push(names);
    Some(Ty::Param(slot))
  }

  pub(super) fn merge_result(&mut self, left: &mut Ty, right: Ty, rule: Evidence) -> Option<()> {
    let receiver = self.tracking_owners().then_some(self);
    fill_with(left, right, rule, receiver)
  }

  // Keep every possible owner across a branch or a fallback. A single
  // unbounded input leaves the decision to ordinary checking.
  pub(super) fn merge_owners(&mut self, left: &mut Ty, right: &Ty) -> Option<()> {
    let (Some(a), Some(b)) = (
      self.alternatives.names(left),
      self.alternatives.names(right),
    ) else {
      *left = UNRESOLVED;
      return Some(());
    };
    self.remaining = self.remaining.checked_sub(a.len() + b.len())?;
    let mut names = Vec::with_capacity(a.len() + b.len());
    names.extend_from_slice(a);
    names.extend_from_slice(b);
    *left = self.overloaded(names)?;
    Some(())
  }

  // The receiver query shares the same work limit as ordinary evidence.
  // Only member_input can use a bounded set to rule out a particular name.
  pub(super) fn receiver_in(&mut self, expr: &Expr, locals: Option<&Scope<'_>>) -> Option<Ty> {
    self.receiver_type(expr, locals).filter(|t| !opaque(t))
  }

  // Count literal fields without requiring their types. Each operand of
  // a chain shares the preview's budget. An unresolved overload can use
  // the remaining fields only if the opposite width is fixed.
  pub(in crate::check) fn tuple_width(&mut self, expr: &Expr) -> Option<tuple_ops::Width> {
    use tuple_ops::Width::*;
    self.remaining = self.remaining.checked_sub(1)?;
    match &expr.value {
      ExprKind::Tuple(fields) => (!fields.is_empty()).then_some(Exact(fields.len())),
      ExprKind::Binary(Binary::Add, a, b) => self.tuple_width(a)?.plus(self.tuple_width(b)?),
      ExprKind::Binary(Binary::Mul, a, b) => {
        let (source, _, n) = self.builder.static_product(a, b)?;
        if n == 0 {
          return None;
        }
        match self.tuple_width(source)? {
          Exact(k) => Some(Exact(k.checked_mul(n)?)),
          AtLeast(k) => Some(AtLeast(k.checked_mul(n)?)),
        }
      }
      _ => {
        self.mark_overloads = true;
        match self.receiver_type(expr, Some(&Scope::new()))? {
          Ty::Tuple(fields) => Some(Exact(fields.len())),
          OVERLOADED => Some(AtLeast(1)),
          _ => None,
        }
      }
    }
  }

  // A tuple, set or other known iterable has its own representation.
  // For id(overload(x)), a direct call can also supply a concrete value
  // independently. Leave ambiguous branches to the list context.
  pub(in crate::check) fn independent_iterable(mut self, expr: &Expr) -> bool {
    self.mark_overloads = true;
    match self.receiver_type(expr, Some(&Scope::new())) {
      Some(OVERLOADED | Ty::Tuple(_) | Ty::Set(..) | Ty::Dict(..)) => true,
      Some(Ty::List(_)) | None => false,
      Some(other) => other.sequence_element().is_some(),
    }
  }

  fn receiver_type(&mut self, expr: &Expr, locals: Option<&Scope<'_>>) -> Option<Ty> {
    let nested = std::mem::replace(&mut self.checking_receiver, true);
    let ty = self.expr(expr, locals);
    self.checking_receiver = nested;
    ty
  }

  // A private method still needs its visibility diagnostic. A generic
  // field may become callable after specialization.
  fn exclude_member(&mut self, ty: &Ty, name: &Ident, field: bool) -> Option<()> {
    if field && name.value.parse::<usize>().is_ok() {
      return None;
    }
    let env = self.builder.env;
    let owners = self.alternatives.names(ty)?;
    self.remaining = self.remaining.checked_sub(owners.len())?;
    for key in owners {
      if !matches!(env.associated(key, name, MemberAccess::Method), Ok(None)) {
        return None;
      }
      if field && let Some(fields) = env.structs.get(key.as_str()) {
        self.remaining = self.remaining.checked_sub(fields.len())?;
        if fields
          .iter()
          .any(|(n, t)| n == &name.value && matches!(t, Ty::Function(..) | Ty::Param(_)))
        {
          return None;
        }
      }
    }
    Some(())
  }

  // Reuse ordinary evidence if available. A more detailed receiver read
  // can rule out a member but cannot supply a generic argument or change
  // the default width of an expression in a callback.
  pub(super) fn member_input(
    &mut self,
    expr: &Expr,
    locals: Option<&Scope<'_>>,
    name: &Ident,
    field: bool,
  ) -> Option<(Ty, bool)> {
    let nested = std::mem::replace(&mut self.alternatives.active, true);
    let ordinary = self.expr(expr, locals);
    let dispatch_only = ordinary.is_none();
    let ty = if dispatch_only && !self.checking_receiver {
      self.receiver_type(expr, locals)
    } else {
      ordinary
    };
    self.alternatives.active = nested;
    let ty = ty?;
    if opaque(&ty) {
      self.exclude_member(&ty, name, field)?;
    }
    Some((ty, dispatch_only))
  }
}
