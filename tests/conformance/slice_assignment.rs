use super::expect;

#[test]
fn slice_assignment_guide() {
  super::expect_guide(include_str!("../../rfcs/0084_slice_assignment.md"));
}

#[test]
fn slice_inputs_get_element_context_including_defaults_and_closures() {
  expect(
    r#"
    fn update<T>(xs: [T], i: i32, j: i32, items: [T], result: [T] = {
      let mut value = xs;
      value[i..j] = items;
      value
    }) -> [T] { result }
    fn main() {
      let xs = [1, 2, 3, 4];
      println(update(xs, 1, 3, xs), xs.update(0, 4, []));
      let mut rows: [[int]] = [[1], [2]];
      rows[..1] = [[], [3, 4]];
      rows[3..] = [[5]];
      let mut parts: [bytearray] = [b"A", b"B"];
      parts[1..] = [b"tea", b"milk"];
      println(rows, parts);
      let mut ops: [(i32) => i32] = [x => x + 1];
      let before = () => ops[0](5);
      ops[..] = [x => x * 2, x => x * 3];
      println(before(), ops[0](5), ops[1](5));
      let mut values: [str | i32] = [1, 2];
      values[1..1] = ["hello", 3];
      println(values);
    }
    "#,
    concat!(
      "[1, 1, 2, 3, 4, 4] []\n",
      "[[], [3, 4], [2], [5]] [bytearray(b'A'), bytearray(b'tea'), bytearray(b'milk')]\n",
      "6 10 15\n[1, \"hello\", 3, 2]\n",
    ),
  );
}

#[test]
fn overlaps_keep_saved_values_and_use_the_visible_part_of_a_view() {
  expect(
    r#"
    fn main() {
      let mut data: bytearray = b"0123456789";
      let view = data.memoryview()[1..9][2..7];
      let saved = () => data;
      data[2..5] = view;
      println(data.decode(), saved().decode(), view.decode());
      data[..2] = data;
      println(data.decode());
      data[2..] = b"";
      data[..0] = memoryview(b"abc")[1..];
      println(data.decode(), saved().decode());
      let mut xs = [0, 1, 2, 3];
      let orig = xs;
      xs[1..2] = xs[2..];
      println(orig, xs);
      xs[..] = [];
      xs[..] = orig;
      xs[2..2] = xs;
      println(xs);
    }
    "#,
    concat!(
      "013456756789 0123456789 34567\n",
      "0134567567893456756789\nbc01 0123456789\n",
      "[0, 1, 2, 3] [0, 2, 3, 2, 3]\n[0, 1, 0, 1, 2, 3, 2, 3]\n",
    ),
  );
}

#[test]
fn source_is_saved_before_bounds_and_replacement_run_left_to_right() {
  expect(
    r#"
    fn main() {
      let mut xs = [0, 1, 2, 3];
      xs[{ print("a"); xs = [7, 8]; 1 }..{ print("b"); xs.len() }] = {
        print("c");
        let saved = xs;
        xs = [99];
        saved
      };
      println(xs);
      let mut data: bytearray = b"abcdef";
      data[{ print("d"); data = b"xy"; 2 }..] = data.memoryview();
      println(data.decode());
      data[..{ print("e"); data = b"Z"; 1 }] = { print("f"); data };
      println(data.decode());
    }
    "#,
    "abc[0, 7, 8, 2, 3]\ndabxy\nefZbxy\n",
  );
}

#[test]
fn early_exits_skip_pending_writes_and_supply_loop_result_types() {
  expect(
    r#"
    fn patch(start: Option<i32>, end: Option<i32>, items: Option<[i32]>) -> Option<[i32]> {
      let mut xs = [1, 2];
      xs[{ print("a"); start? }..{ print("b"); end? }] = { print("c"); items? };
      Option::Some(xs)
    }
    fn main() {
      println(patch(Option::None, Option::None, Option::None));
      println(patch(Option::Some(0), Option::None, Option::None));
      println(patch(Option::Some(-1), Option::Some(4), Option::None));
      println(patch(Option::Some(1), Option::Some(2), Option::Some([3,4])));
      let mut data = [7, 8];
      let exits = [
        [],
        loop { data[{ break [1]; }..] = []; },
        loop { data[..{ break [2]; }] = []; },
        loop { data[..] = { break [3]; }; },
      ];
      println(exits, data);
      for i in range(4) {
        data[0..1] = {
          if i == 2 { continue; }
          if i == 3 { break; };
          [i]
        };
      }
      println(data);
    }
    "#,
    concat!(
      "aOption::None\nabOption::None\nabcOption::None\nabcOption::Some([1, 3, 4])\n",
      "[[], [1], [2], [3]] [7, 8]\n[1, 8]\n",
    ),
  );
}

#[test]
fn both_bounds_and_replacement_run_before_the_interval_is_checked() {
  for (lo, hi) in [
    ("-1", "2"),
    ("2", "1"),
    ("0", "4"),
    ("4", "4"),
    ("-2147483648", "2147483647"),
  ] {
    for (init, value) in [("[1, 2, 3]", "[]"), ("bytearray(b\"abc\")", "b\"\"")] {
      let program = format!(
        r#"
        fn main() {{
          let mut data = {init};
          data[{{ print("s"); {lo} }}..{{ print("e"); {hi} }}] = {{ print("v"); {value} }};
          print("after");
        }}
        "#
      );
      for out in super::run(&program) {
        assert!(!out.status.success(), "{program}");
        assert_eq!(out.stdout, b"sev", "{program}");
      }
    }
  }
}

#[test]
fn byte_array_limit_counts_only_retained_and_inserted_bytes() {
  let source = r#"
    fn main() {
      let mut data = bytearray(b"x" * 16777216);
      data[..2] = b"yz";
      let view = data.memoryview()[1..];
      data[1..] = view;
      println(data.len(), data[..3].decode(), data[16777215]);
      data[1..1] = b"!";
      print("after");
    }
  "#;
  for out in super::run(source) {
    assert!(!out.status.success());
    assert_eq!(out.stdout, b"16777216 yzx 120\n");
  }
}

#[test]
fn a_return_inside_a_bound_skips_the_rest_of_the_call_chain() {
  expect(
    r#"
    fn head() -> i32 {
      let xs = [1];
      xs[{ print("a"); return 3; }..{ print("bad"); 1 }].sum()
    }
    fn tail() -> i32 {
      range(4).reversed()[{ print("b"); 0 }..{ print("c"); return 4; }].len()
    }
    fn write() -> str {
      let mut data: bytearray = b"x";
      data[..] = { return data.decode(); };
    }
    fn main() {
      println(head(), tail(), write());
    }
    "#,
    "abc3 4 x\n",
  );
}
