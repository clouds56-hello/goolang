//! Search uses the traversal's existing loop. A projection returns an
//! Option, so a successful find_map can retain that value directly.

use super::*;
use crate::check::traversal::Rows;
use crate::types::Outcome;

impl Builder<'_, '_> {
  pub(super) fn search_rows(
    &mut self,
    name: &str,
    rows: Rows,
    callback: &Expr,
    expected: Option<&Ty>,
  ) -> Result<Value> {
    let collect = name == "filter_map";
    let project = matches!(name, "find_map" | "filter_map");
    let hint = if project {
      context::iterable_element(expected, !collect)
        .cloned()
        .map(Ty::option)
    } else {
      Some(Ty::Bool)
    };
    let (function, output) = self.callback(callback, std::slice::from_ref(&rows.elem), hint)?;
    let elem = if project {
      let Some(Outcome {
        success,
        error: None,
      }) = output.outcome()
      else {
        return Err(callback.span.error(format!(
          "`{name}` needs a callback returning Option<_>, found {output}"
        )));
      };
      success.clone()
    } else if name == "position" {
      Ty::I32
    } else {
      rows.elem.clone()
    };
    let result = if collect {
      let empty = self.op(Op::Int(0));
      self.value(Ty::list(elem), Op::ListWithCapacity(empty))
    } else {
      let missing = self.op(Op::Int(1));
      self.value(Ty::option(elem), Op::Pack(vec![missing]))
    };
    let end = rows.length;
    self.for_window(rows, None, end, |b, row, next| {
      let item = row.register(b);
      let output = b.op(Op::Invoke(function, vec![item]));
      let (matched, ()) = b.scoped(|b| {
        let op = match name {
          "find_map" => Op::Copy(output),
          "filter_map" => {
            let value = b.op(Op::Field(output, 1));
            Op::GrowList(result.reg, value)
          }
          _ => {
            let value = if name == "position" {
              let one = b.op(Op::Int(1));
              b.op(Op::Binary(Binary::Sub, next, one))
            } else {
              item
            };
            let tag = b.op(Op::Int(0));
            Op::Pack(vec![tag, value])
          }
        };
        b.emit(Inst::Set(result.reg, op));
        if !collect {
          b.emit(Inst::Break);
        }
      });
      if project {
        let missing = b.op(Op::Field(output, 0));
        b.emit(Inst::If(missing, vec![], matched));
      } else {
        b.emit(Inst::If(output, matched, vec![]));
      }
    });
    Ok(result)
  }
}
