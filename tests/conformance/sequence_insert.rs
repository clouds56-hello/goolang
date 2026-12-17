use super::{expect, run};

#[test]
fn insert_guide() {
  super::expect_guide(include_str!("../../rfcs/0116-sequence-insert.md"));
}

#[test]
fn positions_count_from_the_end_and_clip_before_either_extreme() {
  expect(
    r#"
    fn main() {
      for i in [-2147483648, -20, -4, -3, -2, -1, 0, 1, 2, 3, 4, 2147483647] {
        let xs = [1, 2, 3].insert(i, 0);
        let data = insert(b"abc", i, 88n);
        println(i, xs, data.decode());
      }
      println([].insert(-2147483648, -2147483648), b"".insert(2147483647, 255n).hex());
    }
    "#,
    concat!(
      "-2147483648 [0, 1, 2, 3] Xabc\n",
      "-20 [0, 1, 2, 3] Xabc\n",
      "-4 [0, 1, 2, 3] Xabc\n",
      "-3 [0, 1, 2, 3] Xabc\n",
      "-2 [1, 0, 2, 3] aXbc\n",
      "-1 [1, 2, 0, 3] abXc\n",
      "0 [0, 1, 2, 3] Xabc\n",
      "1 [1, 0, 2, 3] aXbc\n",
      "2 [1, 2, 0, 3] abXc\n",
      "3 [1, 2, 3, 0] abcX\n",
      "4 [1, 2, 3, 0] abcX\n",
      "2147483647 [1, 2, 3, 0] abcX\n",
      "[-2147483648] ff\n",
    ),
  );
}

#[test]
fn the_item_and_expected_type_can_complete_the_receiver() {
  expect(
    r#"
    fn add<T>(row: [T], i: i32, item: T) -> [T] { row.insert(i, item) }
    fn id<T>(x: T) -> T { x }
    multi fn read(xs: [i32]) -> str { "narrow" }
    multi fn read(xs: [int]) -> str { "wide" }
    fn main() {
      let wide: [int] | str = insert([], 0, 1);
      let buffers: [bytearray] = [b"a"].insert(-1, b"b");
      let changes: [(int) => int] = [].insert(4, n => n + 1);
      let extra: [[str]] = insert([], -5, []);
      let mixed: [int | str] = [1].insert(0, "x");
      println(wide is [int], buffers, changes[0](4), extra, mixed);
      println(read([].insert(0, 3n)), read([2].insert(-1, 1)));
      println(add([], 1, 3), [].insert(1, []).insert(0, [1]), id([]).insert(1, 2));
      println([].insert(-1, Option::Some(1)).insert(3, Option::None));
      println(range(4).reversed().insert(2, 99), [1].zip(["x"]).insert(0, (2, "y")));
    }
    "#,
    concat!(
      "true [bytearray(b'b'), bytearray(b'a')] 5 [[]] [\"x\", 1]\n",
      "wide narrow\n",
      "[3] [[1], []] [2]\n",
      "[Option::Some(1), Option::None]\n",
      "[3, 2, 99, 1, 0] [(2, \"y\"), (1, \"x\")]\n",
    ),
  );
}

#[test]
fn updates_keep_captured_lists_and_array_views_and_support_typed_callbacks() {
  expect(
    r#"
    struct Note { id: i32 }
    fn main() {
      let mut queue = [Note { id: 1 }, Note { id: 3 }];
      let read = () => queue;
      let note = Note { id: 2 };
      queue = queue.insert(-1, note);
      let old = read();
      println(old.map(n => n.id), queue.map(n => n.id));
      let mut code = b"GO".insert(1, 45n);
      let before = code.memoryview();
      code = code.insert(0, 65);
      code[2] = 66;
      println(before.decode(), code.decode());
      let step: ([i32], i32, i32) => [i32] = insert;
      let add: (bytearray, i32, int) => bytearray = insert;
      let place: (dict<str, i32>, str, i32) => dict<str, i32> = insert;
      println(step([1, 3], 1, 2), add(b"ac", 1, 98).decode(), place({"x": 1}, "x", 5));
    }
    "#,
    "[1, 3] [1, 2, 3]\nG-O AGBO\n[1, 2, 3] abc {\"x\": 5}\n",
  );
}

#[test]
fn a_saved_item_runs_after_the_receiver_and_position_and_respects_exits() {
  expect(
    r#"
    fn pos(i: i32) -> i32 { print("P"); i }
    multi fn make(n: str) -> str { print("S"); n }
    multi fn make(n: i32) -> int { print("I"); int(n) }
    fn front(n: i32) -> i32 {
      let xs = { print("A"); [] }.insert({ if n == 1 { return 1; } pos(-1) }, make(7));
      println(xs);
      let raw = insert({ print("B"); b"ac" }, pos(1), { if n == 2 { return 2; } make(98) });
      println(raw.decode());
      3
    }
    fn main() {
      println(front(0));
      println(front(1));
      println(front(2));
      let r = loop {
        let xs = [1].insert({ break 31; }, { print("never"); 5 });
        println(xs);
      };
      println(r);
    }
    "#,
    "API[7]\nBPIabc\n3\nA1\nAPI[7]\nBP2\n31\n",
  );
}

#[test]
fn members_and_lexical_functions_take_priority() {
  expect(
    r##"
    struct Card { key: str }
    impl Card {
      fn insert(self, extra: str) -> str { self.key + extra }
    }
    struct Holder { insert: (str) => str }
    fn main() {
      let item = Card { key: "A" };
      println(item.insert("!"), insert(item, "?"));
      let h = Holder { insert: text => "[" + text + "]" };
      println(h.insert("x"));
      println(insert([1], 0, 2), b"ab".insert(-1, 42n).decode());
      let insert = (xs: bytes, i: i32, x: i32) => xs.len() + i + x;
      println(b"abc".insert(1, 4), insert(item, "#"));
    }
    "##,
    "A! A?\n[x]\n[2, 1] a*b\n8 A#\n",
  );
}

#[test]
fn direct_insertion_matches_saved_rows_in_logical_order() {
  expect(
    r#"
    fn main() {
      for i in [-2147483648, -4, -1, 0, 1, 4, 2147483647] {
        let rows = (3..11).reversed().step_by(2);
        let saved = rows.insert(i, 99);
        assert((3..11).reversed().step_by(2).insert(i, 99) == saved);
        let letters = "a云🌲e".reversed().enumerate(3);
        let grouped = letters.insert(i, (0, "x"));
        assert("a云🌲e".reversed().enumerate(3).insert(i, (0, "x")) == grouped);
        let pairs = zip(0..9, "abc").reversed();
        assert(pairs.insert(i, (8, "a")) == zip(0..9, "abc").reversed().insert(i, (8, "a")));
        assert(range(0).reversed().insert(i, 7) == [7]);
      }
      println((1..6).reversed().insert(-1, 7));
      println("a云🌲e".reversed().enumerate(3).insert(2, (0, "x")));
      println({"a": 7, "b": 9}.values().insert(1, 8));
      println((1, 2, 4)[1..].insert(-1, 3));
    }
    "#,
    concat!(
      "[5, 4, 3, 2, 7, 1]\n",
      "[(3, \"e\"), (4, \"🌲\"), (0, \"x\"), (5, \"云\"), (6, \"a\")]\n",
      "[7, 8, 9]\n",
      "[2, 3, 4]\n",
    ),
  );
}

#[test]
fn result_sizes_can_reach_both_limits() {
  expect(
    r#"
    fn main() {
      let numbers = ([7] * 4194303).insert(-1, 4);
      println(numbers.len(), numbers[4194302], numbers[4194303]);
      let data = (b"x" * 16777215).insert(-2147483648, 255n);
      println(data.len(), data[0], data[16777215]);
    }
    "#,
    "4194304 4 7\n16777216 255 120\n",
  );
}

#[test]
fn an_invalid_byte_or_oversized_result_fails_after_all_three_arguments() {
  for (source, item) in [
    ("[1] * 4194304", "7"),
    ("range(2147483647).reversed()", "42"),
    ("bytearray(16777216)", "1"),
    (r#"b"z""#, "-1"),
    (r#"b"z""#, "256n"),
    (r#"b"z""#, "1n << 99"),
  ] {
    let program = format!(
      r#"fn main() {{
        print("A");
        ({source}).insert({{ print("B"); -1 }}, {{ print("C"); {item} }});
        print("never");
      }}"#
    );
    for result in run(&program) {
      assert!(!result.status.success(), "{program}");
      assert_eq!(result.stdout, b"ABC", "{program}");
    }
  }
}

#[test]
fn an_early_exit_preserves_list_width_in_a_sibling_branch() {
  expect(
    r#"
    multi fn width(xs: [i32]) -> i32 { 32 }
    multi fn width(xs: [int]) -> i32 { 64 }

    fn check(skip: bool) -> i32 {
      let first = if skip { [1n].reversed().insert({ return 1; }, 2) } else { [4] };
      let second = if skip { [1n].insert(0, { return 2; }) } else { [4] };
      let third = if skip { (1n, 2n)[..].insert(1, { return 3; }) } else { [4] };
      width(first) + width(second) + width(third)
    }

    fn main() { println(check(false), check(true)); }
    "#,
    "192 1\n",
  );
}
