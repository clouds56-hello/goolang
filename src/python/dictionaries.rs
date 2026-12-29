//! Both Python targets instantiate the same dict subclasses. Generate
//! their methods with the ordinary CPython emitter so an escaped object
//! remains usable even after the creating Goo call has finished.

use super::*;
use crate::ir::{PythonOp, Reg};
use std::collections::BTreeSet;

pub(crate) fn types(program: &Program, python_source: bool) -> BTreeSet<Ty> {
  fn include(ty: &Ty, types: &mut BTreeSet<Ty>) {
    if ty.shared_dictionary() && !types.insert(ty.clone()) {
      return;
    }
    for field in ty.parts() {
      include(field, types);
    }
  }
  let mut types = BTreeSet::new();
  // Attaching a Python callable adapter to an otherwise portable module
  // must not change the representation of unrelated public signatures.
  if python_source {
    for f in program.functions.iter().filter(|f| f.python_export()) {
      for ty in &f.params {
        include(ty, &mut types);
      }
      include(f.python_result().0, &mut types);
    }
  }
  program.visit_ops(|op| {
    let Op::Python(op) = op else { return };
    // An erased constructor can reach its first concrete use at a
    // Python argument. Include that contract even without a literal.
    match &**op {
      PythonOp::Dictionary { ty, .. }
      | PythonOp::Checked { ty, .. }
      | PythonOp::Matches { ty, .. } => include(ty, &mut types),
      PythonOp::BoxValue { value: arg, .. }
      | PythonOp::Index(_, arg)
      | PythonOp::Contains(_, arg)
      | PythonOp::Identical(_, arg)
      | PythonOp::SetAttribute(_, _, arg)
      | PythonOp::PushArgument { value: arg, .. }
      | PythonOp::MergeKeywords { value: arg, .. }
      | PythonOp::CallKeywords { mapping: arg, .. } => include(&arg.ty, &mut types),
      PythonOp::SetItem(_, key, value) => {
        include(&key.ty, &mut types);
        include(&value.ty, &mut types);
      }
      PythonOp::Binary(_, left, right) => {
        include(&left.ty, &mut types);
        include(&right.ty, &mut types);
      }
      PythonOp::Callback { defaults: args, .. } | PythonOp::Call { args, .. } => {
        for arg in args {
          include(&arg.ty, &mut types);
        }
      }
      _ => {}
    }
  });
  types
}

pub(crate) fn class_name(ty: &Ty) -> String {
  format!("$shared.{ty}")
}

const MUTABLE: &str = "collections.abc.MutableMapping";

// The native host loads only this small set of type definitions. Resolve
// the same builtin names as the surrounding module in a bytecode build.
pub(crate) fn runtime(version: Version, types: &BTreeSet<Ty>) -> Result<Vec<u8>> {
  let mut m = Builder::new(version, "<goo dictionaries>", 0, 0, true);
  for builtin in [
    "type",
    "str",
    "bool",
    "int",
    "float",
    "bytes",
    "bytearray",
    "memoryview",
    "range",
    "complex",
    "dict",
    "list",
    "tuple",
    "set",
    "frozenset",
    "len",
    "map",
    "issubclass",
    "isinstance",
    "TypeError",
    "ValueError",
    "OverflowError",
  ] {
    m.load_name(builtin);
    m.store_name(&format!("${builtin}"));
  }
  m.callable(|m| m.load_name("type"));
  m.literal(Literal::None);
  m.asm.op(Call, 1);
  m.store_name("$NoneType");
  fn bind(m: &mut Builder, ty: &Ty) {
    if let Ty::Exception(kind) = ty {
      m.load_name(kind.name());
      m.store_name(&format!("${}", kind.name()));
    } else if let Some(path) = ty.python_class() {
      m.require_import(path);
    } else {
      for field in ty.parts() {
        bind(m, field);
      }
    }
  }
  for ty in types {
    bind(&mut m, ty);
  }
  m.link_dictionaries(types)?;
  marshal::code_object(&m.finish()?)
}

impl Builder {
  pub(super) fn link_dictionaries(&mut self, types: &BTreeSet<Ty>) -> Result<()> {
    if types.is_empty() {
      return Ok(());
    }
    self.dictionaries = Rc::new(types.clone());
    self.load_name("zip");
    self.store_name("$zip");
    // Erased constructors cannot select an entry contract until
    // their first concrete use. Give them the same instance layout.
    self.start_dictionary("PendingDict");
    self.asm.op(BuildMap, 1);
    self.asm.op(Call, 3);
    self.store_name("$pending_dict");
    self.require_import(MUTABLE);
    let mut merge = Self::new(self.asm.version, "__ior__", 2, 2, false);
    merge.callable(|f| {
      f.load(0);
      f.attr("update");
    });
    merge.load(1);
    merge.asm.op(Call, 1);
    merge.asm.op(PopTop, 0);
    merge.load(0);
    merge.asm.op(ReturnValue, 0);
    self.define("$dict_merge", merge.finish()?);

    // A receiving process may have no Goo module or generated class.
    // Supply the item iterator separately so pickle can memoize the
    // empty dictionary before serializing aliases and cycles.
    self.require_import("builtins.iter");
    let mut reduce = Self::new(self.asm.version, "__reduce__", 1, 1, false);
    reduce.global("$dict", false);
    reduce.asm.op(BuildTuple, 0);
    reduce.literal(Literal::None);
    reduce.literal(Literal::None);
    reduce.global("$python.builtins.iter", true);
    reduce.dictionary_items(0);
    reduce.asm.op(Call, 1);
    reduce.asm.op(BuildTuple, 5);
    reduce.asm.op(ReturnValue, 0);
    self.define("$dict_reduce", reduce.finish()?);

    for ty in types {
      let Ty::Dict(key, value) = ty else {
        unreachable!()
      };
      let name = class_name(ty);
      for write in [true, false] {
        let method = if write { "__setitem__" } else { "__getitem__" };
        let mut f = Self::new(
          self.asm.version,
          method,
          if write { 3 } else { 2 },
          3,
          false,
        );
        f.dictionaries = self.dictionaries.clone();
        f.check_entry(1, key, "key");
        if !write {
          f.base_item(method, 2);
          f.asm.op(StoreFast, 2);
        }
        f.check_entry(2, value, "value");
        if write {
          if value.has_python_union() {
            f.shared_argument(2, value);
            f.asm.op(StoreFast, 2);
          }
          f.base_item(method, 3);
        } else {
          f.load(2);
        }
        f.asm.op(ReturnValue, 0);
        self.link_python_results(&f)?;
        self.define(&format!("{name}.{method}"), f.finish()?);
      }

      // MutableMapping's methods use subscription. The corresponding
      // dict methods can write straight into the hash table instead.
      self.start_dictionary("GooDict");
      self.text("__setitem__");
      self.load_name(&format!("{name}.__setitem__"));
      // Python reads the stored object. Goo may also need to rebuild
      // a union tag or take a checked snapshot of a mutable field.
      self.text(
        if (value.live_python_read() && !value.has_python_union()) || value.shared_dictionary() {
          "__getitem__"
        } else {
          "$read"
        },
      );
      self.load_name(&format!("{name}.__getitem__"));
      self.text("__ior__");
      self.load_name("$dict_merge");
      self.text("__reduce__");
      self.load_name("$dict_reduce");
      for (name, method) in [
        ("__init__", "update"),
        ("update", "update"),
        ("setdefault", "setdefault"),
      ] {
        self.text(name);
        self.load_name(&format!("$python.{MUTABLE}"));
        self.attr(method);
      }
      self.asm.op(BuildMap, 8);
      self.asm.op(Call, 3);
      self.store_name(&name);
    }
    Ok(())
  }

  fn start_dictionary(&mut self, name: &str) {
    self.callable(|m| m.load_name("$type"));
    self.text(name);
    self.load_name("$dict");
    self.asm.op(BuildTuple, 1);
    self.text("__slots__");
    self.asm.op(BuildTuple, 0);
  }

  // A shared table always stores the Python payload. Only Goo reads
  // rebuild union tags, including for nullable values in a list or tuple.
  pub(super) fn dictionary_entries(&mut self, ty: &Ty, load: impl FnOnce(&mut Self)) {
    if !ty.has_python_union() {
      return load(self);
    }
    let pair = Ty::tuple(ty.parts().cloned().collect());
    self.global("$map", true);
    self.global(&Transfer::Argument.converter(&pair), false);
    self.result_types.insert((Transfer::Argument, pair));
    load(self);
    self.asm.op(Call, 2);
  }

  pub(super) fn bind_dictionary(&mut self, slot: Reg, ty: &Ty) {
    self.global("$type", true);
    self.load(slot);
    self.asm.op(Call, 1);
    self.global("$pending_dict", false);
    self.asm.op(IsOp, 0);
    let ready = self.asm.label();
    self.asm.jump(PopJumpIfFalse, ready);
    self.global(&class_name(ty), false);
    self.load(slot);
    let id = self.name("__class__");
    self.asm.op(StoreAttr, id);
    let Ty::Dict(_, value) = ty else {
      unreachable!()
    };
    if value.has_python_union() || !value.live_python_read() {
      // Reinsert under the existing keys through the typed writer.
      // Even a raw Python values() view must see bound children, plain
      // union payloads and private snapshots of mutable Goo fields.
      self.callable(|f| {
        f.load(slot);
        f.attr("update");
      });
      self.dictionary_entries(ty, |f| f.dictionary_items(slot));
      self.asm.op(Call, 1);
      self.asm.op(PopTop, 0);
    }
    self.asm.mark(ready);
  }

  fn base_item(&mut self, method: &str, count: u32) {
    self.callable(|f| {
      f.global("$dict", false);
      f.attr(method);
    });
    for slot in 0..count {
      self.load(slot);
    }
    self.asm.op(Call, count);
  }

  pub(super) fn check_entry(&mut self, slot: u32, ty: &Ty, field: &str) {
    let message = format!("expected {ty} for dictionary {field}");
    self.python_result(slot, ty, &message);
    self.asm.op(StoreFast, slot);
    if field == "key" && *ty == Ty::Float {
      self.load(slot);
      self.load(slot);
      self.asm.op(CompareOp, emit::EQ);
      let ok = self.asm.label();
      self.asm.jump(PopJumpIfTrue, ok);
      self.raise("$ValueError", "NaN collection key");
      self.asm.mark(ok);
    }
  }

  pub(super) fn dictionary_reader(&mut self, source: Reg) {
    self.global("$getattr", true);
    self.load(source);
    self.text("$read");
    self.load(source);
    self.attr("__getitem__");
    self.asm.op(Call, 3);
  }

  // A Python dict_items view reads the hash table directly. Route Goo
  // iteration through the same checked lookup as a subscript instead.
  pub(super) fn checked_entries(&mut self, source: Reg) {
    if self.dictionaries.is_empty() {
      self.dictionary_items(source);
      return;
    }
    self.global("$zip", true);
    self.load(source);
    self.global("$map", true);
    self.dictionary_reader(source);
    self.load(source);
    self.asm.op(Call, 2);
    self.asm.op(Call, 2);
  }
}
