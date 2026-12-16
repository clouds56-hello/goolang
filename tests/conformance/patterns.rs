use super::expect;

#[test]
fn nested_match_guide() {
  let program = include_str!("../../rfcs/0016-nested-matches.md")
    .split_once("```rust\n")
    .unwrap()
    .1
    .split_once("```")
    .unwrap()
    .0;
  expect(program, "empty done\nignored\nqueued\nurgent 2\n");
}

#[test]
fn failed_tests_skip_absent_fields_and_guard_effects() {
  expect(
    r#"
    enum Value { Empty, First(bool, str), Second(Option<(i32, str)>) }
    fn once(v: Value) -> Value { print("S"); v }
    fn consider(v: str) -> bool { print("G"); v == "win" }
    fn classify(v: Value) -> str {
      let answer = match once(v) {
        Value::Second(Option::Some((0, s))) if consider(s) => s,
        Value::First(true, s) if consider(s) => s + "!",
        Value::Second(Option::Some((0, s))) => s + "?",
        Value::Second(Option::Some((n, _))) => str(n),
        Value::First(false, _) => "skip",
        Value::First(true, _) => "again",
        Value::Empty => "empty",
        Value::Second(Option::None) => "nil",
      };
      answer
    }
    fn main() {
      let values = [
        Value::Empty, Value::Second(Option::None),
        Value::First(false, "win"), Value::First(true, "win"),
        Value::First(true, "lose"), Value::Second(Option::Some((0, "win"))),
        Value::Second(Option::Some((0, "lose"))), Value::Second(Option::Some((42, "!"))),
      ];
      for value in values { println(classify(value)); }
    }
    "#,
    "Sempty\nSnil\nSskip\nSGwin!\nSGagain\nSGwin\nSGlose?\nS42\n",
  );
}

#[test]
fn typed_nested_union_payloads_include_function_types() {
  expect(
    r#"
    type U = bool | (i32, i32) | ((i32) => i32) | None;
    fn number(input: Option<U>) -> i32 {
      match input {
        Option::Some(true: bool) => 1,
        Option::Some(false: bool) => 0,
        Option::Some((0, b): (i32, i32)) => b,
        Option::Some((a, b): (i32, i32)) => a + b,
        Option::Some(f: (i32) => i32) => f(5),
        Option::Some(None) => -1,
        Option::None => -2,
      }
    }
    fn main() {
      let double: (i32) => i32 = x => 2 * x;
      let xs: [U] = [true, false, (0, 2), (5, 4), double, None];
      for x in xs { println(number(Option::Some(x))); }
      println(number(Option::None));
    }
    "#,
    "1\n0\n2\n9\n10\n-1\n-2\n",
  );
}

#[test]
fn recursive_enums_stop_at_unexamined_fields_and_allow_tail_calls() {
  expect(
    r#"
    enum Chain<T> { Link(T, Chain<T>), End }
    fn remove_pairs(xs: Chain<int>, count: i32) -> i32 {
      match xs {
        Chain::Link(_, Chain::Link(_, rest)) => remove_pairs(rest, count + 1),
        Chain::Link(_, Chain::End) => count,
        Chain::End => count,
      }
    }
    fn main() {
      let mut chain: Chain<int> = Chain::End;
      for i in 0..20001 { chain = Chain::Link(int(i), chain); }
      println(remove_pairs(chain, 0));
    }
    "#,
    "10000\n",
  );
}

#[test]
fn scalar_tests_and_reordered_generic_struct_fields_capture_values() {
  expect(
    r#"
    struct Record<T> { label: str, data: T }
    fn describe(item: Record<(bytes, int, float, complex)>) -> () => str {
      match item {
        Record { data: (b"ok", 37, -0.0, 2j), label: mut text } => {
          text += "!";
          () => text
        },
        Record { label: "none", .. } => () => "absent",
        Record { data: (_, n, _, _), .. } => () => str(n),
      }
    }
    fn main() {
      let f = describe(Record { label: "a", data: (b"ok", 37, 0.0, 2j) });
      let g = describe(Record { label: "none", data: (b"other", 37, 0.0, 2j) });
      let h = describe(Record { label: "b", data: (b"ok", 1 << 90, 0.0, 2j) });
      println(h(), f(), g());
    }
    "#,
    "1237940039285380274899124224 a! absent\n",
  );
}
