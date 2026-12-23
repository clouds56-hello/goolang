//! Expose built-in operations without materializing another container.
//! A dictionary keeps its exact key type. A sequence can additionally
//! take a wide position, checked at the read.

use super::*;

pub(super) fn signature(receiver: &Ty, role: Option<InterfaceRole>, requested: &Ty) -> Option<Ty> {
  let Ty::Function(params, _) = requested else {
    return None;
  };
  match role? {
    InterfaceRole::Len
      if matches!(receiver, Ty::Tuple(_) | Ty::Set(..) | Ty::Dict(..))
        || receiver.sequence_element().is_some() =>
    {
      Some(requested.clone())
    }
    InterfaceRole::Len => None,
    InterfaceRole::GetItem => {
      let (key, item) = match receiver {
        Ty::Dict(k, v) => ((**k).clone(), &**v),
        _ => {
          let index = if params[0] == Ty::Int {
            Ty::Int
          } else {
            Ty::I32
          };
          (index, receiver.sequence_element()?)
        }
      };
      Some(Ty::function(vec![key], item.clone()))
    }
  }
}

impl Builder<'_, '_> {
  // Only syntax that already creates a collection may take its key and
  // item context from a requirement. Existing values retain their types.
  pub(in crate::check) fn interface_literal(
    &mut self,
    expr: &Expr,
    hint: Hint<'_>,
    tail: bool,
  ) -> Result<Value> {
    use ExprKind as E;
    let Some((_, Ty::Function(mut params, item))) =
      self.required_index(hint.known().unwrap(), expr.span)?
    else {
      return self.collection_literal(expr, hint, tail);
    };
    let key = params.pop().unwrap();
    let position = matches!(key, Ty::I32 | Ty::Int);
    let shape = match &expr.value {
      E::List(_) if position => Ty::List(item),
      E::Comprehension(p, _) if position && matches!(**p, Projection::List(_)) => Ty::List(item),
      E::Tuple(_) if position => return self.tuple(expr, Hint::TupleItems(&item)),
      E::Dict(_) => Ty::dict(key, *item),
      E::Comprehension(p, _) if matches!(**p, Projection::Dict(..)) => Ty::dict(key, *item),
      E::Block(block) if block.stmts.is_empty() && block.tail.is_none() => Ty::dict(key, *item),
      _ => return self.collection_literal(expr, hint, tail),
    };
    self.collection_literal(expr, Hint::Value(Some(&shape)), tail)
  }

  pub(super) fn collection_operation(
    &mut self,
    receiver: &Ty,
    role: InterfaceRole,
    signature: &Ty,
    span: Span,
  ) -> Result<Reg> {
    let Ty::Function(params, result) = signature else {
      unreachable!()
    };
    let mut b = Builder::new(self.env, self.generated, &[], None);
    b.inherit_evidence(&self.vars);
    b.next = params.len() as Reg + 2;
    let source = Value {
      reg: 1,
      ty: receiver.clone(),
    };
    let output = match role {
      InterfaceRole::Len => {
        let length = b.value(Ty::I32, source.sequence_length());
        if **result == Ty::Int {
          b.primitive(Operation::ToInt, length, None, span)?
        } else {
          length
        }
      }
      InterfaceRole::GetItem => {
        let key = Value {
          reg: 2,
          ty: params[0].clone(),
        };
        if matches!(receiver, Ty::Dict(..)) {
          b.lookup(source, key, ReadMode::Required, span)?
        } else {
          let index = if key.ty == Ty::Int {
            b.primitive(Operation::ToI32, key, None, span)?
          } else {
            key
          };
          b.element(&source, (**result).clone(), index.reg)
        }
      }
    };
    let name = format!("$collection_{}_", role.name());
    let names = b.finish_captures();
    let adapter = b.finish_requirement(receiver, signature, name, output, span);
    let ty = Ty::function(adapter.params.clone(), adapter.result.clone());
    let id = self.generated.prelude_adapter(ty, adapter);
    let captures = self.capture_values(names, span)?;
    Ok(self.op(Op::Closure(self.env.functions.len() + id, captures)))
  }
}
