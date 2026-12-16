use super::{expect, run};

#[test]
fn list_operator_guide() {
  super::expect_guide(include_str!("../../rfcs/0048-list-operators.md"));
}

#[test]
fn integer_counts_empty_inputs_and_the_exact_limit() {
  expect(
    r#"
    fn main() {
      let xs = [1, 2] + [3, 4];
      let ys: [i32] = [];
      let huge = 1n << 100;
      println(xs, xs * 3, 3n * xs);
      println([[1], [2]] * 2, 2n * ["hi"]);
      println(xs * -3, -2n * xs, xs * -huge, ys * huge, huge * ys);
      let mut copy = xs;
      copy += [5];
      copy *= 2;
      println(copy, xs);
      println(([1] * 4194304).len(), ([1, 2] * 2097152n).len());
      println(([2, 3, 4] * 100001)[300002]);
    }
    "#,
    concat!(
      "[1, 2, 3, 4] [1, 2, 3, 4, 1, 2, 3, 4, 1, 2, 3, 4] [1, 2, 3, 4, 1, 2, 3, 4, 1, 2, 3, 4]\n",
      "[[1], [2], [1], [2]] [\"hi\", \"hi\"]\n",
      "[] [] [] [] []\n",
      "[1, 2, 3, 4, 5, 1, 2, 3, 4, 5] [1, 2, 3, 4]\n",
      "4194304 4194304\n",
      "4\n",
    ),
  );
}

#[test]
fn operand_order_propagation_and_compound_assignment_snapshots() {
  expect(
    r#"
    fn collect(tag: str, n: i32) -> [i32] { print(tag); [n, n + 1] }
    fn times(tag: str, n: i32) -> i32 { print(tag); n }
    fn step(n: i32) -> Option<i32> { print(n); if n < 0 { Option::None } else { Option::Some(n) } }
    fn attempt(n: i32) -> Option<[i32]> {
      Option::Some(collect("L", 10) + [step(n)?] * times("K", 2) + collect("R", 20))
    }
    fn main() {
      println(collect("A", 1) + collect("B", 3) * times("C", 2));
      println(times("D", 0) * collect("E", 10), collect("F", 20) * times("G", -1));
      let v = { print("V"); [] } + [times("T", i) for i in collect("C", 2)];
      println(v);
      println(attempt(-1), attempt(7));
      let mut xs = [2, 3];
      let saved = xs;
      let read = () => xs;
      xs += { xs = [4]; xs };
      let expanded = xs;
      xs *= { xs = [9]; xs[0] - 7 };
      println(saved, read(), expanded, xs);
      let mut n = 2;
      let funcs = [{ n += 1; (x: i32) => x + n }] * 3;
      n += 2;
      let more = funcs + [x => x * n];
      println(more.map(f => f(4)), n);
    }
    "#,
    concat!(
      "ABC[1, 2, 3, 4, 3, 4]\n",
      "DEFG[] []\n",
      "VCTT[2, 3]\n",
      "L-1L7KROption::None Option::Some([10, 11, 7, 7, 20, 21])\n",
      "[2, 3] [2, 3] [2, 3, 4] [2, 3, 4, 2, 3, 4]\n",
      "[7, 7, 7, 20] 5\n",
    ),
  );
}

#[test]
fn returns_stop_evaluation_at_the_written_operand() {
  expect(
    r#"
    fn part() -> [i32] { print("X"); [2] }
    fn first() -> [i32] { { return [1]; } + part() }
    fn second() -> [i32] { part() + { return [3]; } }
    fn third() -> [i32] { part() * { return [4]; } }
    fn main() { println(first(), second(), third()); }
    "#,
    "XX[1] [3] [4]\n",
  );
}

#[test]
fn list_context_reaches_either_side_of_chains_and_functions() {
  expect(
    r#"
    type Numbers = [int];
    struct Item { id: i32 }

    fn cycle<T>(xs: [T], n: int, end: [T] = []) -> [T] {
      n * xs + end
    }

    fn main() {
      let xs: Numbers = [2, 5];
      let ys: [bytearray] = [b"ab"];
      let zs = [Option::None] * 2 + [Option::Some(1)];
      println([] + [] + xs + [9], [] * 2 + xs, xs + 2 * []);
      println([0] + xs, [b"A"] + ys, ys + [b"B"], zs);
      println([([], [1n])] * 2 + [([2n], [])] * 3);
      let empty: [int] = [];
      println(2 * [] == empty, xs + [] == [2, 5], [2] + [5] == xs);
      println([] + { print("B"); xs }, [] + match 2 { 0 => [1n], _ => xs });
      println([] + [x + 1 for x in xs], [1].map(x => b"go") + ys);
      let mixed: [i32 | str] = [1] + ["two"];
      let arrays: [bytearray] = [3].map(n => b"y") * 2;
      let optional: [int] | None = 3 * [5];
      println(mixed, arrays, optional);
      let funcs: [(i32) => i32] = [x => x + 1];
      println(([x => x * 2] * 2 + funcs).map(f => f(3)));
      println(cycle(xs, 2n, end: [9]), cycle::<str>([], 4, ["end"]));
      println(cycle([Item { id: 4 }], 2n));
      let mut values = xs;
      values += [];
      values += values;
      values *= 2n;
      println(values);
      let n: i32 | [int] = 2 * (if true { 3 } else { 4 });
      let s: str | [i32] = "ok" * 2;
      println(n, s);
    }
    "#,
    concat!(
      "[2, 5, 9] [2, 5] [2, 5]\n",
      "[0, 2, 5] [bytearray(b'A'), bytearray(b'ab')] [bytearray(b'ab'), bytearray(b'B')] [Option::None, Option::None, Option::Some(1)]\n",
      "[([], [1]), ([], [1]), ([2], []), ([2], []), ([2], [])]\n",
      "true true true\n",
      "B[2, 5] [2, 5]\n",
      "[3, 6] [bytearray(b'go'), bytearray(b'ab')]\n",
      "[1, \"two\"] [bytearray(b'y'), bytearray(b'y')] [5, 5, 5]\n",
      "[6, 6, 4]\n",
      "[2, 5, 2, 5, 9] [\"end\"]\n",
      "[Item { id: 4 }, Item { id: 4 }]\n",
      "[2, 5, 2, 5, 2, 5, 2, 5]\n",
      "6 okok\n",
    ),
  );
}

#[test]
fn oversized_repetitions_fail_after_both_operands_and_before_use() {
  for (expression, trace) in [
    ("rows() * count(2097153)", "RC"),
    ("count(2147483647) * rows()", "CR"),
    ("rows() * (1n << 100)", "R"),
    ("(1n << 100) * rows()", "R"),
    ("[1] * 4194305n", ""),
  ] {
    let source = format!(
      r#"
      fn rows() -> [i32] {{ print("R"); [1, 2] }}
      fn count(n: i32) -> i32 {{ print("C"); n }}
      fn main() {{ println(({expression}).len()); }}
      "#
    );
    for (host, out) in ["CPython", "Wasm"].into_iter().zip(run(&source)) {
      assert!(!out.status.success(), "{host} accepted {expression}");
      assert_eq!(out.stdout, trace.as_bytes(), "{host}: {expression}");
      if host == "CPython" {
        let message = String::from_utf8_lossy(&out.stderr);
        assert!(message.contains("repeated list exceeds"), "{message}");
      }
    }
  }
}

#[test]
fn a_local_list_function_preserves_scalar_operand_types() {
  expect(
    r#"
    fn main() {
      let list = (n: i32) => n;
      let a: [int] | i32 = list(2) * (if true { 3 } else { 4 });
      let b: [int] | i32 = (if true { list(2) } else { list(1) }) * 3;
      let c: [int] = list(2) * [7];
      println(a, b, c, list(2) * "hi");
    }
    "#,
    "6 6 [7, 7] hihi\n",
  );
}
