use super::expect;

#[test]
fn contextual_lambda_inputs_guide() {
  super::expect_guide(include_str!("../../rfcs/0136-contextual-lambda-inputs.md"));
}

#[test]
fn one_parameter_can_identify_the_type_of_another() {
  expect(
    r#"
    fn measure(value: str) -> i32 { value.len() }
    fn build<T, U, R>(f: (T, U) => R, using measure: (T) => U) -> (T) => R {
      x => f(x, measure(x))
    }
    fn main() {
      let label = build((s: str, n) => s + str(n));
      println(label("cat"));
    }
    "#,
    "cat3\n",
  );
}

#[test]
fn the_same_type_can_appear_twice() {
  expect(
    r#"
    fn seed() -> i32 { 4 }
    fn run<T, R>(f: (T, T) => R, using seed: () => T) -> R {
      let x = seed();
      f(x, x)
    }
    fn main() { println(run((a: i32, b) => a + b), run((x, y) => x * y)); }
    "#,
    "8 16\n",
  );
}

#[test]
fn written_and_omitted_callbacks_can_depend_on_each_other() {
  expect(
    r#"
    fn key(x: str) -> i32 { x.len() }
    fn project<X, Y, Z, R>(
      x: X, render: (Z) => R, inner: (Y) => Z, using key: (X) => Y
    ) -> R {
      render(inner(key(x)))
    }
    fn main() { println(project("abc", s => s + "!", n => str(n))); }
    "#,
    "3!\n",
  );
}

#[test]
fn a_later_function_reference_can_supply_the_receiver() {
  expect(
    r#"
    fn key(n: i32) -> str { str(n) }
    fn inc(n: i32) -> i32 { n + 1 }
    fn build<T, U, V>(render: (U) => V, next: (T) => T, using key: (T) => U) -> (T) => V {
      x => render(key(next(x)))
    }
    fn main() {
      let f = build(s => s + "!", inc);
      let next = (x: i32) => x * 2;
      let g = build(s => s + "?", next);
      println(f(4), g(4));
    }
    "#,
    "5! 8?\n",
  );
}

#[test]
fn explicit_types_keep_their_overload_choice() {
  expect(
    r#"
    multi fn key(x: i32) -> i32 { x + 1 }
    multi fn key<T>(x: T) -> str { "a" }
    fn run<T, U, V>(value: T, render: (U) => V, using key: (T) => U) -> V {
      render(key(value))
    }
    fn main() {
      let typed = (s: str) => s + s;
      println(run(1, s => s + s));
      println(run(1, typed));
      println(run(1, if true { s => s + s } else { (s: str) => s }));
    }
    "#,
    "4\naa\naa\n",
  );
}

#[test]
fn the_iterator_method_types_the_explicit_operation() {
  expect(
    r#"
    struct Batch<T> { items: [T] }
    impl<T> Batch<T> { fn iter(self) -> [T] { self.items } }
    fn transform<S, T, U>(source: S, apply: (T) => U, using iter: (S) => [T]) -> [U] {
      [apply(item) for item in source]
    }
    fn main() {
      let batch = Batch { items: ["pie", "salt"] };
      println(batch.transform(s => s.len()));
      println(transform(apply: s => s + "!", source: batch));
    }
    "#,
    "[3, 4]\n[\"pie!\", \"salt!\"]\n",
  );
}

#[test]
fn an_explicit_callback_can_override_a_local() {
  expect(
    r#"
    fn convert<T, U, R>(value: T, render: (U) => R, using parse: (T) => U) -> R {
      render(parse(value))
    }
    fn parse(s: str) -> i32 { s.len() }
    fn main() {
      let parse = (s: str) => s + "!";
      println(convert("tea", x => x + x));
      println(convert("pear", x => x * 2, parse: (s: str) => s.len()));
    }
    "#,
    "tea!tea!\n8\n",
  );
}

#[test]
fn tuple_results_can_supply_distinct_inputs() {
  expect(
    r#"
    fn scale<X, Y, Z, R>(
      x: X, f: (Y, Z) => R, using split: (X) => (Y, Z)
    ) -> R {
      let (a, b) = split(x);
      f(a, b)
    }
    fn split(text: str) -> (str, i32) { (text, text.len()) }
    fn main() {
      println(scale("tea", (word, n) => (n + 1, word)));
      println(scale("mint", (word: str, n) => word + str(n)));
    }
    "#,
    "(4, \"tea\")\nmint4\n",
  );
}

#[test]
fn a_reverse_chain_supplies_the_written_input() {
  expect(
    r#"
    fn report<S, T, U, V>(
      source: S, render: (U) => V, using measure: (T) => U, using parse: (S) => T
    ) -> V {
      render(source.parse().measure())
    }
    fn parse(n: i32) -> [i32] { [n, n + 1] }
    fn measure(v: [i32]) -> i32 { v.sum() }
    fn main() {
      println(report(5, v => [v]));
      println(report(render: v => v * 2, source: 5));
    }
    "#,
    "[11]\n22\n",
  );
}

#[test]
fn a_pattern_receives_the_whole_pair() {
  expect(
    r#"
    fn go<T, U, R>(value: T, render: (U) => R, using key: (T) => U) -> R {
      render(key(value))
    }
    fn key<T>(x: T) -> (T, T) { (x, x) }
    fn main() {
      println(go(3, ((a, b)) => a * b));
      println("ha".go(((a, b)) => a + b));
    }
    "#,
    "9\nhaha\n",
  );
}

#[test]
fn a_branch_or_break_can_supply_the_callback() {
  expect(
    r#"
    fn convert<T, U, R>(value: T, render: (U) => R, using parse: (T) => U) -> R {
      render(parse(value))
    }
    fn parse(s: str) -> i32 { s.len() }
    fn main() {
      println(convert("lime", if true { n => n + 1 } else { n => n }));
      println(convert("mint", match true { true => x => x + 2, false => x => x }));
      println(convert("tea", loop { break x => x + 3; }));
    }
    "#,
    "5\n6\n6\n",
  );
}

#[test]
fn caller_type_parameters_remain_fixed() {
  expect(
    r#"
    fn go<T, U, R>(value: T, render: (U) => R, using key: (T) => U) -> R {
      render(key(value))
    }
    fn key<T>(x: T) -> [T] { [x, x] }
    fn example<X>(value: X) -> (X, X) {
      let pair = go(value, xs => (xs[0], xs[1]));
      pair
    }
    fn main() { println(example(3), example("tea")); }
    "#,
    "(3, 3) (\"tea\", \"tea\")\n",
  );
}

#[test]
fn a_call_can_type_a_neighboring_empty_literal() {
  expect(
    r#"
    fn go<T, U, R>(value: T, render: (U) => R, using key: (T) => U) -> R {
      render(key(value))
    }
    fn key(x: i32) -> [i32] { [x] }
    fn main() {
      println([[], go(1, xs => xs)]);
      println([go(2, xs => xs), []]);
    }
    "#,
    "[[], [1]]\n[[2], []]\n",
  );
}

#[test]
fn the_preview_neither_evaluates_nor_captures_arguments() {
  expect(
    r#"
    fn go<T, U, R>(value: T, render: (U) => R, using key: (T) => U) -> R {
      render(key(value))
    }
    fn main() {
      let mut key = (n: i32) => n + 1;
      let old = () => go(0, x => x);
      let current = go(
        render: { println("render"); x => { println("apply"); x * 2 } },
        value: { println("value"); key = n => { println("key"); n + 2 }; 4 }
      );
      println(current, old());
    }
    "#,
    "render\nvalue\nkey\napply\n12 1\n",
  );
}

#[test]
fn a_lambda_can_still_propagate_its_own_failure() {
  expect(
    r#"
    fn go<T, U, R>(value: T, render: (U) => R, using key: (T) => U) -> R {
      render(key(value))
    }
    fn key(n: i32) -> Option<i32> {
      if n < 0 { return Option::None; }
      Option::Some(n)
    }
    fn run(x: i32) -> Option<i32> {
      let value = go(x, (v) -> Option<i32> { Option::Some(v! + 1) });
      value
    }
    fn main() { println(run(3), run(-1)); }
    "#,
    "Option::Some(4) Option::None\n",
  );
}

#[test]
fn a_default_can_use_a_previous_parameter_as_the_operation() {
  expect(
    r#"
    fn go<T, U, R>(value: T, render: (U) => R, using key: (T) => U) -> R {
      render(key(value))
    }
    fn read(n: i32, key: (i32) => [i32], cost: i32 = go(n, xs => xs.sum())) -> i32 { cost }
    fn main() { println(read(2, x => [x, x + 1])); }
    "#,
    "5\n",
  );
}

#[test]
fn a_receiver_method_precedes_a_shadowing_local() {
  expect(
    r#"
    fn go<T, U, R>(value: T, render: (U) => R, using key: (T) => U) -> R {
      render(key(value))
    }
    struct Row { n: i32 }
    impl Row { fn key(self) -> i32 { self.n } }
    fn key(r: Row) -> str { "shadow" }
    fn main() {
      let key = false;
      let row = Row { n: 4 };
      println(row.go(n => n + 1), go(row, n => n * 2));
    }
    "#,
    "5 8\n",
  );
}

#[test]
fn input_context_selects_named_and_generic_references() {
  expect(
    r#"
    fn convert<T, U, R>(value: T, render: (U) => R, using parse: (T) => U) -> R {
      render(parse(value))
    }
    fn parse(s: str) -> i32 { s.len() }
    multi fn twice(x: i32) -> i32 { x * 2 }
    multi fn twice(x: str) -> str { x + x }
    fn pair<T>(x: T) -> (T, T) { (x, x) }
    fn main() {
      println(convert("lime", twice));
      println(convert("mint", pair));
    }
    "#,
    "8\n(4, 4)\n",
  );
}

#[test]
fn one_contextual_parameter_can_type_another_written_explicitly() {
  expect(
    r#"
    fn report<X, T, R>(x: X, using to_text: (T) => R, using parse: (X) => T) -> R {
      to_text(parse(x))
    }
    fn parse(v: str) -> i32 { v.len() }
    fn main() {
      let to_text = (s: i32) => str(s);
      println(report("tea"), report("tea", to_text: n => [n]));
    }
    "#,
    "3 [3]\n",
  );
}

#[test]
fn a_local_callback_returned_by_a_block_supplies_its_own_types() {
  expect(
    r#"
    multi fn key(n: i32) -> i32 { 3 }
    multi fn key<T>(x: T) -> int { 4n }
    fn run<T, U, V>(value: T, render: (U) => V, using key: (T) => U) -> V {
      render(key(value))
    }
    fn main() {
      let result: int = run(3, { let f = (n: int) => n; f });
      let other = run(3, { let f = (n: int) => n; if true { f } else { f } });
      println(result, other, run(3, n => n));
    }
    "#,
    "4 4 3\n",
  );
}

#[test]
fn a_factory_can_supply_a_complete_function_type() {
  expect(
    r#"
    multi fn make(x: i32) -> (int) => int { (n: int) => n }
    multi fn make(x: str) -> (i32) => i32 { (n: i32) => n }
    multi fn key(n: i32) -> i32 { 3 }
    multi fn key<T>(x: T) -> int { 4n }
    fn run<T, U, V>(value: T, render: (U) => V, using key: (T) => U) -> V {
      render(key(value))
    }
    fn main() {
      let n: int = run(3, { make(1) });
      let m = run(3, if true { make(1) } else { make(2) });
      println(n, m, run(3, loop { break make(1); }));
    }
    "#,
    "4 4 4\n",
  );
}
