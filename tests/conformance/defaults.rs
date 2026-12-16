use super::{expect, run};

#[test]
fn default_parameters_guide() {
  super::expect_guide(include_str!("../../rfcs/0044-default-parameters.md"));
}

#[test]
fn generic_defaults_keep_literal_context_and_capture_earlier_inputs() {
  expect(
    r#"
    type Maybe<T> = Option<T>;
    struct Boxed<T> { value: T }
    fn empty<T>(xs: [T] = []) -> [T] { xs }
    fn clone_or<T>(x: T, alt: Maybe<T> = Maybe::None, boxed: Boxed<T> = Boxed { value: x }) -> T {
      alt.unwrap_or(boxed.value)
    }
    fn factory<T>(value: T, make: () => T = () => value) -> () => T { make }
    fn apply<T, U>(item: T, note: str = "default", change: (T) => Option<U> = _ => Option::None) -> (str, Option<U>) {
      (note, change(item))
    }
    fn packet(tag: int | None = 1 << 60, payload: bytearray = b"goo", flags: [bool] = []) -> (int | None, bytearray, [bool]) {
      (tag, payload, flags)
    }
    fn echo<T>(x: T, y: T = x) -> T { y }
    fn slide<T>(x: T, y: T = x, f: (T) => T = v => v) -> T { f(y) }
    fn main() {
      println(empty::<int>(), clone_or([1n]), clone_or(x: "ok", boxed: Boxed {value: "other"}));
      println(4.clone_or(alt: Maybe::Some(9)), clone_or::<int>(1 << 62));
      let first = factory("abc");
      let second = factory("abc", () => "def");
      println(first(), second(), factory(42)());
      println(packet(), packet(payload: b"ab", tag: None));
      println(slide(f: n => n + 3, x: 4));
      println(7 |> slide(f: n => n - 1), true.slide(), slide::<int>(3, f: v => v * 5));
      println(apply(change: n => Option::Some(n.len()), item: "Goo"), apply::<i32, str>(1));
      println([Maybe::None, echo(x: Maybe::Some(4))]);
      println([Maybe::None, slide(f: v => v, x: Maybe::Some(9))]);
    }
    "#,
    concat!(
      "[] [1] other\n",
      "9 4611686018427387904\n",
      "abc def 42\n",
      "(1152921504606846976, bytearray(b'goo'), []) (None, bytearray(b'ab'), [])\n",
      "7\n",
      "6 true 15\n",
      "(\"default\", Option::Some(3)) (\"default\", Option::None)\n",
      "[Option::None, Option::Some(4)]\n",
      "[Option::None, Option::Some(9)]\n",
    ),
  );
}

#[test]
fn defaults_run_after_explicit_arguments_and_have_their_own_return_scope() {
  expect(
    r#"
    fn mark(label: str, value: i32) -> i32 { print(label); value }
    fn packed(
      a: i32 = mark("A", 1),
      b: i32 = mark("B", a + 1),
      c: i32 = mark("C", b + 1),
      d: i32 = mark("D", c + 1),
    ) -> i32 {
      print("=");
      1000 * a + 100 * b + 10 * c + d
    }
    fn maybe(n: i32) -> Option<i32> {
      print("?");
      if n < 0 { Option::None } else { Option::Some(n) }
    }
    fn probe(
      n: i32,
      item: Option<i32> = { let x = maybe(n)?; Option::Some(mark("!", x + 1)) },
      tag: i32 = mark("T", 9),
    ) -> (Option<i32>, i32) { print("="); (item, tag) }
    fn get(n: i32) -> Option<i32> {
      Option::Some(packed(b: maybe(n)?, d: mark("d", 8)))
    }
    fn local(n: i32, y: i32 = { if n < 0 { return 5; } n }, z: i32 = y * 2) -> i32 { y + z }
    fn main() {
      println(packed());
      println(packed(d: mark("d", 9), b: mark("b", 6)));
      println(mark("a", 5).packed(c: mark("c", 7)));
      println(mark("a", 2) |> packed(d: mark("d", 9), b: mark("b", 6)));
      let mut i = 1;
      println(packed(d: i, a: { i += 1; i }), i);
      println(probe(-1));
      println(probe(2));
      println(probe(3, Option::None));
      println(get(-1));
      println(get(2));
      println(local(-3), local(7), local(-1, z: 3));
      let f = packed;
      println(f(4, 3, 2, 1));
    }
    "#,
    concat!(
      "ABCD=1234\n",
      "dbAC=1679\n",
      "acBD=5678\n",
      "adbC=2679\n",
      "BC=2341 2\n",
      "?T=(Option::None, 9)\n",
      "?!T=(Option::Some(3), 9)\n",
      "T=(Option::None, 9)\n",
      "?Option::None\n",
      "?dAC=Option::Some(1238)\n",
      "15 21 8\n",
      "=4321\n",
    ),
  );
}

#[test]
fn overloads_use_specificity_then_the_number_of_omissions() {
  expect(
    r#"
    multi fn rate(n: i32) -> str { f"exact{n}" }
    multi fn rate(n: i32, label: str = "default") -> str { f"{label}{n}" }
    multi fn rate(s: str, shift: i32 = 1) -> str { s + str(shift) }

    multi fn rank<T>(v: T) -> str { "generic" }
    multi fn rank(n: i32, by: i32 = 2) -> str { f"number{n * by}" }
    multi fn rank(xs: [str], tag: str = "words") -> str { f"{tag}{xs.len()}" }

    multi fn choose(x: i32, key: i32 = 2) -> str { f"key{key}" }
    multi fn choose(x: i32, width: str = "w", step: i32 = 3) -> str { f"{width}{step}" }

    fn main() {
      println(rate(7), rate(7, "t"), rate(n: 8), rate("a"), "b".rate(shift: 2));
      println(rank(7), rank("test"), rank::<i32>(7), rank(n: 9), rank(xs: []));
      println(rank(["a", "b"]), rank(v: 7));
      println(choose(1), choose(x: 1, step: 8), choose(1, width: "s"));
    }
    "#,
    "exact7 t7 exact8 a1 b2\nnumber14 generic generic number18 words0\nwords2 generic\nkey2 w8 s3\n",
  );
}

#[test]
fn initializers_use_lexical_names_and_earlier_inputs_across_expression_forms() {
  expect(
    r#"
    struct Row { id: i32, title: str }
    const label: str = "outer";
    const count: i32 = 10;
    fn answer(prefix: str = label, label: str = label, count: i32 = count + 1) -> str {
      f"{prefix} {label} {count}"
    }
    fn earlier(
      n: i32,
      s: str,
      map: (i32) => str = k => f"{s}{k + n}",
      names: [str] = [map(k) for k in 0..n if k + n >= 4],
      items: [Row] = [Row { id: k, title: names[k] } for k in range(names.len())],
      end: i32 = items.len(),
      rows: [Row] = items[n - end..end],
      dicts: dict<i32, str> = {r.id: r.title for r in rows},
      flags: set<i32> = {r.id for r in rows},
    ) -> ([Row], dict<i32, str>, set<i32>) { (rows, dicts, flags) }

    fn total(
      n: i32,
      xs: [i32] = [k for k in 0..n],
      acc: i32 = {
        let mut v = 0;
        for i in 0..xs.len() { v += xs[i]; }
        while v < n { v += 1; }
        if let Option::Some(i) = xs.last() { v += i; }
        let Option::Some(i) = xs.first() else { return -1; };
        match i { 0 if n > 3 => v + n, _ => v }
      },
    ) -> i32 { acc }

    fn main() {
      let label = "local";
      let count = 999;
      println(answer(), answer(label: label), count);
      println(earlier(4, "v"));
      println(total(0), total(3), total(5));
    }
    "#,
    concat!(
      "outer outer 11 outer local 11 999\n",
      "([Row { id: 0, title: \"v4\" }, Row { id: 1, title: \"v5\" }, Row { id: 2, title: \"v6\" }, Row { id: 3, title: \"v7\" }], {0: \"v4\", 1: \"v5\", 2: \"v6\", 3: \"v7\"}, {0, 1, 2, 3})\n",
      "-1 5 19\n",
    ),
  );
}

#[test]
fn recursive_defaults_are_reserved_before_use_and_keep_tail_calls() {
  expect(
    r#"
    fn even(n: i32, next: i32 = n - 1) -> bool {
      if n == 0 { true } else { odd(next) }
    }
    fn odd(n: i32, next: i32 = n - 1) -> bool {
      if n == 0 { false } else { even(next) }
    }
    fn repeat(n: i32, acc: i32 = 0, step: i32 = 1) -> i32 {
      if n == 0 { acc } else { repeat(acc: acc + step, n: n - 1) }
    }
    fn red(x: i32 = if true { blue() } else { red() }) -> i32 { x + 1 }
    fn blue(y: i32 = if false { red() } else { yellow() }) -> i32 { y + 2 }
    fn yellow(z: i32 = 4) -> i32 { z }
    fn main() {
      println(red(), blue(), yellow());
      println(repeat(300000, step: 5), even(500000), odd(500001));
    }
    "#,
    "7 6 4\n300004 true true\n",
  );
}

#[test]
fn skipped_defaults_never_trap_and_a_failed_default_stops_the_call() {
  let defs = r#"
    fn note(n: i32) -> i32 { print(n); n }
    fn parse(a: i32 = note(1), b: i32 = [5][note(2)], c: i32 = note(3)) -> i32 {
      print("body");
      a + b + c
    }
  "#;
  expect(
    &format!("{defs} fn main() {{ println(parse(b: note(4))); }}"),
    "413body8\n",
  );
  for out in run(&format!("{defs} fn main() {{ println(parse()); }}")) {
    assert!(!out.status.success());
    assert_eq!(out.stdout, b"12");
  }
}

#[test]
fn a_wide_chain_of_defaults_only_passes_the_earlier_inputs_it_needs() {
  let mut source = String::from("fn wide(x0: i32 = 1,");
  for i in 1..1050 {
    source.push_str(&format!("x{i}: i32 = x{} + 1,", i - 1));
  }
  source.push_str(
    ") -> i32 { x1049 }
    fn main() { println(wide(), wide(x1048: 40), wide(x1: 2, x0: 0)); }",
  );
  let program = goolang::Package::single(source.clone()).check().unwrap();
  // The initial literal needs no helper, the other 1,049 defaults do.
  assert_eq!(program.functions.len(), 1051);
  assert!(program.functions[2..].iter().all(|f| f.params.len() <= 1));
  expect(&source, "1050 41 1050\n");
}
