use super::{expect, run};

#[test]
fn dictionary_and_set_guide() {
  super::expect_guide(include_str!("../../rfcs/0010-keyed-collections.md"));
}

#[test]
fn dictionary_order_duplicates_effects_and_generic_values() {
  expect(
    r#"
    fn note(x: i32) -> i32 { print(x); x }
    fn first<T>(d: dict<str, T>, fallback: T) -> T {
      match d.get("first") { Option::Some(x) => x, Option::None => fallback }
    }
    fn main() {
      let d = {note(7): note(1), note(2): note(3), note(7): note(4)};
      println();
      println(d.len(), d[7], d[2], d.keys()[0], d.items()[1].1, d.values().sum());
      let next = d | {3: 10, 7: 0};
      for p in next.items() { println(p.0, p.1); }
      println(d[7], next.remove(2).remove(4).len(), 7 in next, next.contains(5));
      println(d == {2: 3, 7: 4}, d != {7: 3, 2: 4}, d != {7: 4, 8: 3});
      let names: list<(str, bytes)> = [("first", b"1"), ("other", b"2")];
      let suffix = dict(names);
      println(first(suffix, b"???"), list(suffix)[0], suffix["other"].decode());
      let empty: dict<str, int> = dict();
      println(bool(empty), first(empty, 12n), empty.insert("first", 39)["first"]);
      let words = {"red": [1, 2], "green": [4]};
      let nested: dict<str, dict<str, [i32]>> = {"color": words};
      println(nested["color"]["red"].sum(), nested.values()[0]["green"][0]);
    }
    "#,
    concat!(
      "712374\n2 4 3 7 3 7\n7 0\n2 3\n3 10\n4 2 true false\n",
      "true true true\nb'1' first 2\nfalse 12 39\n3 4\n"
    ),
  );
}

#[test]
fn set_algebra_membership_and_deterministic_iteration() {
  expect(
    r#"
    fn main() {
      let a: set<int> = {4, 1, 3, 4};
      let b = frozenset([3n, 4n, 2n]);
      println((a | b).sum(), (a & b).sum(), (a - b).sum(), (a ^ b).sum());
      println(a == frozenset(a), a != b, a <= a, a < (b | a), a >= (a - b), a > a);
      println(a.add(10).remove(4).sum(), a.sum(), list(a)[0], a.contains(4), 2n in b);
      let empty: frozenset<i32> = frozenset();
      let none: set<None> = {None,};
      println(empty.len(), bool(none), None in none, bool(set([false])), {5}, {5,}.len());
      let words: set<str> = set(["红", "blue", "海", "blue"]);
      for x in words { print(x); }
      println();
      let xs: list<i32> = list(b"\x02\xff");
      println(xs.sum(), list("abc")[2], 3 in [1, 2, 3], "海" in "红海", b"oo" in b"goo", 255 in b"\xff");
      println(set(b"abab").len(), set("xx🙂").len(), set([b"b", b"a"]).map(x => x[0]).sum());
      let zeros = {-0.0: 1, 0.0: 2};
      println(zeros.keys()[0], zeros[0.0], zeros[-0.0]);
      let f = {-2.0, 1.25, 0.0, -0.0, 9.0, -3.5};
      println(f.len(), list(f)[0], list(f)[2], list(f)[4], 1.25 in f);
    }
    "#,
    concat!(
      "10 7 1 3\ntrue true true true true false\n14 8 1 true true\n",
      "0 true true true 5 1\nblue海红\n257 c true true true true\n",
      "2 2 195\n-0.0 2 2\n5 -3.5 0.0 9.0 true\n"
    ),
  );
}

#[test]
fn invalid_key_lookups_and_membership_fail() {
  for expr in [
    r#"{"x": 1}["missing"]"#,
    "{-1: 42}[0]",
    r#"set([float("nan")])"#,
    r#"{float("nan"): 0}"#,
    r#"float("nan") in {1.0, 2.0}"#,
    r#"256 in b"" "#,
  ] {
    for (target, res) in ["CPython", "Wasm"]
      .into_iter()
      .zip(run(&format!("fn main() {{ let value = {expr}; }}")))
    {
      assert!(!res.status.success(), "{target} accepted {expr}");
    }
  }
}

#[test]
fn thousands_of_duplicate_rows_survive_collection_and_binary_search() {
  let entries = (0..8192)
    .map(|n| n.to_string())
    .collect::<Vec<_>>()
    .join(",");
  let source = format!(
    r#"
    fn main() {{
      let rows = [{entries}].map(i => (str(i % 4096), [str(i) + "!"]));
      let values = dict(rows);
      assert(values.len() == 4096);
      for i in 0..4096 {{
        assert(values[str(i)][0] == str(i + 4096) + "!");
      }}
      println(values["0"][0], values["4095"][0]);
    }}
  "#
  );
  expect(&source, "4096! 8191!\n");
}

#[test]
fn membership_infers_the_key_width_and_preserves_left_to_right_evaluation() {
  expect(
    r#"
    fn key() -> int { print("k"); 1n }
    fn data() -> dict<int, str> { print("d"); {1: "one", 2147483648: "big"} }
    fn main() {
      let values: dict<int, str> = {1: "one", 2: "two"};
      println(values[1], values.contains(1), 1 in values, 3 in values);
      let numbers: set<int> = {1, 1 << 40};
      println(1 in numbers, (1 << 40) in numbers, 1 in frozenset(numbers));
      println(key() in data());
      let mut i = 1n;
      println(i in { i = 9n; numbers }, i);
      let member: () => bool = () => (1 << 40) in numbers;
      println(member());
    }
    "#,
    "one true true false\ntrue true true\nkdtrue\ntrue 9\ntrue\n",
  );
}

#[test]
fn negative_membership_preserves_probe_order_and_context() {
  expect(
    r#"
    fn key() -> i32 { print("k"); 1 }
    fn table() -> dict<int, str> { print("d"); {2: "two"} }
    fn early() -> bool { key() not in { return false; } }
    fn main() {
      let values: dict<int, str> = {1: "one", 2: "two"};
      println(1 not in values, 0 not in values, 3 not in table());
      println(key() not in 2..4, key() not in [0, 1, 2], early());
      println("oo" not in "goo", 120 not in b"abc", b"oo" not in bytearray(b"goo"));
      println(1 + 2 not in 1..3 == true, 2 not in (1, 2), 4 not in {1, 2});
      println([i for i in range(6) if i not in 1..=4]);
      assert(true || key() not in range(10));
      assert(!(false && key() not in range(10)));
    }
    "#,
    "dfalse true true\nkkktrue false false\nfalse true false\ntrue false true\n[0, 5]\n",
  );
}

#[test]
fn not_stays_a_name_after_compound_statements() {
  expect(
    r#"
    fn not(x: i32) -> bool { x not in [0, 2] }
    fn probe(not: i32) -> bool {
      if true { print("a"); }
      not in [0, 1]
    }
    fn main() {
      println(probe(1), not(3), ({ 3 }) not in [2, 3]);
      let not = 1;
      println(not not in range(2));
      println([not for not in 0..3 if not not in [1]]);
      println((if true { 4 } else { 5 }) not in [5]);
    }
    "#,
    "atrue true false\nfalse\n[0, 2]\ntrue\n",
  );
}
