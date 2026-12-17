//! The same helper formats a nominal type inside collections, as a field
//! of another value and at a top-level print or interpolation site.

use super::*;

impl Builder<'_, '_> {
  pub(in crate::check) fn display_body(&mut self, ty: &Ty, span: Span) -> Result<()> {
    let input = self.new_reg();
    match ty {
      Ty::Struct(name, args) => {
        let definition = &self.env.structs[name.as_str()];
        let fields = generated::fields(args, definition.iter().map(|(_, ty)| ty), span)?;
        let label = name.rsplit("::").next().unwrap();
        let text = self.display_fields(input, label, &fields, Some(definition), span)?;
        self.emit(Inst::Return(text));
      }
      Ty::Enum(name, args) => {
        let tag = self.op(Op::Field(input, 0));
        let label = name.rsplit("::").next().unwrap();
        for (i, (variant, fields)) in self.env.enums[name.as_str()].iter().enumerate() {
          let fields = generated::fields(args, fields, span)?;
          let case = format!("{label}::{variant}");
          let index = self.op(Op::Int(i as i32));
          let active = self.op(Op::Binary(Binary::Eq, tag, index));
          let (body, ()) = self.region(|b| {
            let text = b.display_fields(input, &case, &fields, None, span)?;
            b.emit(Inst::Return(text));
            Ok(())
          })?;
          self.emit(Inst::If(active, body, vec![]));
        }
        self.emit(Inst::Trap("invalid enum tag"));
      }
      _ => unreachable!(),
    }
    Ok(())
  }

  fn display_fields(
    &mut self,
    input: Reg,
    label: &str,
    fields: &[Ty],
    record: Option<&[(String, Ty)]>,
    span: Span,
  ) -> Result<Reg> {
    if fields.is_empty() {
      let text = if record.is_some() {
        format!("{label} {{}}")
      } else {
        label.to_owned()
      };
      return Ok(self.op(Op::Str(text)));
    }
    // The prefix of each field includes its punctuation. Charging each
    // part before joining includes the type name and closing delimiter.
    let count = self.op(Op::Int(2 * fields.len() as i32 + 1));
    let parts = self.parts(count, "");
    for (i, ty) in fields.iter().enumerate() {
      let mut prefix = if i == 0 {
        if record.is_some() {
          format!("{label} {{ ")
        } else {
          format!("{label}(")
        }
      } else {
        ", ".to_owned()
      };
      if let Some(names) = record {
        prefix.push_str(&names[i].0);
        prefix.push_str(": ");
      }
      let prefix = self.op(Op::Str(prefix));
      self.push_part(&parts, prefix);
      let slot = i as u32 + u32::from(record.is_none());
      let field = self.value(ty.clone(), Op::Field(input, slot));
      let text = self.render_value(field, true, span).map_err(|err| {
        let field = match record {
          Some(names) => names[i].0.clone(),
          None => format!("#{}", i + 1),
        };
        err.help(format!(
          "`{label}` contains field `{field}` of type `{ty}`. Select a displayable field or format the value explicitly."
        ))
      })?;
      self.push_part(&parts, text.reg);
    }
    let end = if record.is_some() { " }" } else { ")" };
    let suffix = self.op(Op::Str(end.into()));
    self.push_part(&parts, suffix);
    Ok(self.join_parts(parts))
  }
}
