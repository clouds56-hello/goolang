use super::expect;

#[test]
fn structural_equality_guide() {
  let guide = include_str!("../../rfcs/0024-value-equality.md");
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
fn nominal_fields_tuples_membership_and_keyed_values_agree() {
  expect(
    r#"
    struct Row<A, B> { id: A, data: B }
    type Label = Row<int, (str, [i32])>;
    enum Signal<T> { On(T), Off, Error(i32, str) }
    type Reading = Signal<Label>;
    fn main() {
      let a = Label { id: 3, data: ("first", [4, 5]) };
      let b = Row { data: ("first", [4, 5]), id: 3n };
      let c = Label { id: 3, data: ("first", [4, 6]) };
      println(a == b, c != a, [a, b] == [b, a], c in [a, b]);
      let good = Reading::On(a);
      let rows = [good, Reading::Off, Reading::Error(1, "oops")];
      println(Signal::On(b) in rows, rows.contains(Signal::Off), rows.contains(Signal::On(c)));
      println(good == Reading::Off, rows[2] == Reading::Error(1, "oops"));
      let other = {"b": [Reading::Off], "a": [Reading::On(b)]};
      let dict1 = {"a": [good], "b": [Reading::Off]};
      println(dict1 == other, dict1 != {"a": [good]}, dict1 == {});
      println(() == (), () != (), (a,) == (b,), (a, 3) != (a, 4));
      println((3, "x") in [(1, "z"), (3, "x")], [4, 5] in [[4], [4, 5]], [] in [[1]]);
      let result: Result<[Label], str> = Result::Ok([a]);
      println(result == Result::Ok([b]), Result::Err("wrong") != result);
    }
    "#,
    concat!(
      "true true true false\n",
      "true true false\nfalse true\n",
      "true true false\ntrue false true true\n",
      "true true false\ntrue true\n",
    ),
  );
}

#[test]
fn equality_keeps_union_tags_and_injects_members_or_subsets() {
  expect(
    r#"
    type Narrow = int | None;
    type Wide = str | int | i32 | None;
    fn main() {
      let a: Wide = 1;
      let b: Narrow = 1n;
      let c: Wide = b;
      let empty: Narrow = None;
      let text: Wide = "cat";
      println(a == b, b != a, a == 1, 1n == a, c == b, b == c);
      println(c == 1n, c == 1, text == "cat", None == empty, empty == None);
      let values: [Wide] = [1, 2n, "tea", None];
      println(values == [1, 2n, "tea", None], [1n, 2n, "tea", None] == values);
      println("tea" in values, 2 in values, values.contains(2n), empty in values);
    }
    "#,
    "false true true false true true\ntrue false true true true\ntrue false\ntrue false true true\n",
  );
}

#[test]
fn contextual_operands_preserve_order_and_do_not_reevaluate_effects() {
  expect(
    r#"
    fn calc(n: i32) -> [int] { print(n); [n + 0n] }
    fn mark(n: i32) -> i32 { print(n); n }
    fn maybe(n: i32) -> Option<int> { print(n); Option::Some(n + 0n) }
    fn main() {
      println([mark(1) + 0n] == calc(2));
      println([] == calc(1), calc(2) != []);
      println(calc(3) == [3], [3] == calc(3));
      println(Option::None != maybe(4), maybe(5) == Option::Some(5));
      println(Option::Some(mark(1) + 0n) == maybe(2));
      let none: [Option<i32>] = [Option::None];
      println(Option::None in none, none.contains(Option::Some(1)));
      let empty: [i32] = [];
      println(list() == empty, empty == list(), empty == [], [] == empty);
      let mut n = 2;
      println([n] == { n += 1; [n] }, n);
    }
    "#,
    "12false\n12false true\n33true true\n45true true\n12false\ntrue false\ntrue true true true\nfalse 3\n",
  );
}

#[test]
fn aliased_values_compare_each_component_even_for_nan_and_negative_zero() {
  expect(
    r#"
    struct Sample { x: float }
    fn main() {
      let nan = float("nan");
      let row = Sample { x: nan };
      let f = [row];
      let d = {"k": f};
      println(f == f, f != f, row in f, d == d, (nan,) == (nan,));
      println([0.0] == [-0.0], (0j,) == (-0j,), Sample { x: 0.0 } == Sample { x: -0.0 });
      let r = Option::Some(row);
      println(r == r, r != r, [r] == [r]);
      let mut buffer: bytearray = b"ab";
      let view = memoryview(buffer);
      buffer[1] = 65;
      println([view] == [memoryview(b"ab")], [buffer] == [b"aA"], [buffer] == [b"ab"]);
      println([range(0, 4, 2)] == [range(0, 3, 2)], [{1, 2}] == [{2, 1}]);
    }
    "#,
    "false true false false false\ntrue true true\nfalse true false\ntrue true false\ntrue true\n",
  );
}

#[test]
fn recursive_generic_data_and_mutual_tail_calls_use_bounded_stack() {
  expect(
    r#"
    enum Chain<T> { Empty, More(T, Chain<T>) }
    enum Left { Last(i32), Next(Right) }
    struct Right { next: Left }
    fn chain(n: i32, end: i32) -> Chain<i32> {
      let mut result: Chain<i32> = Chain::More(end, Chain::Empty);
      for i in 0..n { result = Chain::More(i, result); }
      result
    }
    fn alternate(n: i32, end: i32) -> Left {
      let mut value = Left::Last(end);
      for _ in 0..n { value = Left::Next(Right { next: value }); }
      value
    }
    fn main() {
      let a = chain(50000, 2);
      println(a == chain(50000, 2), a != chain(50000, 3), chain(1, 2) != a);
      let b = alternate(20000, 1);
      println(b == alternate(20000, 1), b != alternate(20000, 2));
      let tree = Tree::Node([Tree::Leaf(3), Tree::Leaf(4)]);
      println(tree == Tree::Node([Tree::Leaf(3), Tree::Leaf(4)]), tree == Tree::Node([]));
    }
    enum Tree { Node([Tree]), Leaf(i32) }
    "#,
    "true true true\ntrue true\ntrue false\n",
  );
}

#[test]
fn a_mismatch_skips_non_tail_recursive_data() {
  expect(
    r#"
    enum Tree { Leaf, Children([Tree]) }
    struct Entry { id: i32, body: Tree }
    fn main() {
      let mut deep = Tree::Leaf;
      for _ in 0..5000 { deep = Tree::Children([deep]); }
      let a = Entry { id: 1, body: deep };
      let b = Entry { id: 2, body: deep };
      println(a != b, (1, deep) != (2, deep), [a] != [b], [deep] != [deep, deep]);
      println(deep != Tree::Leaf, Option::Some(deep) != Option::None);
    }
    "#,
    "true true true true\ntrue true\n",
  );
}
