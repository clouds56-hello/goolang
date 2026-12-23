//! Snapshot containers at Python boundaries.
//! Only the field types that occur in linked code need converters.
use super::*;

impl Transfer {
  fn converter(self, ty: &Ty) -> String {
    match self {
      Self::FromPython => format!("$result.{ty}"),
      Self::ToPython => format!("$snapshot.{ty}"),
      Self::Argument => format!("$argument.{ty}"),
    }
  }

  fn needs_conversion(self, ty: &Ty) -> bool {
    match self {
      Self::FromPython => *ty != Ty::PyObject,
      Self::Argument => match ty {
        Ty::List(_) | Ty::Tuple(_) => ty.parts().any(|part| self.needs_conversion(part)),
        _ => ty.shared_dictionary(),
      },
      Self::ToPython => match ty {
        Ty::List(_) | Ty::Dict(..) | Ty::Set(_, false) | Ty::ByteArray | Ty::MemoryView => true,
        Ty::Union(_) => ty.has_python_union(),
        Ty::Tuple(fields) => fields.iter().any(|field| self.needs_conversion(field)),
        _ => false,
      },
    }
  }
}

impl Builder {
  pub(in crate::python) fn link_python_results(&mut self, caller: &Self) -> Result<()> {
    for &(way, ref ty) in &caller.result_types {
      let name = way.converter(ty);
      if self.names.contains_key(&name) {
        continue;
      }
      let mut f = Builder::new(self.asm.version, &name, 1, 1, false);
      f.dictionaries = self.dictionaries.clone();
      match way {
        Transfer::FromPython => {
          f.python_result(0, ty, &format!("expected {ty} in Python container"));
        }
        Transfer::ToPython => f.snapshot(0, ty),
        Transfer::Argument => f.share_dictionaries(0, ty),
      }
      f.asm.op(ReturnValue, 0);
      self.link_python_results(&f)?;
      self.define(&name, f.finish()?);
    }
    Ok(())
  }

  // Copy mutable fields even when the value was captured.
  pub(in crate::python) fn snapshot_result(&mut self, ty: &Ty) {
    if Transfer::ToPython.needs_conversion(ty) {
      let slot = self.code.locals;
      self.code.locals += 1;
      self.asm.op(StoreFast, slot);
      self.snapshot(slot, ty);
    }
  }

  pub(super) fn python_argument(&mut self, arg: &crate::ir::PythonArg) {
    if arg.ty.has_python_union() || (matches!(arg.ty, Ty::Dict(..)) && !arg.ty.shared_dictionary())
    {
      self.snapshot(arg.reg, &arg.ty);
    } else if self.contains_shared_dictionary(&arg.ty) {
      self.share_dictionaries(arg.reg, &arg.ty);
    } else {
      self.load(arg.reg);
    }
  }

  pub(in crate::python) fn contains_shared_dictionary(&self, ty: &Ty) -> bool {
    !self.dictionaries.is_empty() && Transfer::Argument.needs_conversion(ty)
  }

  pub(in crate::python) fn share_dictionaries(&mut self, value: Reg, ty: &Ty) {
    if matches!(ty, Ty::Dict(..)) {
      self.bind_dictionary(value, ty);
      self.load(value);
    } else {
      // Match the native host's aggregate conversion. Concrete checks
      // bind dictionaries made by a generic function even inside a list.
      self.convert_sequence(value, ty, Transfer::Argument);
    }
  }

  pub(super) fn box_python_value(&mut self, arg: &crate::ir::PythonArg) {
    if Transfer::ToPython.needs_conversion(&arg.ty) && !arg.ty.shared_dictionary() {
      self.snapshot(arg.reg, &arg.ty);
    } else {
      self.python_argument(arg);
    }
  }

  fn snapshot(&mut self, value: Reg, ty: &Ty) {
    if let Ty::Union(members) = ty {
      let done = self.asm.label();
      for (tag, member) in members.iter().enumerate() {
        if !Transfer::ToPython.needs_conversion(member)
          || (!member.checked_python_value() && !member.has_python_union())
        {
          continue;
        }
        let next = self.asm.label();
        self.field(value, 0);
        self.int(tag as i64);
        self.asm.op(CompareOp, EQ);
        self.asm.jump(PopJumpIfFalse, next);
        self
          .result_types
          .insert((Transfer::ToPython, member.clone()));
        self.global(&Transfer::ToPython.converter(member), true);
        self.field(value, 1);
        self.asm.op(Call, 1);
        self.asm.jump(JumpForward, done);
        self.asm.mark(next);
      }
      self.field(value, 1);
      self.asm.mark(done);
    } else if *ty == Ty::MemoryView {
      // A view may expose a mutable Goo buffer. Copy only its visible
      // bytes, preserving writability as in the native converter.
      self.global("$memoryview", true);
      self.load(value);
      self.attr("readonly");
      let writable = self.asm.label();
      let copy = self.asm.label();
      self.asm.jump(PopJumpIfFalse, writable);
      self.global("$bytes", true);
      self.asm.jump(JumpForward, copy);
      self.asm.mark(writable);
      self.global("$bytearray", true);
      self.asm.mark(copy);
      self.load(value);
      self.asm.op(Call, 1);
      self.asm.op(Call, 1);
    } else if matches!(ty, Ty::ByteArray | Ty::Set(_, false)) {
      self.global(
        if *ty == Ty::ByteArray {
          "$bytearray"
        } else {
          "$set"
        },
        true,
      );
      self.load(value);
      self.asm.op(Call, 1);
    } else {
      self.convert_sequence(value, ty, Transfer::ToPython);
    }
  }

  // The caller checked the exact built-in type on input. A Goo
  // result already has the declared shape and needs only a copy.
  pub(super) fn convert_sequence(&mut self, value: Reg, ty: &Ty, way: Transfer) {
    if way == Transfer::FromPython {
      self.global("$len", true);
      self.load(value);
      self.asm.op(Call, 1);
      match ty {
        Ty::List(_) | Ty::Dict(..) => {
          self.at_most((goo_runtime::MAX_SCALAR_BYTES / size_of::<u32>()) as i64)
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
        }
        _ => unreachable!(),
      }
    }
    match ty {
      Ty::List(_) | Ty::Dict(..) => {
        let (constructor, item) = match ty {
          Ty::List(item) => ("$list", (**item).clone()),
          Ty::Dict(..) => ("$dict", Ty::tuple(ty.parts().cloned().collect())),
          _ => unreachable!(),
        };
        if way == Transfer::FromPython && self.dictionaries.contains(ty) {
          self.global(&dictionaries::class_name(ty), true);
        } else {
          self.global(constructor, true);
        }
        if way.needs_conversion(&item) {
          // Freeze the entries before checking any children. The
          // pair converter validates each key before its value.
          self.global("$map", true);
          self.global(&way.converter(&item), false);
          self.result_types.insert((way, item));
          self.global("$tuple", true);
          if way == Transfer::ToPython && self.dictionaries.contains(ty) {
            self.checked_entries(value);
          } else if matches!(ty, Ty::Dict(..)) {
            self.dictionary_items(value);
          } else {
            self.load(value);
          }
          self.asm.op(Call, 1);
          self.asm.op(Call, 2);
        } else {
          self.load(value);
        }
        self.asm.op(Call, 1);
      }
      Ty::Tuple(fields) => {
        for (i, field) in fields.iter().enumerate() {
          if way.needs_conversion(field) {
            self.result_types.insert((way, field.clone()));
            self.global(&way.converter(field), true);
            self.field(value, i as u32);
            self.asm.op(Call, 1);
          } else {
            self.field(value, i as u32);
          }
        }
        self.asm.op(BuildTuple, fields.len() as u32);
      }
      _ => unreachable!(),
    }
  }
}
