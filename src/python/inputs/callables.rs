//! The bytecode host can also receive opaque Goo closures returned by
//! this module. Never call Python equality or user indexing to test one.

use super::*;
use crate::ir::{Op, callables::Inputs as Adapters};
use std::collections::BTreeSet;

type Shapes = BTreeSet<(usize, usize)>;

pub(super) fn prepare(
  module: &mut Builder,
  program: &Program,
  adapters: Adapters,
) -> Result<BTreeMap<Ty, String>> {
  let mut helpers = BTreeMap::new();
  if adapters.is_empty() {
    return Ok(helpers);
  }
  let mut shapes = BTreeMap::new();
  for (ty, &id) in &adapters {
    // A Python function passed through an identity export is itself
    // returned as a Goo closure holding one reference.
    shapes.insert(ty.clone(), Shapes::from([(id, 2)]));
  }
  program.visit_ops(|op| {
    if let Op::Closure(id, captures) = op {
      let f = &program.functions[*id];
      let ty = Ty::function(f.params.clone(), f.result.clone());
      if let Some(targets) = shapes.get_mut(&ty) {
        targets.insert((*id, captures.len() + 1));
      }
    }
  });
  for (ty, id) in adapters {
    let name = format!("$input_callable{id}");
    let mut f = Builder::new(module.asm.version, &name, 1, 2, false);
    convert(&mut f, id, &shapes[&ty]);
    module.define(&name, f.finish()?);
    helpers.insert(ty, name);
  }
  Ok(helpers)
}

fn convert(f: &mut Builder, adapter: usize, shapes: &Shapes) {
  const WIDTH: u32 = 1;
  let python = f.asm.label();
  f.global("$type", true);
  f.load(INPUT);
  f.asm.op(Call, 1);
  f.global("$tuple", false);
  f.asm.op(IsOp, 0);
  f.asm.jump(PopJumpIfFalse, python);
  f.global("$len", true);
  f.load(INPUT);
  f.asm.op(Call, 1);
  f.asm.op(StoreFast, WIDTH);
  for (id, width) in shapes {
    let next = f.asm.label();
    f.load(WIDTH);
    f.int(*width as i64);
    f.asm.op(CompareOp, emit::EQ);
    f.asm.jump(PopJumpIfFalse, next);
    f.load(INPUT);
    f.int(0);
    f.asm.op(BinarySubscript, 0);
    f.global(&format!("$f{id}"), false);
    f.asm.op(IsOp, 0);
    f.asm.jump(PopJumpIfFalse, next);
    if *id == adapter {
      // A tuple with our adapter but an invalid captured callable
      // must still fail before defaults or the body can run.
      f.load(INPUT);
      f.int(1);
      f.asm.op(BinarySubscript, 0);
      f.asm.op(StoreFast, WIDTH);
      f.require_callable(WIDTH);
    }
    f.load(INPUT);
    f.asm.op(ReturnValue, 0);
    f.asm.mark(next);
  }
  f.asm.mark(python);
  f.require_callable(INPUT);
  f.global(&format!("$f{adapter}"), false);
  f.load(INPUT);
  f.asm.op(BuildTuple, 2);
  f.asm.op(ReturnValue, 0);
}
