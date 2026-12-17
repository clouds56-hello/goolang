use super::{expect, run};

#[test]
fn set_relations_guide() {
  super::expect_guide(include_str!("../../rfcs/0092_set_relations.md"));
}

#[test]
fn coverage_and_disjointness_ignore_repetition_and_dictionary_values() {
  expect(
    r#"
    fn main() {
      let numbers = {1, 3, 5};
      let frozen = frozenset([3, 1, 3, 5]);
      println(issubset(numbers, frozen), issuperset(frozen, numbers), isdisjoint(numbers, frozen));
      println(numbers.issubset([5, 1, 3, 1]), frozen.issuperset([3, 1, 1]), numbers.isdisjoint([0, 2]));
      println(numbers.issubset([5, 1, 1]), frozen.issuperset([3, 2]), numbers.isdisjoint([0, 5]));
      println(set().issubset(frozen), frozenset().issuperset([1]), set().isdisjoint([2]));
      let empty = set::<i32>();
      println(empty.issubset([]), empty.issuperset(frozenset()), empty.isdisjoint(set()));
      let labels = {"a": 5, "x": 2, "a": 1, "e": 3};
      println({"a", "x"}.issubset(labels), {"a",}.issuperset(labels), {"e",}.isdisjoint(labels));
      println(numbers.issuperset(labels.values().drop(2)), {1, 2, 3}.issubset(values(labels)));
      println({"e", "x"}.issubset(labels.keys().reversed()[..2]));
      println({None,}.issubset([None, None]), frozenset([true]).issuperset([false]));
      println(frozenset([b"go"]).isdisjoint([b"GO"]), {0.0,}.issubset([-0.0]));
      println({-0.0,}.isdisjoint([0.0]), {float("inf"),}.issuperset([float("inf")]));
      println({1n,}.issuperset([1, 1]), {1n, 2n}.issubset({1: "a", 2: "b"}));
    }
    "#,
    concat!(
      "true true false\n",
      "true true true\n",
      "false false false\n",
      "true false true\n",
      "true true true\n",
      "true false false\n",
      "true true\n",
      "true\n",
      "true false\n",
      "true true\n",
      "false true\n",
      "true true\n",
    ),
  );
}

#[test]
fn iterables_supply_scalars_bytes_and_arithmetic_positions() {
  expect(
    r#"
    fn main() {
      let words = {"👒", "山", "e"};
      println(words.issubset("山e👒e"), words.issuperset("👒👒山"), words.isdisjoint("é"));
      println({"é",}.issubset("é"), {"",}.isdisjoint("hello"), {"́",}.isdisjoint("é"));
      let data: bytearray = b"X\x00a\xffY";
      let key = frozenset([0, 255, 97]);
      let view = data.memoryview()[1..4];
      println(key.issuperset(view), key.issubset(view), key.isdisjoint(view));
      println(key.issuperset(data), key.issubset(b"a\xff\0"), key.isdisjoint(b"XY"));
      println({255, 97}.issuperset(view.reversed().take(2)), {0, 255}.issubset(view.step_by(2)));
      let a = {2147483646, 2, 0};
      println(a.issubset(range(2147483647)), a.isdisjoint(range(1, 2147483647, 2)));
      println(a.issuperset(range(2147483647)), a.issuperset(range(2147483647).take(3).step_by(2)));
      println(a.issubset(range(2147483647).reversed().step_by(2)));
      println(a.isdisjoint(range(2147483647).reversed().drop(1).step_by(2)));
      println({-2147483648, 2147483646}.issubset(range(-2147483648, 2147483647, 2147483647)));
      println({-1,}.issubset(range(2147483647, -2147483648, -1073741824).step_by(2)));
    }
    "#,
    concat!(
      "true true true\n",
      "false true false\n",
      "true true false\n",
      "false true true\n",
      "true true\n",
      "true true\n",
      "false true\n",
      "true\n",
      "true\n",
      "true\n",
      "true\n",
    ),
  );
}

#[test]
fn each_operand_runs_once_in_order_and_membership_stops_at_the_decision() {
  expect(
    r#"
    multi fn names(n: i32) -> [str] { print("right "); ["a", str(n)] }
    multi fn names(n: str) -> [i32] { [n.len()] }
    multi fn value(n: i32) -> bool { n > 0 }
    multi fn value(s: str) -> str { s }
    fn left() -> set<i32> { print("left "); {2, 3} }
    fn right() -> [i32] { print("right "); [2, 3, 4] }
    fn stop() -> bool {
      left().issubset({ return false; })
    }
    fn early() -> bool {
      { return true; }.issuperset(right())
    }
    fn main() {
      println({ print("left "); set() }.issubset(names(3)));
      println(issuperset({ print("left "); frozenset([]) }, names(7)));
      println({ print("left "); set() }.isdisjoint(names(9)));
      println(left().issubset(right()));
      println(stop(), early());
      let mut data = {1, 2};
      println(data.issuperset({ data = {4,}; [1, 2] }), data);
      let ids = {1n, 2n};
      println(ids.isdisjoint(dict::fromkeys([], value(0))));
      println(ids.issuperset({1: value(7)}), ids.issubset(dict::fromkeys([1, 2], value(0))));
      println(ids.issuperset({1: value(k) for k in range(2)}));

      let nan = float("nan");
      println({1.0,}.isdisjoint([1.0, nan]), {1.0,}.issuperset([0.0, nan]));
      println({1.0,}.isdisjoint([nan, 1.0].reversed()));
    }
    "#,
    concat!(
      "left right true\n",
      "left right false\n",
      "left right true\n",
      "left right true\n",
      "left false true\n",
      "true {4,}\n",
      "true\n",
      "true true\n",
      "true\n",
      "false false\n",
      "false\n",
    ),
  );
}

#[test]
fn set_names_keep_receiver_lexical_and_callable_field_priority() {
  expect(
    r#"
    struct Palette { size: i32 }
    impl Palette {
      fn issubset(self) -> i32 { self.size }
      fn issuperset(self, arg: i32) -> i32 { self.size + arg }
      fn isdisjoint(self) -> str { "own" }
    }
    struct Test { isdisjoint: (i32) => i32 }

    fn main() {
      let color = Palette { size: 3 };
      let check = Test { isdisjoint: n => n * 2 };
      println(color.issubset(), issubset(color), color.issuperset(4), issuperset(color, 5));
      println(color.isdisjoint(), isdisjoint(color), check.isdisjoint(4));
      {
        let issubset = (s: set<i32>) => s.len();
        let issuperset = (s: str, x: str) => s + x;
        let isdisjoint = (test: Test, n: i32) => n + 5;
        println({1, 2}.issubset(), issubset({2,}), issubset(color));
        println("a".issuperset("b"), issuperset(color, 1));
        println(check.isdisjoint(3), isdisjoint(color));
      }
      println({1,}.issubset([1]), {1,}.isdisjoint([1]));
    }
    "#,
    "3 3 7 8\nown own 8\n2 1 3\nab 4\n8 own\ntrue false\n",
  );
}

#[test]
fn checked_keys_and_invalid_inputs_fail_where_evaluated() {
  for test in [
    "s.issubset([1.0, nan])",
    "s.issuperset([1.0, nan])",
    "s.isdisjoint([0.0, nan])",
    "s.isdisjoint([1.0, nan].reversed())",
    "s.issuperset({1: nan}.values())",
    "s.issubset([1.0, nan].step_by(1))",
    "s.isdisjoint([1.0, [1.0][3]])",
    "s.isdisjoint([1.0].step_by(0))",
    "s.issubset([1.0][..2])",
    "set([nan]).issubset({ print(\"skipped\"); [1.0] })",
  ] {
    let source = format!(
      r#"
      fn main() {{
        let nan = float("nan");
        let s = {{1.0,}};
        print("begin");
        println({test});
      }}
      "#
    );
    for result in run(&source) {
      assert!(!result.status.success(), "{test}");
      assert_eq!(result.stdout, b"begin", "{test}");
    }
  }
}
