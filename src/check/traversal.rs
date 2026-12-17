//! Sequence cursors are compiler state. A saved traversal produces
//! an ordinary list, while a direct loop consumes the same rows in place.

use super::*;
use std::cell::OnceCell;

mod windows;

pub(super) enum Input {
  Value(Value),
  Rows(Rows),
}

#[derive(Clone)]
pub(super) struct Rows {
  pub(super) elem: Ty,
  pub(super) length: Reg,
  // In source order the selected interval starts at this index. Apply
  // the offset after translating any reversal within the interval.
  offset: Option<Reg>,
  // Reversal maps a consumer's index i to last - i for this row.
  last: Option<Reg>,
  source: RowSource,
}

impl Rows {
  pub(super) fn reversed(&self) -> bool {
    self.last.is_some()
  }

  // Reversal preserves the elements of a bare range and their extrema.
  pub(super) fn range(&self) -> Option<&Value> {
    match &self.source {
      RowSource::Sequence { seq, .. } if seq.ty == Ty::Range => Some(seq),
      _ => None,
    }
  }
}

// Keep a newly generated tuple as its component registers until a use
// actually needs the tuple value. A user-provided element stays intact.
pub(super) enum Row {
  Item(Value),
  // A row belongs to one projection path. A whole binding and names
  // for its parts may request the same synthetic tuple more than once.
  Tuple(Ty, Vec<Row>, OnceCell<Reg>),
}

impl Row {
  pub(super) fn ty(&self) -> &Ty {
    match self {
      Row::Item(item) => &item.ty,
      Row::Tuple(ty, ..) => ty,
    }
  }

  pub(super) fn into_value(self, builder: &mut Builder<'_, '_>) -> Value {
    let reg = self.register(builder);
    match self {
      Row::Item(item) => item,
      Row::Tuple(ty, ..) => Value { ty, reg },
    }
  }

  pub(super) fn register(&self, builder: &mut Builder<'_, '_>) -> Reg {
    match self {
      Row::Item(item) => item.reg,
      Row::Tuple(_, fields, packed) => *packed.get_or_init(|| {
        let regs = fields.iter().map(|field| field.register(builder)).collect();
        builder.op(Op::Pack(regs))
      }),
    }
  }
}

#[derive(Clone)]
struct Cursor {
  offset: Reg,
  backwards: bool,
}

#[derive(Clone)]
enum RowSource {
  Sequence {
    seq: Value,
    // Only this original scalar count denotes the end of the backing
    // string. A shorter window can have its own, earlier boundary.
    full_length: Reg,
    cursor: Option<Cursor>,
  },
  Enumerate(Box<Rows>, Reg),
  Zip(Vec<Rows>),
}

impl Builder<'_, '_> {
  fn sequence_rows(seq: Value, elem: Ty, length: Reg) -> Rows {
    Rows {
      elem,
      length,
      offset: None,
      last: None,
      source: RowSource::Sequence {
        seq,
        full_length: length,
        cursor: None,
      },
    }
  }

  // A boundary lies between two scalars. None denotes the leading boundary.
  // A zip can truncate a longer input, so every reversal reflects the
  // boundary in its own length before the child picks its native offset.
  fn start_cursors(&mut self, rows: &mut Rows, mut boundary: Option<Reg>, mut backwards: bool) {
    if rows.last.is_some() {
      boundary = Some(match boundary {
        None => rows.length,
        Some(end) => self.op(Op::Binary(Binary::Sub, rows.length, end)),
      });
      backwards = !backwards;
    }
    boundary = self.add_offsets(rows.offset, boundary);
    match &mut rows.source {
      RowSource::Sequence {
        seq,
        full_length,
        cursor,
      } if seq.ty == Ty::Str => {
        let offset = match boundary {
          None => self.op(Op::Int(0)),
          Some(end) if end == *full_length => self.op(Op::Length(seq.reg)),
          Some(end) => self.op(Op::StrOffset(seq.reg, end)),
        };
        *cursor = Some(Cursor { offset, backwards });
      }
      RowSource::Sequence { .. } => {}
      RowSource::Enumerate(child, _) => self.start_cursors(child, boundary, backwards),
      RowSource::Zip(children) => {
        for child in children {
          self.start_cursors(child, boundary, backwards);
        }
      }
    }
  }

  pub(super) fn read_row(&mut self, rows: Rows, index: Reg) -> Row {
    let index = match rows.last {
      None => index,
      Some(last) => self.op(Op::Binary(Binary::Sub, last, index)),
    };
    let index = match rows.offset {
      Some(offset) => self.op(Op::Binary(Binary::Add, offset, index)),
      None => index,
    };
    let fields = match rows.source {
      RowSource::Sequence {
        seq, cursor: None, ..
      } => return Row::Item(self.element(&seq, rows.elem, index)),
      RowSource::Sequence {
        seq,
        cursor: Some(cursor),
        ..
      } => {
        let Cursor { offset, backwards } = cursor;
        if backwards {
          self.emit(Inst::Set(offset, Op::PrevCursor(seq.reg, offset)));
        }
        let ch = self.value(Ty::Str, Op::ReadScalar(seq.reg, offset));
        if !backwards {
          let size = self.op(Op::Length(ch.reg));
          self.emit(Inst::Set(offset, Op::Binary(Binary::Add, offset, size)));
        }
        return Row::Item(ch);
      }
      RowSource::Enumerate(input, start) => {
        let position = self.value(Ty::I32, Op::Binary(Binary::Add, start, index));
        vec![Row::Item(position), self.read_row(*input, index)]
      }
      RowSource::Zip(inputs) => {
        if inputs.is_empty() {
          return Row::Item(self.unit());
        }
        inputs
          .into_iter()
          .map(|input| self.read_row(input, index))
          .collect()
      }
    };
    Row::Tuple(rows.elem, fields, OnceCell::new())
  }

  // A single lookup uses scalar indexes even on text. Only a sequential
  // loop initializes cursors. Check the logical row before translating a
  // reversed index, since wraparound could otherwise name an actual item.
  pub(super) fn row_at(&mut self, rows: Rows, index: Reg, recover: bool) -> Result<Value> {
    if recover {
      let zero = self.op(Op::Int(0));
      let nonnegative = self.op(Op::Binary(Binary::Ge, index, zero));
      let below = self.op(Op::Binary(Binary::Lt, index, rows.length));
      let valid = self.op(Op::Binary(Binary::BitAnd, nonnegative, below));
      return self.optional(valid, rows.elem.clone(), |b| {
        Ok(b.read_row(rows, index).register(b))
      });
    }
    self.emit(Inst::CheckIndex(index, rows.length));
    Ok(self.read_row(rows, index).into_value(self))
  }

  pub(super) fn subscript(&mut self, base: &Expr, index: &Expr, span: Span) -> Result<Value> {
    let value = match self.input(base, None)? {
      Input::Rows(rows) => {
        let index = self.expr(index, Some(&Ty::I32))?;
        return self.row_at(rows, index.reg, false);
      }
      Input::Value(value) => value,
    };
    if let Ty::Dict(key, _) = &value.ty {
      let key = self.expr(index, Some(key))?;
      return self.lookup(value, key, false, span);
    }
    let i = self.expr(index, Some(&Ty::I32))?;
    let elem = value
      .ty
      .sequence_element()
      .ok_or_else(|| base.span.error(format!("cannot index {}", value.ty)))?;
    Ok(self.element(&value, elem.clone(), i.reg))
  }

  pub(super) fn for_rows<T>(
    &mut self,
    rows: Rows,
    body: impl FnOnce(&mut Self, Row) -> Result<T>,
  ) -> Result<T> {
    let end = rows.length;
    self.for_window(rows, None, end, |b, row, _| body(b, row))
  }

  // The caller has established 0 <= start <= end <= length. Retain the
  // original row indexes for enumerate and each nested reversal.
  // The last callback argument is the next logical position. It can also
  // identify a match without keeping a second loop counter.
  pub(super) fn for_window<T>(
    &mut self,
    mut rows: Rows,
    start: Option<Reg>,
    end: Reg,
    body: impl FnOnce(&mut Self, Row, Reg) -> T,
  ) -> T {
    self.start_cursors(&mut rows, start, false);
    let next = self.op(start.map_or(Op::Int(0), Op::Copy));
    let step = self.op(Op::Int(1));
    self.loop_region(|b| {
      let done = b.op(Op::Binary(Binary::Ge, next, end));
      b.emit(Inst::If(done, vec![Inst::Break], vec![]));
      let item = b.read_row(rows, next);
      // Advance every cursor before user code can continue the loop.
      b.emit(Inst::Set(next, Op::Binary(Binary::Add, next, step)));
      body(b, item, next)
    })
  }

  pub(super) fn for_elements<T>(
    &mut self,
    seq: &Value,
    elem: Ty,
    length: Reg,
    body: impl FnOnce(&mut Self, Value) -> Result<T>,
  ) -> Result<T> {
    let rows = Self::sequence_rows(seq.clone(), elem, length);
    self.for_rows(rows, |b, row| {
      let Row::Item(item) = row else {
        unreachable!("one input supplies one item")
      };
      body(b, item)
    })
  }

  pub(super) fn materialize(&mut self, input: Input) -> Value {
    match input {
      Input::Value(value) => value,
      Input::Rows(rows) => {
        let end = rows.length;
        self.collect_window(rows, None, end)
      }
    }
  }

  pub(super) fn collect_window(&mut self, rows: Rows, start: Option<Reg>, end: Reg) -> Value {
    let length = match start {
      None => end,
      Some(start) => self.op(Op::Binary(Binary::Sub, end, start)),
    };
    let result = self.value(Ty::list(rows.elem.clone()), Op::ListWithCapacity(length));
    self.for_window(rows, start, end, |b, row, _| {
      let item = row.register(b);
      b.emit(Inst::Push(result.reg, item));
    });
    result
  }

  pub(super) fn input(&mut self, expr: &Expr, elem: Option<&Ty>) -> Result<Input> {
    use ExprKind as E;
    // Ordinary inputs already pass through the expression size check.
    // Keep their recursion independent of call and slice temporaries.
    let hint = match &expr.value {
      E::Call(..) | E::NamedCall(..) | E::Binary(Binary::Pipe, ..) | E::Slice(..) => {
        return self.traversal_input(expr, elem);
      }
      E::List(_) => elem,
      E::Comprehension(output, _) if matches!(**output, Projection::List(_)) => elem,
      _ => None,
    };
    self
      .expr(expr, hint.cloned().map(Ty::list).as_ref())
      .map(Input::Value)
  }

  fn traversal_input(&mut self, expr: &Expr, elem: Option<&Ty>) -> Result<Input> {
    use ExprKind as E;
    let result = match &expr.value {
      E::Call(..) | E::NamedCall(..) | E::Binary(Binary::Pipe, ..) => {
        let hint = elem
          .cloned()
          .map(Ty::list)
          .or_else(|| self.shared_fields(expr));
        self.call_expr(expr, hint.as_ref())?
      }
      E::Slice(base, start, end) => {
        self.slice(base, start.as_deref(), end.as_deref(), elem, expr.span)?
      }
      _ => unreachable!("only calls and slices can produce a direct traversal"),
    };
    if let Input::Value(value) = &result {
      TypeSize::default().include(&value.ty, expr.span)?;
    }
    Ok(result)
  }

  pub(super) fn prepare_rows(&mut self, input: Input, span: Span) -> Result<Rows> {
    let value = match input {
      Input::Rows(rows) => return Ok(rows),
      Input::Value(value) => value,
    };
    let seq = self.iterable(value, span)?;
    let (elem, length) = self.sequence(&seq, span)?;
    Ok(Self::sequence_rows(seq, elem, length))
  }

  pub(super) fn iteration_rows(&mut self, expr: &Expr, elem: Option<&Ty>) -> Result<Rows> {
    let input = self.input(expr, elem)?;
    self.prepare_rows(input, expr.span)
  }

  pub(super) fn traversal_call(
    &mut self,
    name: &Ident,
    method: bool,
    prefix: Option<&Expr>,
    args: &[Expr],
    expected: Option<&Ty>,
    span: Span,
  ) -> Result<Input> {
    let enumerate = name.value == "enumerate";
    let reverse = name.value == "reversed";
    let mut inputs = prefix.into_iter().chain(args);
    let count = args.len() + usize::from(prefix.is_some());
    let width = if enumerate { 2 } else { count };
    let fields = context::unique(expected, |ty| {
      let Ty::List(elem) = ty else {
        return None;
      };
      if reverse {
        return Some(std::slice::from_ref(elem.as_ref()));
      }
      let Ty::Tuple(fields) = &**elem else {
        return None;
      };
      (fields.len() == width && (!enumerate || fields[0] == Ty::I32)).then_some(fields.as_slice())
    });
    let hint = |index| fields.and_then(|fields| fields.get(index));

    let first = if let Some(expr) = inputs.next() {
      let input = self.input(expr, hint(usize::from(enumerate)))?;
      // A record field could be called under this name before the built-in
      // existed. Keep the receiver evaluation and call the original field.
      if method
        && let Input::Value(base) = &input
        && let Some(result) = self.member_call(base, expr, name, args, expected, span)?
      {
        return Ok(Input::Value(result));
      }
      Some(self.prepare_rows(input, expr.span)?)
    } else {
      None
    };

    let rows = if reverse {
      let Some(mut rows) = first.filter(|_| count == 1) else {
        return Err(span.error("reversed expects exactly one iterable"));
      };
      rows.last = if rows.last.is_some() {
        None
      } else {
        Some(self.last_index(rows.length))
      };
      rows
    } else if enumerate {
      let Some(rows) = first.filter(|_| count <= 2) else {
        return Err(span.error("enumerate expects an iterable and an optional i32 start"));
      };
      let start = match inputs.next() {
        Some(start) => self.expr(start, Some(&Ty::I32))?.reg,
        None => self.op(Op::Int(0)),
      };
      Rows {
        elem: Ty::Tuple(vec![Ty::I32, rows.elem.clone()]),
        length: rows.length,
        offset: None,
        last: None,
        source: RowSource::Enumerate(Box::new(rows), start),
      }
    } else {
      let rest = inputs;
      let mut inputs: Vec<_> = first.into_iter().collect();
      let mut size = TypeSize::default();
      if let Some(first) = inputs.first() {
        size.include(&first.elem, span)?;
      }
      for expr in rest {
        let rows = self.iteration_rows(expr, hint(inputs.len()))?;
        size.include(&rows.elem, expr.span)?;
        inputs.push(rows);
      }
      let length = if let Some((first, rest)) = inputs.split_first() {
        let length = self.op(Op::Copy(first.length));
        for row in rest {
          let shorter = self.op(Op::Binary(Binary::Lt, row.length, length));
          let update = Inst::Set(length, Op::Copy(row.length));
          self.emit(Inst::If(shorter, vec![update], vec![]));
        }
        length
      } else {
        self.op(Op::Int(0))
      };
      Rows {
        elem: Ty::tuple(inputs.iter().map(|row| row.elem.clone()).collect()),
        length,
        offset: None,
        last: None,
        source: RowSource::Zip(inputs),
      }
    };
    // A fused loop bypasses the ordinary list expression boundary.
    TypeSize::default().include(&Ty::list(rows.elem.clone()), span)?;
    Ok(Input::Rows(rows))
  }
}
