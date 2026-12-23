//! Validate at a Python entry point. Keep unchanged containers except
//! when a Python-hosted Goo dictionary needs its checked representation.
use super::*;
mod callables;

#[derive(Default)]
pub(super) struct Inputs {
  sequences: BTreeMap<Ty, String>,
  callables: BTreeMap<Ty, String>,
}

fn expected(ty: &Ty) -> Option<&'static str> {
  Some(match ty {
    Ty::I32 | Ty::Int => "$int",
    Ty::Float => "$float",
    Ty::Complex => "$complex",
    Ty::Bytes => "$bytes",
    Ty::ByteArray => "$bytearray",
    Ty::MemoryView => "$memoryview",
    Ty::Range => "$range",
    Ty::NoneType => "$NoneType",
    Ty::Dict(..) => "$dict",
    Ty::Set(_, false) => "$set",
    Ty::Set(_, true) => "$frozenset",
    Ty::List(_) => "$list",
    Ty::Tuple(_) => "$tuple",
    Ty::Bool => "$bool",
    Ty::Str => "$str",
    _ => return None,
  })
}

fn checked(ty: &Ty) -> bool {
  matches!(ty, Ty::Exception(_))
    || ty.python_class().is_some()
    || expected(ty).is_some()
    || matches!(ty, Ty::Union(_) if ty.has_python_union())
}

fn require_kind(f: &mut Builder, ty: &Ty, slot: u32) {
  require(f, ty, slot, &format!("expected {ty}"));
}

// Imported classes use the instance protocol. Scalar and collection
// checks require exact built-ins, including when nested in a snapshot.
pub(super) fn require(f: &mut Builder, ty: &Ty, slot: u32, message: &str) {
  if !checked(ty) {
    return;
  }
  test(f, ty, slot);
  let valid = f.asm.label();
  f.asm.jump(PopJumpIfTrue, valid);
  f.raise("$TypeError", message);
  f.asm.mark(valid);
}

pub(super) fn test(f: &mut Builder, ty: &Ty, slot: u32) {
  if let Ty::Exception(kind) = ty {
    // The actual class matters, even if __class__ is a property.
    f.global("$issubclass", true);
    f.global("$type", true);
    f.load(slot);
    f.asm.op(Call, 1);
    f.global(&format!("${}", kind.name()), false);
    f.asm.op(Call, 2);
  } else if let Some(path) = ty.python_class() {
    let class = format!("$python.{path}");
    // Test the actual metaclass, even when a non-class object
    // exposes a custom __class__ attribute.
    f.global("$issubclass", true);
    f.global("$type", true);
    f.global(&class, false);
    f.asm.op(Call, 1);
    f.global("$type", false);
    f.asm.op(Call, 2);
    let valid = f.asm.label();
    f.asm.jump(PopJumpIfTrue, valid);
    f.raise("$TypeError", &format!("expected a Python class at {path}"));
    f.asm.mark(valid);
    f.global("$isinstance", true);
    f.load(slot);
    f.global(&class, false);
    f.asm.op(Call, 2);
  } else if let Some(name) = expected(ty) {
    test_exact(f, slot, name);
  } else {
    unreachable!("a checked Python member has a kind or class");
  }
}

pub(super) fn test_exact(f: &mut Builder, slot: u32, name: &str) {
  f.global("$type", true);
  f.load(slot);
  f.asm.op(Call, 1);
  f.global(name, false);
  f.asm.op(IsOp, 0);
}

// Locals in a sequence checker. OUTPUT starts as INPUT. Write only
// into an independent list, including when reconstructing a tuple.
const INPUT: u32 = 0;
const OUTPUT: u32 = 1;
const LENGTH: u32 = 2;
const INDEX: u32 = 3;
const ITEM: u32 = 4;
const NEW: u32 = 5;

impl Inputs {
  pub(super) fn new(
    module: &mut Builder,
    program: &Program,
    adapters: crate::ir::callables::Inputs,
  ) -> Result<Self> {
    Ok(Self {
      callables: callables::prepare(module, program, adapters)?,
      ..Self::default()
    })
  }

  pub(super) fn prepare(&mut self, module: &mut Builder, types: &[Ty]) -> Result<()> {
    for ty in types {
      if self.sequences.contains_key(ty) {
        continue;
      }
      match ty {
        Ty::List(item) => self.prepare(module, std::slice::from_ref(item))?,
        Ty::Tuple(fields) => self.prepare(module, fields)?,
        Ty::Union(members) if ty.has_python_union() => {
          self.prepare(module, members)?;
          let name = format!("$sequence{}", self.sequences.len());
          let mut f = Builder::new(module.asm.version, &name, 1, 1, false);
          f.dictionaries = module.dictionaries.clone();
          if ty.checked_python_value() {
            f.union_input(INPUT, members, &format!("expected {ty}"), |f, member| {
              self.check(f, member, INPUT);
              f.load(INPUT);
            });
          } else {
            // A nullable Goo value with no external type discriminator
            // has just two arms. Select None before checking its payload.
            let absent = f.asm.label();
            let done = f.asm.label();
            f.load(INPUT);
            f.literal(Literal::None);
            f.asm.op(IsOp, 0);
            f.asm.jump(PopJumpIfTrue, absent);
            self.check(&mut f, &members[0], INPUT);
            f.int(0);
            f.asm.jump(JumpForward, done);
            f.asm.mark(absent);
            f.int(1);
            f.asm.mark(done);
            f.load(INPUT);
            f.asm.op(BuildTuple, 2);
          }
          f.asm.op(ReturnValue, 0);
          module.define(&name, f.finish()?);
          self.sequences.insert(ty.clone(), name);
          continue;
        }
        Ty::Dict(key, _) if **key == Ty::Str => {
          self.dictionary(module, ty)?;
          continue;
        }
        Ty::Dict(..) if module.dictionaries.contains(ty) => {
          // Bytecode can expose dictionaries with scalar keys beyond
          // str. Narrowing an integer key could collapse two entries.
          let name = format!("$sequence{}", self.sequences.len());
          let mut f = Builder::new(module.asm.version, &name, 1, 1, false);
          f.dictionaries = module.dictionaries.clone();
          f.python_result(INPUT, ty, &format!("expected {ty}"));
          f.asm.op(ReturnValue, 0);
          module.link_python_results(&f)?;
          module.define(&name, f.finish()?);
          self.sequences.insert(ty.clone(), name);
          continue;
        }
        _ => continue,
      }
      let name = format!("$sequence{}", self.sequences.len());
      let mut f = Builder::new(module.asm.version, &name, 1, 6, false);
      require_kind(&mut f, ty, INPUT);
      f.load(INPUT);
      f.asm.op(StoreFast, OUTPUT);
      f.global("$len", true);
      f.load(INPUT);
      f.asm.op(Call, 1);
      f.asm.op(StoreFast, LENGTH);
      match ty {
        Ty::List(item) if checked(item) => {
          self.list(module, &mut f, item);
        }
        Ty::Tuple(fields) => self.tuple(&mut f, fields),
        _ => {}
      }
      f.load(OUTPUT);
      f.asm.op(ReturnValue, 0);
      module.define(&name, f.finish()?);
      self.sequences.insert(ty.clone(), name);
    }
    Ok(())
  }

  // Validate the item pairs before narrowing. A Python-hosted package
  // can pass this value on to another Python function, so give a plain
  // input its own checked Goo table. A matching shared table stays live.
  fn dictionary(&mut self, module: &mut Builder, ty: &Ty) -> Result<()> {
    const ORIGINAL: u32 = 1;
    const CHECKED: u32 = 2;
    let entries = Ty::list(Ty::tuple(ty.parts().cloned().collect()));
    self.prepare(module, std::slice::from_ref(&entries))?;
    let name = format!("$sequence{}", self.sequences.len());
    let mut f = Builder::new(module.asm.version, &name, 1, 3, false);
    if module.dictionaries.contains(ty) {
      test_exact(&mut f, INPUT, &dictionaries::class_name(ty));
      let ordinary = f.asm.label();
      f.asm.jump(PopJumpIfFalse, ordinary);
      f.load(INPUT);
      f.asm.op(ReturnValue, 0);
      f.asm.mark(ordinary);
    }
    require_kind(&mut f, ty, INPUT);
    f.global("$list", true);
    f.dictionary_items(INPUT);
    f.asm.op(Call, 1);
    f.asm.op(StoreFast, ORIGINAL);
    f.load(ORIGINAL);
    f.asm.op(StoreFast, CHECKED);
    self.check(&mut f, &entries, CHECKED);
    if module.dictionaries.contains(ty) {
      f.global(&dictionaries::class_name(ty), true);
      f.dictionary_entries(ty, |f| f.load(CHECKED));
      module.link_python_results(&f)?;
    } else {
      f.load(ORIGINAL);
      f.load(CHECKED);
      f.asm.op(IsOp, 0);
      let changed = f.asm.label();
      f.asm.jump(PopJumpIfFalse, changed);
      f.load(INPUT);
      f.asm.op(ReturnValue, 0);
      f.asm.mark(changed);
      f.global("$dict", true);
      f.load(CHECKED);
    }
    f.asm.op(Call, 1);
    f.asm.op(ReturnValue, 0);
    module.define(&name, f.finish()?);
    self.sequences.insert(ty.clone(), name);
    Ok(())
  }

  pub(super) fn parameter(&self, f: &mut Builder, ty: &Ty, slot: u32, optional: bool) {
    let adapter = self.callables.get(ty);
    if adapter.is_none() && !checked(ty) {
      return;
    }
    let checked = f.asm.label();
    if optional {
      f.load(slot);
      f.literal(Literal::Ellipsis);
      f.asm.op(IsOp, 0);
      f.asm.jump(PopJumpIfTrue, checked);
    }
    if let Some(name) = adapter {
      f.global(name, true);
      f.load(slot);
      f.asm.op(Call, 1);
      f.asm.op(StoreFast, slot);
    } else {
      self.check(f, ty, slot);
    }
    f.asm.mark(checked);
  }

  fn check(&self, f: &mut Builder, ty: &Ty, slot: u32) {
    if let Some(name) = self.sequences.get(ty) {
      f.global(name, true);
      f.load(slot);
      f.asm.op(Call, 1);
    } else {
      require_kind(f, ty, slot);
      if *ty != Ty::I32 {
        return;
      }
      f.load(slot);
      f.wrap();
    }
    f.asm.op(StoreFast, slot);
  }

  fn list(&self, module: &mut Builder, f: &mut Builder, item: &Ty) {
    // For a homogeneous list of leaves, let CPython run the type scan
    // in C. map(is_, map(type, items), repeat(expected)) is lazy. It
    // never compares user values or calls a metaclass's equality hook.
    if expected(item).is_some() && !self.sequences.contains_key(item) {
      for path in ["_operator.is_", "itertools.repeat", "builtins.all"] {
        module.require_import(path);
      }
      f.global("$python.builtins.all", true);
      f.global("$map", true);
      f.global("$python._operator.is_", false);
      f.global("$map", true);
      f.global("$type", false);
      f.load(INPUT);
      f.asm.op(Call, 2);
      f.global("$python.itertools.repeat", true);
      f.global(expected(item).unwrap(), false);
      f.asm.op(Call, 1);
      f.asm.op(Call, 3);
      f.asm.op(Call, 1);
      let valid = f.asm.label();
      f.asm.jump(PopJumpIfTrue, valid);
      f.raise("$TypeError", &format!("expected {item}"));
      f.asm.mark(valid);
      if *item != Ty::I32 {
        return;
      }
    }
    let end = f.asm.label();
    if *item == Ty::I32 {
      let scan = f.asm.label();
      // All values are exact ints. A second generated loop is needed
      // only when at least one of them requires conversion.
      f.load(LENGTH);
      f.int(0);
      f.asm.op(CompareOp, emit::EQ);
      f.asm.jump(PopJumpIfTrue, end);
      for (name, bound, op, target) in [
        ("min", i32::MIN, emit::LT, scan),
        ("max", i32::MAX, emit::LE, end),
      ] {
        let path = format!("builtins.{name}");
        module.require_import(&path);
        f.global(&format!("$python.{path}"), true);
        f.load(INPUT);
        f.asm.op(Call, 1);
        f.int(bound.into());
        f.asm.op(CompareOp, op);
        f.asm.jump(PopJumpIfTrue, target);
      }
      f.asm.mark(scan);
    }
    f.int(0);
    f.asm.op(StoreFast, INDEX);
    let start = f.asm.label();
    f.asm.mark(start);
    f.load(INDEX);
    f.load(LENGTH);
    f.asm.op(CompareOp, emit::EQ);
    f.asm.jump(PopJumpIfTrue, end);
    self.field(f, item);
    f.load(INDEX);
    f.int(1);
    f.asm.op(BinaryOp, emit::ADD);
    f.asm.op(StoreFast, INDEX);
    f.asm.jump(JumpBackward, start);
    f.asm.mark(end);
  }

  fn tuple(&self, f: &mut Builder, fields: &[Ty]) {
    f.load(LENGTH);
    f.int(fields.len() as i64);
    f.asm.op(CompareOp, emit::EQ);
    let valid = f.asm.label();
    f.asm.jump(PopJumpIfTrue, valid);
    f.raise(
      "$TypeError",
      &format!("expected tuple of length {}", fields.len()),
    );
    f.asm.mark(valid);
    for (index, ty) in fields.iter().enumerate() {
      if !checked(ty) {
        continue;
      }
      f.int(index as i64);
      f.asm.op(StoreFast, INDEX);
      self.field(f, ty);
    }
    let unchanged = f.asm.label();
    f.load(INPUT);
    f.load(OUTPUT);
    f.asm.op(IsOp, 0);
    f.asm.jump(PopJumpIfTrue, unchanged);
    f.global("$tuple", true);
    f.load(OUTPUT);
    f.asm.op(Call, 1);
    f.asm.op(ReturnValue, 0);
    f.asm.mark(unchanged);
  }

  fn field(&self, f: &mut Builder, ty: &Ty) {
    f.load(INPUT);
    f.load(INDEX);
    f.asm.op(BinarySubscript, 0);
    f.asm.op(StoreFast, ITEM);
    let unchanged = f.asm.label();
    if *ty == Ty::I32 {
      // The common in-range case needs neither a wrapped integer nor
      // a container copy. Compare only after checking the exact type.
      require_kind(f, ty, ITEM);
      let wrap = f.asm.label();
      f.load(ITEM);
      f.int(i32::MIN.into());
      f.asm.op(CompareOp, emit::LT);
      f.asm.jump(PopJumpIfTrue, wrap);
      f.load(ITEM);
      f.int(i32::MAX.into());
      f.asm.op(CompareOp, emit::LE);
      f.asm.jump(PopJumpIfTrue, unchanged);
      f.asm.mark(wrap);
      f.load(ITEM);
      f.wrap();
      f.asm.op(StoreFast, NEW);
    } else if let Some(name) = self.sequences.get(ty) {
      f.global(name, true);
      f.load(ITEM);
      f.asm.op(Call, 1);
      f.asm.op(StoreFast, NEW);
      f.load(ITEM);
      f.load(NEW);
      f.asm.op(IsOp, 0);
      f.asm.jump(PopJumpIfTrue, unchanged);
    } else {
      require_kind(f, ty, ITEM);
      f.asm.mark(unchanged);
      return;
    }
    let copied = f.asm.label();
    f.load(OUTPUT);
    f.load(INPUT);
    f.asm.op(IsOp, 0);
    f.asm.jump(PopJumpIfFalse, copied);
    f.global("$list", true);
    f.load(INPUT);
    f.asm.op(Call, 1);
    f.asm.op(StoreFast, OUTPUT);
    f.asm.mark(copied);
    f.load(NEW);
    f.load(OUTPUT);
    f.load(INDEX);
    f.asm.op(StoreSubscript, 0);
    f.asm.mark(unchanged);
  }
}
