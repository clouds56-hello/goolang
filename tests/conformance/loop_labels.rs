use super::expect;

#[test]
fn named_loop_guide() {
  super::expect_guide(include_str!("../../rfcs/0065-loop-labels.md"));
}

#[test]
fn for_and_while_targets_keep_their_original_step_and_condition() {
  expect(
    r#"
    fn main() {
      let mut seen = 0;
      let mut kept = 0;
      'rows: for row in [[1, 2], [3, 0], [5, 7], [6, 9], [4]] {
        seen += 1;
        for n in row {
          if n == 0 { continue 'rows; }
          if n > 8 { break 'rows; }
        }
        kept += row.sum();
      }
      println(seen, kept);
      let mut n = 0;
      let mut sum = 0;
      'turns: while n < 7 {
        n += 1;
        loop {
          if n == 5 { break 'turns; }
          if n % 2 == 0 { continue 'turns; }
          sum += n;
          break;
        }
      }
      println(n, sum);
      let mut i = 0;
      let numbers = [3, 5, 7, 9, 1];
      'values: while let Option::Some(v) = numbers.get(i) {
        i += 1;
        for j in 0..=2 {
          if v == 5 { continue 'values; }
          if v == 9 { break 'values; }
          print(v + j);
        }
        print(" ");
      }
      println(i);
    }
    "#,
    "4 15\n5 4\n345 789 4\n",
  );
}

#[test]
fn a_shadowing_label_starts_after_the_for_source() {
  expect(
    r#"
    fn main() {
      let row = 30;
      let a = 'row: loop {
        let b = 'row: loop {
          loop { break 'row 12; }
        };
        break 'row row + b;
      };
      let c = '行: loop { break '行 .5; };
      let d = 'row: loop { break 'row a * 2; };
      let e = loop { break 'value: loop { break 'value d - 1; }; };
      println(a, c, d, e);
      let next = 'outer: loop {
        'outer: for n in { if true { break 'outer 3; }; [4] } {
          println(n);
        }
        break 'outer 5;
      };
      println(next);
    }
    "#,
    "42 0.5 84 83\n3\n",
  );
}

#[test]
fn typed_outer_results_follow_pattern_scopes_guards_and_callbacks() {
  expect(
    r#"
    fn main() {
      let names = ["a", "b", "c"];
      let a = 'outer: loop {
        if names.len() == 0 { break []; }
        for n in names { break 'outer [n]; }
      };
      let b = 'outer: loop {
        if false { break Option::None; }
        while let Option::Some(n) = names.get(1) {
          break 'outer Option::Some(n);
        }
      };
      let c = 'outer: loop {
        if false { break []; }
        let i = 'outer: loop { break 'outer true; };
        let j = loop { break 1; };
        loop { if i { break 'outer [j]; } }
      };
      let d = 'outer: loop {
        if false { break []; }
        let xs = [{ if i == 4 { break 'outer [i]; } i } for i in 0..10];
        break xs;
      };
      let e = 'outer: loop {
        if false { break []; }
        for (i, name) in names.enumerate() {
          match i {
            1 if { break 'outer [name]; } => { continue; },
            _ => (),
          }
        }
      };
      println(a, b, c, d, e);
      let step: (i32) => i32 = 'f: loop {
        for i in 2..4 {
          break 'f n => n + i;
        }
      };
      let data = [1, 2].map('outer: loop { loop { break 'outer v => step(v); } });
      let empty = [].map('outer: loop { loop { break 'outer (v: int) => v.bit_count(); } });
      println(data, empty);
    }
    "#,
    "[\"a\"] Option::Some(\"b\") [1] [4] [\"b\"]\n[3, 4] []\n",
  );
}

#[test]
fn named_control_can_leave_implicit_comprehension_loops() {
  expect(
    r#"
    fn main() {
      let mut visited = 0;
      let mut total = 0;
      'line: for i in 1..6 {
        visited += 1;
        let xs = [{ if i == 3 { continue 'line; } if i == 5 { break 'line; } i * j } for j in 1..3];
        total += xs.sum();
      }
      let first = 'search: loop {
        if false { break Option::None; }
        let unused = {j: { if j == 4 { break 'search Option::Some((i, j)); } i }
          for i in 1..4 for j in 2..6 if i + j == 6};
      };
      let second = 'outer: loop {
        if false { break []; }
        let unused = [v for v in 1..5 if { if v > 2 { break 'outer [v]; } true }];
      };
      println(visited, total, first, second);
    }
    "#,
    "5 21 Option::Some((2, 4)) [3]\n",
  );
}

#[test]
fn conditions_and_break_values_can_transfer_control_again() {
  expect(
    r#"
    fn mark(n: i32) -> i32 { print(n); n }

    fn choose(flag: bool) -> i32 {
      let mut turn = 0;
      'find: loop {
        turn += 1;
        while true {
          break 'find {
            if turn == 1 { continue 'find; }
            if flag { break 'find mark(3); }
            mark(4)
          };
        }
      }
    }

    fn fallback(n: i32, chosen: i32 = 'pick: loop { loop { break 'pick n + 1; } }) -> i32 {
      chosen
    }

    fn main() {
      let mut test = 0;
      let mut ran = 0;
      'again: while {
        test += 1;
        if test == 2 { continue 'again; }
        if test == 5 { break 'again; }
        true
      } {
        ran += 1;
      }
      println(test, ran);
      let a = choose(true);
      let b = choose(false);
      println(a, b, fallback(6));
      let found: int | str = 'answer: loop {
        for i in 0..5 {
          if i == 3 { break 'answer 1 << 65; }
        }
        break "missing";
      };
      let mut raw: bytearray = 'build: loop {
        for _ in 0..1 { break 'build b"goo"; }
      };
      raw[1] = 65;
      println(found, raw);
    }
    "#,
    "5 3\n343 4 7\n36893488147419103232 bytearray(b'gAo')\n",
  );
}

#[test]
fn locals_records_and_labels_use_independent_names() {
  expect(
    r#"
    struct loop {}
    fn main() {
      let record = loop {};
      let loop = true;
      let value = 'loop: loop {
        if loop { break 'loop "hello"; }
      };
      let select = (value: str) => 'loop: loop { break 'loop value; };
      println(record, select(value));
    }
    "#,
    "loop {} hello\n",
  );
}

#[test]
fn outer_breaks_and_continues_cross_deep_loop_nests() {
  let nested = "for _ in 0..1 { ".repeat(56);
  let end = " }".repeat(56);
  let source = format!(
    "fn main() {{
      let mut n = 0;
      let found = 'start: loop {{
        n += 1;
        {nested}
          if n < 3 {{ continue 'start; }}
          break 'start n;
        {end}
      }};
      println(found);
    }}"
  );
  expect(&source, "3\n");
}

#[test]
fn exits_in_arguments_items_slices_and_fields_preserve_source_order() {
  expect(
    r#"
    fn echo(n: i32) -> i32 { print(n); n }

    fn main() {
      let a = 'search: loop {
        if false { break []; }
        let n = echo(n: { if true { break 'search [1]; } 0 });
      };
      let b = 'search: loop {
        if false { break []; }
        let xs = [echo(1), { if true { break 'search ["ok"]; } 4 }, echo(3)];
      };
      let c = 'search: loop {
        if false { break Option::None; }
        let entry = f"msg { { if true { break 'search Option::Some(1); } 2 } }";
      };
      let d = loop {
        if false { break []; }
        let xs = [1, 2][{ if true { break [false]; } 0 }..];
      };
      println(a, b, c, d);
    }
    "#,
    "1[1] [\"ok\"] Option::Some(1) [false]\n",
  );
}
