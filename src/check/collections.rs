//! Keyed collections project to lists for iteration. Only construction,
//! projection and lookup need backend-specific operations. Updates compose
//! those operations with the same loops and conditionals as user code.

mod comprehension;

use super::*;
use goo_runtime::{Access, Collection, Kind, Table};

impl Ty {
  fn table(&self, span: Span) -> Result<Table> {
    let (key, form) = match self {
      Ty::Dict(k, _) => (k, Collection::Dict),
      Ty::Set(t, false) => (t, Collection::Set),
      Ty::Set(t, true) => (t, Collection::FrozenSet),
      _ => return Err(span.error(format!("expected a dictionary or set, found {self}"))),
    };
    Ok(Table {
      form,
      key: key.key_kind(span)?,
    })
  }

  fn key_hint(&self) -> Option<&Ty> {
    match self {
      Ty::Dict(k, _) | Ty::Set(k, _) => Some(k),
      _ => None,
    }
  }

  fn entry_type(&self) -> Option<Ty> {
    match self {
      Ty::Dict(k, v) => Some(Ty::Tuple(vec![(**k).clone(), (**v).clone()])),
      Ty::Set(t, _) | Ty::List(t) => Some((**t).clone()),
      _ => None,
    }
  }
}

impl Builder<'_, '_> {
  pub(super) fn dict_literal(
    &mut self,
    items: &[(Expr, Expr)],
    expected: Option<&Ty>,
    span: Span,
  ) -> Result<Value> {
    let (mut key, mut value) = match expected {
      Some(Ty::Dict(k, v)) => (Some((**k).clone()), Some((**v).clone())),
      None if items.len() > 1 => (None, self.peer_hint(items.iter().map(|(_, value)| value))),
      _ => (None, None),
    };
    let n = self.op(Op::Int(items.len() as i32));
    let data = self.op(Op::ListWithCapacity(n));
    for (left, right) in items {
      let k = self.expr(left, key.as_ref())?;
      k.ty.key_kind(left.span)?;
      let v = self.expr(right, value.as_ref())?;
      let pair = self.op(Op::Pack(vec![k.reg, v.reg]));
      self.emit(Inst::Push(data, pair));
      key = Some(k.ty);
      value = Some(v.ty);
    }
    let ty = Ty::dict(key.unwrap(), value.unwrap());
    self.collect_table(ty, data, span)
  }

  pub(super) fn set_literal(
    &mut self,
    items: &[Expr],
    expected: Option<&Ty>,
    span: Span,
  ) -> Result<Value> {
    let (hint, frozen) = match expected {
      Some(Ty::Set(t, frozen)) => (Some(Ty::List(t.clone())), *frozen),
      _ => (None, false),
    };
    let data = self.list(items, hint.as_ref(), span)?;
    let ty = Ty::set(data.ty.entry_type().unwrap(), frozen);
    self.collect_table(ty, data.reg, span)
  }

  pub(super) fn check_key(&mut self, kind: Kind, key: Reg) {
    if kind == Kind::Float {
      let eq = Primitive::new(Operation::Eq, Kind::Float, Some(Kind::Float));
      let valid = self.op(Op::Apply(eq, key, Some(key)));
      self.emit(Inst::If(
        valid,
        vec![],
        vec![Inst::Trap("NaN collection key")],
      ));
    }
  }

  pub(super) fn collect_table(&mut self, ty: Ty, data: Reg, span: Span) -> Result<Value> {
    let table = ty.table(span)?;
    if table.key == Kind::Float {
      let elem = ty.entry_type().unwrap();
      let rows = Value {
        reg: data,
        ty: Ty::list(elem.clone()),
      };
      let len = self.op(Op::Length(data));
      self.for_elements(&rows, elem, len, |b, row| {
        let key = if table.form == Collection::Dict {
          b.op(Op::Field(row.reg, 0))
        } else {
          row.reg
        };
        b.check_key(table.key, key);
        Ok(())
      })?;
    }
    Ok(self.value(ty, Op::Keyed(table, Access::Collect, data, None)))
  }

  pub(super) fn construct_collection(
    &mut self,
    name: &str,
    arg: Option<&Expr>,
    prefix: Option<Value>,
    expected: Option<&Ty>,
    span: Span,
  ) -> Result<Value> {
    let hint = context::unique(expected, |t| {
      matches!(
        (name, t),
        ("dict", Ty::Dict(..))
          | ("list", Ty::List(_))
          | ("set", Ty::Set(_, false))
          | ("frozenset", Ty::Set(_, true))
      )
      .then_some(t)
    });
    let source = if let Some(v) = prefix {
      v
    } else if let Some(e) = arg {
      let list = hint.and_then(Ty::entry_type).map(Ty::list);
      let context = match &e.value {
        ExprKind::List(_) => list.as_ref(),
        ExprKind::Comprehension(output, _) => match (&**output, hint) {
          (Projection::List(_), _) => list.as_ref(),
          (Projection::Set(_), Some(Ty::Set(..))) | (Projection::Dict(..), Some(Ty::Dict(..))) => {
            hint
          }
          _ => None,
        },
        _ => None,
      };
      self.expr(e, context)?
    } else {
      let Some(ty) = hint else {
        return Err(
          span
            .error(format!("cannot infer the type of empty {name}()"))
            .help("Annotate the binding or the return type."),
        );
      };
      let zero = self.op(Op::Int(0));
      let data = self.op(Op::ListWithCapacity(zero));
      return if name == "list" {
        Ok(Value {
          reg: data,
          ty: ty.clone(),
        })
      } else {
        self.collect_table(ty.clone(), data, span)
      };
    };
    let rows = if name == "dict" && matches!(source.ty, Ty::Dict(..)) {
      self.entries(&source, span)?
    } else {
      self.collect_list(source, span)?
    };
    let elem = rows.ty.entry_type().unwrap();
    let ty = match name {
      "list" => return Ok(rows),
      "dict" => {
        let Ty::Tuple(pair) = elem else {
          return Err(span.error("dict requires a list of key-value pairs"));
        };
        let [key, value] = pair.as_slice() else {
          return Err(span.error("dict entries must have exactly two elements"));
        };
        Ty::dict(key.clone(), value.clone())
      }
      _ => Ty::set(elem, name == "frozenset"),
    };
    self.collect_table(ty, rows.reg, span)
  }

  pub(super) fn entries(&mut self, source: &Value, span: Span) -> Result<Value> {
    let table = source.ty.table(span)?;
    let elem = source.ty.entry_type().unwrap();
    Ok(self.value(Ty::list(elem), Op::Entries(table.form, source.reg)))
  }

  fn project(&mut self, source: &Value, field: u32, span: Span) -> Result<Value> {
    let Ty::Dict(k, v) = &source.ty else {
      return Err(span.error("expected a dictionary"));
    };
    let selected = if field == 0 { k } else { v };
    let rows = self.entries(source, span)?;
    let (elem, len) = self.sequence(&rows, span)?;
    let list = self.op(Op::ListWithCapacity(len));
    self.for_elements(&rows, elem, len, |b, row| {
      let value = b.op(Op::Field(row.reg, field));
      b.emit(Inst::Push(list, value));
      Ok(())
    })?;
    Ok(Value {
      reg: list,
      ty: Ty::List(selected.clone()),
    })
  }

  pub(super) fn iterable(&mut self, source: Value, span: Span) -> Result<Value> {
    match source.ty {
      Ty::Dict(..) => self.project(&source, 0, span),
      Ty::Set(..) => self.entries(&source, span),
      _ => Ok(source),
    }
  }

  pub(super) fn collect_list(&mut self, source: Value, span: Span) -> Result<Value> {
    let seq = self.iterable(source, span)?;
    if matches!(seq.ty, Ty::List(_)) {
      return Ok(seq);
    }
    let (elem, len) = self.sequence(&seq, span)?;
    let dest = self.value(Ty::list(elem.clone()), Op::ListWithCapacity(len));
    self.for_elements(&seq, elem, len, |b, value| {
      b.emit(Inst::Push(dest.reg, value.reg));
      Ok(())
    })?;
    Ok(dest)
  }
}

impl Builder<'_, '_> {
  pub(super) fn lookup(
    &mut self,
    source: Value,
    key: Value,
    recover: bool,
    span: Span,
  ) -> Result<Value> {
    let table = source.ty.table(span)?;
    let Ty::Dict(_, elem) = source.ty else {
      return Err(span.error("only a dictionary supports keyed lookup"));
    };
    self.check_key(table.key, key.reg);
    let op = Op::Keyed(table, Access::Index, source.reg, Some(key.reg));
    if !recover {
      return Ok(self.value(*elem, op));
    }
    let found = self.op(Op::Keyed(
      table,
      Access::Contains,
      source.reg,
      Some(key.reg),
    ));
    self.optional(found, *elem, |b| Ok(b.op(op)))
  }

  pub(super) fn membership(&mut self, left: &Expr, right: &Expr, span: Span) -> Result<Value> {
    // Determine the key type before checking the literal on the left.
    // Delay the right operand's instructions to preserve source order.
    let (code, source) = self.region(|b| b.expr(right, None))?;
    let key = self.member_key(&source.ty, left)?;
    self.code.extend(code);
    self.contains(source, key, span)
  }

  fn member_key(&mut self, source: &Ty, left: &Expr) -> Result<Value> {
    match source {
      Ty::List(element) => self.equality_operand(left, element),
      _ => self.expr(left, source.key_hint()),
    }
  }

  fn contains(&mut self, source: Value, key: Value, span: Span) -> Result<Value> {
    match &source.ty {
      Ty::Dict(k, _) | Ty::Set(k, _) => {
        let key = self.coerce(key, Some(k), span)?;
        let table = source.ty.table(span)?;
        self.check_key(table.key, key.reg);
        Ok(self.value(
          Ty::Bool,
          Op::Keyed(table, Access::Contains, source.reg, Some(key.reg)),
        ))
      }
      Ty::Str => self.primitive(Operation::Contains, source, Some(key), span),
      Ty::Bytes | Ty::ByteArray | Ty::MemoryView => {
        let (data, key) = (self.freeze(source), self.freeze(key));
        self.primitive(Operation::Contains, data, Some(key), span)
      }
      Ty::Range => {
        let k = self.coerce(key, Some(&Ty::I32), span)?;
        Ok(self.value(
          Ty::Bool,
          Op::Sequence(Sequence::RangeContains, vec![source.reg, k.reg]),
        ))
      }
      Ty::List(_) => {
        let result = self.value(Ty::Bool, Op::Bool(false));
        let (elem, len) = self.sequence(&source, span)?;
        self.for_elements(&source, elem, len, |b, value| {
          let equal = b.binary(Binary::Eq, value, key, span)?;
          b.emit(Inst::If(
            equal.reg,
            vec![Inst::Set(result.reg, Op::Bool(true)), Inst::Break],
            vec![],
          ));
          Ok(())
        })?;
        Ok(result)
      }
      ty => Err(span.error(format!("membership requires a collection, found {ty}"))),
    }
  }

  pub(super) fn collection_method(
    &mut self,
    name: &str,
    source: Value,
    args: &[Expr],
    span: Span,
  ) -> Result<Value> {
    let hint = source.ty.key_hint();
    if name == "contains" {
      let key = self.member_key(&source.ty, &args[0])?;
      return self.contains(source, key, span);
    }
    if let Ty::Dict(..) = source.ty {
      match name {
        "items" => return self.entries(&source, span),
        "keys" => return self.project(&source, 0, span),
        "values" => return self.project(&source, 1, span),
        "get" => {
          let key = self.expr(&args[0], hint)?;
          return self.lookup(source, key, true, span);
        }
        _ => (),
      }
    }
    let (addition, removal) = match (name, &source.ty) {
      ("remove", Ty::Dict(..) | Ty::Set(..)) => (None, Some(self.expr(&args[0], hint)?)),
      ("add", Ty::Set(..)) => (Some(self.expr(&args[0], hint)?.reg), None),
      ("insert", Ty::Dict(_, ty)) => {
        let k = self.expr(&args[0], hint)?;
        let v = self.expr(&args[1], Some(ty))?;
        return self.insert_entry(source, k.reg, v.reg, span);
      }
      _ => return Err(span.error(format!("cannot call `{name}` on {}", source.ty))),
    };
    self.update_table(source, addition, removal, span)
  }

  pub(super) fn insert_entry(
    &mut self,
    source: Value,
    key: Reg,
    value: Reg,
    span: Span,
  ) -> Result<Value> {
    let pair = self.op(Op::Pack(vec![key, value]));
    self.update_table(source, Some(pair), None, span)
  }

  fn update_table(
    &mut self,
    source: Value,
    addition: Option<Reg>,
    removal: Option<Value>,
    span: Span,
  ) -> Result<Value> {
    let rows = self.entries(&source, span)?;
    let (elem, len) = self.sequence(&rows, span)?;
    let size = if addition.is_some() {
      let one = self.op(Op::Int(1));
      self.op(Op::Binary(Binary::Add, len, one))
    } else {
      len
    };
    let dest = self.op(Op::ListWithCapacity(size));
    if let Some(remove) = &removal {
      self.check_key(source.ty.table(span)?.key, remove.reg);
    }
    self.for_elements(&rows, elem, len, |b, row| {
      if let Some(remove) = removal {
        let key = if let Ty::Dict(k, _) = &source.ty {
          b.value((**k).clone(), Op::Field(row.reg, 0))
        } else {
          row.clone()
        };
        let same = b.binary(Binary::Eq, key, remove, span)?;
        b.emit(Inst::If(same.reg, vec![Inst::Continue], vec![]));
      }
      b.emit(Inst::Push(dest, row.reg));
      Ok(())
    })?;
    if let Some(item) = addition {
      self.emit(Inst::Push(dest, item));
    }
    self.collect_table(source.ty, dest, span)
  }
}

impl Builder<'_, '_> {
  pub(super) fn collection_binary(
    &mut self,
    op: Binary,
    a: Value,
    b: Value,
    span: Span,
  ) -> Result<Value> {
    use Binary::*;
    let invalid = || {
      span.error(format!(
        "invalid operands for {op:?}: {} and {}",
        a.ty, b.ty
      ))
    };
    let mapping = match (&a.ty, &b.ty) {
      (Ty::Dict(..), Ty::Dict(..)) if a.ty == b.ty && matches!(op, BitOr | Eq | Ne) => true,
      (Ty::Set(x, _), Ty::Set(y, _)) if x == y => false,
      _ => return Err(invalid()),
    };
    let left = self.op(Op::Length(a.reg));
    let right = self.op(Op::Length(b.reg));
    if matches!(op, Eq | Ne | Lt | Le | Gt | Ge) {
      let length_test = if op == Ne { Eq } else { op };
      let result = self.value(Ty::Bool, Op::Binary(length_test, left, right));
      let (small, large) = if matches!(op, Gt | Ge) {
        (&b, &a)
      } else {
        (&a, &b)
      };
      let (body, _) = self.region(|builder| builder.subset(small, large, result.reg, span))?;
      self.emit(Inst::If(result.reg, body, vec![]));
      if op == Ne {
        return Ok(self.value(Ty::Bool, Op::Unary(Unary::Not, result.reg)));
      }
      return Ok(result);
    }
    if !matches!(op, BitOr | BitAnd | BitXor | Sub) {
      return Err(invalid());
    }
    let cap = self.op(Op::Binary(Add, left, right));
    let dest = self.op(Op::ListWithCapacity(cap));
    for (items, other) in [(&a, &b), (&b, &a)] {
      let rows = self.entries(items, span)?;
      let (elem, len) = self.sequence(&rows, span)?;
      self.for_elements(&rows, elem, len, |builder, row| {
        if !mapping && op != BitOr {
          let has = builder.contains(other.clone(), row.clone(), span)?;
          let keep = if op == BitAnd {
            has.reg
          } else {
            builder.op(Op::Unary(Unary::Not, has.reg))
          };
          builder.emit(Inst::If(keep, vec![Inst::Push(dest, row.reg)], vec![]));
        } else {
          builder.emit(Inst::Push(dest, row.reg));
        }
        Ok(())
      })?;
      if matches!(op, BitAnd | Sub) {
        break;
      }
    }
    self.collect_table(a.ty, dest, span)
  }

  fn subset(&mut self, small: &Value, large: &Value, result: Reg, span: Span) -> Result<()> {
    let rows = self.entries(small, span)?;
    let (elem, len) = self.sequence(&rows, span)?;
    self.for_elements(&rows, elem, len, |b, row| {
      let fail = || vec![Inst::Set(result, Op::Bool(false)), Inst::Break];
      let key = if let Ty::Dict(k, _) = &small.ty {
        b.value((**k).clone(), Op::Field(row.reg, 0))
      } else {
        row.clone()
      };
      let has = b.contains(large.clone(), key.clone(), span)?;
      b.emit(Inst::If(has.reg, vec![], fail()));
      if let Ty::Dict(_, value) = &small.ty {
        let first = b.value((**value).clone(), Op::Field(row.reg, 1));
        let second = b.lookup(large.clone(), key, false, span)?;
        let equal = b.binary(Binary::Eq, first, second, span)?;
        b.emit(Inst::If(equal.reg, vec![], fail()));
      }
      Ok(())
    })
  }
}
