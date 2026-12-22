use super::{expect, run};

#[test]
fn inclusive_slice_guide() {
  super::expect_guide(include_str!("../../rfcs/0110-inclusive-slices.md"));
}

#[test]
fn read_and_edit_context_flows_through_list_items_and_defaults() {
  expect(
    r#"
    fn take_part<T>(xs: [T], last: i32, answer: [T] = xs[..=last]) -> [T] { answer }
    fn edit<T>(xs: [T], first: i32, last: i32, items: [T], answer: [T] = {
      let mut copy = xs;
      copy[first..=last] = items;
      copy
    }) -> [T] { answer }

    fn main() {
      let mut part: bytearray = b" abc ".strip()[..=1];
      part[0..=0] = b"XY";
      let ints: [int] = [2147483647 + 1, 2, 3][..=1];
      let labels: [bytearray] = [b"AB", b"CD"][1..=1];
      let mut fs: [(i32) => i32] = [n => n + 1, n => n + 2][..=0];
      let prior = () => fs[0](10);
      fs[..=0] = [n => n * 2];
      println(part, ints, labels, prior(), fs[0](10));
      let xs = [1, 2, 3, 4];
      println(xs.take_part(1), edit(xs, 0, 2, []), xs.edit(1, 1, xs[..=1]));
    }
    "#,
    r#"bytearray(b'XYb') [2147483648, 2] [bytearray(b'CD')] 11 20
[1, 2] [4] [1, 1, 2, 3, 4]
"#,
  );
}

#[test]
fn source_and_bounds_run_once_and_overlaps_keep_their_snapshots() {
  expect(
    r#"
    fn source() -> [i32] { print("a"); [0, 1, 2, 3] }
    fn pos(mark: str, index: i32) -> i32 { print(mark); index }
    fn main() {
      println(source()[pos("b", 1)..=pos("c", 2)]);
      let mut xs = [0, 1, 2, 3];
      let original = () => xs;
      xs[{ print("d"); xs = [7, 8]; 1 }..={ print("e"); xs.len() }] = {
        print("f");
        let items = xs;
        xs = [99];
        items
      };
      println(xs, original());
      let mut data: bytearray = b"abcdef";
      let view = data.memoryview();
      data[1..=3] = view[2..=4];
      data[..=1] = data[2..=4];
      println(data.decode(), view.decode(), view[1..=4][1..=2].decode());
    }
    "#,
    r#"abc[1, 2]
def[0, 7, 8, 3] [0, 1, 2, 3]
deedeef abcdef cd
"#,
  );
}

#[test]
fn exits_can_skip_an_inclusive_read_or_write_and_supply_a_loop_result() {
  expect(
    r#"
    fn pick(last: Option<i32>) -> Option<str> {
      Option::Some("Moon"[{ print("r"); 1 }..={ print("s"); last! }])
    }
    fn patch(i: Option<i32>, j: Option<i32>, items: Option<[i32]>) -> Option<[i32]> {
      let mut xs = [1, 2, 3];
      xs[{ print("a"); i! }..={ print("b"); j! }] = { print("c"); items! };
      Option::Some(xs)
    }
    fn main() {
      println(pick(Option::None), pick(Option::Some(2)));
      println(patch(Option::None, Option::None, Option::None));
      println(patch(Option::Some(0), Option::None, Option::None));
      println(patch(Option::Some(-1), Option::Some(4), Option::None));
      println(patch(Option::Some(1), Option::Some(2), Option::Some([4])));
      let mut data = [7, 8];
      let exits = [
        [],
        loop { data[{ break [1]; }..=0] = []; },
        loop { data[..={ break [2]; }] = []; },
        loop { data[1..=1] = { break [3]; }; },
        loop { let ignored = data[..={ break [4]; }]; },
      ];
      println(exits, data);
    }
    "#,
    r#"rsrsOption::None Option::Some("oo")
aOption::None
abOption::None
abcOption::None
abcOption::Some([1, 4])
[[], [1], [2], [3], [4]] [7, 8]
"#,
  );
}

#[test]
fn direct_windows_and_range_boundaries_stay_compact_near_i32_limits() {
  expect(
    r#"
    fn main() {
      let top = 2147483647;
      let xs = range(top);
      println(xs[..=top - 1].len(), list(xs[top - 3..=top - 1]));
      println(xs.reversed()[..=2], xs.reversed()[top - 3..=top - 1]);
      println(xs.reversed().step_by(2)[..=1], xs.enumerate(1)[top - 2..=top - 1]);
      println(zip(xs, xs.reversed())[1..=2]);
      println(xs.reversed()[1..=top - 1][..=1].last());
      println(xs[..=top - 1].step_by(top).first());
      println(range(-2147483648, 2147483647, 3)[1431655764..=1431655764]);
      println(range(2147483647, -2147483648, -3)[1431655764..=1431655764]);
    }
    "#,
    r#"2147483647 [2147483644, 2147483645, 2147483646]
[2147483646, 2147483645, 2147483644] [2, 1, 0]
[2147483646, 2147483644] [(2147483646, 2147483645), (2147483647, 2147483646)]
[(1, 2147483645), (2, 2147483644)]
Option::Some(2147483644)
Option::Some(0)
range(2147483644, 2147483647, 3)
range(-2147483645, -2147483648, -3)
"#,
  );
}

#[test]
fn unicode_scalars_and_composed_rows_keep_their_positions() {
  expect(
    r#"
    fn main() {
      let labels = "A月🌙éΣZ";
      println(labels[..=0], labels[1..=4], labels[2..=2]);
      println(labels.enumerate(2).reversed()[1..=3].reversed());
      println(labels.step_by(2)[..=1], labels.reversed()[2..=4].step_by(2));
      let r = range(18, 1, -3);
      println(r[..=2], r[2..=5], r[5..=5]);
      println(zip(labels, r)[1..=4].get(2));
      println(r.enumerate()[..=3][1..=2].map(((i, v)) => i + v));
    }
    "#,
    r#"A 月🌙éΣ 🌙
[(4, "🌙"), (5, "é"), (6, "Σ")]
["A", "🌙"] ["é", "月"]
range(18, 9, -3) range(12, 1, -3) range(3, 1, -3)
Option::Some(("é", 9))
[16, 14]
"#,
  );
}

#[test]
fn an_inclusive_slice_requires_an_existing_last_position() {
  for source in [
    "list::<i32>()[..=0]",
    r#""x"[1..=0]"#,
    r#"b"x"[..=-1]"#,
    r#"memoryview(b"hi")[..=2]"#,
    r#"bytearray(b"abc")[-1..=1]"#,
    "range(2147483647)[..=2147483647]",
    "range(3).reversed()[..=3].take(0)",
    r#"zip([1, 2], "x")[1..=1].first()"#,
  ] {
    let program = format!("fn main() {{ println({source}); }}");
    for output in run(&program) {
      assert!(!output.status.success(), "{source}");
      assert!(output.stdout.is_empty(), "{source}");
    }
  }
}

#[test]
fn check_original_bounds_after_evaluating_the_replacement() {
  for (first, last) in [("1", "0"), ("0", "3"), ("0", "2147483647")] {
    let source = format!(
      r#"
      fn main() {{
        let mut data = [1, 2, 3];
        data[{{ print("s"); {first} }}..={{ print("e"); {last} }}] = {{
          print("v");
          data = [4, 5, 6, 7];
          data
        }};
        print("after");
      }}
      "#
    );
    for output in run(&source) {
      assert!(!output.status.success());
      assert_eq!(output.stdout, b"sev");
    }
  }
}

#[test]
fn inclusive_replacement_counts_the_last_byte_once_at_the_limit() {
  let source = r#"
    fn main() {
      let mut data = bytearray(16777216);
      data[16777215..=16777215] = b"Z";
      println(data.len(), data[16777215]);
      data[..=0] = b"xy";
      println("after");
    }
  "#;
  for output in run(source) {
    assert!(!output.status.success());
    assert_eq!(output.stdout, b"16777216 90\n");
  }
}
