use super::{expect, run};

#[test]
fn search_guide() {
  super::expect_guide(include_str!("../../rfcs/0042-iterable-search.md"));
}

#[test]
fn first_matches_stop_before_later_faults_and_empty_inputs_create_the_callback() {
  expect(
    r#"
    fn source(n: i32) -> range { print("s"); range(n) }
    fn pred(limit: i32) -> (i32) => bool {
      print("p");
      x => { print(x); assert(x <= limit); x == limit }
    }
    fn projection(limit: i32) -> (i32) => Option<i32> {
      print("f");
      x => { print(x); assert(x <= limit); if x == limit { Option::Some(0) } else { Option::None } }
    }
    fn main() {
      for size in [0, 2, 5, 2147483647] {
        println(source(size).find_first(pred(2)));
        println(position(source(size), pred(2)));
        println(source(size).find_map(projection(2)));
      }
      println(source(0).filter_map(projection(2)));
      println(source(3).filter_map(projection(2)));
      println(range(4).map(i => { print(i); i }).find_first(pred(1)));
    }
    "#,
    concat!(
      "spOption::None\n",
      "spOption::None\n",
      "sfOption::None\n",
      "sp01Option::None\n",
      "sp01Option::None\n",
      "sf01Option::None\n",
      "sp012Option::Some(2)\n",
      "sp012Option::Some(2)\n",
      "sf012Option::Some(0)\n",
      "sp012Option::Some(2)\n",
      "sp012Option::Some(2)\n",
      "sf012Option::Some(0)\n",
      "sf[]\n",
      "sf012[0]\n",
      "0123p01Option::Some(1)\n",
    ),
  );
}

#[test]
fn projections_preserve_false_and_empty_values_and_use_context() {
  expect(
    r#"
    type Maybe<T> = Option<T>;

    fn positive(n: i32) -> bool { n > 0 }
    fn wrap<T>(x: T) -> Maybe<T> { Maybe::Some(x) }
    fn first_of<T, U>(xs: [T], f: (T) => Maybe<U>) -> Maybe<U> {
      find_map(xs, f)
    }
    fn present<T>(xs: [Maybe<T>]) -> [T] {
      xs.filter_map(v => v)
    }

    fn main() {
      println([].find_first(positive), [].position((v: str) => v == ""));
      println([].find_map(wrap::<int>), [].filter_map(wrap::<bool>), [].map(positive));
      let zero: Option<int> = [].find_first(n => n == 0n);
      let items: [int] = [].filter(n => n == 0n);
      let pages: [Maybe<int>] = [Option::None, [].find_first((n: int) => n != 0n)];
      println(zero, items, pages, [].find_first(n => n > 0).unwrap_or(7));
      let found: Maybe<bytearray> | None = ["x"].find_map(s => Maybe::Some(b"goo"));
      let data: [bytearray] | None = range(2).filter_map(_ => Option::Some(b"G"));
      let wide: [int] = [1, 2].map(x => 1 << 50);
      let arrays: [bytearray] = [1].map(n => b"goo");
      let mut start: bytearray = [1].find_map(n => Maybe::Some(b"goo")).unwrap_or(b"");
      start[0] = 71;
      println(found, data, wide, arrays, start);
      let nested: [Option<[int]>] = [Option::None, [3].find_map(x => Option::Some([4n]))];
      let fallback = [2].find_map(x => Option::None).unwrap_or(9);
      println(nested, fallback, range(3).filter_map(n => Option::None).first().unwrap_or(2));
      let nums = [Maybe::Some(0), Maybe::None, Maybe::Some(5)];
      println(present(nums), first_of([None], wrap::<None>), first_of([false], wrap::<bool>));
      let more = [false, true].filter_map(x => Maybe::Some(x));
      println(more, [None].filter_map(wrap::<None>), nums.filter_map(n => Maybe::Some(n)));
      let values: [int] = [[1n], [], [3n]].filter_map(xs => {
        let x = xs.first()?;
        if x == 1n { return Maybe::None; }
        Maybe::Some(x * 2n)
      });
      println(values);
    }
    "#,
    concat!(
      "Option::None Option::None\n",
      "Option::None [] []\n",
      "Option::None [] [Option::None, Option::None] 7\n",
      "Option::Some(bytearray(b'goo')) [bytearray(b'G'), bytearray(b'G')] [1125899906842624, 1125899906842624] [bytearray(b'goo')] bytearray(b'Goo')\n",
      "[Option::None, Option::Some([4])] 9 2\n",
      "[0, 5] Option::Some(None) Option::Some(false)\n",
      "[false, true] [None] [Option::Some(0), Option::None, Option::Some(5)]\n",
      "[6]\n",
    ),
  );
}

#[test]
fn text_binary_tables_ranges_and_composed_windows_keep_iteration_order() {
  expect(
    r#"
    fn main() {
      let text = "a🌙é山🌙!";
      println(text.find("🌙"), text.rfind("🌙"), text.position(s => s == "山"));
      println(text.find_first(x => x.ord() > 127), text.filter_map(c => {
        if c.ord() > 127 { Option::Some(c.ord()) } else { Option::None }
      }));
      let letters = text.take(5).reversed().drop(1).enumerate(80).reversed();
      let saved = letters.position(p => p.1 == "山");
      println(saved, text.take(5).reversed().drop(1).enumerate(80).reversed().position(p => p.1 == "山"));
      println(text.take(5).reversed().drop(1).enumerate(80).reversed().find_first(p => p.1 == "山"));
      println(zip(text, range(5)).reversed().drop(1).filter_map(p => {
        if p.1 % 2 == 1 { Option::Some(p.0) } else { Option::None }
      }));
      let raw = b"\0a\xff\xff";
      let buf: bytearray = b"\0a\xff\xff";
      let view = memoryview(buf);
      println(raw.find(b"\xff"), raw.find_first(x => x > 0), buf.position(x => x == 255));
      println(view.find_map(x => Option::Some(x)), view.filter_map(x => Option::Some(x * 2)));
      let costs = {"tea": 2, "pear": 3, "cake": 4};
      println(costs.find_first(key => costs[key] >= 3));
      println(costs.items().position(p => p.1 > 3), costs.filter_map(k => costs.get(k)));
      let priorities = {9, 4, 9, 3};
      println(priorities.find_first(n => n <= 4), frozenset(priorities).position(n => n == 3));
      println(range(2, -9, -2).position(n => n < -5), range(0).find_first(n => true));
      println(zip().position(x => true), zip([42], []).find_first((p: (i32, str)) => true));
    }
    "#,
    concat!(
      "1 4 Option::Some(3)\n",
      "Option::Some(\"🌙\") [127769, 233, 23665, 127769]\n",
      "Option::Some(3) Option::Some(3)\n",
      "Option::Some((80, \"山\"))\n",
      "[\"山\", \"🌙\"]\n",
      "2 Option::Some(97) Option::Some(2)\n",
      "Option::Some(0) [0, 194, 510, 510]\n",
      "Option::Some(\"pear\")\n",
      "Option::Some(2) [2, 3, 4]\n",
      "Option::Some(3) Option::Some(0)\n",
      "Option::Some(4) Option::None\n",
      "Option::None Option::None\n",
    ),
  );
}

#[test]
fn callback_parameters_supply_missing_input_types_across_traversals() {
  expect(
    r#"
    fn positive(n: int) -> bool { n > 0n }

    fn main() {
      println([].reversed().position((x: str) => x == ""), list().find_first(positive));
      println(zip([], []).find_map((p: (i32, str)) => Option::Some(p.0)));
      println([[], []].filter_map((xs: [int]) => xs.first()), [].take(2).filter(positive));
      println([b"hey"].find_first((x: bytearray) => true));
      println([].any(positive), [].all(positive));
      let fallback = [].filter(positive).find_first(n => true).unwrap_or(7n);
      let inferred = [Option::None, [1].find_map(x => Option::Some(x + 1))];
      println(fallback, inferred);
    }
    "#,
    concat!(
      "Option::None Option::None\n",
      "Option::None\n",
      "[] []\n",
      "Option::Some(bytearray(b'hey'))\n",
      "false true\n",
      "7 [Option::None, Option::Some(2)]\n",
    ),
  );
}

#[test]
fn call_precedence_snapshots_and_closures_keep_their_values() {
  expect(
    r#"
    struct Custom {
      find_first: () => str,
      filter_map: (i32, str) => str,
    }

    fn custom() -> Custom {
      print("c");
      Custom { find_first: () => "found", filter_map: (x, s) => s * x }
    }

    fn main() {
      let local_find_map = {
        let find_map = (n: i32) => n + 1;
        2.find_map()
      };
      println(local_find_map, custom().find_first(), custom().filter_map(2, "x"));
      println(position(7), "hi".position(), "go".position());
      println([1, 0].find_map(n => Option::Some(n)));
      let mut source = [9, 1];
      let hit = source.find_first({ source = [5]; (n: i32) => n >= 1 });
      println(hit, source);
      let funcs: [() => i32] = range(8).filter_map(n => {
        if n % 3 == 0 { Option::Some(() => n) } else { Option::None }
      });
      println(funcs.map(f => f()));
      let mut data: bytearray = b"goo";
      let chosen = data.find_first({ data[0] = 71; (n: i32) => n == 103 });
      println(chosen, data);
    }

    multi fn position(n: i32) -> i32 { n * 3 }
    multi fn position(s: str) -> str { s.upper() }
    "#,
    concat!(
      "cc3 found xx\n",
      "21 HI GO\n",
      "Option::Some(1)\n",
      "Option::Some(9) [5]\n",
      "[0, 3, 6]\n",
      "Option::Some(103) bytearray(b'Goo')\n",
    ),
  );
}

#[test]
fn visited_items_and_callback_factories_keep_their_faults() {
  for (expr, trace) in [
    ("range(5).find_first(predicate)", "012"),
    ("range(5).position(predicate)", "012"),
    ("range(5).find_map(project)", "012"),
    ("range(5).filter_map(project)", "012"),
    (
      "range(0).position({ print(7); assert(false); predicate })",
      "7",
    ),
  ] {
    let src = format!(
      "fn predicate(n: i32) -> bool {{ print(n); assert(n < 2); false }}
      fn project(n: i32) -> Option<i32> {{
        if predicate(n) {{ Option::Some(n) }} else {{ Option::None }}
      }}
      fn main() {{ let result = {expr}; }}"
    );
    for (name, out) in ["CPython", "Wasm"].into_iter().zip(run(&src)) {
      assert!(!out.status.success(), "{name} accepted {expr}");
      assert_eq!(out.stdout, trace.as_bytes(), "{name}: {expr}");
    }
  }
}
