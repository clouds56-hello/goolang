use super::expect;

#[test]
fn generic_result_guide() {
  super::expect_guide(include_str!("../../rfcs/0049-result-context.md"));
}

#[test]
fn lists_methods_pipes_and_defaults_take_element_types_from_context() {
  expect(
    r#"
    fn blank<T>() -> [T] { [] }
    fn copy<T>(items: [T] = []) -> [T] { items }
    fn keep<T>(x: T) -> T { x }

    fn main() {
      let xs = [2n, 5n];
      let t: [int] = blank() * 2;
      let u: [int] = 2 * blank();
      println(blank() + xs, xs + blank(), t, u);
      println(copy([]) + xs, xs + copy([]), keep([]) + xs, copy(items: []) + xs);
      assert([1] + blank() + xs == [1n, 2n, 5n]);
      let a: [bytearray] = [b"goo"].copy();
      let b: [bytearray] = [b"foo"] |> copy;
      let c: [bytearray] = copy(items: keep(blank())) * 10;
      println(a, b, c);
      let rows = [blank(), copy(), keep([]), xs];
      let columns = [keep([]), xs];
      println(rows, columns);
      let v: [int] | str = blank();
      println(v, [copy([]), xs], [copy(), xs]);
    }
    "#,
    concat!(
      "[2, 5] [2, 5] [] []\n",
      "[2, 5] [2, 5] [2, 5] [2, 5]\n",
      "[bytearray(b'goo')] [bytearray(b'foo')] []\n",
      "[[], [], [], [2, 5]] [[], [2, 5]]\n",
      "[] [[], [2, 5]] [[], [2, 5]]\n",
    ),
  );
}

#[test]
fn result_templates_preserve_alias_order_and_outer_type_parameters() {
  expect(
    r#"
    type Checked<T> = Result<T, str>;
    type Swapped<T, U> = (U, Option<T>);
    struct Cache<V> { rows: dict<str, V> }

    fn missing<T>() -> Option<T> { Option::None }
    fn empty<T>() -> Cache<T> { Cache { rows: {} } }
    fn fail<A, B>(why: B) -> Result<A, B> { Result::Err(why) }
    fn pair<T, U>(v: U) -> Swapped<T, U> { (v, missing()) }
    fn keep<A>(v: A) -> A { v }
    fn outer<X, Y>(value: X) -> (X, Option<Y>) { keep(pair(value)) }
    fn factory<T>(item: T) -> () => T { () => item }

    fn main() {
      let r: Checked<[int]> = fail("lost");
      let c: Cache<[int]> = empty();
      let f: () => [bytearray] = factory([b"ok"]);
      let x: Swapped<int, str> = outer("here");
      let y: Swapped<str, int> = outer(1 << 70);
      let z: (bytearray, [int]) = keep((b"goo", []));
      let mixed: [int | str] = keep([1, "two"]);
      println(r, c, f(), x, y, z, mixed);
    }
    "#,
    concat!(
      "Result::Err(\"lost\") Cache { rows: {} } [bytearray(b'ok')] (\"here\", Option::None) ",
      "(1180591620717411303424, Option::None) (bytearray(b'goo'), []) [1, \"two\"]\n",
    ),
  );
}

#[test]
fn guarded_arguments_run_in_source_order_before_defaults() {
  expect(
    r#"
    fn page<T>(xs: [T] = { println("new"); [] }) -> [T] {
      println("page");
      xs
    }
    fn run<X, Y>(value: X, change: (X) => Y) -> Y {
      println("run");
      change(value)
    }
    fn log(n: i32) -> i32 { println(n); n }
    fn task(stop: bool) -> Option<[int]> {
      let a: [int] = run(
        change: { println("lambda"); x => { println(x); return [1 << x]; } },
        value: { if stop { return Option::None; } log(65) },
      );
      let xs = page() + { println("read"); a };
      Option::Some(page(xs) + page())
    }
    fn main() {
      println(task(false));
      println(task(true));
      let key = "outer";
      let shift: int = run(change: x => 1 << x, value: { let key = 65; key });
      println(key, shift);
    }
    "#,
    concat!(
      "lambda\n",
      "65\n",
      "run\n",
      "65\n",
      "new\n",
      "page\n",
      "read\n",
      "page\n",
      "new\n",
      "page\n",
      "Option::Some([36893488147419103232])\n",
      "lambda\n",
      "Option::None\n",
      "run\nouter 36893488147419103232\n",
    ),
  );
}

#[test]
fn only_one_signature_and_a_unique_result_supply_context() {
  expect(
    r#"
    multi fn choice<T>(xs: [T]) -> [T] { xs }
    multi fn choice(x: i32) -> i32 { x + 1 }
    multi fn choose<T>(item: T) -> str { "generic" }
    multi fn choose(item: i32) -> i32 { item * 4 }
    multi fn width(v: int) -> str { "big" }
    multi fn width(v: i32) -> str { "small" }
    fn keep<T>(value: T) -> T { value }
    fn main() {
      let first: [int] = choice(xs: [1 << 68]);
      let second: [str] = choice(xs: []);
      let tag: int | i32 = keep(4);
      let selected: i32 | str = choose(3);
      let word: int = keep(4);
      let other: [int] | [str] = choice([2n]);
      println(first, second, selected, width(word), width(keep(4)), other);
      if tag is i32 { println(width(tag)); }
    }
    "#,
    "[295147905179352825856] [] 12 big small [2]\nsmall\n",
  );
}

#[test]
fn either_comparison_operand_can_fill_a_generic_aggregate_result() {
  expect(
    r#"
    fn blank<T>() -> [T] { println("blank"); [] }
    fn some<T>() -> Option<T> { Option::None }
    fn empty<T>() -> dict<str, T> { {} }
    fn names() -> [str] { println("names"); ["one"] }
    fn main() {
      let yes = Option::Some(1);
      println(blank() == names(), names() != blank());
      println(blank() == [1], [1] == blank(), some() != yes, yes == some());
      println(empty() == {"k": 1});
      println(blank() + [n + 1 for n in range(2)]);
    }
    "#,
    concat!(
      "blank\n",
      "names\n",
      "names\n",
      "blank\n",
      "false true\n",
      "blank\n",
      "blank\n",
      "false false true false\n",
      "false\n",
      "blank\n",
      "[1, 2]\n",
    ),
  );
}
