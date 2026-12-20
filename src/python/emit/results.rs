//! Snapshot list and tuple results from a typed Python binding.
//! Only the field types that occur in a linked result need converters.
use super::*;

fn converter(ty: &Ty) -> String {
  format!("$result.{ty}")
}

impl Builder {
  pub(in crate::python) fn link_python_results(&mut self, caller: &Self) -> Result<()> {
    for ty in &caller.result_types {
      let name = converter(ty);
      if self.names.contains_key(&name) {
        continue;
      }
      let mut f = Builder::new(self.asm.version, &name, 1, 1, false);
      f.python_result(0, ty, &format!("expected {ty} in Python binding result"));
      f.asm.op(ReturnValue, 0);
      self.link_python_results(&f)?;
      self.define(&name, f.finish()?);
    }
    Ok(())
  }

  // The caller checked the exact built-in type. Freeze a list before
  // converting any children so a finalizer cannot move the next item.
  pub(super) fn convert_sequence(&mut self, value: Reg, ty: &Ty) {
    self.global("$len", true);
    self.load(value);
    self.asm.op(Call, 1);
    match ty {
      Ty::List(item) => {
        self.at_most((goo_runtime::MAX_SCALAR_BYTES / size_of::<u32>()) as i64);
        self.global("$list", true);
        if **item == Ty::PyObject {
          self.load(value);
        } else {
          self.result_types.insert(*item.clone());
          self.global("$map", true);
          self.global(&converter(item), false);
          self.global("$tuple", true);
          self.load(value);
          self.asm.op(Call, 1);
          self.asm.op(Call, 2);
        }
        self.asm.op(Call, 1);
      }
      Ty::Tuple(fields) => {
        self.int(fields.len() as i64);
        self.asm.op(CompareOp, EQ);
        let valid = self.asm.label();
        self.asm.jump(PopJumpIfTrue, valid);
        self.raise(
          "$TypeError",
          &format!("expected tuple of length {}", fields.len()),
        );
        self.asm.mark(valid);
        for (i, field) in fields.iter().enumerate() {
          self.result_types.insert(field.clone());
          self.global(&converter(field), true);
          self.field(value, i as u32);
          self.asm.op(Call, 1);
        }
        self.asm.op(BuildTuple, fields.len() as u32);
      }
      _ => unreachable!(),
    }
  }
}
