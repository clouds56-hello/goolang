//! A direct traversal supplies a list's length and individual rows without
//! constructing the whole list. Only a binding can request a rest slice.

use super::*;
use crate::check::traversal::{Input, Row, Rows};

#[derive(Clone)]
pub(super) enum Subject {
  Value(Reg),
  Rows(Rc<Rows>),
}

type Fields = BTreeMap<(Reg, Step), Reg>;

#[derive(Default)]
pub(super) struct Projections {
  fields: Fields,
  rows: BTreeMap<Step, Row>,
}

impl Builder<'_, '_> {
  pub(super) fn pattern_subject(&mut self, expr: &Expr) -> Result<(Ty, Subject)> {
    // A tuple pattern consumes individual fields, each with its own type.
    if self.tuple_literal_width(expr).is_some() {
      let value = self.expr(expr, None)?;
      return Ok((value.ty, Subject::Value(value.reg)));
    }
    Ok(match self.input(expr, None)? {
      Input::Value(value) => (value.ty, Subject::Value(value.reg)),
      Input::Rows(rows) => (Ty::list(rows.elem.clone()), Subject::Rows(Rc::new(rows))),
    })
  }

  pub(super) fn project_subject(
    &mut self,
    subject: &Subject,
    path: &[Step],
    cache: &mut Projections,
  ) -> Reg {
    let rows = match subject {
      Subject::Value(reg) => return self.project_path(*reg, path, &mut cache.fields),
      Subject::Rows(rows) => rows.as_ref(),
    };
    // An empty path binds the entire subject by name. Defer this work
    // until the enclosing arm succeeds, just as for a named rest.
    let (&step, path) = path.split_first().unwrap_or((&Step::Rest(0, 0), &[]));
    let row = cache.rows.entry(step).or_insert_with(|| {
      let index = match step {
        Step::Item(index) => self.op(Op::Int(index as i32)),
        Step::FromEnd(offset) => self.position_from_end(rows.length, offset),
        Step::Rest(before, after) => {
          let start = (before > 0).then(|| self.op(Op::Int(before as i32)));
          let end = self.position_from_end(rows.length, after);
          return Row::Item(self.collect_window(rows.clone(), start, end));
        }
        Step::Field(_)
        | Step::Transparent(_)
        | Step::Absent
        | Step::Present(_)
        | Step::Unpack(..)
        | Step::UnpackRest(..)
        | Step::TupleRest(..) => {
          unreachable!("a traversal produces a list")
        }
      };
      self.read_row(rows.clone(), index)
    });
    self.project_row(row, path, &mut cache.fields)
  }

  // Follow synthetic zip/enumerate fields before packing any tuples.
  // A name for a whole row or subtuple still receives a normal value.
  pub(super) fn project_row(
    &mut self,
    mut row: &Row,
    mut path: &[Step],
    fields: &mut Fields,
  ) -> Reg {
    while let (Row::Tuple(_, parts, _), [Step::Field(index), tail @ ..]) = (row, path) {
      row = &parts[*index as usize];
      path = tail;
    }
    // Select the middle columns of a direct zip or enumerate row
    // before packing. The discarded columns need no tuple allocation.
    if let (Row::Tuple(_, parts, _), [Step::TupleRest(start, width)]) = (row, path) {
      if *width == 0 {
        return self.op(Op::Unit);
      }
      let regs = parts[*start as usize..(*start + *width) as usize]
        .iter()
        .map(|part| part.register(self))
        .collect();
      return self.op(Op::Pack(regs));
    }
    let base = row.register(self);
    self.project_path(base, path, fields)
  }

  fn project_path(&mut self, root: Reg, path: &[Step], fields: &mut Fields) -> Reg {
    path.iter().fold(root, |base, &i| {
      *fields.entry((base, i)).or_insert_with(|| match i {
        Step::Field(index) => self.op(Op::Field(base, index)),
        Step::Transparent(index) => self.transparent_payload(base, index),
        Step::Absent => self.op(Op::Unit),
        Step::Present(slot) => self.option_payload(base, &Ty::Param(slot)),
        Step::Unpack(width, _) => self.op(Op::Python(Box::new(PythonOp::Unpack(base, width)))),
        Step::UnpackRest(before, after, _) => self.op(Op::Python(Box::new(PythonOp::UnpackRest(
          base, before, after,
        )))),
        Step::TupleRest(_, 0) => self.op(Op::Unit),
        Step::TupleRest(start, width) => self.op(Op::TupleFields {
          source: base,
          start,
          width,
        }),
        Step::Item(index) => {
          let position = self.op(Op::Int(index as i32));
          self.op(Op::Index(base, position))
        }
        Step::FromEnd(offset) => {
          let position = self.list_position_from_end(base, offset);
          self.op(Op::Index(base, position))
        }
        Step::Rest(0, 0) => base,
        Step::Rest(before, after) => {
          let start = self.op(Op::Int(before as i32));
          let end = self.list_position_from_end(base, after);
          self.op(Op::Sequence(Sequence::SliceList, vec![base, start, end]))
        }
      })
    })
  }

  fn list_position_from_end(&mut self, base: Reg, offset: u32) -> Reg {
    let len = self.op(Op::Length(base));
    self.position_from_end(len, offset)
  }

  fn position_from_end(&mut self, len: Reg, offset: u32) -> Reg {
    if offset == 0 {
      return len;
    }
    let offset = self.op(Op::Int(offset as i32));
    self.op(Op::Binary(Binary::Sub, len, offset))
  }
}
