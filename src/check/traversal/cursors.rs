//! Consecutive scans start at a known boundary. A sampled row instead
//! knows its exact scalar index after all the enclosing projections.

use super::*;

#[derive(Clone)]
pub(super) enum Cursor {
  Consecutive { offset: Reg, backwards: bool },
  Sampled { offset: Reg, previous: Reg },
}

impl Builder<'_, '_> {
  // A zip can truncate a longer input. Reflect each boundary in its
  // own length until a stride requires following the actual row indexes.
  pub(super) fn start_cursors(
    &mut self,
    rows: &mut Rows,
    mut boundary: Option<Reg>,
    mut backwards: bool,
    sampled: bool,
  ) {
    let sampled = sampled || rows.stride.is_some();
    if rows.reversed() {
      if !sampled {
        boundary = Some(match boundary {
          None => rows.length,
          Some(end) => self.op(Op::Binary(Binary::Sub, rows.length, end)),
        });
      }
      backwards = !backwards;
    }
    if !sampled {
      boundary = self.add_offsets(rows.offset, boundary);
    }
    match &mut rows.source {
      RowSource::Sequence {
        seq,
        full_length,
        cursor,
      } if seq.ty == Ty::Str => {
        *cursor = Some(if sampled {
          // Start at the leading boundary in traversal order. Deltas between
          // requested rows then have a fixed sign. No scan is performed
          // for an empty traversal or after the last requested row.
          let (offset, previous) = if backwards {
            (
              self.op(Op::Length(seq.reg)),
              self.op(Op::Copy(*full_length)),
            )
          } else {
            (self.op(Op::Int(0)), self.op(Op::Int(0)))
          };
          Cursor::Sampled { offset, previous }
        } else {
          let offset = match boundary {
            None => self.op(Op::Int(0)),
            Some(end) if end == *full_length => self.op(Op::Length(seq.reg)),
            Some(end) => self.op(Op::StrOffset(seq.reg, end)),
          };
          Cursor::Consecutive { offset, backwards }
        });
      }
      RowSource::Sequence { .. } | RowSource::Column { .. } => {}
      RowSource::Enumerate(child, _) => self.start_cursors(child, boundary, backwards, sampled),
      RowSource::Zip(children) => {
        for child in children {
          self.start_cursors(child, boundary, backwards, sampled);
        }
      }
    }
  }

  pub(super) fn read_cursor(&mut self, cursor: Cursor, source: Reg, index: Reg) -> Value {
    match cursor {
      Cursor::Sampled { offset, previous } => {
        let seek = Op::SeekCursor {
          source,
          offset,
          from: previous,
          to: index,
        };
        self.emit(Inst::Set(offset, seek));
        self.emit(Inst::Set(previous, Op::Copy(index)));
        self.value(Ty::Str, Op::ReadScalar(source, offset))
      }
      Cursor::Consecutive { offset, backwards } => {
        if backwards {
          self.emit(Inst::Set(offset, Op::PrevCursor(source, offset)));
        }
        let ch = self.value(Ty::Str, Op::ReadScalar(source, offset));
        if !backwards {
          let size = self.op(Op::Length(ch.reg));
          self.emit(Inst::Set(offset, Op::Binary(Binary::Add, offset, size)));
        }
        ch
      }
    }
  }
}
