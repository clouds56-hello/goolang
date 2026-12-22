//! Sequence cursors are compiler state. A saved traversal produces
//! an ordinary list, while a direct loop consumes the same rows in place.

use super::*;
use std::cell::OnceCell;

mod cursors;
mod windows;

use cursors::Cursor;

#[derive(Clone)]
pub(super) enum Input {
  Value(Value),
  Rows(Rows),
}

pub(super) fn can_yield_rows(expr: &Expr) -> bool {
  use ExprKind as E;
  matches!(expr.value, E::Call(..) | E::NamedCall(..) | E::Slice(..))
}

impl Ty {
  pub(super) fn can_supply_iteration(&self) -> bool {
    matches!(self, Ty::Struct(..) | Ty::Enum(..) | Ty::Param(_))
  }

  pub(super) fn column_lists(&self) -> Option<Vec<Ty>> {
    let Ty::Tuple(fields) = self else { return None };
    (!fields.is_empty()).then(|| fields.iter().cloned().map(Ty::list).collect())
  }

  pub(super) fn checked_element(&self, span: Span) -> Result<Option<&Self>> {
    let item = self.sequence_element();
    if item.is_none() && matches!(self, Ty::Tuple(_)) {
      return Err(
        span
          .error(format!(
            "tuple fields must have the same type for sequence operations, found {self}"
          ))
          .help("Use a positional field such as `pair.0` or unpack the tuple."),
      );
    }
    Ok(item)
  }
}

impl Input {
  pub(super) fn element(&self, span: Span) -> Result<&Ty> {
    match self {
      Self::Rows(rows) => Ok(&rows.elem),
      Self::Value(value) if value.ty == Ty::Never => Ok(&value.ty),
      Self::Value(value) => value
        .ty
        .key_hint()
        .or(value.ty.checked_element(span)?)
        .ok_or_else(|| span.error(format!("expected an iterable, found {}", value.ty))),
    }
  }
}

#[derive(Clone)]
pub(super) struct Rows {
  pub(super) elem: Ty,
  pub(super) length: Reg,
  // The source index is offset + stride * i after any reversal.
  // Omitted terms mean a zero offset and a unit stride.
  pub(super) offset: Option<Reg>,
  pub(super) stride: Option<Reg>,
  // Reversal maps a consumer's index i to last - i for this row.
  last: Option<Reg>,
  source: RowSource,
}

impl Rows {
  pub(super) fn reversed(&self) -> bool {
    self.last.is_some()
  }

  // This is the backing progression. Reductions must also account
  // for any stride and offset retained in the row projection.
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
enum RowSource {
  Sequence {
    seq: Value,
    // Only this original scalar count denotes the end of the backing
    // string. A shorter window can have its own, earlier boundary.
    full_length: Reg,
    cursor: Option<Cursor>,
  },
  Column {
    entries: Reg,
    field: u32,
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
      stride: None,
      last: None,
      source: RowSource::Sequence {
        seq,
        full_length: length,
        cursor: None,
      },
    }
  }

  // The host dictionary layout exposes pairs in insertion order. Keep
  // the field selection until a consumer asks for an individual row.
  pub(super) fn dictionary_column(
    &mut self,
    input: &Value,
    column: Column,
    span: Span,
  ) -> Result<Rows> {
    let Ty::Dict(key, value) = &input.ty else {
      return Err(span.error("expected a dictionary"));
    };
    // Adjacent columns of one dictionary, as in zip(d.keys(), d.values()),
    // can use the same snapshot. Any intervening computation starts afresh.
    let (entries, length) = match self.code.as_slice() {
      [
        ..,
        Inst::Set(rows, Op::Entries(goo_runtime::Collection::Dict, dict)),
        Inst::Set(len, Op::Length(read)),
      ] if rows == read && *dict == input.reg => (*rows, *len),
      _ => {
        let rows = self.entries(input, span)?.reg;
        (rows, self.op(Op::Length(rows)))
      }
    };
    let (elem, field) = match column {
      Column::Key => ((**key).clone(), 0),
      Column::Value => ((**value).clone(), 1),
    };
    Ok(Rows {
      elem,
      length,
      offset: None,
      stride: None,
      last: None,
      source: RowSource::Column { entries, field },
    })
  }

  pub(super) fn read_row(&mut self, rows: Rows, index: Reg) -> Row {
    let index = match rows.last {
      None => index,
      Some(last) => self.op(Op::Binary(Binary::Sub, last, index)),
    };
    let index = self.source_index(&rows, index);
    let fields = match rows.source {
      RowSource::Sequence {
        seq, cursor: None, ..
      } => return Row::Item(self.element(&seq, rows.elem, index)),
      RowSource::Sequence {
        seq,
        cursor: Some(cursor),
        ..
      } => return Row::Item(self.read_cursor(cursor, seq.reg, index)),
      RowSource::Column { entries, field } => {
        let pair = self.op(Op::Index(entries, index));
        return Row::Item(self.value(rows.elem, Op::Field(pair, field)));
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
  pub(super) fn row_at(&mut self, rows: Rows, index: Reg, mode: ReadMode) -> Result<Value> {
    if !matches!(mode, ReadMode::Required) {
      let zero = self.op(Op::Int(0));
      let nonnegative = self.op(Op::Binary(Binary::Ge, index, zero));
      let below = self.op(Op::Binary(Binary::Lt, index, rows.length));
      let valid = self.op(Op::Binary(Binary::BitAnd, nonnegative, below));
      return self.guarded_read(valid, rows.elem.clone(), mode, |b| {
        b.read_row(rows, index).register(b)
      });
    }
    self.emit(Inst::CheckIndex(index, rows.length));
    Ok(self.read_row(rows, index).into_value(self))
  }

  pub(super) fn subscript(
    &mut self,
    base: &Expr,
    index: &Expr,
    context: Hint<'_>,
    span: Span,
  ) -> Result<Value> {
    let expected = context.known();
    if expected.is_none()
      && matches!(&base.value, ExprKind::Block(block) if block.stmts.is_empty() && block.tail.is_none())
    {
      return Err(
        base
          .span
          .error("cannot infer the value type of an empty dictionary")
          .help("Annotate the lookup result or give the dictionary a type."),
      );
    }
    let hint = related::Preview::new(self).indexed_source(base, context);
    let input = if let Some(Ty::Dict(key, item)) = hint {
      return self.dictionary_index(base, index, *key, *item, span);
    } else if let Some(selection) = context.selection(self, base, Selector::Index) {
      Input::Value(self.expr_at(base, selection, false)?)
    } else if let Some(Ty::List(elem)) = hint {
      self.input(base, Some(&elem))?
    } else if let Some(shape) = text::part_shape(self, base, expected) {
      Input::Value(self.expr_at(base, Hint::Shape(&shape), false)?)
    } else {
      self.input(base, None)?
    };
    let value = match input {
      Input::Rows(rows) => {
        let index = self.expr(index, Some(&Ty::I32))?;
        return self.row_at(rows, index.reg, ReadMode::Required);
      }
      Input::Value(value) => value,
    };
    if value.ty.is_python() {
      return self.python_getitem(&value, index, span);
    }
    if let Ty::Dict(key, _) = &value.ty {
      let key = self.expr(index, Some(key))?;
      return self.lookup(value, key, ReadMode::Required, span);
    }
    if let Some(item) = self.interface_index(&value, index, span)? {
      return Ok(item);
    }
    if let Some(getitem) = self.env.operator(&value.ty, "getitem", span)? {
      return getitem.call(self, &value, index);
    }
    let i = self.expr(index, Some(&Ty::I32))?;
    let elem = value
      .ty
      .checked_element(base.span)?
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
    self.start_cursors(&mut rows, start, false, false);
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

  // A known collection type can reach a block or conditional intact.
  // Keep calls such as zip and reversed on the direct traversal path.
  pub(super) fn contextual_input(&mut self, expr: &Expr, ty: &Ty) -> Result<Input> {
    if let Ty::List(item) = ty
      && (can_yield_rows(expr) || self.tuple_literal_width(expr).is_some())
    {
      self.input(expr, Some(item))
    } else {
      self.expr(expr, Some(ty)).map(Input::Value)
    }
  }

  // Ordinary tuple fields are independent. When a literal supplies a
  // sequence, complete missing types only if all known parts agree.
  pub(super) fn tuple_input(&mut self, expr: &Expr, hint: Option<&Ty>) -> Result<Value> {
    let peer = if hint.is_none() && self.tuple_literal_width(expr).unwrap() > 1 {
      related::Preview::new(self).tuple_item(expr)
    } else {
      None
    };
    let context = hint
      .or(peer.as_ref())
      .map_or(Hint::Value(None), Hint::TupleItems);
    self.expr_at(expr, context, false)
  }

  pub(super) fn input(&mut self, expr: &Expr, elem: Option<&Ty>) -> Result<Input> {
    use ExprKind as E;
    // In a partial zip, each column gets its own evidence. Bare
    // holes supply no information, even for an empty list.
    let elem = elem.filter(|ty| !related::hole(ty));
    // Ordinary inputs already pass through the expression size check.
    // Keep their recursion independent of call and slice temporaries.
    if can_yield_rows(expr) {
      return self.traversal_input(expr, elem);
    }
    if self.tuple_literal_width(expr).is_some() {
      return self.tuple_input(expr, elem).map(Input::Value);
    }
    if let Some(partial) = elem.filter(|ty| related::incomplete(ty)) {
      let shape = Ty::list(partial.clone());
      return self
        .expr_at(expr, Hint::Shape(&shape), false)
        .map(Input::Value);
    }
    let hint = match &expr.value {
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
    let list = elem.cloned().map(Ty::list);
    let result = match &expr.value {
      // A generic wrapper can return a tuple or another iterable
      // unchanged. Preserve its shape when applying an item hint.
      E::Call(..) | E::NamedCall(..)
        if elem.is_some() && related::Preview::new(self).independent_iterable(expr) =>
      {
        let shape = text::part_shape(self, expr, elem);
        self.call_expr(expr, shape.as_ref().map_or(Hint::Value(None), Hint::Shape))?
      }
      E::Call(..) | E::NamedCall(..) => {
        let hint = list.or_else(|| self.shared_fields(expr));
        self.call_expr(expr, hint.as_ref().map_or(Hint::Value(None), Hint::data))?
      }
      E::Slice(base, bounds) => self.slice(base, bounds, list.as_ref(), expr.span)?,
      _ => unreachable!("only calls and slices can produce a direct traversal"),
    };
    if let Input::Value(value) = &result {
      TypeSize::default().include(&value.ty, expr.span)?;
    }
    if let Some(facts) = &mut self.generated.inspection {
      match &result {
        Input::Value(value) => facts.expression(expr, value, self.generics, self.code.last()),
        Input::Rows(rows) => facts.typed(expr, &Ty::list(rows.elem.clone()), self.generics),
      }
    }
    Ok(result)
  }

  pub(super) fn prepare_rows(&mut self, input: Input, span: Span) -> Result<Rows> {
    let value = match input {
      Input::Rows(rows) => return Ok(rows),
      Input::Value(value) => value,
    };
    let seq = match value.ty {
      Ty::Dict(..) => return self.dictionary_column(&value, Column::Key, span),
      Ty::Set(..) => self.entries(&value, span)?,
      _ => value,
    };
    let (elem, length) = self.sequence(&seq, span)?;
    Ok(Self::sequence_rows(seq, elem, length))
  }

  pub(super) fn iteration_rows(&mut self, expr: &Expr, elem: Option<&Ty>) -> Result<Rows> {
    let input = self.input(expr, elem)?;
    self.prepare_rows(input, expr.span)
  }

  pub(super) fn traversal_call(
    &mut self,
    call: &calls::Call<'_>,
    context: Hint<'_>,
  ) -> Result<Input> {
    let calls::Call {
      name,
      prefix,
      args,
      span,
      ..
    } = *call;
    let expected = context.known();
    let enumerate = name.value == "enumerate";
    let pairwise = name.value == "pairwise";
    let reverse = name.value == "reversed";
    let mut inputs = prefix.into_iter().chain(args);
    let count = args.len() + usize::from(prefix.is_some());
    let width = if enumerate || pairwise { 2 } else { count };
    let fields = context::unique(context.shape(), |ty| {
      let Ty::List(elem) = ty else {
        return None;
      };
      if reverse {
        return Some(std::slice::from_ref(elem.as_ref()));
      }
      let Ty::Tuple(fields) = &**elem else {
        return None;
      };
      (fields.len() == width
        && (!enumerate || fields[0] == Ty::I32)
        && (!pairwise || fields[0] == fields[1]))
        .then_some(fields.as_slice())
    });
    let hint = |index| fields.and_then(|fields| fields.get(index));

    let first = if let Some(expr) = inputs.next() {
      let elem = call.prelude_hint(hint(usize::from(enumerate)));
      let input = self.input(expr, elem)?;
      // A record field could be called under this name before the built-in
      // existed. Keep the receiver evaluation and call the original field.
      if let Input::Value(base) = &input
        && let Some(result) = self.member_call(base, call, expected)?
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
    } else if pairwise {
      let Some(rows) = first.filter(|_| count == 1) else {
        return Err(span.error("pairwise expects exactly one iterable"));
      };
      self.adjacent_pairs(rows)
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
        stride: None,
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
        stride: None,
        last: None,
        source: RowSource::Zip(inputs),
      }
    };
    // A fused loop bypasses the ordinary list expression boundary.
    TypeSize::default().include(&Ty::list(rows.elem.clone()), span)?;
    Ok(Input::Rows(rows))
  }
}
