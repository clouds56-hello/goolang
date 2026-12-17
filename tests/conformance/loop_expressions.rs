use super::expect;

#[test]
fn loop_expression_guide() {
  super::expect_guide(include_str!("../../rfcs/0064_loop_expressions.md"));
}

#[test]
fn bare_break_continue_and_nested_statement_loops() {
  expect(
    r#"
    fn search(words: [str]) -> str {
      let mut i = 0;
      loop {
        let Option::Some(key) = words.get(i) else { break "empty"; };
        i += 1;
        if key == "" { continue; }
        break key;
      }
    }
    fn main() {
      println(search(["", "ready"]), search([]));
      let mut t = 0;
      loop { t += 1; if t == 5 { break; } }
      let value = loop {
        for n in 0..3 {
          t += n;
          if n == 1 { break; }
        }
        let v = loop { break t + 2; };
        break (t, v);
      };
      println(value);
      println((loop { break [1, 2]; }).len());
      println(loop { break 10; } + loop { break 5; });
    }
    "#,
    "ready empty\n(6, 8)\n2\n15\n",
  );
}

#[test]
fn break_values_use_local_pattern_bindings_to_fill_partial_types() {
  expect(
    r#"
    fn select(item: Option<str>, flag: bool) -> [str] {
      let list = loop {
        let Option::Some(word) = item else { break []; };
        if flag { break ["skip"]; }
        break [word];
      };
      list
    }

    fn main() {
      let xs = loop {
        if false { break []; }
        let num = 42;
        break [num];
      };
      let ys = loop {
        if false { break Option::None; }
        if let Option::Some(n) = xs.first() { break Option::Some(n); }
        break Option::None;
      };
      let zs = loop {
        if false { break []; }
        match ys {
          Option::Some(n) => { break [n]; },
          Option::None => { break []; },
        }
      };
      let rows = [[], loop { let n = 7; break [n]; }];
      let words = loop { break []; } + ["tail"];
      println(xs, ys, zs, rows, words);
      println(select(Option::Some("yes"), false), select(Option::None, true));
      println((loop { break []; }) == [123]);
    }
    "#,
    "[42] Option::Some(42) [42] [[], [7]] [\"tail\"]\n[\"yes\"] []\nfalse\n",
  );
}

#[test]
fn callbacks_receive_argument_and_result_context_across_exits() {
  expect(
    r#"
    fn main() {
      let offset = 4;
      let plus: (i32) => i32 = loop { break x => x + offset; };
      let rows = [1, 2].map(loop { break x => plus(x); });
      let more = [3, 4].map(loop { if false { break x => x; } break x => x + 1; });
      let empty = [].map(loop { break (n: int) => n.bin(); });
      println(rows, more, empty);
    }
    "#,
    "[5, 6] [4, 5] []\n",
  );
}

#[test]
fn exit_values_run_once_and_can_return_continue_or_break_early() {
  expect(
    r#"
    fn project(value: Option<i32>) -> Option<i32> {
      let doubled = loop {
        let n = value?;
        if n < 0 { return Option::Some(0); }
        break 2 * n
      };
      Option::Some(doubled)
    }

    fn choose(flag: bool) -> i32 {
      loop { break { if flag { break 3; } 4 }; }
    }

    fn retry(count: i32, limit: i32 = loop { break count + 1; }) -> i32 {
      limit
    }

    fn mark(x: i32) -> i32 { print(x); x }

    fn main() {
      let mut i = 0;
      let pair = loop {
        i += 1;
        break {
          if i == 1 { continue; }
          if i == 2 { break (mark(2), mark(3)); };
          (mark(4), mark(5))
        };
      };
      println(pair, mark(6));
      let mut k = 0;
      loop {
        k += 1;
        if k < 4 { continue; }
        break
      }
      if (loop { break k == 4; }) { println(k, retry(k), retry(k, 30)); }
      println(choose(true), choose(false));
      println(project(Option::Some(21)), project(Option::Some(-1)), project(Option::None));
      println(false && loop { break mark(9) == 9; });
    }
    "#,
    "236(2, 3) 6\n4 5 30\n3 4\nOption::Some(42) Option::Some(0) Option::None\nfalse\n",
  );
}

#[test]
fn context_selects_buffer_width_union_and_fresh_iterations() {
  expect(
    r#"
    fn pick(flag: bool) -> int | str {
      loop {
        if flag { break "off"; }
        break 7;
      }
    }

    fn main() {
      let mut data: bytearray = loop { break b"goo"; };
      let alias = data;
      let mut other: bytearray = loop { break b"goo"; };
      data[0] = 71;
      other[1] = 65;
      let scalar: int = loop { break 1 << 80; };
      let sign = loop { break -0.0; };
      println(data, alias, other, pick(true), pick(false));
      println(scalar, sign.hex());
      let readers = [loop { let offset = i * 2; break () => offset; } for i in 1..4];
      println(readers[0](), readers[1](), readers[2]());
    }
    "#,
    concat!(
      "bytearray(b'Goo') bytearray(b'goo') bytearray(b'gAo') off 7\n",
      "1208925819614629174706176 -0x0.0p+0\n",
      "2 4 6\n",
    ),
  );
}

#[test]
fn either_operand_can_supply_context_without_reordering_effects() {
  expect(
    r#"
    fn main() {
      let names: [int] = [1];
      let raw: [bytearray] = [b"x"];
      println((loop { break names; }) == [1], [1] == (loop { let x = names; break x; }));
      println(raw == (loop { break [b"x"]; }), (loop { break raw; }) == [b"x"]);
      let pair = loop { if false { break ([], [1]); } break ([1], []); };
      let nested = loop { break { if false { break []; }; [1] }; };
      let score = loop {
        let vals = [{ if i == 4 { break; } i } for i in 0..10];
        break vals.sum();
      };
      println(pair, nested, score);
      let values = loop { print("a"); break [1]; } == loop { print("b"); break names; };
      println(values);
    }
    "#,
    "true true\ntrue true\n([1], []) [1] 6\nabtrue\n",
  );
}

#[test]
fn a_visible_struct_and_a_local_can_still_be_named_loop() {
  expect(
    r#"
    fn main() {
      let x = 4;
      let a = loop { x };
      let b = loop { x: 5 };
      let c = loop { ..a };
      let n = loop { break 8; };
      let loop = true;
      if loop { println(a.x, b.x, c.x, n); }
    }
    struct loop { x: i32 }
    "#,
    "4 5 4 8\n",
  );
}

#[test]
fn an_alias_to_an_empty_record_can_still_be_named_loop() {
  expect(
    r#"
    fn main() {
      println(loop {}, loop { break true; });
    }
    type loop = Row;
    struct Row {}
    "#,
    "Row {} true\n",
  );
}

#[test]
fn direct_and_receiver_calls_can_still_be_named_loop() {
  expect(
    r#"
    fn loop(x: i32) -> i32 { x * 2 }
    fn main() {
      println(loop(5), loop { break 3.loop(); }, (loop { break 6; }).loop());
    }
    "#,
    "10 6 12\n",
  );
}

#[test]
fn a_dot_after_break_can_start_a_number_and_after_a_loop_selects_a_field() {
  expect(
    r#"
    fn main() {
      let half = loop { break .5; };
      let imag = loop { break .75j; };
      let n = loop { break (half, imag); }.0;
      println(half, imag, n);
    }
    "#,
    "0.5 0.75j 0.5\n",
  );
}
