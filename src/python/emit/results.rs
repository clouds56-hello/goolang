//! Check, share or snapshot containers at Python boundaries.
//! Only the field types that occur in linked code need converters.
use super::*;

impl Transfer {
  pub(in crate::python) fn converter(self, ty: &Ty) -> String {
    match self {
      Self::FromPython => format!("$result.{ty}"),
      Self::Key => format!("$key.{ty}"),
      Self::ToPython => format!("$snapshot.{ty}"),
      Self::Argument => format!("$argument.{ty}"),
    }
  }

  fn needs_conversion(self, ty: &Ty) -> bool {
    match self {
      Self::FromPython => *ty != Ty::PyObject,
      Self::Key => true,
      Self::Argument => match ty {
        Ty::List(_) | Ty::Tuple(_) => ty.parts().any(|part| self.needs_conversion(part)),
        Ty::Dict(..) => true,
        Ty::Union(_) => ty.has_python_union(),
        _ => false,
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
        Transfer::Key => {
          f.check_entry(0, ty, "key");
          f.load(0);
        }
        Transfer::ToPython => f.snapshot(0, ty),
        Transfer::Argument => f.shared_argument(0, ty),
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
    if self.contains_shared_dictionary(&arg.ty) {
      self.shared_argument(arg.reg, &arg.ty);
    } else if arg.ty.has_python_union() || matches!(arg.ty, Ty::Dict(..)) {
      self.snapshot(arg.reg, &arg.ty);
    } else {
      self.load(arg.reg);
    }
  }

  pub(in crate::python) fn contains_shared_dictionary(&self, ty: &Ty) -> bool {
    match ty {
      Ty::List(_) | Ty::Tuple(_) | Ty::Union(_) => {
        ty.parts().any(|t| self.contains_shared_dictionary(t))
      }
      _ => self.dictionaries.contains(ty),
    }
  }

  pub(in crate::python) fn shared_argument(&mut self, value: Reg, ty: &Ty) {
    if self.dictionaries.contains(ty) {
      self.bind_dictionary(value, ty);
      self.load(value);
    } else if let Ty::Union(members) = ty {
      self.untag(value, members, Transfer::Argument);
    } else if matches!(ty, Ty::Dict(..)) {
      self.snapshot(value, ty);
    } else {
      // Match the native host's aggregate conversion. Concrete checks
      // bind dictionaries made by a generic function even inside a list.
      self.convert_sequence(value, ty, Transfer::Argument);
    }
  }

  pub(super) fn box_python_value(&mut self, arg: &crate::ir::PythonArg) {
    if Transfer::ToPython.needs_conversion(&arg.ty) && !arg.ty.boxes_shared_dictionary() {
      self.snapshot(arg.reg, &arg.ty);
    } else {
      self.python_argument(arg);
    }
  }

  // Removing an option or union tag must preserve the caller's choice
  // between a live argument and a callback's independent snapshot.
  fn untag(&mut self, value: Reg, members: &[Ty], way: Transfer) {
    let done = self.asm.label();
    for (tag, member) in members.iter().enumerate() {
      if !way.needs_conversion(member)
        || (!member.checked_python_value()
          && !member.has_python_union()
          && !self.contains_shared_dictionary(member))
      {
        continue;
      }
      let next = self.asm.label();
      self.field(value, 0);
      self.int(tag as i64);
      self.asm.op(CompareOp, EQ);
      self.asm.jump(PopJumpIfFalse, next);
      self.result_types.insert((way, member.clone()));
      self.global(&way.converter(member), true);
      self.field(value, 1);
      self.asm.op(Call, 1);
      self.asm.jump(JumpForward, done);
      self.asm.mark(next);
    }
    self.field(value, 1);
    self.asm.mark(done);
  }

  fn snapshot(&mut self, value: Reg, ty: &Ty) {
    if let Ty::Union(members) = ty {
      self.untag(value, members, Transfer::ToPython);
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

  pub(super) fn check_range_field(&mut self, value: Reg) {
    let field = self.code.locals;
    self.code.locals += 1;
    for name in ["start", "stop", "step"] {
      self.load(value);
      self.attr(name);
      self.asm.op(StoreFast, field);
      self.check_i32(field);
    }
    self.global("$len", true);
    self.load(value);
    self.asm.op(Call, 1);
    self.at_most(i32::MAX.into());
  }

  // Preserve the visible octets and the read-only flag. A multidimensional
  // view or a different element format has no matching Goo representation.
  pub(super) fn checked_view_field(&mut self, value: Reg) {
    for name in ["ndim", "format"] {
      self.load(value);
      self.attr(name);
      if name == "ndim" {
        self.int(1);
      } else {
        self.text("B");
      }
      self.asm.op(CompareOp, EQ);
      let valid = self.asm.label();
      self.asm.jump(PopJumpIfTrue, valid);
      self.raise(
        "$TypeError",
        "expected a one-dimensional unsigned byte view",
      );
      self.asm.mark(valid);
    }
    self.check_byte_length(value);
    self.snapshot(value, &Ty::MemoryView);
  }

  // The caller checked the exact built-in type on input. A Goo
  // result already has the declared shape and needs only a copy.
  pub(super) fn convert_sequence(&mut self, value: Reg, ty: &Ty, way: Transfer) {
    if way == Transfer::FromPython {
      self.global("$len", true);
      self.load(value);
      self.asm.op(Call, 1);
      match ty {
        Ty::List(_) | Ty::Dict(..) | Ty::Set(..) => {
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
      Ty::List(_) | Ty::Dict(..) | Ty::Set(..) => {
        let (constructor, item, way) = match ty {
          Ty::List(item) => ("$list", (**item).clone(), way),
          Ty::Dict(..) => ("$dict", Ty::tuple(ty.parts().cloned().collect()), way),
          Ty::Set(key, frozen) => (
            if *frozen { "$frozenset" } else { "$set" },
            (**key).clone(),
            Transfer::Key,
          ),
          _ => unreachable!(),
        };
        if way == Transfer::FromPython && self.dictionaries.contains(ty) {
          // Freeze the source entries before checking them. The typed
          // constructor validates both fields and stores Python values.
          self.global(&dictionaries::class_name(ty), true);
          self.global("$tuple", true);
          self.dictionary_items(value);
          self.asm.op(Call, 1);
          self.asm.op(Call, 1);
          return;
        }
        self.global(constructor, true);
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
