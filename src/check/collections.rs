//! Keyed collections expose ordered entries. Updates compose construction,
//! projection and lookup with the same loops and conditionals as user code.

mod comprehension;
mod from_keys;

use super::traversal::Input;
use super::*;
use crate::ir::KeyOperation;
use goo_runtime::{Access, Collection, Kind};

#[derive(Clone, Copy)]
enum Key {
  Static(Kind),
  Parameter(Reg),
}

#[derive(Clone, Copy)]
struct Table {
  form: Collection,
  key: Key,
}

impl Table {
  fn access(self, access: Access, source: Reg, key: Option<Reg>) -> Op {
    match self.key {
      Key::Static(kind) => Op::Keyed(
        goo_runtime::Table {
          form: self.form,
          key: kind,
        },
        access,
        source,
        key,
      ),
      Key::Parameter(reg) => {
        Op::GenericKey(KeyOperation::Table(self.form, access), reg, source, key)
      }
    }
  }
}

impl Ty {
  fn form(&self, span: Span) -> Result<Collection> {
    match self {
      Ty::Dict(..) => Ok(Collection::Dict),
      Ty::Set(_, false) => Ok(Collection::Set),
      Ty::Set(_, true) => Ok(Collection::FrozenSet),
      _ => Err(span.error(format!("expected a dictionary or set, found {self}"))),
    }
  }

  pub(super) fn key_hint(&self) -> Option<&Ty> {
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
  fn table(&mut self, ty: &Ty, span: Span) -> Result<Table> {
    let form = ty.form(span)?;
    let key = match ty.key_hint().unwrap() {
      Ty::Param(slot) => {
        self.require_type(ty, span)?;
        Key::Parameter(self.key_tag(*slot, span)?)
      }
      key => Key::Static(key.key_kind_named(span, self.generics)?),
    };
    Ok(Table { form, key })
  }

  // A single check outside the loop keeps the NaN scan specific to
  // floating point collections, even when the key is a parameter.
  fn if_float_key(&mut self, key: Key, check: impl FnOnce(&mut Self) -> Result<()>) -> Result<()> {
    match key {
      Key::Static(Kind::Float) => check(self)?,
      Key::Static(_) => {}
      Key::Parameter(reg) => {
        let float = self.op(Op::Int(Kind::Float as i32));
        let test = self.op(Op::Binary(Binary::Eq, reg, float));
        let (body, ()) = self.region(check)?;
        self.emit(Inst::If(test, body, vec![]));
      }
    }
    Ok(())
  }

  fn validate_key(&mut self, key: Key, value: Reg) -> Result<()> {
    self.if_float_key(key, |b| {
      b.check_key(Kind::Float, value);
      Ok(())
    })
  }

  pub(super) fn dict_literal(
    &mut self,
    items: &[(Expr, Expr)],
    hint: Hint<'_>,
    span: Span,
  ) -> Result<Value> {
    let (k, v) = hint.dictionary();
    let mut key = k.cloned();
    let mut value = if v.is_none() && hint.known().is_none() {
      self.literal_evidence(hint, items.iter().map(|(_, value)| value))
    } else {
      v.cloned()
    };
    let n = self.op(Op::Int(items.len() as i32));
    let data = self.op(Op::ListWithCapacity(n));
    for (left, right) in items {
      let k = self.expr(left, key.as_ref())?;
      if k.ty != Ty::Never {
        k.ty.collection_key(left.span, self.generics)?;
        key = Some(k.ty);
      }
      let entry = self.collection_item(right, hint, &mut value)?;
      let pair = self.op(Op::Pack(vec![k.reg, entry]));
      self.emit(Inst::Push(data, pair));
    }
    let key = key.ok_or_else(|| {
      span
        .error("cannot infer a dictionary key type when every key exits")
        .help("Annotate the dictionary with its key and value types.")
    })?;
    let ty = Ty::dict(key, value.unwrap_or(Ty::Never));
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
    let data = self.list(items, Hint::Value(hint.as_ref()), span)?;
    let elem = data.ty.entry_type().unwrap();
    if elem == Ty::Never {
      return Err(
        span
          .error("cannot infer a set element type when every element exits")
          .help("Annotate the set with its element type."),
      );
    }
    let ty = Ty::set(elem, frozen);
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
    let table = self.table(&ty, span)?;
    self.if_float_key(table.key, |b| {
      let elem = ty.entry_type().unwrap();
      let rows = Value {
        reg: data,
        ty: Ty::list(elem.clone()),
      };
      let len = b.op(Op::Length(data));
      b.for_elements(&rows, elem, len, |b, row| {
        let key = if table.form == Collection::Dict {
          b.op(Op::Field(row.reg, 0))
        } else {
          row.reg
        };
        b.check_key(Kind::Float, key);
        Ok(())
      })
    })?;
    let op = if self.env.scopes.python_imports.is_some() && ty.shared_dictionary() {
      Op::Python(Box::new(crate::ir::PythonOp::Dictionary {
        entries: data,
        ty: ty.clone(),
      }))
    } else {
      table.access(Access::Collect, data, None)
    };
    Ok(self.value(ty, op))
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
      self.collection_input(e, hint)?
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
          return Err(span.error("dict requires an iterable of key-value pairs"));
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

  fn collection_input(&mut self, expr: &Expr, target: Option<&Ty>) -> Result<Value> {
    if self.tuple_literal_width(expr).is_some() {
      return self.tuple_input(expr, target.and_then(Ty::entry_type).as_ref());
    }
    let Some(target) = target else {
      return self.expr(expr, None);
    };
    if let Ty::Set(key, _) = target {
      let input = self.key_input(expr, Some(key))?;
      return Ok(self.materialize(input));
    }
    // Keep the source representation. A dictionary can copy a mapping
    // or collect pairs. A partition can supply a tuple of byte arrays.
    let shape = related::Preview::new(self).receiver(expr);
    if let (Ty::List(item), Some(Ty::Tuple(_))) = (target, &shape)
      && let Some(parts) = text::part_shape(self, expr, Some(item))
    {
      return self.expr_at(expr, Hint::Shape(&parts), false);
    }
    let hint = match (target, shape) {
      (Ty::Dict(..), Some(Ty::Dict(..))) => Some(target.clone()),
      (_, Some(Ty::List(_))) => target.entry_type().map(Ty::list),
      _ => None,
    };
    self.expr(expr, hint.as_ref())
  }

  pub(super) fn entries(&mut self, source: &Value, span: Span) -> Result<Value> {
    let form = source.ty.form(span)?;
    let elem = source.ty.entry_type().unwrap();
    Ok(self.value(Ty::list(elem), Op::Entries(form, source.reg)))
  }

  pub(super) fn key_input(&mut self, keys: &Expr, hint: Option<&Ty>) -> Result<Input> {
    let Some(key) = hint else {
      return self.input(keys, None);
    };
    key.collection_key(keys.span, self.generics)?;
    // Only the key type is known. A dictionary input supplies its own
    // value type, and a non-collection input keeps its native shape.
    let source = match related::Preview::new(self).receiver(keys) {
      Some(Ty::List(_)) => Ty::list(key.clone()),
      Some(Ty::Set(_, frozen)) => Ty::set(key.clone(), frozen),
      Some(Ty::Dict(_, item)) if related::usable_hint(&item) => Ty::dict(key.clone(), *item),
      Some(Ty::Dict(..)) => {
        // A computed value may still need overload resolution. The key
        // alone is enough to type the source of fromkeys or a literal.
        return self
          .expr_at(keys, Hint::Column(Column::Key, key), false)
          .map(Input::Value);
      }
      _ => return self.input(keys, hint),
    };
    self.contextual_input(keys, &source)
  }

  pub(super) fn collect_list(&mut self, source: Value, span: Span) -> Result<Value> {
    match source.ty {
      Ty::List(_) => Ok(source),
      Ty::Set(..) => self.entries(&source, span),
      _ => {
        let rows = self.prepare_rows(Input::Value(source), span)?;
        Ok(self.materialize(Input::Rows(rows)))
      }
    }
  }
}

impl Builder<'_, '_> {
  pub(super) fn lookup(
    &mut self,
    source: Value,
    key: Value,
    mode: ReadMode,
    span: Span,
  ) -> Result<Value> {
    let table = self.table(&source.ty, span)?;
    let Ty::Dict(_, elem) = source.ty else {
      return Err(span.error("only a dictionary supports keyed lookup"));
    };
    self.validate_key(table.key, key.reg)?;
    let op = table.access(Access::Index, source.reg, Some(key.reg));
    if matches!(mode, ReadMode::Required) {
      return Ok(self.value(*elem, op));
    }
    let found = self.op(table.access(Access::Contains, source.reg, Some(key.reg)));
    self.guarded_read(found, *elem, mode, |b| b.op(op))
  }

  pub(super) fn contains(&mut self, source: Value, key: Value, span: Span) -> Result<Value> {
    match &source.ty {
      Ty::Dict(k, _) | Ty::Set(k, _) => {
        let key = self.coerce(key, Some(k), span)?;
        let table = self.table(&source.ty, span)?;
        self.validate_key(table.key, key.reg)?;
        Ok(self.value(
          Ty::Bool,
          table.access(Access::Contains, source.reg, Some(key.reg)),
        ))
      }
      Ty::Never => Ok(source),
      ty if ty.is_python() => self.python_contains(source, key, span),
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
      ty => Err(span.error(format!("membership requires a collection, found {ty}"))),
    }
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

  pub(super) fn update_table(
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
    let removal = if let Some(remove) = removal {
      let key = self.table(&source.ty, span)?.key;
      self.validate_key(key, remove.reg)?;
      Some((key, remove))
    } else {
      None
    };
    self.for_elements(&rows, elem, len, |b, row| {
      if let Some((kind, remove)) = removal {
        let key = if let Ty::Dict(k, _) = &source.ty {
          b.value((**k).clone(), Op::Field(row.reg, 0))
        } else {
          row.clone()
        };
        let same = match kind {
          Key::Static(_) => b.binary(Binary::Eq, key, remove, span)?.reg,
          Key::Parameter(tag) => b.op(Op::GenericKey(
            KeyOperation::Equal,
            tag,
            key.reg,
            Some(remove.reg),
          )),
        };
        b.emit(Inst::If(same, vec![Inst::Continue], vec![]));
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
        let second = b.lookup(large.clone(), key, ReadMode::Required, span)?;
        let equal = b.binary(Binary::Eq, first, second, span)?;
        b.emit(Inst::If(equal.reg, vec![], fail()));
      }
      Ok(())
    })
  }
}
