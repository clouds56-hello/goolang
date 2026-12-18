//! A tuple supplies a known number of fields to the output. For a
//! variable-length inner sequence, check the remaining space per row.

use super::*;
use traversal::{Row, Rows};

impl Builder<'_, '_> {
  fn check_row_count(&mut self, len: Reg, width: usize, message: &'static str) {
    // Divide the budget first so even a full i32 range cannot overflow.
    let limit = self.op(Op::Int(list_ops::MAX_LIST_EXPANSION / width as i32));
    let too_long = self.op(Op::Binary(Binary::Gt, len, limit));
    self.emit(Inst::If(too_long, vec![Inst::Trap(message)], vec![]));
  }

  pub(super) fn unzip_rows(&mut self, rows: Rows, span: Span) -> Result<Value> {
    let columns = rows.elem.column_lists().ok_or_else(|| {
      span
        .error(format!(
          "unzip requires tuple elements, found {}",
          rows.elem
        ))
        .help("Pass a sequence of tuples, such as `pairs` or `d.items()`.")
    })?;
    let width = columns.len();
    let ty = Ty::Tuple(columns);
    TypeSize::default().include(&ty, span)?;

    self.check_row_count(
      rows.length,
      width,
      "unzipped columns exceed the list element limit",
    );
    let lists: Vec<_> = (0..width)
      .map(|_| self.op(Op::ListWithCapacity(rows.length)))
      .collect();
    self.for_rows(rows, |b, row| {
      // A direct zip or enumerate already exposes each column.
      // A stored tuple needs one read per field.
      for (index, &list) in lists.iter().enumerate() {
        let item = match &row {
          Row::Tuple(_, parts, _) => parts[index].register(b),
          Row::Item(value) => b.op(Op::Field(value.reg, index as u32)),
        };
        b.emit(Inst::Push(list, item));
      }
      Ok(())
    })?;
    Ok(self.value(ty, Op::Pack(lists)))
  }

  pub(super) fn flatten_rows(&mut self, rows: Rows, span: Span) -> Result<Value> {
    const LIMIT: &str = "flattened list exceeds the element limit";
    let item = rows
      .elem
      .key_hint()
      .or(rows.elem.checked_element(span)?)
      .ok_or_else(|| {
        span
          .error(format!(
            "flatten requires iterable elements, found {}",
            rows.elem
          ))
          .help("Pass a sequence of collections, such as `[[1, 2], [3]]`.")
      })?;
    let ty = Ty::list(item.clone());
    let fixed = matches!(&rows.elem, Ty::Tuple(_));
    let capacity = if let Ty::Tuple(fields) = &rows.elem {
      self.check_row_count(rows.length, fields.len(), LIMIT);
      let width = self.op(Op::Int(fields.len() as i32));
      self.op(Op::Binary(Binary::Mul, rows.length, width))
    } else {
      self.op(Op::Int(0))
    };
    let list = self.op(Op::ListWithCapacity(capacity));
    self.for_rows(rows, |b, row| {
      let value = match row {
        Row::Tuple(_, fields, _) => {
          // Zip and pairwise already have the fields in registers.
          for field in fields {
            let reg = field.register(b);
            b.emit(Inst::Push(list, reg));
          }
          return Ok(());
        }
        Row::Item(value) => value,
      };
      let inner = b.prepare_rows(Input::Value(value), span)?;
      if !fixed {
        let used = b.op(Op::Length(list));
        b.check_growth(used, inner.length, list_ops::MAX_LIST_EXPANSION, LIMIT);
      }
      b.for_rows(inner, |b, row| {
        let reg = row.register(b);
        b.emit(if fixed {
          Inst::Push(list, reg)
        } else {
          Inst::Set(list, Op::GrowList(list, reg))
        });
        Ok(())
      })
    })?;
    Ok(Value { ty, reg: list })
  }
}
