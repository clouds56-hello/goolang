//! Refinements guaranteed by the outcome of a Boolean expression.
//! Only direct type tests and the logical operators carry facts.

use super::*;
use std::rc::Rc;

#[derive(Default)]
pub(super) struct Facts<'a> {
  pub(super) yes: Vec<Projection<'a>>,
  pub(super) no: Vec<Projection<'a>>,
}

pub(super) struct Projection<'a> {
  pub(super) name: &'a Ident,
  pub(super) ty: Ty,
  source: Rc<Value>,
  projected: Option<Reg>,
}

// The right operand, successful body and surviving continuation
// can share a projection. Every later use is dominated by the
// first one on this path, even when the other path exits early.
pub(super) fn bind(b: &mut Builder<'_, '_>, projections: &mut [Projection<'_>]) {
  for p in projections {
    let value = &p.source;
    let reg = *p.projected.get_or_insert_with(|| match (&value.ty, &p.ty) {
      (_, Ty::NoneType) => b.op(Op::Unit),
      (_, ty) if matches!(value.ty.present_members(), Some([Ty::Param(_)])) => {
        b.option_payload(value.reg, ty)
      }
      (Ty::Union(from), Ty::Union(to)) => b.retag(value.reg, from, to).reg,
      _ => b.op(Op::Field(value.reg, 1)),
    });
    b.bind(
      p.name,
      Value {
        reg,
        ty: p.ty.clone(),
      },
      false,
    );
  }
}

impl Builder<'_, '_> {
  pub(super) fn boolean<'a>(&mut self, expr: &'a Expr) -> Result<(Reg, Facts<'a>)> {
    self.boolean_in(expr, &mut vec![])
  }

  fn boolean_in<'a>(
    &mut self,
    expr: &'a Expr,
    path: &mut Vec<Projection<'a>>,
  ) -> Result<(Reg, Facts<'a>)> {
    use ExprKind as E;
    if let Some(facts) = &mut self.generated.inspection {
      facts.typed(expr, &Ty::Bool, self.generics);
    }
    match &expr.value {
      E::Is(input, target, negated) => self.is_test(input, target, *negated, path),
      E::Unary(Unary::Not, inner) => {
        let (test, Facts { yes, no }) = self.boolean_in(inner, path)?;
        Ok((
          self.op(Op::Unary(Unary::Not, test)),
          Facts { yes: no, no: yes },
        ))
      }
      E::Binary(op @ (Binary::And | Binary::Or), lhs, rhs) => {
        let and = *op == Binary::And;
        let (first, left) = self.boolean_in(lhs, path)?;
        let result = self.op(Op::Copy(first));
        let start = path.len();
        path.extend(if and { left.yes } else { left.no });
        let (body, right) = self.region(|b| {
          bind(b, &mut path[start..]);
          let (second, facts) = b.boolean_in(rhs, path)?;
          b.emit(Inst::Set(result, Op::Copy(second)));
          Ok(facts)
        })?;
        // Only one outcome guarantees both operands ran. Keep its
        // projections in evaluation order, so a later test can refine
        // an already smaller union and all its source registers exist.
        let mut known = path.split_off(start);
        let mut facts = Facts::default();
        if and {
          self.emit(Inst::If(first, body, vec![]));
          known.extend(right.yes);
          facts.yes = known;
        } else {
          self.emit(Inst::If(first, vec![], body));
          known.extend(right.no);
          facts.no = known;
        }
        Ok((result, facts))
      }
      _ => Ok((self.expr(expr, Some(&Ty::Bool))?.reg, Facts::default())),
    }
  }

  fn is_test<'a>(
    &mut self,
    expr: &'a Expr,
    target: &IsTarget,
    negated: bool,
    path: &[Projection<'a>],
  ) -> Result<(Reg, Facts<'a>)> {
    let value = self.expr(expr, None)?;
    let local = match &expr.value {
      ExprKind::Var(name)
        if self
          .vars
          .get(name.local_key().as_ref())
          .is_some_and(|v| !v.mutable) =>
      {
        Some(name)
      }
      _ => None,
    };
    // A direct test that was valid on entry remains a tag test.
    // For example, in `x is A || x is B` the second test of an
    // A | B is already decided. Do not reinterpret a known union
    // member as a Python object reference after projection.
    if let (Some(name), IsTarget::TypeOrName(ty)) = (local, target)
      && let Some(previous) = path.iter().find(|p| p.name.local_key() == name.local_key())
      && let Ty::Union(original) = &previous.source.ty
      && let Ok(member) = self.ty(ty)
      && original.contains(&member)
      && !matches!((&value.ty, &member), (Ty::Exception(_), Ty::Exception(_)))
      && !matches!(&value.ty, Ty::Union(types) if types.contains(&member))
    {
      return Ok((
        self.op(Op::Bool((value.ty == member) != negated)),
        Facts::default(),
      ));
    }
    if matches!(&value.ty, Ty::Struct(name, _) if self.env.resources.contains_key(name.as_str())) {
      let right = match target {
        IsTarget::Computed(expr) => self.expr(expr, Some(&value.ty))?,
        IsTarget::TypeOrName(ty)
          if let TypeKind::Named(name, args) = &ty.value
            && args.is_empty() =>
        {
          let rhs = self.read(&ty.span.at(name.clone()))?;
          self.coerce(rhs, Some(&value.ty), ty.span)?
        }
        _ => {
          return Err(
            expr
              .span
              .error("native identity requires a value of the same type"),
          );
        }
      };
      let op = if negated { Binary::Ne } else { Binary::Eq };
      return Ok((
        self.op(Op::Binary(op, value.reg, right.reg)),
        Facts::default(),
      ));
    }
    if value.ty.is_python() {
      let same = self.python_identity(value.reg, target)?;
      let reg = if negated {
        self.op(Op::Unary(Unary::Not, same))
      } else {
        same
      };
      return Ok((reg, Facts::default()));
    }

    let IsTarget::TypeOrName(ty) = target else {
      let message = if matches!(target, IsTarget::Computed(_)) {
        "a computed identity reference requires a PyObject on the left"
      } else {
        "a Boolean singleton test requires a PyObject"
      };
      return Err(expr.span.error(message));
    };
    if value.ty == Ty::NoneType && self.ty(ty).is_ok_and(|t| t == Ty::NoneType) {
      return Ok((self.op(Op::Bool(!negated)), Facts::default()));
    }
    let types = match &value.ty {
      Ty::Union(items) => items.as_slice(),
      Ty::Exception(_) => &[],
      _ => {
        return Err(
          expr
            .span
            .error("the left operand of `is` must be a union, an exception or a PyObject"),
        );
      }
    };
    let member = self.ty(ty)?;
    let index = types.iter().position(|t| t == &member);
    // A listed member still uses the union tag and narrows both branches.
    // For a parent or subclass, test the exception object itself.
    if index.is_none() && value.ty.widens_exception_to(&Ty::EXCEPTION) {
      let Ty::Exception(kind) = member else {
        return Err(ty.span.error("expected an exception type"));
      };
      let error = self.widen_exception(&value, &Ty::EXCEPTION);
      let test = self.op(Op::ExceptionIs(error.reg, kind));
      let mut facts = Facts::default();
      if let Some(name) = local {
        let arm = if negated {
          &mut facts.no
        } else {
          &mut facts.yes
        };
        arm.push(Projection {
          name,
          projected: Some(error.reg),
          ty: Ty::Exception(kind),
          source: Rc::new(value),
        });
      }
      return Ok((
        if negated {
          self.op(Op::Unary(Unary::Not, test))
        } else {
          test
        },
        facts,
      ));
    }
    let index = index.ok_or_else(|| {
      ty.span
        .error(format!("{member} is not a member of {}", value.ty))
    })?;
    let tag = if let Some([payload @ Ty::Param(_)]) = value.ty.present_members() {
      self.option_missing(value.reg, payload)
    } else {
      self.op(Op::Field(value.reg, 0))
    };
    let expected = self.op(Op::Int(index as i32));
    let op = if negated { Binary::Ne } else { Binary::Eq };
    let test = self.op(Op::Binary(op, tag, expected));
    let mut facts = Facts::default();
    if let Some(name) = local {
      let mut others = types.to_vec();
      others.remove(index);
      let source = Rc::new(value);
      facts.yes.push(Projection {
        name,
        projected: None,
        ty: member,
        source: Rc::clone(&source),
      });
      facts.no.push(Projection {
        name,
        projected: None,
        ty: Ty::union(others),
        source,
      });
      if negated {
        std::mem::swap(&mut facts.yes, &mut facts.no);
      }
    }
    Ok((test, facts))
  }
}
