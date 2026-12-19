//! A computed spread is a tuple value with independent field types. Find
//! its width before call resolution. Emit its code at the first projection,
//! after the callee and any ordinary arguments that precede the tuple.

use super::*;

// The names are private to this call. Keep them out of lexical scopes
// so a block or closure never copies a whole expanded argument list.
pub(in crate::check) struct SpreadField {
  pub value: Value,
  pub pending: Option<Box<Pending>>,
}

#[derive(Default)]
pub(in crate::check) struct Pending {
  code: Code,
  deferred: Option<(Box<Expr>, Value)>,
  // A guard before the tuple may project a union to a narrower type.
  // Conversely a guard in the tuple may narrow a later argument.
  inputs: Vec<(String, Value)>,
  outputs: Vec<(String, Binding)>,
}

pub(in crate::check) fn field_name(span: Span, index: usize) -> Ident {
  span.at(format!("$spread{}_{index}", span.start))
}

impl Builder<'_, '_> {
  pub(super) fn spread_call(
    &mut self,
    site: CallSite<'_>,
    hint: Hint<'_>,
    span: Span,
  ) -> Result<Input> {
    let mut args = Vec::new();
    let mut fields = Vec::new();
    let mut size = TypeSize::default();
    let mut guards = related::Scope::new();
    let watch_guards = self
      .vars
      .values()
      .any(|b| !b.mutable && matches!(b.value.ty, Ty::Union(_)));
    let outer = watch_guards.then(|| self.vars.clone());
    if watch_guards {
      related::Preview::new(self).after_argument(site.callee, &mut guards);
    }
    for arg in site.positional {
      let ExprKind::Spread(source) = &arg.value else {
        if watch_guards {
          related::Preview::new(self).after_argument(arg, &mut guards);
        }
        args.push(arg.clone());
        continue;
      };
      let mut pending = Pending::default();
      for (name, ty) in std::mem::take(&mut guards) {
        let input = Value {
          reg: self.new_reg(),
          ty: ty.into_type(),
        };
        let name = name.into_owned();
        self.bind(
          &Ident::from_local_key(name.clone(), arg.span),
          input.clone(),
          false,
        );
        pending.inputs.push((name, input));
      }
      let (reg, types) = self.spread_source(source, arg.span, &mut pending)?;
      let first = fields.len();
      for (index, ty) in types.into_iter().enumerate() {
        size.include(&ty, arg.span)?;
        let name = field_name(arg.span, index);
        let field = self.new_reg();
        pending
          .code
          .push(Inst::Set(field, Op::Field(reg, index as u32)));
        args.push(arg.span.at(ExprKind::Var(name.clone())));
        self.spreads.insert(
          name.value.clone(),
          SpreadField {
            value: Value { reg: field, ty },
            pending: None,
          },
        );
        fields.push(name.value);
      }
      self.spreads.get_mut(&fields[first]).unwrap().pending = Some(Box::new(pending));
    }
    if let Some(outer) = outer {
      self.vars = outer;
    }
    let result = self.call_site(
      CallSite {
        positional: &args,
        ..site
      },
      hint,
      span,
    );
    for name in fields {
      let field = self.spreads.remove(&name).unwrap();
      debug_assert!(result.is_err() || field.pending.is_none());
    }
    result
  }

  fn spread_source(
    &mut self,
    source: &Expr,
    span: Span,
    pending: &mut Pending,
  ) -> Result<(Reg, Vec<Ty>)> {
    let previous: Vec<_> = self
      .vars
      .iter()
      .filter(|(_, b)| !b.mutable && matches!(b.value.ty, Ty::Union(_)))
      .map(|(name, b)| (name.clone(), b.value.reg))
      .collect();
    std::mem::swap(&mut self.code, &mut pending.code);
    let (result, deferred) = self.probe_exits(|b| b.expr(source, None));
    std::mem::swap(&mut self.code, &mut pending.code);
    let value = result?;
    if deferred {
      pending.code.clear();
      pending.deferred = Some((Box::new(source.clone()), value.clone()));
    }
    let Ty::Tuple(types) = value.ty else {
      return Err(
        span
          .error(format!("expected a tuple after `...`, found {}", value.ty))
          .help("Use `(value,)` for one field. A list has no fixed argument count."),
      );
    };
    for (name, old) in previous {
      let current = &self.vars[&name];
      if old != current.value.reg {
        pending.outputs.push((name, current.clone()));
      }
    }
    Ok((value.reg, types))
  }

  pub(in crate::check) fn emit_spread(&mut self, pending: Pending, span: Span) -> Result<()> {
    for (name, input) in pending.inputs {
      // A preview can never authorize a narrowing. Only the ordinary
      // checker can supply a projected register for the same binding.
      let Some(actual) = self
        .vars
        .get(&name)
        .filter(|b| !b.outer && b.value.ty == input.ty)
      else {
        return Err(span.error(format!(
          "`{name}` must be narrowed before the tuple argument"
        )));
      };
      self.emit(Inst::Set(input.reg, Op::Copy(actual.value.reg)));
    }
    if let Some((source, promised)) = pending.deferred {
      let tuple = self.expr(&source, None)?;
      if tuple.ty != promised.ty {
        return Err(
          span
            .error("cannot determine the tuple type before checking loop exits")
            .help("Annotate the loop result before spreading this tuple."),
        );
      }
      self.emit(Inst::Set(promised.reg, Op::Copy(tuple.reg)));
      for (name, projected) in &pending.outputs {
        let actual = &self.vars[name].value;
        self.emit(Inst::Set(projected.value.reg, Op::Copy(actual.reg)));
      }
    }
    self.code.extend(pending.code);
    self.vars.extend(pending.outputs);
    Ok(())
  }
}
