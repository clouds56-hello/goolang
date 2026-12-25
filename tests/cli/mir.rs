//! RFC 0303. Check the graph, the CLI and the code lowered from it.

use super::*;
use goolang::{
  Package,
  ir::{Inst, Op},
  mir::{self, Exit, Operation, Terminator, Type},
  types::Ty,
};

const CHOOSE: &str = r#"
pub fn choose(flag: bool, a: i32, b: i32) -> i32 {
  let x = if flag { a } else { b };
  x + 1
}
"#;

fn inspect(source: &str) -> mir::Program {
  let pkg = Package::single(source);
  let (ir, hir, mir) = pkg
    .check_with_mir()
    .unwrap_or_else(|e| panic!("{}", pkg.render(&e)));
  mir.verify().unwrap();
  let plain = pkg.check().unwrap();
  assert_eq!(
    serde_json::to_vec(&ir).unwrap(),
    serde_json::to_vec(&plain).unwrap()
  );
  assert_eq!(mir.entry, ir.entry);
  for decl in hir.functions {
    if let Some(id) = decl.linked_function {
      assert_eq!(mir.functions[id].name, ir.functions[id].name);
      assert_eq!(ir.functions[id].span, decl.span);
    }
  }
  mir
}

#[test]
fn multi_branches_only_when_the_selected_implementation_can_change() {
  let mir = inspect(
    r#"
    multi fn label(n: i32 | str) -> str { "common" }
    multi fn label(n: bool) -> str { "other" }
    pub fn known(x: i32 | str) -> str { label(x) }
    pub fn either(x: i32 | bool) -> str { label(x) }
    "#,
  )
  .to_string();
  let known = mir
    .split("fn known(")
    .nth(1)
    .unwrap()
    .split("\n}")
    .next()
    .unwrap();
  let either = mir
    .split("fn either(")
    .nth(1)
    .unwrap()
    .split("\n}")
    .next()
    .unwrap();
  assert_eq!(known.matches("call @label").count(), 1);
  assert!(!known.contains("branch"));
  assert_eq!(either.matches("call @label").count(), 2);
  assert!(either.contains("branch"));
}

#[test]
fn cli_displays_a_typed_join_and_exports_the_same_graph() {
  let dir = tempdir().unwrap();
  write(dir.path(), "choose.goo", CHOOSE);
  let mir = inspect(CHOOSE);
  let text = success(dir.path(), &["mir", "choose.goo"]);
  assert_eq!(text, mir.to_string());
  assert!(text.contains("branch %1, bb1, bb2"));
  assert!(text.contains("goto bb3(%2)"));
  assert!(text.contains("goto bb3(%3)"));
  assert!(text.contains("bb3(%4: i32):"));
  assert!(text.contains("add %4, %5"));
  assert!(!text.contains("copy"));
  let json = success(dir.path(), &["mir", "--json", "choose.goo"]);
  assert_eq!(json, serde_json::to_string_pretty(&mir).unwrap() + "\n");
  assert!(!json.contains("home"));
  write(dir.path(), "bad.goo", "fn main() { broken(); }");
  let bad = |action: &str| command(dir.path(), &[action, "bad.goo"]);
  let error = bad("mir");
  assert!(!error.status.success());
  assert_eq!(error.stderr, bad("check").stderr);
}

#[test]
fn public_contracts_preserve_the_goo_type_before_host_conversion() {
  let source = r#"
    #[transparent]
    enum Input { Text(str), Flag(bool) }
    pub fn echo(raw: Input) -> Input { raw }
    pub fn text(raw: str) -> Input { raw }
    pub fn digits(raw: str) -> bool { raw.isdigit() }
  "#;
  let mir = inspect(source).to_string();
  assert!(mir.contains("fn echo(%1: Input) -> Input"));
  assert!(mir.contains("fn text(%1: str) -> Input"));
  assert!(mir.contains("classify.isdigit %1"));
  let ir = Package::single(source).check().unwrap();
  let echo = ir.functions.iter().find(|f| f.name == "echo").unwrap();
  assert!(matches!(echo.result, Ty::Union(_)));
  assert_eq!(echo.params, std::slice::from_ref(&echo.result));

  let outer = inspect(
    r#"
    type R = Result<i32, str>;
    #[transparent]
    enum Wrapped { Value(R) }
    pub fn advance(Wrapped::Value(r): Wrapped) -> R { r! + 1 }
    "#,
  );
  let body = outer.listing(0);
  assert!(body.contains("fn advance(%1: Wrapped) -> Result<i32, str>"));
  assert!(body.contains("branch_result"));
  assert!(body.contains("propagate_err"));
  assert!(!body.contains("pack"));
}

#[test]
fn displaying_a_nullable_value_joins_both_cases_without_an_unset_path() {
  let graph = inspect("pub fn render(n: i32?) -> str { str(n) }");
  let text = graph.to_string();
  assert_eq!(text.matches("branch ").count(), 1, "{text}");
  assert!(!text.contains("inactive"));
  assert!(text.contains(": str):"), "{text}");
}

#[test]
fn malformed_ssa_is_rejected_before_lowering() {
  let graph = inspect(CHOOSE);
  let original = &graph.functions[0];
  let reject = |needle: &str, mutate: fn(&mut mir::Function)| {
    let mut f = original.clone();
    mutate(&mut f);
    let message = f.verify().expect_err(needle);
    assert!(message.contains(needle), "{message}");
  };
  reject("multiple definitions", |f| f.blocks[3].params[0] = 1);
  reject("missing definition", |f| f.blocks[3].params.clear());
  reject("does not dominate", |f| {
    let code = &mut f.blocks[3].instructions;
    code.swap(0, 1);
  });
  reject("does not dominate", |f| {
    let edge = f.blocks[1].terminator.edges_mut().next().unwrap();
    edge.args[0] = 4;
  });
  reject("type mismatch", |f| {
    let edge = f.blocks[1].terminator.edges_mut().next().unwrap();
    edge.args[0] = 1;
  });
  reject("supplies 0 arguments", |f| {
    f.blocks[1]
      .terminator
      .edges_mut()
      .next()
      .unwrap()
      .args
      .clear()
  });
  reject("unknown value", |f| {
    f.blocks[1].terminator.edges_mut().next().unwrap().args[0] = u32::MAX
  });
  reject("invalid edge", |f| {
    f.blocks[0].terminator.edges_mut().next().unwrap().target = usize::MAX
  });
  reject("branch condition", |f| f.values[1].ty = Type::Goo(Ty::Str));
  reject("expected bool", |f| f.result = Ty::Bool);
  let mut invalid = inspect("pub fn f(b: bool) -> i32 { if b { 4 } else { 5 } }");
  let f = &mut invalid.functions[0];
  let left = f.blocks[1].instructions[0].result.unwrap();
  f.blocks[2].terminator.edges_mut().next().unwrap().args[0] = left;
  assert!(invalid.verify().unwrap_err().contains("does not dominate"));
}

#[test]
fn only_live_loop_values_are_passed_to_the_header() {
  let mir = inspect(
    r#"
    pub fn sum_to(limit: i32) -> i32 {
      let mut i = 0;
      let mut total = 0;
      while i < limit {
        i += 1;
        total += i;
      }
      total
    }
  "#,
  );
  let f = &mir.functions[0];
  let before = f.blocks[0].terminator.edges().next().unwrap();
  let head = &f.blocks[before.target];
  assert_eq!(head.params.len(), 2);
  assert!(
    head
      .params
      .iter()
      .all(|&v| f.values[v as usize].ty == Type::Goo(Ty::I32))
  );
  let back = f
    .blocks
    .iter()
    .skip(1)
    .flat_map(|b| b.terminator.edges())
    .find(|e| e.target == before.target)
    .unwrap();
  assert_eq!(back.args.len(), 2);
  assert_ne!(before.args, back.args);
  assert!(!mir.to_string().contains("copy"));
}

#[test]
fn inspect_only_linked_bodies_but_check_unreachable_expressions() {
  let mir = inspect(
    r#"
    fn dropped() {}
    pub fn choose(flag: bool) -> i32 {
      if flag { return 2; }
      3
    }
    fn main() { let pair: (int, int) = { return; } + (1,); }
  "#,
  );
  assert_eq!(mir.functions.len(), 2);
  let choose = &mir.functions[0];
  assert!(choose.blocks[1..].iter().all(|b| b.params.is_empty()));
  let main = mir.listing(mir.entry.unwrap());
  assert!(!main.contains("const 1"));
  assert!(!main.contains("pack"));
}

#[test]
fn result_branches_distinguish_propagation_from_a_host_exception() {
  let mut mir = inspect(include_str!("../../site/examples/saved_result.goo"));
  let delayed = mir
    .functions
    .iter()
    .position(|f| f.name == "delayed")
    .unwrap();
  let listing = mir.listing(delayed);
  let at = |text: &str| listing.find(text).unwrap();
  assert!(at("call @read") < at("finished reading"));
  assert!(at("write") < at("branch_result"));
  assert!(listing.contains("propagate_err"));
  assert!(listing.contains("ok_payload"));
  let mapped = mir
    .functions
    .iter()
    .position(|f| f.name == "mapped")
    .unwrap();
  assert!(mir.listing(mapped).contains("forward_err"));
  let f = &mut mir.functions[delayed];
  let Terminator::BranchResult { err, ok, .. } = &mut f.blocks[0].terminator else {
    panic!()
  };
  std::mem::swap(err, ok);
  assert!(f.verify().is_err());

  let ordinary = inspect(
    r#"
    pub fn pair(x: i32) -> (i32, i32) { (1, x) }
    pub fn option(x: i32) -> i32? { x }
    pub fn checked(x: i32) -> Result<i32, i32> { Result::Err(x) }
  "#,
  );
  let text = ordinary.to_string();
  assert_eq!(text.matches(" = err ").count(), 1);
  assert_eq!(text.matches(" = pack ").count(), 2);
}

#[test]
fn cleanup_paths_and_python_success_inputs_are_explicit() {
  let mut mir = inspect(include_str!("../../site/examples/context.goo"));
  let f = &mut mir.functions[0];
  assert!(
    f.blocks
      .iter()
      .any(|b| matches!(b.terminator, Terminator::EnterPython { .. }))
  );
  let routes = f
    .blocks
    .iter()
    .find_map(|b| match &b.terminator {
      Terminator::ExitPython(routes) => Some(routes),
      _ => None,
    })
    .unwrap();
  for reason in [Exit::Normal, Exit::Return, Exit::Unwind] {
    assert!(routes.iter().any(|r| r.reason == reason));
  }
  let (normal, unwind) = f
    .blocks
    .iter()
    .find_map(|b| match &b.terminator {
      Terminator::Invoke { normal, unwind, .. } if f.blocks[normal.target].input.is_some() => {
        Some((normal.target, unwind.target))
      }
      _ => None,
    })
    .unwrap();
  let v = f.blocks[normal].input.unwrap();
  f.blocks[unwind].instructions.push(mir::Instruction {
    result: None,
    operation: Operation::Write(v),
  });
  assert!(f.verify().unwrap_err().contains("does not dominate"));

  let catch = inspect(
    r#"
    use python::{PyObject, operator};
    pub fn attempt(f: PyObject) -> Result<i32, PyObject> = operator::call;
  "#,
  );
  assert!(catch.to_string().contains("catch_python"));
  let cleanup = inspect(
    r#"
    struct Scope {}
    impl Scope { fn enter(self) {} fn exit(self) {} }
    pub fn run() { with (Scope {}) {} }
  "#,
  );
  assert!(cleanup.to_string().contains("resume normal"));
  let status = inspect(include_str!("../../site/examples/context_outcomes.goo")).to_string();
  assert!(status.contains("forward_err"));
  assert!(status.contains("call @Batch::finish"));
  assert!(!status.contains("resume normal"));
  let guarded = inspect(
    r#"
    pub fn read(settings: dict<str, str>, key: str) -> Result<int, KeyError | ValueError> {
      int(settings[key]).#try(KeyError | ValueError)
    }
  "#,
  )
  .to_string();
  assert!(guarded.contains("invoke dict.index"));
  assert!(guarded.contains("catch KeyError | ValueError"));
  assert!(guarded.contains("unwind caller"));
}

#[test]
fn exception_properties_use_the_typed_payload_without_testing_the_union_tag() {
  let text = inspect(
    "pub fn info(e: KeyError | ValueError) -> (str, str, str) { (e.name, e.message, str(e)) }",
  )
  .to_string();
  assert!(text.contains(": Exception = field[1]"));
  assert!(!text.contains("word = field[1]"));
  assert!(!text.contains("field[0]"));
  assert!(!text.contains("branch "));
  assert_eq!(text.matches("exception_name").count(), 1);
  assert_eq!(text.matches("exception_message").count(), 2);
}

#[test]
fn mutable_function_aliases_resolve_by_definition_and_stop_at_a_merge() {
  let source = r#"
    type R = Result<i32, str>;
    fn one() -> R { 1 }
    fn two() -> R { 2 }
    pub fn select(flag: bool) -> R {
      let mut f = one;
      let a = f()!;
      f = two;
      let b = f()!;
      if flag { f = one; }
      a + b + f()!
    }
  "#;
  let mir = inspect(source);
  let id = mir
    .functions
    .iter()
    .position(|f| f.name == "select")
    .unwrap();
  let listing = mir.listing(id);
  assert!(listing.contains("call @one()"));
  assert!(listing.contains("call @two()"));
  assert_eq!(listing.matches("call_indirect").count(), 1);
  let ir = Package::single(source).check().unwrap();
  assert_eq!(
    ir.functions[id]
      .body
      .iter()
      .filter(|i| matches!(i, Inst::Set(_, Op::Call(..))))
      .count(),
    2
  );
}

#[test]
fn many_sequential_branches_do_not_recurse_through_the_graph() {
  let mut source = String::from("pub fn walk(b: bool) -> i32 { let mut x = 0;");
  for _ in 0..1200 {
    source.push_str("if b { x += 1; }");
  }
  source.push_str("x }");
  let mir = inspect(&source);
  assert!(mir.functions[0].blocks.len() > 2000);
}
