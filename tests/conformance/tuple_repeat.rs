use super::expect;

#[test]
fn tuple_repetition_guide() {
  super::expect_guide(include_str!("../../rfcs/0120-tuple-repetition.md"));
}

#[test]
fn fields_keep_types_and_positions() {
  expect(
    r#"
    fn main() {
      let pair = (1, "ok");
      let (a, b, c, d) = pair * 2;
      println(a + c, b + d);
      println(2n * (pair,), ((),) * 2, pair);
      let rows = (((1,), true) * 2) * 3;
      println(rows.len(), rows.10.0, rows.11);
    }
    "#,
    "2 okok\n((1, \"ok\"), (1, \"ok\")) (None, None) (1, \"ok\")\n12 1 true\n",
  );
}

#[test]
fn repeat_constants_and_generic_results() {
  expect(
    r#"
    fn twice<T>(value: T) -> (T, T) {
      (value,) * TIMES
    }

    fn make<T>(item: T) -> (T,) { (item,) }

    fn main() {
      let names: ([str], [str]) = TIMES * make([]);
      let mixed: (int, bytearray, int, bytearray) = 2 * (1, b"ok");
      println(names, mixed.0 + mixed.2, mixed.1.decode(), mixed.3[0]);
      let pair: (int, int) | str = (5,) * TIMES;
      println(twice(true), twice(("x", 1)), pair);
    }

    const TIMES: int = 1n + 1;
    "#,
    "([], []) 2 ok 111\n(true, true) ((\"x\", 1), (\"x\", 1)) (5, 5)\n",
  );
}

#[test]
fn evaluate_each_field_once_in_order() {
  expect(
    r#"
    fn note(mark: str, n: i32) -> i32 {
      print(mark);
      n
    }

    fn main() {
      let p = (note("a", 1), note("b", 2)) * 3 + 2 * (note("c", 7),);
      println(p);
      let mut counter = 0;
      let copies = 3 * ({ counter += 1; (x: i32) => x + counter },);
      counter += 4;
      println(counter, copies.0(5), copies.1(6), copies.2(7));
    }
    "#,
    "abc(1, 2, 1, 2, 1, 2, 7, 7)\n5 6 7 8\n",
  );
}

#[test]
fn selection_and_sequence_context_reach_the_source_once() {
  expect(
    r#"
    fn main() {
      let ids: [int] = ((1,) + ([],) * 2).2;
      let buf: bytearray = ((b"go", 1) * 3).4;
      let one: [str] = (2 * (([],) * 3))[5];
      let all: [int] = list(3n * (1,));
      println(ids, buf.decode(), one, all);
      println(list(([],) * 2 + ([3],)));
      let d: dict<str, [int]> = dict((("x", []),) * 2);
      let v: [int] = dict(2 * (("y", []),))["y"];
      println(d["x"], v);
    }
    "#,
    "[] go [] [1, 1, 1]\n[[], [], [3]]\n[] []\n",
  );
}

#[test]
fn tuple_callbacks_accept_context_and_preserve_snapshots() {
  expect(
    r#"
    type Adjust = (int) => int;

    fn main() {
      let mut n: int = 3;
      let f: (Adjust, Adjust) = (x => x + n,) * 2;
      n += 2;
      let g: Adjust = (3 * (v => v + n,)).2;
      println(f.0(1), f.1(2), g(3));
      let mut data: bytearray = b"abc";
      let row = (data, data.memoryview()) * 2;
      data[0] = 120;
      println(row.0.decode(), row.2.decode(), row.3[0], data.decode());
    }
    "#,
    "4 5 8\nabc abc 97 xbc\n",
  );
}

#[test]
fn repetitions_allow_indexing_traversal_and_fixed_assignment() {
  expect(
    r#"
    fn main() {
      let mut row = 3 * (1, 2);
      row *= 1n;
      let mut values = [row];
      values[0] *= 1;
      println(row[5], row[2..5], row.sum(), row.reversed().take(3).list());
      println(row.map(x => x * 2), values[0].len());
      println(".".join(("red", "blue") * 2));
    }
    "#,
    "2 [1, 2, 1] 9 [2, 1, 2]\n[2, 4, 2, 4, 2, 4] 6\nred.blue.red.blue\n",
  );
}

#[test]
fn overloads_and_exits_keep_ordinary_rules() {
  expect(
    r#"
    multi fn part(i: i32) -> (int,) { (int(i),) }
    multi fn part(flag: bool) -> i32 { if flag { 3 } else { 1 } }

    fn branch(early: bool) -> (int, int) {
      let pair = if early { return (8n, 9n); } else { 6.part() };
      pair * 2
    }

    fn main() {
      println(2 * part(7), part(true) * 2);
      println(branch(true), branch(false));
      let x: (int, int, str) = (loop { break (1,); }) * 2 + ("done",);
      println(x);
    }
    "#,
    "(7, 7) 6\n(8, 9) (6, 6)\n(1, 1, \"done\")\n",
  );
}

#[test]
fn dynamic_reads_keep_the_bounds_of_the_full_tuple() {
  for index in [-1, 6] {
    let source = format!("fn main() {{ let row = (1, 2) * 3; println(row[{index}]); }}");
    for output in super::run(&source) {
      assert!(!output.status.success());
    }
  }
}

#[test]
fn dynamic_reads_reach_both_ends_at_the_type_limit() {
  expect(
    r#"
    fn main() {
      let row = 5461 * (7, 2, 9);
      println(row.len(), row[0], row[8192], row[16382]);
    }
    "#,
    "16383 7 9 9\n",
  );
}
