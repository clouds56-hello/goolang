use super::*;
use crate::resolve::unique;

impl Builder<'_, '_> {
    pub(super) fn variant_info(&self, ty: &Ident, variant: &Ident) -> Result<(Ty, usize, Vec<Ty>)> {
        let Some(resolved @ Ty::Enum(name)) = self.env.types.get(&ty.value) else {
            return Err(ty.span.error(format!("unknown enum `{}`", ty.value)));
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
        ty: &Ident,
        variant: &Ident,
        args: &[Expr],
        span: Span,
    ) -> Result<Value> {
        let (kind, index, types) = self.variant_info(ty, variant)?;
        if types.len() != args.len() {
            return Err(span.error(format!(
                "expected {} variant fields, found {}",
                types.len(),
                args.len()
            )));
        }
        let mut fields = vec![self.op(Op::Int(index as i32))];
        for (arg, ty) in args.iter().zip(&types) {
            fields.push(self.expr(arg, Some(ty))?.reg);
        }
        Ok(self.value(kind, Op::Pack(fields)))
    }

    pub(super) fn record(&mut self, name: &Ident, fields: &[(Ident, Expr)]) -> Result<Value> {
        let Some(ty @ Ty::Struct(key)) = self.env.types.get(&name.value) else {
            return Err(name.span.error(format!("unknown struct `{}`", name.value)));
        };
        unique(fields.iter().map(|(n, _)| n), "field")?;
        let definition = &self.env.structs[key];
        let mut result = vec![None; definition.len()];
        // Evaluate in source order. Pack in the order defined by the struct.
        for (name, expr) in fields {
            let Some((i, (_, field_ty))) = definition
                .iter()
                .enumerate()
                .find(|(_, (n, _))| n == &name.value)
            else {
                return Err(name
                    .span
                    .error(format!("unknown field `{}` on {ty}", name.value)));
            };
            result[i] = Some(self.expr(expr, Some(field_ty))?.reg);
        }
        if let Some(i) = result.iter().position(Option::is_none) {
            return Err(name
                .span
                .error(format!("missing field `{}` on {ty}", definition[i].0)));
        }
        Ok(self.value(ty.clone(), Op::Pack(result.into_iter().flatten().collect())))
    }

    pub(super) fn tuple(&mut self, items: &[Expr], expected: Option<&Ty>) -> Result<Value> {
        if items.is_empty() {
            return Ok(self.unit());
        }
        let mut fields = vec![];
        let mut types = vec![];
        for (index, expr) in items.iter().enumerate() {
            let hint = match expected {
                Some(Ty::Tuple(ts)) => ts.get(index),
                _ => None,
            };
            let field = self.expr(expr, hint)?;
            fields.push(field.reg);
            types.push(field.ty);
        }
        Ok(self.value(Ty::Tuple(types), Op::Pack(fields)))
    }

    pub(super) fn list(
        &mut self,
        items: &[Expr],
        expected: Option<&Ty>,
        span: Span,
    ) -> Result<Value> {
        let mut elem = match expected {
            Some(Ty::List(t)) => Some(t.as_ref().clone()),
            _ => None,
        };
        let len = self.op(Op::Int(items.len() as i32));
        let list = self.op(Op::ListWithCapacity(len));
        for item in items {
            let v = self.expr(item, elem.as_ref())?;
            elem = Some(v.ty);
            self.emit(Inst::Push(list, v.reg));
        }
        let elem = elem.ok_or_else(|| {
            span.error("cannot infer the element type of an empty list")
                .help("Use an annotation such as `let xs: [i32] = [];`.")
        })?;
        Ok(Value {
            reg: list,
            ty: Ty::list(elem),
        })
    }

    pub(super) fn field(&mut self, base: &Expr, name: &Ident) -> Result<Value> {
        let value = self.expr(base, None)?;
        let (i, ty) = match &value.ty {
            Ty::Struct(key) => self.env.structs[key]
                .iter()
                .enumerate()
                .find(|(_, (n, _))| n == &name.value)
                .map(|(i, (_, t))| (i, t)),
            Ty::Tuple(fields) => name
                .value
                .parse::<usize>()
                .ok()
                .and_then(|i| fields.get(i).map(|t| (i, t))),
            _ => None,
        }
        .ok_or_else(|| {
            name.span
                .error(format!("no field `{}` on {}", name.value, value.ty))
        })?;
        Ok(self.value(ty.clone(), Op::Field(value.reg, i as u32)))
    }

    pub(super) fn sequence(&mut self, value: &Value, span: Span) -> Result<(Ty, Reg)> {
        match &value.ty {
            Ty::List(t) => Ok(((**t).clone(), self.op(Op::Length(value.reg)))),
            Ty::Str => Ok((Ty::Str, self.op(Op::StrLength(value.reg)))),
            t => Err(span.error(format!("expected a list or string, found {t}"))),
        }
    }

    pub(super) fn element(&mut self, value: &Value, ty: Ty, index: Reg) -> Value {
        let op = if value.ty == Ty::Str {
            Op::StrIndex(value.reg, index)
        } else {
            Op::Index(value.reg, index)
        };
        self.value(ty, op)
    }
}
