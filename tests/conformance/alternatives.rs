use super::expect;

#[test]
fn pattern_alternatives_guide() {
  let guide = include_str!("../../rfcs/0027-pattern-alternatives.md");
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
fn the_first_successful_choice_runs_the_guard_only_once() {
  expect(
    r#"
    fn subject(pair: (i32, i32)) -> (i32, i32) { print("s"); pair }
    fn accept(n: i32) -> bool { print("g", n); n > 1 }
    fn choose(pair: (i32, i32)) -> i32 {
      match subject(pair) {
        (0, n) | (n, 1) | (_, n) if accept(n) => n * 10,
        (0, n) | (n, 1) => n + 1,
        _ => -1,
      }
    }
    fn main() {
      for pair in [(0, 1), (2, 1), (0, 4), (3, 7), (8, 0)] {
        let value = choose(pair);
        println("=", value);
      }
      let x = match 3 {
        2 | 3 if accept(0) => "wrong",
        3 | 4 => "ok",
        _ => "wrong",
      };
      println("=", x);
    }
    "#,
    "sg 1= 2\nsg 2= 20\nsg 4= 40\nsg 7= 70\nsg 0= -1\ng 0= ok\n",
  );
}

#[test]
fn union_choices_and_nested_variant_groups_project_only_present_payloads() {
  expect(
    r#"
    type Count = i32;
    type Value = Count | Option<Count> | None;
    struct Row { payload: Value, priority: i32 }
    fn describe(v: Value) -> str {
      match v {
        (0: Count) | None | (Option::None: Option<Count>) => "missing",
        (1 | 2): i32 => "small",
        (n: Count) | (Option::Some(n): Option<i32>) => str(n),
      }
    }
    fn main() {
      let values: [Value] = [0, None, Option::<Count>::None, 2, Option::Some(9), 10];
      println([describe(v) for v in values]);
      let rows = [Row { payload: values[i], priority: i } for i in 0..values.len()];
      let result = [n for r in rows if let Row {
        priority: 1 | 4 | 5,
        payload: (n: i32) | (Option::Some(n): Option<i32>),
      } = r];
      println(result);
    }
    "#,
    "[\"missing\", \"missing\", \"missing\", \"small\", \"9\", \"10\"]\n[9, 10]\n",
  );
}

#[test]
fn ordered_choices_preserve_mutability_shadowing_and_loop_captures() {
  expect(
    r#"
    enum Message<T> { Label(str, T), Id(T, i32), End }
    fn main() {
      let items: [Message<int>] = [
        Message::Id(5n, 2), Message::Label("go", 6n), Message::End, Message::Id(99n, 3)
      ];
      let n = "outer";
      let mut readers: [() => int] = [];
      let mut i = 0;
      while let Option::Some(Message::Label(_, mut n) | Message::Id(mut n, _)) = items.get(i) {
        readers = readers.append(() => n);
        i += 1;
        n += 1;
        println(n);
      }
      println(i, readers[0](), readers[1](), n);
      for item in items {
        if let Message::Id(n, 2 | 3) | Message::Label("go", n) = item {
          println(n);
        } else {
          println(n);
        }
      }
    }
    "#,
    "6\n7\n2 5 6 outer\n5\n6\nouter\n99\n",
  );
}

#[test]
fn nested_alternatives_keep_independent_bindings_and_shared_tail_calls() {
  expect(
    r#"
    enum Step { Left(i32), Right(i32), End }
    fn walk(n: i32, acc: i32) -> i32 {
      let next = if n == 0 { Step::End } else if n % 2 == 0 { Step::Left(n) } else { Step::Right(n) };
      match next {
        Step::Left(i) | Step::Right(i) => walk(i - 1, acc + 1),
        Step::End => acc,
      }
    }
    fn main() {
      let pairs = [(true, 2, 9), (false, 3, 7)];
      for a in pairs {
        for b in pairs {
          let ((true, x, _) | (false, _, x), (true, y, _) | (false, _, y), 3 | 5) = (a, b, 3)
            else { continue; };
          println(x, y);
        }
      }
      println(walk(100000, 0));
    }
    "#,
    "2 2\n2 7\n7 2\n7 7\n100000\n",
  );
}
