//! Construct a dictionary with one initializer shared across the keys.
//! A direct traversal only needs storage for the new entries.
use super::*;
use crate::check::traversal::Input;
use crate::types::{infer, substitute};

impl Builder<'_, '_> {
  pub(in crate::check) fn dict_from_keys(
    &mut self,
    path: &TypePath,
    template: &Ty,
    args: &[Expr],
    expected: Hint<'_>,
    span: Span,
  ) -> Result<Value> {
    let ([keys] | [keys, _]) = args else {
      return Err(span.error("`dict::fromkeys` expects keys and an optional value"));
    };
    let (template, slots) = self.env.expression_template(path, template)?;
    let template = template.as_ref();
    let Ty::Dict(key, item) = template else {
      unreachable!("fromkeys requires a dictionary owner");
    };
    let mut bound = self.owner_bindings(path, template, slots, expected.known())?;
    if self.open_types(&path.args)
      && let Hint::Column(field, ty) = expected
    {
      let part = match field {
        Column::Key => key,
        Column::Value => item,
      };
      // A projection may fill a hole but cannot undo a written type.
      let mut candidate = bound.clone();
      if infer(part, ty, &mut candidate) {
        bound = candidate;
      }
    }
    let hint = substitute(key, &bound, keys.span)?;
    let input = self.key_input(keys, hint.as_ref())?;
    let rows = match input {
      Input::Value(value) if value.ty == Ty::Never => None,
      source => {
        let rows = self.prepare_rows(source, keys.span)?;
        rows.elem.collection_key(keys.span, self.generics)?;
        if !infer(key, &rows.elem, &mut bound) {
          let target = hint.as_ref().unwrap_or(key);
          return Err(keys.span.error(format!(
            "expected keys of type {target}, found {}",
            rows.elem
          )));
        }
        Some(rows)
      }
    };

    let omitted = span.at(ExprKind::Literal(Constant::None));
    let init = args.get(1).unwrap_or(&omitted);
    let selected = expected.selected(self, Selector::Index, init);
    let value = self
      .constructor_value(init, item, &mut bound, self.partial_types(&path.args), None, selected)
      .map_err(|error| {
        if args.len() == 1 {
          error.help("Omitting the value uses `None`. Supply a second argument of the dictionary’s value type.")
        } else {
          error
        }
      })?;
    let Some(rows) = rows.filter(|_| value.ty != Ty::Never) else {
      return Ok(Value::never());
    };
    let result = data::constructed(path, template, &bound, span)?;
    let entries = self.op(Op::ListWithCapacity(rows.length));
    self.for_rows(rows, |b, key| {
      let key = key.register(b);
      let pair = b.op(Op::Pack(vec![key, value.reg]));
      b.emit(Inst::Push(entries, pair));
      Ok(())
    })?;
    self.collect_table(result, entries, span)
  }
}
