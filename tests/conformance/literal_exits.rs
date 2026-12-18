use super::expect;

#[test]
fn literal_exits_guide() {
  super::expect_guide(include_str!("../../rfcs/0130-literal-exits.md"));
}

#[test]
fn collection_items_preserve_established_and_later_types() {
  expect(
    r#"
    fn row(n: i32) -> [i32] {
      print(n);
      [n]
    }

    fn stop() -> [i32] {
      [row(3), { return [4]; }, row(5)].flatten()
    }

    fn leading() -> i32 {
      [{ return 2; }, 5].sum()
    }

    fn trailing() -> i32 {
      [5, { return 9; }].sum()
    }

    fn nested() -> [[int]] {
      [[], { return [[7]]; }, [4]]
    }

    fn main() {
      println(stop());
      println(leading(), trailing(), nested());
    }
    "#,
    "3[4]\n2 9 [[7]]\n",
  );
}

#[test]
fn dictionary_keys_are_checked_before_values_and_keep_their_types() {
  expect(
    r#"
    fn mark(n: i32) -> i32 {
      print(n);
      n
    }

    fn key_exit() -> dict<i32, i32> {
      {mark(1): mark(2), { return {8: 9}; }: mark(3), mark(4): mark(5)}
    }

    fn value_exit() -> dict<i32, i32> {
      {mark(1): mark(2), mark(3): { return {6: 7}; }, mark(4): mark(5)}
    }

    fn main() {
      println(key_exit());
      println(value_exit());
    }
    "#,
    "12{8: 9}\n123{6: 7}\n",
  );
}

#[test]
fn set_elements_and_tuple_fields_keep_context_on_exit() {
  expect(
    r#"
    fn winner() -> set<i32> {
      {1, { return {4,}; }, 7}
    }

    fn frozen() -> frozenset<i32> {
      {{ return frozenset([8]); },}
    }

    fn pair() -> (int, str) {
      ({ return (3, "ok"); }, "late")
    }

    fn replaced() -> [bytearray] {
      [{ return [b"a"]; }, { return [b"b"]; }]
    }

    fn main() {
      println(winner(), frozen(), pair(), replaced());
    }
    "#,
    "{4,} frozenset({8,}) (3, \"ok\") [bytearray(b'a')]\n",
  );
}

#[test]
fn break_and_continue_leave_the_loop_at_the_correct_item() {
  expect(
    r#"
    fn score() -> i32 {
      loop {
        let xs = [1, { break 7; }, 3];
        break xs.sum();
      }
    }

    fn mark(n: i32) -> i32 {
      print(n);
      n
    }

    fn main() {
      for i in 0..3 {
        let xs = [mark(i), { continue; }, mark(9)];
        println(xs.sum());
      }
      println(score());
      for i in 0..4 {
        let xs = {i: mark(4), i + 1: { break; }, i + 2: mark(5)};
        println(xs);
      }
      println(" done");
    }
    "#,
    "0127\n4 done\n",
  );
}

#[test]
fn projected_context_reaches_the_first_value_after_exits() {
  expect(
    r#"
    fn selected() -> int {
      [{ return 7; }, 2][1]
    }

    fn lookup() -> bytearray {
      {1: { return b"x"; }, 2: b"a"}[2]
    }

    fn first() -> [i32 | str] {
      [1, { return ["done", 3]; }, "a"]
    }

    fn numbers() -> [Option<int>] {
      [Option::None, { return [Option::Some(5)]; }, Option::Some(7)]
    }

    fn main() {
      println(selected(), lookup(), first(), numbers());
    }
    "#,
    "7 bytearray(b'x') [\"done\", 3] [Option::Some(5)]\n",
  );
}
