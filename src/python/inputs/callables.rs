//! The bytecode host can also receive opaque Goo closures returned by
//! this module. Never call Python equality or user indexing to test one.

use super::*;
use crate::ir::{
  Op,
  callables::{Inputs as Adapters, optional},
};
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
  let exports = program.functions.iter().filter(|f| f.public && !f.kernel);
  for ty in exports.clone().flat_map(|f| &f.params) {
    let Some((function, tag)) = optional(ty) else {
      continue;
    };
    let Some(inner) = helpers.get(function) else {
      continue;
    };
    if helpers.contains_key(ty) {
      continue;
    }
    let tagged = exports.clone().any(|f| contains(f.python_result().0, ty));
    let name = format!("{inner}_optional");
    let mut f = Builder::new(
      module.asm.version,
      &name,
      1,
      if tagged { 3 } else { 1 },
      false,
    );
    convert_optional(&mut f, inner, i64::from(tag), tagged);
    module.define(&name, f.finish()?);
    helpers.insert(ty.clone(), name);
  }
  Ok(helpers)
}

fn contains(result: &Ty, target: &Ty) -> bool {
  result == target
    || (!matches!(result, Ty::Function(..)) && result.parts().any(|part| contains(part, target)))
}

fn convert(f: &mut Builder, adapter: usize, shapes: &Shapes) {
  const WIDTH: u32 = 1;
  let python = f.asm.label();
  test_exact(f, INPUT, "$tuple");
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
    f.field(INPUT, 0);
    f.global(&format!("$f{id}"), false);
    f.asm.op(IsOp, 0);
    f.asm.jump(PopJumpIfFalse, next);
    if *id == adapter {
      // A tuple with our adapter but an invalid captured callable
      // must still fail before defaults or the body can run.
      f.field(INPUT, 1);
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

fn convert_optional(f: &mut Builder, inner: &str, tag: i64, tagged: bool) {
  let present = f.asm.label();
  f.load(INPUT);
  f.literal(Literal::None);
  f.asm.op(IsOp, 0);
  f.asm.jump(PopJumpIfFalse, present);
  f.int(1 - tag);
  f.literal(Literal::None);
  f.asm.op(BuildTuple, 2);
  f.asm.op(ReturnValue, 0);
  f.asm.mark(present);
  if tagged {
    unpack_returned(f, tag);
  }
  f.global(inner, true);
  f.load(INPUT);
  f.asm.op(Call, 1);
  f.int(tag);
  f.asm.op(Swap, 2);
  f.asm.op(BuildTuple, 2);
  f.asm.op(ReturnValue, 0);
}

// An optional Goo closure returned by this module already has a tag.
// Only unwrap exact pairs. The ordinary converter then verifies the
// closure's function and capture count before accepting the payload.
fn unpack_returned(f: &mut Builder, tag: i64) {
  const TAG: u32 = 1;
  const PAYLOAD: u32 = 2;
  let direct = f.asm.label();
  let present = f.asm.label();
  test_exact(f, INPUT, "$tuple");
  f.asm.jump(PopJumpIfFalse, direct);
  f.global("$len", true);
  f.load(INPUT);
  f.asm.op(Call, 1);
  f.int(2);
  f.asm.op(CompareOp, emit::EQ);
  f.asm.jump(PopJumpIfFalse, direct);
  f.field(INPUT, 0);
  f.asm.op(StoreFast, TAG);
  test(f, &Ty::Int, TAG);
  f.asm.jump(PopJumpIfFalse, direct);
  f.field(INPUT, 1);
  f.asm.op(StoreFast, PAYLOAD);
  f.load(TAG);
  f.int(tag);
  f.asm.op(CompareOp, emit::EQ);
  f.asm.jump(PopJumpIfTrue, present);
  f.load(TAG);
  f.int(1 - tag);
  f.asm.op(CompareOp, emit::EQ);
  f.asm.jump(PopJumpIfFalse, direct);
  f.load(PAYLOAD);
  f.literal(Literal::None);
  f.asm.op(IsOp, 0);
  f.asm.jump(PopJumpIfFalse, direct);
  f.load(INPUT);
  f.asm.op(ReturnValue, 0);
  f.asm.mark(present);
  test_exact(f, PAYLOAD, "$tuple");
  f.asm.jump(PopJumpIfFalse, direct);
  f.load(PAYLOAD);
  f.asm.op(StoreFast, INPUT);
  f.asm.mark(direct);
}
