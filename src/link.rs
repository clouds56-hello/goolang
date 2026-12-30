//! Assemble just the package functions reachable from entry points and the
//! public interface. Semantic checking has already visited every item.

use crate::{
  ir::{Code, Function, Inst, Op, Program, PythonDefaults, PythonOp},
  resolve::Environment,
  types::Ty,
};
use std::collections::BTreeSet;
mod locals;
pub(crate) use locals::{inputs, visit_inputs};
mod names;
pub(crate) mod placement;
mod results;
mod rows;
mod tail;
pub(crate) mod temporaries;

// Limit argument expansion in private calls. In particular, one wide
// member must not force an entire recursive group to grow that wide.
const MAX_EXPANDED_ARGS: usize = 16;

fn blocks(inst: &mut Inst, mut visit: impl FnMut(&mut Code)) {
  match inst {
    Inst::If(_, a, b)
    | Inst::Finally(a, b)
    | Inst::Catch {
      body: a,
      handler: b,
      ..
    } => {
      visit(a);
      visit(b);
    }
    Inst::Loop(body) | Inst::With(_, _, body) => visit(body),
    _ => (),
  }
}

fn walk(code: &mut [Inst], visit: &mut impl FnMut(&mut Inst)) {
  for inst in code {
    visit(inst);
    blocks(inst, |code| walk(code, visit));
  }
}

fn retain(code: &mut Code, keep: &impl Fn(&Inst) -> bool) {
  code.retain_mut(|inst| {
    if !keep(inst) {
      return false;
    }
    blocks(inst, |code| retain(code, keep));
    true
  });
}

fn targets(function: &mut Function, visit: &mut impl FnMut(&mut usize)) {
  for (_, formatter) in &mut function.python_error_formats {
    visit(formatter);
  }
  match &mut function.python_defaults {
    PythonDefaults::None => {}
    PythonDefaults::Initializers(items) => {
      for default in items {
        visit(&mut default.function);
      }
    }
    PythonDefaults::Bound { entry, .. } => visit(entry),
  }
  body_targets(&mut function.body, visit);
}

fn body_targets(body: &mut Code, mut visit: impl FnMut(&mut usize)) {
  walk(body, &mut |inst| match inst {
    Inst::Set(_, Op::Call(id, _) | Op::Closure(id, _)) => visit(id),
    Inst::Set(_, Op::Python(op)) => {
      if let PythonOp::Callback { adapter, .. } = &mut **op {
        visit(adapter);
      }
    }
    _ => {}
  });
}

fn reachable(program: &mut Program) -> (Vec<bool>, Vec<usize>) {
  // Traverse from the roots in signature order. A shared helper might
  // first have been requested while checking a dead declaration.
  let mut live = vec![false; program.functions.len()];
  let mut order = Vec::new();
  for (id, function) in program.functions.iter().enumerate() {
    if function.python_export() || Some(id) == program.entry {
      live[id] = true;
      order.push(id);
    }
  }
  if let Some(main) = program.entry
    && !program.functions[main].public
    && program.functions[main].name != "main"
  {
    // A sibling type or constant named main cannot change the order
    // in which the entry point and public functions request helpers.
    program.functions[main].name = "main".into();
    order.sort_by_key(|&id| &program.functions[id].name);
  }
  let mut next = 0;
  while let Some(&id) = order.get(next) {
    next += 1;
    targets(&mut program.functions[id], &mut |&mut callee| {
      if !live[callee] {
        live[callee] = true;
        order.push(callee);
      }
    });
  }
  (live, order)
}

// A type written as module::Class requires the same runtime class
// binding as a direct import. Generated operations can also use builtins.
// Keep dependencies used only by dead code out.
fn python_imports(function: &mut Function, imports: &mut BTreeSet<String>) {
  fn include(ty: &Ty, imports: &mut BTreeSet<String>) {
    if let Some(path) = ty.python_class() {
      imports.insert(path.to_string());
      // An iterator or mapping is one reference. Checks at a live
      // loop or lookup site introduce imports for its items.
      return;
    }
    for part in ty.parts() {
      include(part, imports);
    }
  }
  if function.python_export() {
    for param in &function.params {
      include(param, imports);
    }
  }
  walk(&mut function.body, &mut |inst| {
    if let Inst::Set(_, Op::Python(op)) = inst {
      match op.as_ref() {
        PythonOp::Checked { ty, .. }
        | PythonOp::Dictionary { ty, .. }
        | PythonOp::Matches { ty, .. } => include(ty, imports),
        PythonOp::Subclass { child, parent } => {
          imports.insert(child.clone());
          imports.insert(parent.clone());
        }
        PythonOp::Imported(path) => {
          imports.insert(path.clone());
        }
        _ => {}
      }
    }
  });
}

fn select(mut program: Program, order: Vec<usize>, declared: usize) -> (Program, Vec<usize>) {
  let mut ids = vec![0; program.functions.len()];
  let mut functions = Vec::with_capacity(order.len());
  let mut slots: Vec<_> = program.functions.into_iter().map(Some).collect();
  for id in order {
    let mut function = slots[id].take().unwrap();
    ids[id] = functions.len();
    if id >= declared {
      function.name.push_str(&ids[id].to_string());
    }
    functions.push(function);
  }
  let mut references = vec![0usize; functions.len()];
  for function in &mut functions {
    if let Some(imports) = &mut program.python_imports {
      python_imports(function, imports);
    }
    targets(function, &mut |id| {
      *id = ids[*id];
      references[*id] += 1;
    });
  }
  for contract in &mut program.type_requirements {
    contract.function = contract
      .function
      .and_then(|id| slots[id].is_none().then_some(ids[id]));
  }
  for class in program.python_classes.values_mut() {
    for method in class.methods.values_mut() {
      method.function = ids[method.function];
      if let Some(imports) = &mut program.python_imports {
        imports.extend(method.decorators.iter().cloned());
      }
    }
  }
  if let Some(imports) = &mut program.python_imports {
    imports.retain(|path| !path.starts_with(crate::ir::CLASS_PREFIX));
    imports.extend(program.python_classes.values().map(|c| c.base.clone()));
  }
  let linked = Program {
    python_classes: program.python_classes,
    functions,
    tiles: program.tiles,
    tile_specializations: program.tile_specializations,
    type_requirements: program.type_requirements,
    python_imports: program.python_imports,
    unannotated_function: program.unannotated_function,
    entry: program.entry.map(|id| ids[id]),
    constants: program.constants,
  };
  (linked, references)
}

/// Omit Python export initializers and error formatting from standalone
/// programs. An embedded Python callback still needs its own converters.
pub(crate) fn full_arity(program: &Program) -> std::borrow::Cow<'_, Program> {
  use std::borrow::Cow;
  if program
    .functions
    .iter()
    .all(|f| f.python_defaults.is_empty() && (!f.public || f.python_error_formats.is_empty()))
  {
    return Cow::Borrowed(program);
  }
  let mut program = program.clone();
  for f in &mut program.functions {
    if f.python_method && !f.public {
      // The embedded interpreter still calls class methods through Python.
      continue;
    }
    f.python_defaults = PythonDefaults::None;
    if f.public {
      f.python_error_formats.clear();
    }
  }
  let (live, _) = reachable(&mut program);
  let order = (0..live.len()).filter(|&i| live[i]).collect();
  Cow::Owned(select(program, order, live.len()).0)
}

pub(crate) fn link(
  mut program: Program,
  env: &Environment<'_>,
  hir: Option<&mut crate::hir::Program>,
  mir: Option<&mut crate::mir::Program>,
) -> Result<Program, crate::Diagnostic> {
  let declared = env.functions.len();
  let (live, order) = reachable(&mut program);
  // Keep source declarations in signature order, followed by helpers
  // in order of discovery. Only linked IDs belong in their debug names.
  let mut selected = names::declarations(&mut program, env, &live);
  if let Some(hir) = hir {
    for (linked, &source) in selected.iter().enumerate() {
      hir.functions[source].linked_function = Some(linked);
    }
  }
  selected.extend(order.into_iter().filter(|&id| id >= declared));
  let (mut linked, references) = select(program, selected, declared);
  crate::mir::lower(&mut linked, mir)?;
  rows::lower(&mut linked, &references);
  tail::lower(&mut linked);
  results::identify(&mut linked);
  for func in &mut linked.functions {
    locals::compact(func);
  }
  Ok(linked)
}

#[cfg(test)]
mod tests {
  use crate::Package;

  #[test]
  fn follow_calls_and_escaping_closures_and_drop_unreachable_cycles() {
    let p = Package::single(
      "
      fn a() { b(); }
      fn b() { a(); }
      pub fn choose(b: bool) -> (i32) => i32 {
        if b { increment } else { x => x - 1 }
      }
      fn increment(x: i32) -> i32 { x + 1 }
      fn main() { println(choose(true)(1)); }
    ",
    )
    .check()
    .unwrap();
    assert_eq!(p.functions.len(), 4);
    assert_eq!(p.entry, Some(2));
    assert_eq!(p.functions[0].name, "choose");
    assert_eq!(p.functions[1].name, "increment");
  }

  #[test]
  fn generated_names_use_linked_ids_outside_the_source_namespace() {
    let program = Package::single(
      "
      pub fn lambda2(x: i32) -> i32 { x + 2 }
      fn main() {
        let inc = (x: i32) => x + 1;
        println(inc(39).lambda2());
      }
      ",
    )
    .check()
    .unwrap();
    let names: Vec<_> = program.functions.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(names, ["lambda2", "main", "$lambda2"]);
    assert!(program.functions[0].public);
    assert_eq!(program.entry, Some(1));
  }

  #[test]
  fn tail_groups_keep_source_arities_and_limit_argument_expansion() {
    for width in [super::MAX_EXPANDED_ARGS, super::MAX_EXPANDED_ARGS + 1] {
      let params = (0..width)
        .map(|i| format!("x{i}: i32"))
        .collect::<Vec<_>>()
        .join(", ");
      let args = vec!["0"; width].join(", ");
      let source = format!(
        "
        pub fn enter() -> i32 {{ visit({args}) }}
        fn visit({params}) -> i32 {{ if x0 == 0 {{ 0 }} else {{ enter() }} }}
        "
      );
      let program = Package::single(&source).check().unwrap();
      assert_eq!(program.functions[0].params.len(), 0);
      assert_eq!(program.functions[1].params.len(), width);
      let worker = program
        .functions
        .iter()
        .find(|f| f.name.starts_with("$tail_group"));
      assert_eq!(worker.is_some(), width == super::MAX_EXPANDED_ARGS);
    }
  }

  #[test]
  fn a_tail_dispatcher_cannot_share_a_declared_name() {
    let program = Package::single(
      "
      fn even(n: i32) -> bool { n == 0 || odd(n - 1) }
      fn odd(n: i32) -> bool { n != 0 && even(n - 1) }
      pub fn tail_group_3(n: i32) -> bool { even(n) }
      ",
    )
    .check()
    .unwrap();
    assert_eq!(program.functions[2].name, "tail_group_3");
    assert!(program.functions[2].public);
    assert_eq!(program.functions[3].name, "$tail_group3");
    assert!(!program.functions[3].public);
  }
}
