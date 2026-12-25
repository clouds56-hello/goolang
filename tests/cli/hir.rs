//! RFC 0296. Inspect the same check as ordinary code generation.

use super::*;
use goolang::{
  Package,
  hir::{Dispatch, Function, Node, Program},
};

fn inspect(source: &str) -> Program {
  let package = Package::single(source);
  let (ir, hir) = package
    .check_with_hir()
    .unwrap_or_else(|e| panic!("{}", package.render(&e)));
  let normal = package.check().unwrap();
  assert_eq!(
    serde_json::to_vec(&ir).unwrap(),
    serde_json::to_vec(&normal).unwrap()
  );
  for f in &hir.functions {
    if let Some(id) = f.linked_function {
      assert_eq!(ir.functions[id].span, f.span);
    }
  }
  hir
}

fn function<'a>(hir: &'a Program, name: &str) -> &'a Function {
  hir.functions.iter().find(|f| f.name == name).unwrap()
}

fn child(node: &Node) -> &Node {
  assert_eq!(node.children.len(), 1, "{node:?}");
  &node.children[0]
}

#[test]
fn multi_alternatives_keep_their_declarations_and_generic_arguments() {
  let hir = inspect(
    r#"
    multi fn select(n: i32) -> str { str(n) }
    multi fn select<T>(x: T) -> T { x }
    pub fn joined(v: i32 | bool) -> bool | str { select(v) }
    pub fn known(v: i32) -> str { select(v) }
    "#,
  );
  let call = child(&function(&hir, "joined").body);
  assert_eq!(call.dispatch, Some(Dispatch::Multi));
  assert_eq!(call.ty.as_deref(), Some("bool | str"));
  assert!(call.target.is_none());
  assert_eq!(call.alternatives.len(), 2);
  for target in &call.alternatives {
    let f = &hir.functions[target.declaration];
    assert_eq!(f.name, "select");
    assert!(f.linked_function.is_some());
    if f.params[0].ty == "T" {
      assert_eq!(target.type_arguments["T"], "bool");
    } else {
      assert_eq!(f.params[0].ty, "i32");
      assert!(target.type_arguments.is_empty());
    }
  }
  let plain = child(&function(&hir, "known").body);
  assert_eq!(plain.dispatch, Some(Dispatch::Function));
  assert!(plain.target.is_some() && plain.alternatives.is_empty());
}

#[test]
fn transparent_enum_inputs_keep_source_identity_in_hir() {
  let hir = inspect(
    r#"
    #[transparent]
    enum Input { Text(str), Flag(bool) }
    pub fn text(raw: str) -> Input { raw }
    pub fn read(item: Input) -> str {
      match item { Input::Text(s) => s, Input::Flag(b) => str(b) }
    }
    "#,
  );
  let text = function(&hir, "text");
  let payload = child(&text.body);
  assert_eq!(text.result, "Input");
  assert_eq!(payload.ty.as_deref(), Some("str"));
  assert_eq!(payload.coerced_to.as_deref(), Some("Input"));
  assert_eq!(function(&hir, "read").params[0].ty, "Input");
}

#[test]
fn inferred_results_expose_the_contract_and_only_lift_the_return_expression() {
  let hir = inspect(
    r#"
    fn first(x: i32?) { later(x)! + 1 }
    fn later(x: i32?) { x! }
    fn with_lambda() { let read = (x: i32?) => x!; }
    "#,
  );
  for name in ["first", "later"] {
    let f = function(&hir, name);
    assert_eq!(f.result, "Result<i32, NoneError>");
    assert!(!f.implicit_python_result);
    let expr = child(&f.body);
    assert_eq!(expr.ty.as_deref(), Some("i32"));
    assert_eq!(expr.coerced_to.as_deref(), Some(f.result.as_str()));
  }
  assert_eq!(function(&hir, "with_lambda").result, "None");
  let propagate = child(&function(&hir, "later").body);
  assert_eq!(propagate.kind, "Propagate");
  assert_eq!(propagate.label.as_deref(), Some("!"));
}

#[test]
fn with_exposes_each_selected_hook_without_changing_the_tail_type() {
  let hir = inspect(
    r#"
    struct Guard<E> { code: E }
    impl<E> Guard<E> {
      fn enter(self) -> E { self.code }
      #[protocol(exit)]
      fn finish(self, status: Result<(), E>) -> Result<(), str> {
        if status.is_err() { return Result::Err("failed"); }
      }
    }
    fn guard() -> Guard<i32> { Guard { code: 4 } }
    fn run() {
      with n = guard() { Result::Err(n) }
      5
    }
    "#,
  );
  let run = function(&hir, "run");
  assert_eq!(run.result, "Result<i32, str>");
  let [init, enter, block, exit] = run.body.children[0].children.as_slice() else {
    panic!("expected a manager, entry, body and exit");
  };
  for (node, name) in [
    (init, "guard"),
    (enter, "Guard::enter"),
    (exit, "Guard::finish"),
  ] {
    assert_eq!(node.dispatch, Some(Dispatch::Function));
    assert_eq!(
      hir.functions[node.target.as_ref().unwrap().declaration].name,
      name
    );
  }
  assert_eq!(enter.ty.as_deref(), Some("i32"));
  assert_eq!(exit.target.as_ref().unwrap().type_arguments["E"], "i32");
  assert_eq!(exit.label.as_deref(), Some("Result<None, i32>"));
  assert_eq!(exit.ty.as_deref(), Some("Result<None, str>"));
  assert_eq!(child(block).ty.as_deref(), Some("Result<None, i32>"));
  assert!(child(block).coerced_to.is_none());
}

#[test]
fn explicit_selectors_keep_the_source_and_their_chosen_declaration() {
  let hir = inspect(
    r#"
    struct V { n: i32 }
    impl V { fn read(self) -> i32 { self.n } }
    fn read(v: V) -> str { "free" }
    fn run(v: V) -> str {
      v.read();
      ::read(v);
      v.::read();
      v.main::read()
    }
    "#,
  );
  let body = &function(&hir, "run").body;
  let [method, prefix, dot, last] = body.children.as_slice() else {
    panic!("expected four calls");
  };
  assert_eq!(child(method).ty.as_deref(), Some("i32"));
  for (call, spelling) in [
    (child(prefix), "::read"),
    (child(dot), ".::read"),
    (last, ".main::read"),
  ] {
    assert_eq!(call.children[0].kind, "Selector");
    assert_eq!(call.children[0].label.as_deref(), Some(spelling));
    assert_eq!(call.ty.as_deref(), Some("str"));
    assert_eq!(
      hir.functions[call.target.as_ref().unwrap().declaration].name,
      "read"
    );
  }
}

#[test]
fn standard_call_labels_identify_builtins_and_respect_receiver_priority() {
  let hir = inspect(
    r#"
    use std::iter::sum as total;
    struct Batch { n: i32 }
    impl Batch { fn total(self) -> i32 { self.n } }
    fn run(b: Batch, xs: [i32]) -> i32 {
      b.total();
      xs.total();
      xs.::total();
      xs.std::iter::sum()
    }
    "#,
  );
  let body = &function(&hir, "run").body;
  let [method, alias, lexical, module] = body.children.as_slice() else {
    panic!("expected four calls");
  };
  assert!(child(method).target.is_some());
  assert!(child(method).label.is_none());
  for (call, spelling) in [
    (child(alias), "total"),
    (child(lexical), ".::total"),
    (module, ".std::iter::sum"),
  ] {
    assert_eq!(call.label.as_deref(), Some("std::iter::sum"));
    assert_eq!(call.children[0].label.as_deref(), Some(spelling));
    assert!(call.target.is_none());
  }
}

#[test]
fn addition_has_source_operands_types_and_dispatch() {
  let source = include_str!("../../rfcs/0296-typed-hir.md")
    .split_once("```rust\n")
    .unwrap()
    .1
    .split_once("```")
    .unwrap()
    .0;
  let hir = inspect(source);
  for (name, ty, dispatch) in [
    ("add", "PyObject", Dispatch::Python),
    ("add_integers", "int", Dispatch::Primitive),
    ("add_words", "i32", Dispatch::WrappingI32),
  ] {
    let f = function(&hir, name);
    assert_eq!(f.implicit_python_result, name == "add");
    assert_eq!(f.params[0].ty, if name == "add" { "dynamic" } else { ty });
    let addition = child(&f.body);
    assert_eq!(addition.kind, "Binary");
    assert_eq!(addition.label.as_deref(), Some("Add"));
    assert_eq!(addition.ty.as_deref(), Some(ty));
    assert_eq!(addition.dispatch, Some(dispatch));
    assert_eq!(&source[addition.span.start..addition.span.end], "a + b");
    for (node, label) in addition.children.iter().zip(["a", "b"]) {
      assert_eq!(node.label.as_deref(), Some(label));
      assert_eq!(node.ty.as_deref(), Some(ty));
    }
  }
}

#[test]
fn calls_keep_overloads_generics_and_unlinked_source_declarations() {
  let hir = inspect(
    r#"
    pub fn run(n: i32) -> i32 {
      let k = id(n + 1);
      choose(k)
    }
    multi fn choose(n: str) -> str { n }
    multi fn choose(n: i32) -> i32 { n }
    fn id<T>(item: T) -> T { item }
    fn unused(x: i32) -> i32 | str { x }
  "#,
  );
  let body = &function(&hir, "run").body;
  let init = child(&body.children[0]);
  let generic = init.target.as_ref().unwrap();
  assert_eq!(hir.functions[generic.declaration].name, "id");
  assert_eq!(generic.type_arguments["T"], "i32");
  assert_eq!(init.children[1].dispatch, Some(Dispatch::WrappingI32));
  let overload = body.children[1].target.as_ref().unwrap();
  let selected = &hir.functions[overload.declaration];
  assert_eq!(selected.signature, "fn choose(n: i32) -> i32");
  assert!(selected.linked_function.is_some());
  let unused = function(&hir, "unused");
  assert_eq!(unused.linked_function, None);
  let result = child(&unused.body);
  assert_eq!(result.ty.as_deref(), Some("i32"));
  assert_eq!(result.coerced_to.as_deref(), Some("i32 | str"));
}

#[test]
fn final_pass_keeps_inferred_contracts_protocol_calls_defaults_and_expansions() {
  let hir = inspect(
    r#"
    struct Point { x: i32 }
    impl Point {
      #[protocol(add)]
      fn shift(self, n: i32) -> Self { Self { x: self.x + n } }
    }
    macro twice($e) { $e + $e }
    fn move_point(a: Point, delta: i32 = 1) -> Point { a + delta }
    fn seen<K>(key: K) -> bool {
      let values: dict<_, bool> = {key: true};
      key in values
    }
    fn main() { println(2.seen(), #twice(3)); }
  "#,
  );
  let contract = hir
    .type_requirements
    .iter()
    .find(|c| c.name == "seen")
    .unwrap();
  let seen = &hir.functions[contract.function.unwrap()];
  assert_eq!(
    seen.signature,
    "fn seen<K>(key: K) -> bool where dict<K, bool>"
  );
  assert_eq!(contract.inferred, ["dict<K, bool>"]);
  assert!(contract.declared.is_empty());
  assert_eq!(seen.body.children[0].ty.as_deref(), Some("dict<K, bool>"));
  let move_point = function(&hir, "move_point");
  assert_eq!(
    move_point.params[1].default.as_ref().unwrap().ty.as_deref(),
    Some("i32")
  );
  let target = child(&move_point.body).target.as_ref().unwrap();
  assert_eq!(hir.functions[target.declaration].name, "Point::shift");
  let print = child(child(&function(&hir, "main").body));
  assert_eq!(
    print.children[1].target.as_ref().unwrap().type_arguments["K"],
    "i32"
  );
  let twice = &print.children[2];
  assert!(twice.expansion.is_some());
  assert_eq!(twice.children.len(), 2);
  assert!(
    twice
      .children
      .iter()
      .all(|n| n.ty.as_deref() == Some("i32"))
  );
}

#[test]
fn folded_tuples_indexed_places_and_specialized_arguments_keep_their_types() {
  let hir = inspect(
    r#"
    const COPIES: int = 2;
    fn tuple_sum() -> (i32, str, bool) { (1,) + ("x",) + (true,) }
    fn repeat() -> (i32, i32) { (1,) * COPIES }
    fn main() {
      let mut data: bytearray = b"abc";
      data[1] = 67;
      let text = b"".join([data, data.memoryview()]);
      let value = format(2, "03d");
    }
  "#,
  );
  let tuple = child(&function(&hir, "tuple_sum").body);
  assert_eq!(tuple.dispatch, Some(Dispatch::Concatenation));
  let pair = &tuple.children[0];
  assert_eq!(pair.dispatch, Some(Dispatch::Concatenation));
  assert_eq!(pair.ty.as_deref(), Some("(i32, str)"));
  assert!(pair.children.iter().all(|part| part.ty.is_some()));
  let repeat = child(&function(&hir, "repeat").body);
  assert_eq!(repeat.children[1].ty.as_deref(), Some("int"));
  let body = &function(&hir, "main").body;
  let index = &body.children[1].children[0];
  assert_eq!(index.ty.as_deref(), Some("i32"));
  assert_eq!(index.children[0].ty.as_deref(), Some("bytearray"));
  let parts = &child(&body.children[2]).children[1];
  assert!(parts.ty.is_some());
  assert!(parts.children.iter().all(|part| part.coerced_to.is_some()));
  let spec = &child(&body.children[3]).children[2];
  assert_eq!(spec.ty.as_deref(), Some("str"));
}

#[test]
fn identical_macro_spans_can_choose_different_call_types() {
  let hir = inspect(
    r#"
    macro duplicate($e) {
      {
        let x: i32 = $e;
        let y: int = $e;
        y
      }
    }
    fn id<T>(v: T) -> T { v }
    pub fn test() -> int { #duplicate(id(2)) }
  "#,
  );
  let block = child(&function(&hir, "test").body);
  let first = child(&block.children[0]);
  let second = child(&block.children[1]);
  assert_eq!(first.span, second.span);
  assert_eq!(first.target.as_ref().unwrap().type_arguments["T"], "i32");
  assert_eq!(second.target.as_ref().unwrap().type_arguments["T"], "int");
}

#[test]
fn package_inspection_is_independent_of_reachability_and_reports_check_errors() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  write(root, "Goo.toml", "[package]\nname='demo'\n");
  write(
    root,
    "src/main.goo",
    "use words::count; fn main() { println(count(1)); }",
  );
  write(
    root,
    "src/words.goo",
    "pub fn count(x: i32) -> i32 { x + 1 }",
  );
  let json: serde_json::Value = serde_json::from_str(&success(root, &["hir", "."])).unwrap();
  let files = json["files"].as_object().unwrap();
  assert_eq!(files.len(), 2);
  let functions = json["functions"].as_array().unwrap();
  assert_eq!(functions.len(), 2);
  assert_ne!(functions[0]["span"]["file"], functions[1]["span"]["file"]);
  let bad = Package::single("fn main() { let n: i32 = false; }");
  assert_eq!(bad.check().unwrap_err(), bad.check_with_hir().unwrap_err());
}
