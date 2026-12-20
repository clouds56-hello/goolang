use super::expect;

#[test]
fn chain_guide() {
  super::expect_guide(include_str!("../../rfcs/0070-condition-chains.md"));
}

#[test]
fn ordinary_boolean_precedence_and_lone_binding_inputs_stay_unchanged() {
  expect(
    r#"
    fn maybe(n: i32) -> Option<i32> { Option::Some(n) }
    fn flip(flag: bool) -> bool { !flag }
    fn main() {
      for a in [false, true] {
        for b in [false, true] {
          println(a, b, if let false = a && b { 1 } else { 0 },
            if let false = a || b { 1 } else { 0 },
            if let false = (a || b) && a { 1 } else { 0 },
            if (a && b).flip() { 1 } else { 0 },
            if a || b && !a { 1 } else { 0 });
        }
      }
      if let Option::Some(n) = 12.maybe() { println(n); }
      println([n for n in [1, 3, 6] if n > 2 && n < 5 || n == 6]);
    }
    "#,
    concat!(
      "false false 1 1 1 1 0\n",
      "false true 1 0 1 1 1\n",
      "true false 1 0 0 1 1\n",
      "true true 0 0 0 0 1\n",
      "12\n",
      "[3, 6]\n",
    ),
  );
}

#[test]
fn later_operands_run_once_and_only_after_success() {
  expect(
    r#"
    fn probe(label: str, n: i32) -> Option<i32> {
      print(label);
      if n > 0 { Option::Some(n) } else { Option::None }
    }
    fn passes(label: str, b: bool) -> bool { print(label); b }
    fn decide(a: i32, b: i32) -> i32 {
      let n = 9;
      if passes("A", a >= 0)
        && let Option::Some(n) = probe("B", a)
        && passes("C", n < 4)
        && let Option::Some(n) = probe("D", n + b)
        && passes("E", n < 7) {
        n
      } else if let Option::Some(x) = probe("F", n - 1) && passes("G", a != 3) {
        x
      } else {
        n
      }
    }
    fn main() {
      for (a, b) in [(-1, 1), (0, 1), (4, 1), (2, -2), (1, 6), (2, 3), (3, 8)] {
        println(decide(a, b));
      }
      let mut t = 0;
      let old = 77;
      if let Option::Some(mut old) = probe("X", 5)
        && { old += 2; t = old; false }
        && let [x] = [1 / t] {
        println("bad", old, x);
      } else {
        println(t, old);
      }
      let zero = 0;
      if false && let [v] = [1 / zero] && v != 0 { println("bad"); }
    }
    "#,
    "AFG8\nABFG8\nABCFG8\nABCDFG8\nABCDEFG8\nABCDE5\nABCDEFG9\nX7 77\n",
  );
}

#[test]
fn while_loops_and_comprehensions_refresh_captured_bindings() {
  expect(
    r#"
    fn sample(i: i32) -> Option<(str, i32)> {
      print(i);
      [("A", 2), ("B", 1), ("C", 3), ("Z", 0), ("D", 4)].get(i)
    }

    fn main() {
      let mut i = 0;
      let n = "outer";
      let mut callbacks: [() => str] = [];
      'scan: while i < 6
        && let Option::Some((k, mut n)) = sample(i)
        && n > 0
        && let Option::Some(suffix) = ["", "i", "ii", "iii"].get(n) {
        i += 1;
        for _ in 0..1 {
          if n == 1 { continue 'scan; }
          callbacks = callbacks.append(() => k + suffix + str(n));
          n += 10;
        }
      }
      println("/", i, n, callbacks[0](), callbacks[1]());
      let data = [[2, 3], [], [7, 1], [2, 5], [0, 0], [4, 6]];
      println([(x, y, j) for r in data
        if let [x, y] = r && x < y
        for j in 1..x if j == 1]);
      println({x: y for r in data if r.len() != 0 && let [x, y] = r && x < y});
      println({x for r in data if let [x, y] = r && (x < y || x == 0)});
      let fs = [() => x + y for r in data if let [x, y] = r && x < y];
      println(fs[0](), fs[1](), fs[2]());
    }
    "#,
    "0123/ 3 outer Aii2 Ciii3\n[(2, 3, 1), (2, 5, 1), (4, 6, 1)]\n{2: 5, 4: 6}\n{0, 2, 4}\n5 7 10\n",
  );
}

#[test]
fn immutable_union_members_narrow_only_on_success() {
  expect(
    r#"
    type Item = i32 | str | None;
    fn field(x: Item, enabled: bool) -> str {
      if x is str && enabled && let [k, v] = x.split("=") && k.len() > 0 {
        k + "/" + v
      } else if let n: i32 = x && n > 0 {
        str(n)
      } else {
        match x { s: str => "other " + s, _: i32 => "small", None => "missing" }
      }
    }
    fn main() {
      let data: [Item] = ["k=v", "=3", 7, None, 0, "none", "a=b=c"];
      for x in data { println(field(x, true)); }
      let mut i = 0;
      while let Option::Some(v) = data.get(i) && v is str && v.len() > 0 {
        println(v.upper());
        i += 1;
      }
      let out = [v.upper() for (i, _) in data.enumerate()
        if let Option::Some(v) = data.get(i) && v is str && v.len() == 3];
      println(out);
    }
    "#,
    "k/v\nother =3\n7\nmissing\nsmall\nother none\nother a=b=c\nK=V\n=3\n[\"K=V\"]\n",
  );
}

#[test]
fn related_types_and_callbacks_see_the_right_bindings() {
  expect(
    r#"
    fn choose(xs: [i32], active: bool, start: i32, limit: i32,
      fallback: i32 = if active && let Option::Some(n) = xs.get(start) && n <= limit {
        n
      } else { -1 }) -> i32 { fallback }
    fn main() {
      let rows = [[2, 3], [7], []];
      for row in rows {
        let a = if let [x, y] = row && x < y { [] } else { [1] };
        let b = if row.len() > 0 && let [x, ..] = row { [x] } else { [] };
        let c = if let [x, ..] = row && let Option::Some(y) = row.get(1) && y > x {
          Option::Some((x, y))
        } else { Option::None };
        let d = [1, 2].map(if let [x, ..] = row && x > 0 { v => v + x } else { v => v });
        println(a, b, c, d);
        println(choose(row, true, 0, 4), choose(row, false, 0, 9), choose(row, true, 0, 1, 99));
      }
      let f = (n: i32) => if n > 0 && let [x, ..] = [n] { () => x } else { () => n - 1 };
      println(f(4)(), f(-1)());
    }
    "#,
    concat!(
      "[] [2] Option::Some((2, 3)) [3, 4]\n",
      "2 -1 99\n",
      "[1] [7] Option::None [8, 9]\n",
      "-1 -1 99\n",
      "[1] [] Option::None [1, 2]\n",
      "-1 -1 99\n",
      "4 -2\n",
    ),
  );
}

#[test]
fn propagation_tail_calls_and_labeled_exits_preserve_their_targets() {
  expect(
    r#"
    fn advance(v: Result<Option<i32>, str>, enabled: bool) -> Result<i32, str> {
      if enabled && let Option::Some(n) = v? && n > 2 {
        Result::Ok(n + 1)
      } else {
        Result::Ok(0)
      }
    }

    fn tail(n: i32, total: i32) -> i32 {
      if n > 0 && let Option::Some(i) = Option::Some(n - 1) && i >= 0 {
        tail(i, total + 1)
      } else { total }
    }

    fn early(v: i32) -> i32 {
      if let [n] = [v] && n == 0 && { return 4; } { return 6; }
      if let [n] = [v] && { if n == 1 { return 8; } n == 2 } { 10 } else { 12 }
    }

    fn main() {
      let values: [Result<Option<i32>, str>] = [
        Result::Ok(Option::Some(4)), Result::Ok(Option::None), Result::Err("bad"),
      ];
      for value in values {
        println(advance(value, true), advance(value, false));
      }
      println(tail(100000, 0), early(0), early(1), early(2), early(3));
      let found = 'outer: loop {
        while let Option::Some(row) = [[4]].get(0) && let [n] = row
          && { if n > 0 { break 'outer n; } false } {
          break;
        }
        break -1;
      };
      println(found);
    }
    "#,
    concat!(
      "Result::Ok(5) Result::Ok(0)\n",
      "Result::Ok(0) Result::Ok(0)\n",
      "Result::Err(\"bad\") Result::Ok(0)\n",
      "100000 4 8 10 12\n",
      "4\n",
    ),
  );
}

#[test]
fn alternatives_and_direct_traversals_share_the_condition_scope() {
  expect(
    r#"
    enum Entry { Pair(i32, i32), Two(i32, i32), Single(i32), End }
    struct Packet { good: bool, samples: [i32] }
    fn main() {
      let entries = [Entry::Pair(5, 7), Entry::Two(8, 6), Entry::End, Entry::Single(5)];
      for e in entries {
        if let Entry::Pair(a, b) | Entry::Two(a, b) = e
          && let Option::Some(v) = [a, b].get(0)
          && (v == b || v < b) {
          println(a, b);
        } else if let Entry::Single(x) = e && x >= 4 {
          println("one", x);
        } else { println("other"); }
      }
      let packet = Packet { good: true, samples: [10, 20, 30, 40] };
      if let Packet { good: true, samples } = packet
        && let [(0, a), .., (_, b)] = samples.enumerate()
        && let Option::Some(answer) = [a, b].largest() {
        println(answer);
      }
    }
    fn largest(xs: [i32]) -> Option<i32> { xs.max() }
    "#,
    "5 7\nother\nother\none 5\n40\n",
  );
}

#[test]
fn later_breaks_can_type_earlier_literals_in_loops() {
  expect(
    r#"
    fn main() {
      let a = loop {
        if false { break []; }
        if let [x, y] = [3, 4] && { break [x, y]; } {}
        break [];
      };
      let b = 'rows: loop {
        if false { break []; }
        while let [x] = [8] && let [y] = [x] && y > 0 {
          break 'rows [y];
        }
        break [];
      };
      let c = 'pick: loop {
        if false { break []; }
        let _ = [n for row in [[11]] if let [n] = row && { break 'pick [n]; }];
        break [];
      };
      let d = if let [x] = [1] && let [(y, z)] = [(x, [x])] && y > 0 {
        if false { [] } else { z }
      } else { [] };
      println(a, b, c, d);
    }
    "#,
    "[3, 4] [8] [11] [1]\n",
  );
}

#[test]
fn parameters_referenced_in_later_tests_are_available_to_defaults() {
  expect(
    r#"
    fn field(seed: i32, start: i32, names: [str], min: i32,
      key: str = if seed >= 0 && let Option::Some(s) = names.get(start)
        && let [id, tag] = s.split("/") && tag.len() >= min {
        id
      } else { "?" }) -> str { key }
    fn count(values: [i32], n: i32,
      total: i32 = {
        let mut last = 0;
        let mut i = 0;
        while let Option::Some(x) = values.get(i) && x <= n {
          last += x;
          i += 1;
        }
        last
      }) -> i32 { total }
    fn take(xs: [i32], limit: i32,
      out: [i32] = [a for i in xs if i >= 0 && let [a] = [i] && a < limit]) -> [i32] { out }
    fn main() {
      let names = ["id/cat", "k/it", "word"];
      println(field(1, 0, names, 3), field(0, 1, names, 3), field(1, 2, names, 2));
      println(count([2, 3, 4], 3), count([2, 3, 4], 0));
      println(take([-3, 5, 4, 2], 5));
    }
    "#,
    "id ? ?\n5 0\n[4, 2]\n",
  );
}

#[test]
fn negated_union_tests_refine_both_arms_and_the_surviving_value() {
  expect(
    r#"
    type Input = i32 | str | bool | None;
    fn number(x: i32) -> i32 { x + 1 }
    fn describe(x: Input) -> str {
      if x is not str {
        if x is not bool {
          if x is not None { str(number(x)) } else { str(x) }
        } else if x { "yes" } else { "no" }
      } else { x.upper() }
    }
    fn after(x: Input) -> str {
      if x is not str { return describe(x); }
      x.lower()
    }
    fn before(x: Input) -> str {
      if x is not i32 { print("r"); } else { return str(number(x)); }
      if x is not None { return describe(x); }
      str(x)
    }
    fn maybe(x: str | None) -> i32 {
      if x is not None { x.len() } else { let n: NoneType = x; 0 }
    }
    fn main() {
      let data: [Input] = ["Hi", 6, true, None, false];
      for x in data { println(describe(x), after(x), before(x)); }
      let rows: [str | None] = [None, "four", "one"];
      println([s.upper() for s in rows if s is not None], rows.map(maybe));
    }
    "#,
    "rHI hi HI\n7 7 7\nryes yes yes\nrNone None None\nrno no no\n[\"FOUR\", \"ONE\"] [0, 4, 3]\n",
  );
}

#[test]
fn negated_chain_refines_only_success_and_not_is_still_a_type_name() {
  expect(
    r#"
    type not = str;
    fn show(x: i32 | not) -> str {
      if x is not { return x.upper(); }
      str(x + 1)
    }
    fn choose(x: str | i32 | None) -> str {
      if x is not None && let true = true && x is not i32 && x.len() > 1 {
        x.upper()
      } else if x is None { "none" }
      else if x is i32 { str(x + 1) }
      else { x }
    }
    fn read(x: i32 | not) -> str {
      if x is not not { str(x + 1) } else { x.lower() }
    }
    fn kind(value: bool) -> i32 { if value { 1 } else { 0 } }
    fn selected(x: (i32, str) | [i32] | None) -> i32 {
      if x is not (i32, str) {
        if x is not [i32] { return 0; }
        x.len()
      } else { x.0 }
    }
    fn main() {
      println(show("ok"), show(3), read("OK"), read(2));
      println(choose(None), choose(4), choose("a"), choose("ab"));
      let x: str | i32 = 2;
      println(x is not str.kind(), x is i32.kind(), x is not not);
      println(selected(None), selected([3, 4]), selected((5, "x")));
    }
    "#,
    "OK 4 ok 3\nnone 5 a AB\n1 1 true\n0 2 5\n",
  );
}
