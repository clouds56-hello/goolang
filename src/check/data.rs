use super::*;
use crate::resolve::{MemberAccess, unique};
use crate::types::{Substitution, infer, substitute};

impl Value {
  pub(super) fn sequence_length(&self) -> Op {
    match &self.ty {
      Ty::Tuple(fields) => Op::Int(fields.len() as i32),
      Ty::Str => Op::StrLength(self.reg),
      _ => Op::Length(self.reg),
    }
  }
}

pub(super) enum ReadMode {
  Required,
  Optional,
  Fallback(Reg),
}

pub(super) enum Selection<'p> {
  PythonAttribute(Ty),
  Interface(usize, Ty),
  Field(u32, Ty),
  Property(super::operators::OperatorMethod),
  Exception(fn(Reg) -> Op),
  Method(calls::Targets<'p>),
  Sequence(Sequence, Ty),
  Numeric(Operation, Ty),
}

// A free function can supply a missing dot call, but a plain field
// read can only select data or an actual bound method.
pub(super) enum MemberSite<'a> {
  Read(&'a [Type]),
  Call,
}

fn missing_field(subject: impl std::fmt::Display, name: &Ident) -> Diagnostic {
  name
    .span
    .error(format!("no field `{}` on {subject}", name.value))
}

pub(super) fn constructed(
  path: &TypePath,
  template: &Ty,
  bindings: &Substitution,
  span: Span,
) -> Result<Ty> {
  let ty = substitute(template, bindings, span)?.ok_or_else(|| {
    if let Some((_, ty)) = path
      .args
      .iter()
      .enumerate()
      .find(|(i, _)| !bindings.contains_key(i))
    {
      return calls::missing_type(ty.span);
    }
    span
      .error(format!(
        "cannot infer all type arguments of {}",
        path.name.value
      ))
      .help("Provide explicit type arguments with `::<...>` or add an annotation.")
  })?;
  ty.validate(false, span)?;
  Ok(ty)
}

impl<'p> Builder<'p, '_> {
  // A constructor has two sets of parameters. First express the original
  // definition's fields in the alias's parameters. Then infer those
  // parameters from the context and arguments of this particular call.
  fn constructor_types(
    &self,
    path: &TypePath,
    template: &Ty,
    slots: usize,
    expected: Option<&Ty>,
  ) -> Result<(Substitution, Substitution)> {
    let definition = template
      .constructor_arguments()
      .expect("constructor template");
    Ok((
      definition,
      self.owner_bindings(path, template, slots, expected)?,
    ))
  }

  pub(super) fn owner_bindings(
    &self,
    path: &TypePath,
    template: &Ty,
    slots: usize,
    expected: Option<&Ty>,
  ) -> Result<Substitution> {
    if path.args.is_empty() {
      return Ok(context::result_bindings(template, expected, None));
    }
    let mut bound = self.type_arguments(&path.name, &path.args, slots)?;
    if bound.len() < slots {
      for (index, ty) in context::result_bindings(template, expected, Some(&bound)) {
        bound.entry(index).or_insert(ty);
      }
    }
    Ok(bound)
  }

  fn constructor_arg(
    &mut self,
    expr: &Expr,
    field_ty: &Ty,
    definition: &Substitution,
    bindings: &mut Substitution,
    partial: bool,
  ) -> Result<Reg> {
    let ty = substitute(field_ty, definition, expr.span)?
      .ok_or_else(|| expr.span.error("unresolved field arguments"))?;
    Ok(
      self
        .constructor_value(expr, &ty, bindings, partial, None, None)?
        .reg,
    )
  }

  pub(super) fn constructor_value(
    &mut self,
    expr: &Expr,
    ty: &Ty,
    bindings: &mut Substitution,
    partial: bool,
    update: Option<&Ident>,
    selected: Option<Hint<'_>>,
  ) -> Result<Value> {
    let hint = substitute(ty, bindings, expr.span)?;
    if let Some(hint) = &hint {
      hint.validate(false, expr.span)?;
    }
    let shape = if partial && hint.is_none() {
      related::Preview::new(self).partial_argument(ty, expr, bindings)
    } else {
      None
    };
    let context = shape
      .as_ref()
      .map_or(Hint::Value(hint.as_ref()), Hint::data);
    let value = self.literal_item(
      expr,
      context,
      selected.filter(|_| context.known().is_none()),
    )?;
    if value.ty != Ty::Never && hint.is_none() && !infer(ty, &value.ty, bindings) {
      if let Some(name) = update {
        return Err(
          expr
            .span
            .error(format!(
              "expected a compatible `{}` base, found {}",
              name.value, value.ty
            ))
            .help("Use the same struct and type arguments for the update and its base."),
        );
      }
      return Err(
        expr
          .span
          .error(format!("expected {ty}, found {}", value.ty)),
      );
    }
    Ok(value)
  }

  pub(super) fn variant_info(&self, ty: &Ident, variant: &Ident) -> Result<(Ty, usize, Vec<Ty>)> {
    let Some(resolved) = self.env.lookup_type(ty) else {
      return Err(self.env.unknown_item(ty, "enum"));
    };
    let name = match resolved {
      Ty::Enum(name, _) => name.as_str(),
      _ if resolved.present_members().is_some() => "Option",
      _ => return Err(self.env.unknown_item(ty, "enum")),
    };
    let variants = &self.env.enums[name];
    let (idx, (_, fields)) = variants
      .iter()
      .enumerate()
      .find(|(_, (n, _))| n == &variant.value)
      .ok_or_else(|| {
        variant
          .span
          .error(format!("no variant `{}` on {name}", variant.value))
      })?;
    Ok((resolved.clone(), idx, fields.clone()))
  }

  pub(super) fn variant(
    &mut self,
    path: &TypePath,
    variant: &Ident,
    args: &[Expr],
    expected: Option<&Ty>,
    span: Span,
  ) -> Result<Value> {
    let (kind, index, types) = self
      .variant_info(&path.name, variant)
      .map_err(|e| self.env.suggest_module_function(e, &path.name, variant))?;
    if types.len() != args.len() {
      return Err(span.error(format!(
        "expected {} variant fields, found {}",
        types.len(),
        args.len()
      )));
    }
    let (kind, slots) = self.env.expression_template(path, &kind)?;
    let (definition_args, mut bound) = self.constructor_types(path, &kind, slots, expected)?;
    if self.env.transparent.get(&kind).is_some() {
      let payload = if let [expr] = args {
        let ty = substitute(&types[0], &definition_args, span)?
          .ok_or_else(|| span.error("unresolved transparent variant field"))?;
        self.constructor_value(
          expr,
          &ty,
          &mut bound,
          self.partial_types(&path.args),
          None,
          None,
        )?
      } else {
        self.unit()
      };
      let target = constructed(path, &kind, &bound, span)?;
      let repr = self.env.transparent.representation(&target, span)?.unwrap();
      return self.transparent_value(payload, &target, &repr, span);
    }
    if let Some(payload) = kind.present_type() {
      if let Some(target) = substitute(&kind, &bound, span)? {
        target.validate(false, span)?;
        return match args {
          [expr] => self.expr(expr, Some(&target)),
          _ => {
            let unit = self.unit();
            self.coerce(unit, Some(&target), span)
          }
        };
      }
      let Some(arg) = args.first() else {
        if path.args.is_empty() {
          return Ok(self.unit());
        }
        return Err(calls::missing_type(span));
      };
      let value = self.constructor_value(
        arg,
        &payload,
        &mut bound,
        self.partial_types(&path.args),
        None,
        None,
      )?;
      let target = constructed(path, &kind, &bound, span)?;
      return self.coerce(value, Some(&target), span);
    }
    let mut fields = vec![self.op(Op::Int(index as i32))];
    let partial = self.partial_types(&path.args);
    for (arg, ty) in args.iter().zip(&types) {
      fields.push(self.constructor_arg(arg, ty, &definition_args, &mut bound, partial)?);
    }
    Ok(self.value(constructed(path, &kind, &bound, span)?, Op::Pack(fields)))
  }

  pub(super) fn record(
    &mut self,
    path: &TypePath,
    fields: &[(Ident, Expr)],
    base: Option<&Expr>,
    expected: Option<&Ty>,
  ) -> Result<Value> {
    let name = &path.name;
    let Some(ty @ Ty::Struct(key, _)) = self.env.lookup_type(name) else {
      return Err(self.env.unknown_item(name, "struct"));
    };
    if self.env.resources.contains_key(key.as_str()) {
      return Err(name.span.error(format!(
        "native type `{key}` cannot be constructed with a record literal"
      )));
    }
    unique(fields.iter().map(|(n, _)| n), "field")?;
    let (ty, slots) = self.env.expression_template(path, ty)?;
    let ty = ty.as_ref();
    let (definition_args, mut bound) = self.constructor_types(path, ty, slots, expected)?;
    let partial = self.partial_types(&path.args);
    if (bound.is_empty() || partial)
      && ty.has_param()
      && let Some(base) = base
    {
      for (index, arg) in self.update_arguments(ty, base) {
        bound.entry(index).or_insert(arg);
      }
    }
    let definition = &self.env.structs[key.as_str()];
    let mut result = vec![None; definition.len()];
    // Evaluate in source order. Pack in the order defined by the struct.
    for (position, (name, expr)) in fields.iter().enumerate() {
      let Some((i, (_, field_ty))) = definition
        .iter()
        .enumerate()
        .find(|(_, (n, _))| n == &name.value)
      else {
        return Err(name.span.error(format!(
          "unknown field `{}` on {}",
          name.value, path.name.value
        )));
      };
      let value = self.constructor_arg(expr, field_ty, &definition_args, &mut bound, partial);
      // A forgotten comma before `..base` looks like a range. Only suggest
      // an update when the failing bound actually names this record type.
      if let Err(error) = &value
        && base.is_none()
        && position + 1 == fields.len()
        && let ExprKind::Range(bounds) = &expr.value
        && !bounds.inclusive
        && error.span == bounds.end.span
        && let Some(Ty::Struct(owner, _)) = related::Preview::new(self).receiver(&bounds.end)
        && owner == *key
      {
        return Err(
          bounds
            .separator
            .error("expected `,` before a record update or an i32 range bound")
            .help("Write `field: value, ..base` for an update. A range needs two i32 bounds."),
        );
      }
      result[i] = Some(value?);
    }
    if let Some(base) = base {
      // The base runs after every written field, even if no field is inherited.
      let original = self.constructor_value(base, ty, &mut bound, partial, Some(name), None)?;
      if original.ty == Ty::Never || fields.is_empty() {
        return Ok(original);
      }
      for (i, field) in result.iter_mut().enumerate() {
        if field.is_none() {
          *field = Some(self.op(Op::Field(original.reg, i as u32)));
        }
      }
    } else if let Some(i) = result.iter().position(Option::is_none) {
      return Err(name.span.error(format!(
        "missing field `{}` on {}",
        definition[i].0, name.value
      )));
    }
    Ok(self.value(
      constructed(path, ty, &bound, name.span)?,
      Op::Pack(result.into_iter().flatten().collect()),
    ))
  }

  // A projected value can borrow its consumer's type to complete a
  // literal. Leave union injection to the result of the lookup. Later
  // elements must use the actual type of the first one.
  pub(super) fn literal_item(
    &mut self,
    expr: &Expr,
    hint: Hint<'_>,
    selected: Option<Hint<'_>>,
  ) -> Result<Value> {
    match selected {
      Some(context) => self.lower_expr(expr, context, false),
      None => self.expr_at(expr, hint, false),
    }
  }

  pub(super) fn tuple(&mut self, expr: &Expr, hint: Hint<'_>) -> Result<Value> {
    let width = tuple_ops::pack_width(&expr.value).unwrap();
    if width == 0 {
      return Ok(self.unit());
    }
    let mut fields = vec![];
    let mut types = vec![];
    let mut size = TypeSize::default();
    for (index, expr) in tuple_ops::literal_fields(expr).enumerate() {
      let component = match hint {
        Hint::Value(Some(Ty::Tuple(ts))) => Hint::Value(ts.get(index)),
        Hint::Shape(Ty::Tuple(ts)) if ts.len() == width => Hint::data(&ts[index]),
        Hint::TupleItems(item) => Hint::data(item),
        _ => Hint::Value(None),
      };
      let selected = hint
        .selected(self, Selector::Field(index), expr)
        .or_else(|| hint.selected(self, Selector::Index, expr));
      let mut field = match hint {
        Hint::PythonLiteral(mode) => {
          let arg = self.python_literal_item(expr, mode, Column::Value)?;
          Value {
            reg: arg.reg,
            ty: arg.ty,
          }
        }
        _ => self.literal_item(expr, component, selected)?,
      };
      // A field that always exits can still occupy a typed position.
      if field.ty == Ty::Never
        && let Some(ty) = component.known()
      {
        field.ty = ty.clone();
      }
      fields.push(field.reg);
      size.include(&field.ty, expr.span)?;
      types.push(field.ty);
    }
    if matches!(hint, Hint::PythonLiteral(_)) && types.contains(&Ty::Never) {
      return Ok(Value::never());
    }
    Ok(self.value(Ty::Tuple(types), Op::Pack(fields)))
  }

  // A list element or dictionary value that exits provides no type
  // evidence. Until an item produces a value, an index result can
  // still supply context to a later literal.
  pub(super) fn collection_item(
    &mut self,
    item: &Expr,
    hint: Hint<'_>,
    elem: &mut Option<Ty>,
  ) -> Result<Reg> {
    let component = match (elem.as_ref(), hint) {
      (None, Hint::Shape(Ty::List(t))) => Hint::data(t),
      (ty, _) => Hint::Value(ty),
    };
    let selected = if elem.is_none() {
      hint.selected(self, Selector::Index, item)
    } else {
      None
    };
    let value = self.literal_item(item, component, selected)?;
    if value.ty != Ty::Never {
      *elem = Some(value.ty);
    }
    Ok(value.reg)
  }

  pub(super) fn list(&mut self, items: &[Expr], hint: Hint<'_>, span: Span) -> Result<Value> {
    let mut elem = match hint.known() {
      Some(Ty::List(t)) => Some(t.as_ref().clone()),
      None => self.literal_evidence(hint, items.iter()),
      _ => None,
    };
    let len = self.op(Op::Int(items.len() as i32));
    let list = self.op(Op::ListWithCapacity(len));
    for item in items {
      let reg = self.collection_item(item, hint, &mut elem)?;
      self.emit(Inst::Push(list, reg));
    }
    let elem = match elem {
      Some(elem) => elem,
      None if !items.is_empty() => Ty::Never,
      None => {
        return Err(
          span
            .error("cannot infer the element type of an empty list")
            .help("Use an annotation such as `let xs: [i32] = [];`."),
        );
      }
    };
    Ok(Value {
      reg: list,
      ty: Ty::list(elem),
    })
  }

  pub(super) fn field(
    &mut self,
    base: &Expr,
    name: &Ident,
    types: &[Type],
    hint: Hint<'_>,
  ) -> Result<Value> {
    let value = if types.is_empty()
      && let Ok(index) = name.value.parse::<usize>()
      && let Some(selection) = hint.selection(self, base, Selector::Field(index))
    {
      self.expr_at(base, selection, false)?
    } else if let Some(shape @ Ty::Tuple(_)) = text::part_shape(self, base, hint.known())
      && name.value.parse::<usize>().is_ok_and(|n| n < 3)
    {
      self.expr_at(base, Hint::Shape(&shape), false)?
    } else {
      self.expr(base, None)?
    };
    self.select_member(value, name, MemberSite::Read(types), hint)
  }

  pub(super) fn value_member(
    &self,
    ty: &Ty,
    name: &Ident,
    site: MemberSite<'_>,
  ) -> Result<Selection<'p>> {
    let types = match site {
      MemberSite::Read(types) => types,
      MemberSite::Call => &[],
    };
    // Reading an existing field must keep working even if a method has
    // the same name. Explicit type arguments can only select a method.
    if types.is_empty() {
      if ty.is_python() {
        let field = self.env.python.attribute(self.env.scopes, ty, name);
        return Ok(Selection::PythonAttribute(field.unwrap_or(Ty::PyObject)));
      }
      if let Some((slot, signature)) = self.required_method(ty, name)? {
        return Ok(Selection::Interface(slot, signature));
      }
      if let Some((i, field)) = self.lookup_field(ty, name)? {
        return Ok(Selection::Field(i as u32, field));
      }
      if let Some(property) = self.env.property(ty, name)? {
        return Ok(Selection::Property(property));
      }
      let field = match (ty, name.value.as_str()) {
        (_, "name") if ty.widens_exception_to(&Ty::EXCEPTION) => {
          Some(Selection::Exception(Op::ExceptionName))
        }
        (_, "message") if ty.widens_exception_to(&Ty::EXCEPTION) => {
          Some(Selection::Exception(Op::ExceptionMessage))
        }
        (Ty::Range, "start") => Some(Selection::Sequence(Sequence::Start, Ty::I32)),
        (Ty::Range, "stop") => Some(Selection::Sequence(Sequence::Stop, Ty::I32)),
        (Ty::Range, "step") => Some(Selection::Sequence(Sequence::Step, Ty::I32)),
        (Ty::MemoryView, "readonly") => Some(Selection::Sequence(Sequence::ReadOnly, Ty::Bool)),
        (_, property) => primitives::numeric_field(property).and_then(|op| {
          let result = Primitive::new(op, ty.scalar()?, None).result()?;
          Some(Selection::Numeric(op, result.into()))
        }),
      };
      if let Some(field) = field {
        return Ok(field);
      }
    }
    if let Some(targets) = self.method_targets(ty, name, types)? {
      return Ok(Selection::Method(targets));
    }
    if let Ty::Struct(key, _) | Ty::Enum(key, _) = ty
      && self
        .env
        .associated(key, name, MemberAccess::Qualified)?
        .is_some()
    {
      let member = &name.value;
      return Err(
        name
          .span
          .error(format!(
            "associated function `{member}` requires a type-qualified path"
          ))
          .help(format!("Use `Type::{member}` to refer to the function.")),
      );
    }
    if !types.is_empty() {
      return Err(name.span.error("a specialized method needs a call"));
    }
    let mut error = missing_field(self.type_label(ty), name);
    if matches!(site, MemberSite::Call) {
      error
        .message
        .push_str(" and no method or function in scope with that name");
      error = self
        .env
        .scopes
        .suggest_import(error, &name.value, |key| self.env.by_name.contains_key(key));
    }
    Err(error)
  }

  pub(super) fn select_member(
    &mut self,
    value: Value,
    name: &Ident,
    site: MemberSite<'_>,
    hint: Hint<'_>,
  ) -> Result<Value> {
    let (op, ty) = match self.value_member(&value.ty, name, site)? {
      Selection::PythonAttribute(ty) => return Ok(self.python_attribute(&value, name, ty)),
      Selection::Interface(slot, ty) => return self.bound_requirement(value, slot, ty, name.span),
      Selection::Field(i, ty) => (Op::Field(value.reg, i), ty),
      Selection::Property(method) => return method.emit(self, vec![value.reg]),
      Selection::Exception(property) => {
        let error = self.widen_exception(&value, &Ty::EXCEPTION);
        (property(error.reg), Ty::Str)
      }
      Selection::Sequence(op, ty) => (Op::Sequence(op, vec![value.reg]), ty),
      Selection::Numeric(op, _) => return self.primitive(op, value, None, name.span),
      Selection::Method(targets) => {
        return targets.value(self, name, Some(value), hint);
      }
    };
    Ok(self.value(ty, op))
  }

  pub(super) fn field_info(&self, subject: &Ty, name: &Ident) -> Result<(usize, Ty)> {
    self
      .lookup_field(subject, name)?
      .ok_or_else(|| missing_field(subject, name))
  }

  pub(super) fn lookup_field(&self, subject: &Ty, name: &Ident) -> Result<Option<(usize, Ty)>> {
    Ok(match subject {
      Ty::Struct(key, args) => self.env.structs[key.as_str()]
        .iter()
        .enumerate()
        .find(|(_, (n, _))| n == &name.value)
        .map(|(i, (_, t))| {
          let bound = args.iter().cloned().enumerate().collect();
          let ty = substitute(t, &bound, name.span)?
            .ok_or_else(|| name.span.error("unresolved struct arguments"))?;
          Ok((i, ty))
        })
        .transpose()?,
      Ty::Tuple(fields) => name
        .value
        .parse::<usize>()
        .ok()
        .and_then(|i| fields.get(i).cloned().map(|t| (i, t))),
      _ => None,
    })
  }

  // Only the successful path may read the row. A written fallback
  // has already run, even on a hit. Avoid packing an intermediate Option.
  pub(super) fn guarded_read(
    &mut self,
    valid: Reg,
    elem: Ty,
    mode: ReadMode,
    payload: impl FnOnce(&mut Self) -> Reg,
  ) -> Result<Value> {
    let ReadMode::Fallback(other) = mode else {
      return self.optional(valid, elem, |b| Ok(payload(b)));
    };
    let reg = self.new_reg();
    let (found, ()) = self.scoped(|b| {
      let item = payload(b);
      b.emit(Inst::Set(reg, Op::Copy(item)));
    });
    self.emit(Inst::If(
      valid,
      found,
      vec![Inst::Set(reg, Op::Copy(other))],
    ));
    Ok(Value { reg, ty: elem })
  }

  // Evaluate the payload only on the successful path and allocate one tag.
  pub(super) fn optional(
    &mut self,
    valid: Reg,
    elem: Ty,
    payload: impl FnOnce(&mut Self) -> Result<Reg>,
  ) -> Result<Value> {
    let reg = self.new_reg();
    let (some, ()) = self.region(|b| {
      let item = payload(b)?;
      let op = b.option_some(item, &elem);
      b.emit(Inst::Set(reg, op));
      Ok(())
    })?;
    let none = self.option_none(&elem);
    self.emit(Inst::If(valid, some, vec![Inst::Set(reg, none)]));
    Ok(Value {
      reg,
      ty: Ty::option(elem),
    })
  }

  pub(super) fn sequence(&mut self, value: &Value, span: Span) -> Result<(Ty, Reg)> {
    let elem = value
      .ty
      .checked_element(span)?
      .ok_or_else(|| span.error(format!("expected a sequence, found {}", value.ty)))?;
    Ok((elem.clone(), self.op(value.sequence_length())))
  }

  pub(super) fn element(&mut self, value: &Value, ty: Ty, index: Reg) -> Value {
    let op = match value.ty {
      Ty::Str => Op::StrIndex(value.reg, index),
      Ty::Tuple(ref fields) => Op::TupleIndex(value.reg, index, fields.len() as u32),
      Ty::Bytes | Ty::ByteArray => Op::ByteIndex(value.reg, index),
      Ty::Range => Op::Sequence(Sequence::RangeIndex, vec![value.reg, index]),
      Ty::MemoryView => Op::Sequence(Sequence::ViewIndex, vec![value.reg, index]),
      _ => Op::Index(value.reg, index),
    };
    self.value(ty, op)
  }
}
