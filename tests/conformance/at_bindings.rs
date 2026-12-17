use super::expect;

#[test]
fn at_binding_guide() {
  super::expect_guide(include_str!("../../rfcs/0072_at_bindings.md"));
}

#[test]
fn retain_records_variants_and_fields_without_repeating_effects() {
  expect(
    r#"
    struct Route { id: i32, ends: (i32, i32) }
    enum Entry { Ready(Route), Blocked(Route), Missing }
    fn sample(n: i32) -> Entry {
      print(n);
      let r = Route { id: n, ends: (n, n * 2) };
      if n == 0 { Entry::Missing } else if n > 2 { Entry::Blocked(r) } else { Entry::Ready(r) }
    }
    fn inspect(n: i32) -> str {
      match sample(n) {
        event @ Entry::Ready(route @ Route { id: code @ (1 | 2), ends: pair @ (a, b) })
          if let copy @ [_, last] = [a, b] && last == pair.1 => {
          assert(event == Entry::Ready(route));
          assert(route.id == code && route.ends == pair);
          f" ok {pair} {copy}"
        },
        all @ (Entry::Ready(r) | Entry::Blocked(r)) => f" other {r.id} {all}",
        e @ Entry::Missing => f" none {e}",
      }
    }
    fn main() {
      for i in 0..4 { println(inspect(i)); }
      let entry @ other @ (x, y) = (2, "port");
      println(entry, other, x, y);
      let route @ Route { ends: both @ (a, b), .. } = Route { id: 4, ends: (5, 9) };
      println(route.id, both, b - a);
    }
    "#,
    concat!(
      "0 none Entry::Missing\n",
      "1 ok (1, 2) [1, 2]\n",
      "2 ok (2, 4) [2, 4]\n",
      "3 other 3 Entry::Blocked(Route { id: 3, ends: (3, 6) })\n",
      "(2, \"port\") (2, \"port\") 2 port\n",
      "4 (5, 9) 4\n",
    ),
  );
}

#[test]
fn whole_and_inner_bindings_have_independent_mutability_and_captures() {
  expect(
    r#"
    fn main() {
      let mut source: bytearray = b"abc";
      let mut bundle @ (mut data, n) = (source, 4);
      let keep = () => (bundle, data, n);
      data[0] = 88;
      source[2] = 90;
      println(source.hex(), bundle.0.hex(), data.hex(), n);
      bundle = (source, 99);
      println(bundle, data, keep());
      let (part @ (mut v, _), tag) = ((3, "old"), 6);
      v += tag;
      println(part, v);
      match (1, 2) {
        mut pair @ (mut a, b) if { a += b; pair = (a, b + 7); true } => println(pair, a, b),
        _ => println("bad"),
      }
    }
    "#,
    concat!(
      "61625a 616263 586263 4\n",
      "(bytearray(b'abZ'), 99) bytearray(b'Xbc') ((bytearray(b'abc'), 4), bytearray(b'abc'), 4)\n",
      "(3, \"old\") 9\n",
      "(3, 9) 3 2\n",
    ),
  );
}

#[test]
fn annotations_bind_more_loosely_than_whole_names() {
  expect(
    r#"
    type Field = str | i32 | None;
    fn describe(v: Field) -> str {
      match v {
        n @ (1 | 2): i32 => f"number {n + 5}",
        all @ (s: str) => {
          assert(all is str);
          s.upper()
        },
        all @ None => if all is NoneType { "nothing" } else { "bad" },
        all @ (n: i32) => f"{all} and {n}",
      }
    }
    fn main() {
      let values: [Field] = [2, "hi", None, -1];
      for v in values {
        println(describe(v));
        if let name @ (s: str) = v && name is str {
          println(s.len(), name.upper());
        }
        let n @ (1 | 2): i32 = v else { continue; };
        println(n + 10);
      }
    }
    "#,
    "number 7\n12\nHI\n2 HI\nnothing\n-1 and -1\n",
  );
}

#[test]
fn whole_bindings_follow_iteration_order_and_capture_each_row() {
  expect(
    r#"
    fn main() {
      let paths = [(2, 3), (4, 5), (7, 8)];
      let mut save: [() => (i32, (i32, i32))] = [];
      for entry @ (i, pair @ (x, y)) in paths.enumerate(5) {
        if i == 6 { continue; }
        save = save.append(() => entry);
        println(i, pair, x + y);
      }
      println(save[0](), save[1]());
      let entries = [e for e @ (n, (x, y)) in paths.enumerate()
        if let point @ [u, v] = [x, y] && u + v > 5 && point[0] > n];
      println(entries);
      let mut i = 0;
      while let Option::Some(row @ (a, b)) = paths.get(i) && a < 6 {
        i += 1;
        println(row, b - a);
      }
      if let all @ [first @ (n, _), .., last @ (m, _)] = paths.enumerate().reversed() {
        println(all, first, last, n - m);
      }
    }
    "#,
    concat!(
      "5 (2, 3) 5\n",
      "7 (7, 8) 15\n",
      "(5, (2, 3)) (7, (7, 8))\n",
      "[(1, (4, 5)), (2, (7, 8))]\n",
      "(2, 3) 1\n",
      "(4, 5) 1\n",
      "[(2, (7, 8)), (1, (4, 5)), (0, (2, 3))] (2, (7, 8)) (0, (2, 3)) 2\n",
    ),
  );
}

#[test]
fn typed_and_contextual_lambda_patterns_receive_whole_inputs() {
  expect(
    r#"
    fn apply<T, U>(x: T, f: (T) => U) -> U { f(x) }
    fn main() {
      let pairs = [(2, 3), (5, 6)];
      let lines = pairs.map((pair @ (x, y)) => (pair, x + y));
      println(lines);
      let f = (pair @ (x, y): (i32, i32)) => () => (y - x, pair);
      println(f((4, 9))());
      let g: ((i32, i32)) => i32 = (whole @ (x, _)) => whole.1 - x;
      println(g((8, 10)));
      println(apply((2, 4), (input @ (a, b)) => (input, a * b)));
      let ys = pairs.map((outer @ (inner @ left, right)) => inner + left + right + outer.1);
      println(ys);
      let h = (xs @ [..all]: [i32]) => xs == all;
      println(h([]), h([1]));
    }
    "#,
    "[((2, 3), 5), ((5, 6), 11)]\n(5, (4, 9))\n2\n((2, 4), 8)\n[10, 22]\ntrue true\n",
  );
}

#[test]
fn alternatives_keep_the_first_matching_projection_and_run_one_guard() {
  expect(
    r#"
    fn choose(v: ((i32, i32), (i32, i32))) -> (i32, i32) {
      match v {
        (p @ (n, 1), _) | (_, p @ (n, 4))
          if { print(p); n == 3 } => p,
        rest @ _ => rest.0,
      }
    }
    fn main() {
      println(choose(((2, 1), (3, 4))));
      println(choose(((2, 5), (3, 4))));
      let n = 8;
      if let n @ (1 | 2) = n { println("bad"); } else { println(n); }
      let all @ [a, ..inner, b] = [n, 9, 11, 12] else { return; };
      println(all, a, inner, b);
      match true { yes @ (true | false) => println(yes) }
      let word @ "abc" = "abc" else { return; };
      println(word.upper());
    }
    "#,
    "(2, 1)(2, 1)\n(3, 4)(3, 4)\n8\n[8, 9, 11, 12] 8 [9, 11] 12\ntrue\nABC\n",
  );
}

#[test]
fn pattern_names_supply_context_in_related_expressions_and_defaults() {
  expect(
    r#"
    fn total(x: (i32, i32), y: i32 = {
      let both @ (a, b) = x;
      if a < b { both.1 } else { both.0 }
    }) -> i32 { y }
    fn main() {
      let items = [[], match [[4, 8]] { [r @ [_, _]] => r, _ => [] }];
      let choices = [Option::None, match [[3]] {
        v if let [p @ [n]] = v && n > 0 => Option::Some(p),
        _ => Option::None,
      }];
      let loops = [[], loop {
        if let Option::Some(part @ [a, b]) = items.get(1) && a <= b { break part; }
        break [];
      }];
      println(items, choices, loops);
      println(total((4, 8)), total((5, 2)));
    }
    "#,
    "[[], [4, 8]] [Option::None, Option::Some([3])] [[], [4, 8]]\n8 5\n",
  );
}

#[test]
fn whole_traversals_materialize_in_logical_order_only_on_success() {
  expect(
    r#"
    fn main() {
      let large = range(1000000000);
      match large.enumerate() {
        whole @ [(0, 0)] => println(whole.len()),
        _ => println("length"),
      }
      if let all @ [(_, -2), ..] = large.enumerate().reversed() {
        println(all.len());
      }
      let rows @ [head @ (a, _), ..rest, tail @ (b, _)] =
        "aé海🌙z".reversed().zip(range(10)).enumerate(7).reversed() else { return; };
      println(rows, head, rest, tail, a - b);
      for n in 0..5 {
        let xs @ [..copy] = range(n).enumerate().reversed();
        println(xs, xs == copy);
      }
    }
    "#,
    concat!(
      "length\n",
      "[(11, (\"a\", 4)), (10, (\"é\", 3)), (9, (\"海\", 2)), (8, (\"🌙\", 1)), (7, (\"z\", 0))] (11, (\"a\", 4)) [(10, (\"é\", 3)), (9, (\"海\", 2)), (8, (\"🌙\", 1))] (7, (\"z\", 0)) 4\n",
      "[] true\n",
      "[(0, 0)] true\n",
      "[(1, 1), (0, 0)] true\n",
      "[(2, 2), (1, 1), (0, 0)] true\n",
      "[(3, 3), (2, 2), (1, 1), (0, 0)] true\n",
    ),
  );
}
