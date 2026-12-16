use super::expect;

#[test]
fn conditional_binding_guide() {
  let program = include_str!("../../rfcs/0017-conditional-bindings.md")
    .split_once("```rust\n")
    .unwrap()
    .1
    .split_once("```")
    .unwrap()
    .0;
  expect(program, "teal 2\ngold 3\nred 5\n");
}

#[test]
fn repeated_inputs_are_evaluated_once_until_mismatch_or_break() {
  expect(
    r#"
    fn read(i: i32) -> Option<(bool, i32)> {
      print(i);
      if i < 5 { Option::Some((i != 3, i)) } else { Option::None }
    }
    fn main() {
      let mut i = 0;
      let mut total = 0;
      while let Option::Some((true, n)) = read(i) {
        i += 1;
        if n == 1 { continue; }
        total += n;
      }
      println(":", total, i);
      while let Option::Some((_, n)) = read(i) {
        if n == 4 { break; }
        i += 1;
      }
      println(":", i);
      while let Option::Some((_, _)) = read(i) { i += 1; }
      println(":", i);
      if let Option::Some((_, n)) = read(i) {
        println("bad", n);
      } else if let Option::Some((false, n)) = read(i - 2) {
        println(":", n);
      } else {
        println("bad");
      }
      if let Option::Some((true, n)) = read(2) { println(":", n); }
    }
    "#,
    "0123: 2 3\n34: 4\n45: 5\n53: 3\n2: 2\n",
  );
}

#[test]
fn conditional_bindings_capture_and_shadow_per_iteration() {
  expect(
    r#"
    fn name(v: str | int | None) -> str {
      let n = "outer";
      let s = if let n: int = v {
        str(n)
      } else if let None = v {
        n
      } else if v is str {
        v
      } else {
        "unreachable"
      };
      s + "/" + n
    }
    fn main() {
      println(name(19n), name(None), name("in"));
      let labels = ["a", "b", "c"];
      let label = "outside";
      let mut saved: [() => str] = [];
      let mut i = 0;
      while let Option::Some(mut label) = labels.get(i) {
        i += 1;
        saved = saved.append(() => label + str(i));
        label += "!";
        println(label);
      }
      println(saved[0](), saved[1](), saved[2](), label);
      let mut active: Option<i32> = Option::Some(9);
      while let Option::Some(n) = active {
        active = Option::None;
        println(n);
      }
    }
    "#,
    "19/outer outer/outer in/outer\na!\nb!\nc!\na1 b2 c3 outside\n9\n",
  );
}

#[test]
fn generic_conditional_bindings_with_return_propagation_and_tail_calls() {
  expect(
    r#"
    enum Only<T> { Entry(Option<T>) }
    fn fallback<T>(item: Only<T>, other: T) -> T {
      if let Only::Entry(Option::Some(x)) = item { return x; }
      other
    }
    fn next(x: Result<Option<i32>, str>) -> Result<i32, str> {
      if let Option::Some(n) = x? { Result::Ok(n + 1) } else { Result::Err("empty") }
    }
    fn count(n: i32, acc: i32) -> i32 {
      if let 0 = n { acc } else { count(n - 1, acc + 1) }
    }
    fn main() {
      println(fallback(Only::Entry(Option::Some("kept")), "lost"));
      let empty: Only<int> = Only::Entry(Option::None);
      println(fallback(empty, 10n));
      let cases: [Result<Option<i32>, str>] = [
        Result::Ok(Option::Some(7)), Result::Ok(Option::None), Result::Err("failed")
      ];
      for arg in cases {
        match next(arg) {
          Result::Ok(n) => println(n),
          Result::Err(e) => println(e),
        }
      }
      println(count(100000, 0));
    }
    "#,
    "kept\n10\n8\nempty\nfailed\n100000\n",
  );
}

#[test]
fn matching_in_nested_loops_and_result_contexts() {
  expect(
    r#"
    struct Flag { enabled: bool, n: i32 }
    fn packet(x: Option<bool>) -> bytearray {
      if let Option::Some(true) = x { b"yes" } else { b"no" }
    }
    fn main() {
      let groups = [[1, 2, 3], [7], [0, 5]];
      let mut i = 0;
      let mut sum = 0;
      while let Option::Some(group) = groups.get(i) {
        i += 1;
        let mut j = 0;
        while let Option::Some(n) = group.get(j) {
          j += 1;
          if let 2 = n { break; }
          if let 0 = n { continue; }
          sum += n;
        }
      }
      if let Flag { enabled: true, n } = (Flag { enabled: true, n: sum }) {
        println(n, packet(Option::Some(true)), packet(Option::None));
      }
    }
    "#,
    "13 bytearray(b'yes') bytearray(b'no')\n",
  );
}
