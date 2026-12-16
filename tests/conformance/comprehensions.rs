use super::{expect, run};

#[test]
fn comprehension_guide() {
  let guide = include_str!("../../rfcs/0023-comprehensions.md");
  let program = guide
    .split_once("```rust\n")
    .unwrap()
    .1
    .split_once("```")
    .unwrap()
    .0;
  let output = guide
    .split_once("```text\n")
    .unwrap()
    .1
    .split_once("```")
    .unwrap()
    .0;
  expect(program, output);
}

#[test]
fn ordinary_blocks_can_still_contain_adjacent_compound_statements() {
  expect(
    r#"
    fn main() {
      let x = [1, 2, 3];
      let a = { if true { print("A"); } for i in x { print(i); } 99 };
      let b = { { print("B"); } for _ in [1] { print("!"); } 33 };
      let c = { match 1 { _ => print("M") } for _ in x { print("!"); } 12 };
      println(a, b, c);
      println({if i == 1 { 42 } else { 40 } for i in x});
      println({ { i * 2 } for i in 1..3});
      println({match i { 0 => "z", _ => "a" } for i in 0..2});
      println({42}, {42,}, {42: 3}, [1,], (1,));
    }
    "#,
    "A123B!M!!!99 33 12\n{40, 42}\n{2, 4}\n{\"a\", \"z\"}\n42 {42,} {42: 3} [1] (1,)\n",
  );
}

#[test]
fn nested_sources_guards_and_projections_run_in_iteration_order() {
  expect(
    r#"
    fn source() -> [i32] { print("S"); [1, 2, 3] }
    fn select(x: i32) -> bool { print("A", x); x != 2 }
    fn rows(x: i32) -> [i32] { print("R", x); [x, x + 1] }
    fn mark(x: i32) -> i32 { print(x); x }
    fn main() {
      let a = [(mark(i), mark(j))
        for i in source() if select(i) if mark(i) > 0
        for j in rows(i) if j > i];
      println(a);
      let b = {mark(i % 2): mark(i + 4) for i in mark(0)..mark(4)};
      println(b);
      let c = [mark(i) for i in 0..4 if false for j in rows(i)];
      println(c);
      println([[i * j for j in 1..=i] for i in 1..=3]);
    }
    "#,
    concat!(
      "SA 11R 112A 2A 33R 334[(1, 2), (3, 4)]\n",
      "0404150617{0: 6, 1: 7}\n",
      "[]\n",
      "[[1], [2, 4], [3, 6, 9]]\n",
    ),
  );
}

#[test]
fn comprehension_types_come_from_the_result_context() {
  expect(
    r#"
    fn main() {
      let x = [1, 2, 3];
      let numbers: [int] = [i + 1 for i in x];
      let unique: frozenset<int> = {i + 1 for i in x};
      let buffers: [bytearray] = [b"hi" for i in 0..2];
      let lists: dict<str, [i32]> = {key: [] for key in ["x", "z"]};
      let callbacks: [(i32) => i32] = [v => v + n for n in 1..=3];
      println(numbers, unique, buffers, lists, callbacks[1](7));
      println(list::<int>([i + 1 for i in x]));
      println(dict::<str, int>({str(i): i + 1 for i in x}));
      println(set::<int>({i + 1 for i in x}));
      let empty: [Option<int>] = [Option::None for n in 0..0];
      let arrays: dict<i32, bytearray> = {n: b"x" for n in 0..1};
      println(empty.len(), arrays, {i for i in 1..1}, {i: i for i in 2..1});
    }
    "#,
    concat!(
      "[2, 3, 4] frozenset({2, 3, 4}) [bytearray(b'hi'), bytearray(b'hi')] ",
      "{\"x\": [], \"z\": []} 9\n",
      "[2, 3, 4]\n{\"1\": 2, \"2\": 3, \"3\": 4}\n{2, 3, 4}\n",
      "0 {0: bytearray(b'x')} set() {}\n",
    ),
  );
}

#[test]
fn bindings_narrow_scope_and_captures_follow_each_iteration() {
  expect(
    r#"
    struct P { name: str, num: i32 }
    fn main() {
      let n = 7;
      let mixed: [i32 | str | None] = [1, 2, "hi", None, 33];
      println([n + 1 for n in mixed if n is i32], n);
      let things = [P { name: "pear", num: 3 }, P { name: "cat", num: 2 }];
      let fns = [(x: i32) => f"{name}={n + x}" for P { name, num: n } in things];
      println(fns[0](1), fns[1](2), n);
      let options: [Option<(str, i32)>] =
        [Option::Some(("a", 1)), Option::None, Option::Some(("b", 3))];
      let pairs = [(name, j) for p in options if let Option::Some((name, n)) = p
        if n > 1 for j in 0..n if j != 1];
      println(pairs, n);
      println([i for i in 1..=3 for i in i..=i + 1]);
      println([x for mut x in [3, 4, 5] if { x += 1; x % 2 == 0 }]);
    }
    "#,
    "[2, 3, 34] 7\npear=4 cat=4 7\n[(\"b\", 0), (\"b\", 2)] 7\n[1, 2, 2, 3, 3, 4]\n[4, 6]\n",
  );
}

#[test]
fn sequence_iteration_matches_for_loops() {
  expect(
    r#"
    fn main() {
      println([v for v in "猫🍋"], [v for v in b"a\0\xff"]);
      let a: bytearray = b"ab\0";
      println([x for x in a], {b for b in memoryview(a)[1..]});
      let m = {"b": 1, "a": 2};
      println([s for s in m], [n for (_, n) in m.items()]);
      println([n for n in {3, 1, 2}], [n for n in frozenset([9, 4])]);
      println([n for n in range(7, 0, -2)]);
      println([i for i in 2147483646..=2147483647]);
      println([i for i in -2147483648..-2147483646]);
    }
    "#,
    concat!(
      "[\"猫\", \"🍋\"] [97, 0, 255]\n",
      "[97, 98, 0] {0, 98}\n",
      "[\"b\", \"a\"] [1, 2]\n",
      "[1, 2, 3] [4, 9]\n",
      "[7, 5, 3, 1]\n[2147483646, 2147483647]\n[-2147483648, -2147483647]\n",
    ),
  );
}

#[test]
fn propagation_and_loop_exits_stop_only_the_intended_work() {
  expect(
    r#"
    fn read(v: i32) -> Option<i32> {
      print(v);
      if v == 0 { Option::None } else { Option::Some(v) }
    }
    fn gather(rows: [i32]) -> Option<[i32]> {
      Option::Some([read(x)? for x in rows])
    }
    fn early() -> i32 {
      let nums = [{ if x > 4 { return x; } x } for x in 1..=2147483647];
      nums.len()
    }
    fn main() {
      let xs: [i32] = [
        { if i == 6 { break; } if i == 4 { continue; } i * 3 }
        for i in 1..=2147483647
      ];
      let ys = [(i, j) for i in 0..3 for j in 0..100 if { if j == i { break; } true }];
      println(xs, ys);
      let z: [i32] = [{ break; } for i in 0..=2147483647];
      println(z, early());
      if let Option::Some(v) = gather([1, 2, 3]) { println(v); }
      if let Option::None = gather([2, 0, 1]) { println("stop"); }
    }
    "#,
    "[3, 6, 9, 15] [(1, 0), (2, 0), (2, 1)]\n[] 5\n123[1, 2, 3]\n20stop\n",
  );
}

#[test]
fn sparse_filters_and_dense_nested_results_survive_reallocation() {
  expect(
    r#"
    fn main() {
      println([i for i in 0..1000000 if i % 333333 == 0]);
      let labels = [f"cat{n}" for n in 0..32769];
      let copies = [(n, labels[n]) for n in 0..labels.len()];
      println(copies.len(), copies[0], copies[8191], copies[32768]);
      let index = {i % 100: s for (i, s) in copies};
      println(index.len(), index[0], index[68], index[69]);
      let cells = [(r, c) for r in 0..137 for c in 0..127];
      println(cells.len(), cells[127], cells[17398]);
      let values = {i % 13 for i in 0..20000};
      println(values.len(), 12 in values);
    }
    "#,
    concat!(
      "[0, 333333, 666666, 999999]\n",
      "32769 (0, \"cat0\") (8191, \"cat8191\") (32768, \"cat32768\")\n",
      "100 cat32700 cat32768 cat32669\n",
      "17399 (1, 0) (136, 126)\n",
      "13 true\n",
    ),
  );
}

#[test]
fn many_clauses_share_the_normal_nesting_limit() {
  let body = "for i in 0..1 ".repeat(62);
  let src = format!("fn main() {{ println([i {body}]); }}");
  expect(&src, "[0]\n");
}

#[test]
fn invalid_entries_and_inputs_fail_on_each_target() {
  for expr in [
    r#"{float("nan") for x in 0..1}"#,
    r#"{float("nan"): x for x in 0..1}"#,
    "[42 / x for x in [1, 0]]",
    "[x for x in range(0, 4, 0)]",
    "[x for x in 0..1 if 5 / x == 1]",
    "[k for k in 0..1 for j in range(0, 4, k)]",
  ] {
    for output in run(&format!("fn main() {{ {expr}; println(42); }}")) {
      assert!(!output.status.success(), "{expr} should fail");
      assert!(output.stdout.is_empty(), "{expr} continued after failure");
    }
  }
}
