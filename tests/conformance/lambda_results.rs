use super::expect;

#[test]
fn declared_lambda_results_guide() {
  super::expect_guide(include_str!("../../rfcs/0133-lambda-results.md"));
}

#[test]
fn a_declared_result_can_be_a_tuple_or_another_function() {
  expect(
    r#"
    fn main() {
      let pair = (x: i32) -> (i32, str) { (x, str(x)) };
      let add = (x: i32) -> (i32) => i32 { (y) -> i32 { x + y } };
      let thunk = () -> () => (i32,) { () -> (i32,) { (9,) } };
      println(pair(5), add(7)(2), thunk()());
    }
    "#,
    "(5, \"5\") 9 (9,)\n",
  );
}

#[test]
fn propagation_can_change_the_success_type_and_preserves_failure() {
  expect(
    r#"
    fn main() {
      let scale = (input: Result<i32, str>) -> Result<(i32, i32), str> {
        let n = input!;
        if n == 0 { return Result::Err("zero"); }
        Result::Ok((n, n * 2))
      };
      println(scale(Result::Ok(3)), scale(Result::Err("bad")), scale(Result::Ok(0)));
    }
    "#,
    "Result::Ok((3, 6)) Result::Err(\"bad\") Result::Err(\"zero\")\n",
  );
}

#[test]
fn generic_inputs_reach_destructuring_and_generic_results_capture_values() {
  expect(
    r#"
    fn remember<T>(value: T) -> (bool) => Option<T> {
      (active) -> Option<T> {
        if !active { return Option::None; }
        Option::Some(value)
      }
    }
    fn through<A, B>(x: A, f: (A) => B) -> B { f(x) }
    fn main() {
      let pick = remember("go");
      println(pick(true), pick(false));
      println(through((2, 3), ((x, y)) -> i32 { x + y }));
    }
    "#,
    "Option::Some(\"go\") Option::None\n5\n",
  );
}

#[test]
fn return_without_a_value_exits_a_unit_callback() {
  expect(
    r#"
    fn main() {
      let show = (n: i32) -> () {
        if n < 0 { return; }
        print(n);
      };
      show(-1);
      show(1);
      show(2);
      println(3);
    }
    "#,
    "123\n",
  );
}

#[test]
fn a_default_lambda_reads_projections_of_an_earlier_input() {
  expect(
    r#"
    fn score((x, y): (i32, i32), f: (i32) => i32 = (n) -> i32 {
      if n < 0 { return y; }
      x + n
    }) -> i32 { f(x - y) }
    fn main() {
      println(score((2, 3)), score((4, 1)));
      println(score((2, 3), f: (n) -> i32 { n + 5 }));
    }
    "#,
    "3 7\n4\n",
  );
}

#[test]
fn nested_returns_exit_the_nearest_callback_and_captures_are_snapshots() {
  expect(
    r#"
    fn main() {
      let mut threshold = 3;
      let limit = (n: i32) -> i32 {
        let select = (n: i32) -> i32 {
          if n < threshold { return -1; }
          n
        };
        1 + select(n)
      };
      threshold = 0;
      println(limit(2), limit(4));
    }
    "#,
    "0 5\n",
  );
}

#[test]
fn the_declared_result_selects_literal_widths_and_empty_elements() {
  expect(
    r#"
    fn main() {
      let pieces = [-1, 1].map((n) -> [bytearray] {
        if n < 0 { return []; };
        [b"goo"]
      });
      let wide = () -> int { 2147483647 + 1 };
      println(pieces, wide());
    }
    "#,
    "[[], [bytearray(b'goo')]] 2147483648\n",
  );
}

#[test]
fn a_lambda_can_name_self_in_a_generic_method() {
  expect(
    r#"
    struct Tag<T> { value: T }
    impl<T> Tag<T> {
      fn replace(self) -> (T) => Self {
        (value) -> Self { Self { value } }
      }
    }
    fn main() {
      let set = (Tag { value: 1 }).replace();
      println(set(4));
    }
    "#,
    "Tag { value: 4 }\n",
  );
}

#[test]
fn the_local_result_can_tag_a_union() {
  expect(
    r#"
    type Value = i32 | str;
    fn main() {
      let choose = (n: i32) -> Value {
        if n < 0 { return "negative"; }
        n
      };
      println(choose(1), choose(-2));
    }
    "#,
    "1 negative\n",
  );
}

#[test]
fn block_callbacks_receive_context_across_branches() {
  expect(
    r#"
    fn main() {
      let normal = false;
      let yes = [1, 2].map(if normal {
        (x) -> int { int(x) }
      } else {
        (x) -> int { return int(x + 2); }
      });
      let op = match normal {
        true => (n: i32) -> str { str(n) },
        false => (n: i32) -> str { "skip" }
      };
      println(yes, op(1));
    }
    "#,
    "[3, 4] skip\n",
  );
}

#[test]
fn a_typed_block_can_be_invoked_immediately() {
  expect(
    r#"
    fn main() {
      println(((x: i32) -> i32 { x + 1 })(2));
      println((x: i32) -> i32 { x + 1 }(3));
      if (() -> bool { true })() { println("yes"); }
    }
    "#,
    "3\n4\nyes\n",
  );
}

#[test]
fn an_early_return_still_supplies_the_static_receiver_type() {
  expect(
    r#"
    struct Tag { id: i32 }
    impl Tag { fn score(self) -> i32 { self.id + 1 } }
    fn score(row: Tag) -> i32 { 0 }
    fn use_f<T>(f: (i32) => T) -> T { f(5) }
    fn main() {
      let get = (x: i32) -> Tag { return Tag { id: x }; };
      println(get(3).score(), score(get(7)));
      println(score(use_f((x) -> Tag { Tag { id: x } })));
    }
    "#,
    "4 8\n6\n",
  );
}

#[test]
fn a_result_marker_is_unambiguous_inside_a_condition() {
  expect(
    r#"
    fn main() {
      if (n: i32) -> bool { n > 0 }(1) { println(42); }
    }
    "#,
    "42\n",
  );
}

#[test]
fn a_lambda_can_give_context_to_an_arrow_in_the_same_list() {
  expect(
    r#"
    fn main() {
      let fs = [(x: i32) -> int { 1 }, x => int(x)];
      let a = [x => x + 1, (x: int) -> int { x * 2 }];
      println(fs[0](5), fs[1](6), a[0](2n), a[1](3n));
    }
    "#,
    "1 6 3 6\n",
  );
}

#[test]
fn a_lambda_block_is_checked_like_a_function_body() {
  expect(
    r#"
    fn main() {
      let empty = () -> dict<str, i32> { {} };
      let skip = () -> () {};
      let value = 5;
      match value {
        x if (x > 0) => println(empty(), skip()),
        _ => println("negative")
      };
    }
    "#,
    "{} None\n",
  );
}
