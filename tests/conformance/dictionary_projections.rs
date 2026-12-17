use super::{expect, run};

#[test]
fn dictionary_projections_guide() {
  super::expect_guide(include_str!("../../rfcs/0091_dictionary_projections.md"));
}

#[test]
fn a_result_supplies_only_the_missing_key_or_value() {
  expect(
    r#"
    type Pairs<T> = dict<str, [T]>;
    multi fn score(s: str) -> bool { s.len() > 2 }
    multi fn score(n: i32) -> i32 { n * 10 }
    fn empty<T>() -> dict<str, T> { dict() }

    fn main() {
      let events: [(str, int)] = (if true { dict() } else { {} }).items();
      let either: [(str, int)] | [(int, i32)] = items(dict::fromkeys([], 2));
      let initial: [[int]] = Pairs::fromkeys("cc", []).values();
      let boxes: [Option<str>] = dict::fromkeys("a", Option::None).values();
      println(events, either, initial, boxes, empty().items().get(0, ("c", 6)));
      let saved: [(str, (i32) => i32)] = dict::fromkeys("a", x => x + 3).items();
      let callback: (i32) => i32 = dict::fromkeys("b", x => x + 1).values()[0];
      println(saved[0].1(2), callback(4));

      let names: [str] = (loop { break dict::fromkeys([], score(3)) }).keys();
      let other: [int] = (match 1 { _ => dict::fromkeys([], score("yes")) }).keys();
      let missing: [str] = keys({ let v = score(2); dict::fromkeys([], v) });
      let pairs: [(str, bool)] = items(dict::fromkeys([], score("ok")));
      println(names, other, missing, pairs);
      let mixed: [[i32]] = {1: [], 2: [score(3)]}.values();
      let heads: [[int]] = {score(x): [] for x in range(2)}.values();
      let group: [str] = values({score(1): []})[0];
      println(mixed, heads, group);

      let labels: Option<str> = dict::fromkeys([], 0).keys().first();
      let ids: [(int, i32)] = zip(dict::fromkeys([], False).keys(), range(2));
      let lengths = keys(dict::fromkeys([], 1)).map((s: str) => s.len());
      let total = dict::fromkeys("ab", []).values().fold(2, (n: i32, xs: [int]) => n + xs.len());
      let span: [[str]] = dict::fromkeys("ab", []).values()[..].reversed().take(1);
      println(labels, ids, lengths, total, span, dict().items().count(("x", 1)));
    }
    "#,
    concat!(
      "[] [] [[]] [Option::None] (\"c\", 6)\n",
      "5 5\n",
      "[] [] [] []\n",
      "[[], [30]] [[], []] []\n",
      "Option::None [] [] 2 [[]] 0\n",
    ),
  );
}

#[test]
fn columns_compose_in_logical_insertion_order() {
  expect(
    r#"
    fn main() {
      let d = {"🍊": 3, "a": 1, "é": 5, "b": -2, "a": 7, "z": 4};
      let k = d.keys();
      let v = d.values();
      let pairs = d.items();
      println(k, v, list(d), dict(pairs) == d);
      println(d.keys().zip(d.values()) == pairs, d.values().sum(), d.values().count(7));
      println(d.values()[1..5].step_by(2).reversed(), values(d).reversed()[1..4]);
      println(keys(d).drop(2).reversed().enumerate(5).step_by(2));
      println(d.values().step_by(2).reversed().zip(d.keys().reversed().drop(1)));
      println(d.keys().take(2).get(2), d.values().get(-1, -5), d.items().last());
      println(d.keys().index("é"), -2 in d.values(), "z" in keys(d), d.contains("a"));
      println([x for x in values(d).reversed() if x > 3]);
      println(0 in dict::fromkeys("aa", 0).values(), {b"go": 6, b"o": 2}.keys());
      let empty = dict::<i32, str>();
      println(empty.keys().reversed().len(), empty.values().first(), empty.items().get(0));
    }
    "#,
    concat!(
      "[\"🍊\", \"a\", \"é\", \"b\", \"z\"] [3, 7, 5, -2, 4] [\"🍊\", \"a\", \"é\", \"b\", \"z\"] true\n",
      "true 17 1\n",
      "[-2, 7] [-2, 5, 7]\n",
      "[(5, \"z\"), (7, \"é\")]\n",
      "[(4, \"b\"), (5, \"é\"), (3, \"a\")]\n",
      "Option::None -5 Option::Some((\"z\", 4))\n",
      "2 true true true\n",
      "[4, 5, 7]\n",
      "true [b'go', b'o']\n",
      "0 Option::None Option::None\n",
    ),
  );
}

#[test]
fn direct_and_captured_columns_keep_the_original_entries() {
  expect(
    r#"
    fn show(d: dict<str, i32>) -> dict<str, i32> {
      println("receiver");
      d
    }

    fn main() {
      let mut d = {"a": 2, "b": 5, "c": 7};
      let saved_keys = d.keys();
      let saved = d.values();
      let rows = d.items();
      let watch = () => (saved_keys, saved, rows);
      let old = show(d).values().get(
        { println("index"); d["b"] = 11; 1 },
        { println("fallback"); d = {"f": 4}; 9 }
      );
      println(old, d, watch());
      let mut names = {"first": 1, "next": 2};
      println(names.keys()[{ names = {"last": 3}; 1 }], names);
      let mut table = {"a": 1, "b": 2};
      let mixed = table.keys().zip({ table = {"c": 8, "d": 9}; table }.values());
      println(mixed, table);
      let mut nums = {"x": 2, "y": 3, "z": 5, "w": 11};
      let mut sum = 0;
      for n in nums.values() {
        nums = {"only": n};
        if n == 3 { continue; }
        if n > 10 { break; }
        sum += n;
      }
      println(sum, nums);
      println(match rows { [(s, a), .., (t, b)] => (s, a, t, b), _ => ("", 0, "", 0) });
    }
    "#,
    concat!(
      "receiver\n",
      "index\n",
      "fallback\n",
      "5 {\"f\": 4} ([\"a\", \"b\", \"c\"], [2, 5, 7], [(\"a\", 2), (\"b\", 5), (\"c\", 7)])\n",
      "next {\"last\": 3}\n",
      "[(\"a\", 8), (\"b\", 9)] {\"c\": 8, \"d\": 9}\n",
      "7 {\"only\": 11}\n",
      "(\"a\", 2, \"c\", 7)\n",
    ),
  );
}

#[test]
fn methods_then_lexical_names_then_fields_precede_projections() {
  expect(
    r#"
    struct Bin { n: i32 }
    impl Bin {
      fn contains(self) -> i32 { self.n * 2 }
      fn values(self) -> [i32] { [self.n, 7] }
      fn keys(self, extra: str) -> str { extra + str(self.n) }
    }
    struct Callback { items: (i32) => str }

    fn main() {
      let b = Bin { n: 5 };
      let c = Callback { items: x => "x" + str(x) };
      let d = {"a": 1, "b": 3};
      let from_bin: [i32] = values(b);
      println(from_bin, b.values(), b.keys("a"), keys(b, "a"), c.items(2));
      {
        let contains = (d: dict<str, i32>, s: str) => d.get(s, -1);
        println(contains(b), b.contains(), contains(d, "c"), d.contains("a"));
        let values = (d: dict<str, i32>) => [d.get("a", 0) * 5];
        let keys = (s: str) => s.len();
        let items = (a: Callback, n: i32) => "local" + str(n);
        println(values(d), d.values(), b.values(), values(b));
        println("ok".keys(), keys("ok"), b.keys("x"), keys(b, "y"), c.items(3));
      }
      println(values(d), d.keys(), c.items(4));
    }
    "#,
    concat!(
      "[5, 7] [5, 7] a5 a5 x2\n",
      "10 10 -1 1\n",
      "[5] [5] [5, 7] [5, 7]\n",
      "2 2 x5 y5 local3\n",
      "[1, 3] [\"a\", \"b\"] x4\n",
    ),
  );
}

#[test]
fn invalid_positions_stop_after_evaluating_the_receiver_and_index() {
  for (expr, trace) in [
    ("source().keys().take(1)[index(1)]", "di"),
    ("source().values().reversed()[index(-1)]", "di"),
    ("source().items().drop(2)[index(0)]", "di"),
    ("keys(source())[0..index(3)]", "di"),
    ("values(source()).step_by(index(0)).len()", "di"),
    ("source().keys().take(0)[index(0)]", "di"),
    ("{float(\"nan\"): 1}.values().len()", ""),
  ] {
    let src = format!(
      r#"
      fn source() -> dict<str, i32> {{ print("d"); {{"a": 1, "b": 2}} }}
      fn index(n: i32) -> i32 {{ print("i"); n }}
      fn main() {{ println({expr}); }}
      "#
    );
    for result in run(&src) {
      assert!(!result.status.success(), "{expr}");
      assert_eq!(result.stdout, trace.as_bytes(), "{expr}");
    }
  }
}

#[test]
fn membership_keeps_operand_order_and_checks_direct_rows() {
  expect(
    r#"
    fn show(d: dict<str, i32>) -> dict<str, i32> {
      print("d");
      d
    }
    fn item(n: i32) -> i32 { print("i"); n }

    fn main() {
      let mut d = {"a": 3, "b": 9};
      println(item(3) in show(d).values());
      println(show(d).values().contains(item(3)));
      println(contains(show(d).values(), item(4)));
      println(d.values().contains({ d["a"] = 5; 3 }), d);
      println({ d["a"] = 6; 6 } in d.values(), d);
      println(("b", 9) in d.keys().zip(d.values()), contains(d.items(), ("c", 3)));
      println((2, "a") in d.keys().enumerate(2), 9 in d.values().drop(1));
      println(range(2147483647).reversed().contains(0));
      println(1 in range(2147483647).step_by(2), 9.0 in range(2147483647).drop(8));
      println("文" in "a文字".reversed(), b"ab".reversed().contains(97));
    }
    "#,
    concat!(
      "idtrue\n",
      "ditrue\n",
      "difalse\n",
      "true {\"a\": 5, \"b\": 9}\n",
      "true {\"a\": 6, \"b\": 9}\n",
      "true false\n",
      "true true\n",
      "true\n",
      "false true\n",
      "true true\n",
    ),
  );
}

#[test]
fn a_probe_can_supply_missing_fields_before_a_membership_test() {
  expect(
    r#"
    multi fn look(s: str) -> (str, i32) { print("probe"); (s, 5) }
    multi fn look(n: i32) -> i32 { n }
    fn main() {
      println(("k", 1) in dict().items(), {}.items().contains(("x", 3)));
      println("id" in dict::fromkeys([], 8).keys(), contains(dict::fromkeys("k", []).values(), [1]));
      println(look("x") in { print("source"); dict() }.items());
      println({ print("source"); dict() }.items().contains(look("x")));
      println([1, 2] in [[]], [1] in [], [].contains(7), [] in {"k":[1]}.values());
    }
    "#,
    concat!(
      "false false\n",
      "false false\n",
      "probesourcefalse\n",
      "sourceprobefalse\n",
      "false false false false\n",
    ),
  );
}
