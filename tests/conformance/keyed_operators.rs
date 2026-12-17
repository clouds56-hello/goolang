use super::{expect, run};

#[test]
fn keyed_operator_guide() {
  super::expect_guide(include_str!("../../rfcs/0093_keyed_operators.md"));
}

#[test]
fn set_peers_supply_member_types_in_both_directions() {
  expect(
    r#"
    type Winners = set<int>;
    type Seed = frozenset<int>;

    fn keep<T>(x: T) -> T { x }
    fn give<T>(make: () => T) -> T { make() }

    fn main() {
      let seeded: Seed = {1, 3, 5};
      let union = {4, 6} | seeded;
      let available: Winners = union;
      let mut cut = frozenset() | available;
      cut -= {3, 5};
      cut &= {1, 3, 4, 5};
      cut ^= [4, 6].set();
      let remaining: Seed = cut;
      println(available, remaining);
      println(keep({2,}) | seeded, give(() => set([3, 9])) & seeded);
      println(set() | set() | {3,}, (frozenset() ^ set()) | seeded);
      println(set() < seeded, seeded >= {1,}, frozenset([1, 3, 5]) == seeded);
      println(({1,} | {3,}) != seeded, seeded <= [1, 3, 5].set(), seeded > set());
      println(keep({3,}) <= seeded, ({1,} | seeded).issubset(set([1n, 3n, 5n])));
      let yes = true;
      let a: Winners = (if yes { set() } else { set([3]) }) | frozenset();
      let b: Seed = {2,} | (loop { break set(); });
      let c = match yes { true => {5,}, false => {2,} } & seeded;
      let d: Seed | str = {7,} ^ frozenset();
      println(a, b, c, d is Seed);
      let wide: set<int> = {340282366920938463463374607431768211457n,};
      println(frozenset([2]) | wide);
    }
    "#,
    concat!(
      "{1, 3, 4, 5, 6} frozenset({1, 6})\n",
      "{1, 2, 3, 5} {3,}\n",
      "{3,} frozenset({1, 3, 5})\n",
      "true true true\n",
      "true true true\n",
      "true true\n",
      "set() frozenset({2,}) {5,} true\n",
      "frozenset({2, 340282366920938463463374607431768211457})\n",
    ),
  );
}

#[test]
fn dictionary_merges_type_empty_rows_callbacks_and_buffers() {
  expect(
    r#"
    type Week<T> = dict<str, T>;

    fn fill<T>(base: Week<T>) -> Week<T> { {} | base | dict() }
    fn main() {
      let mut events: Week<[int]> = {};
      events |= {"Fri": [1, 2], "Sat": []};
      let capture = () => events;
      events |= dict([("Sat", [2]), ("Sun", [])]);
      let more = {"Thu": [], "Sat": [4, 6]} | events | {"Fri": [9]};
      println(events.keys(), more.keys(), more.values());
      println(capture().values(), fill(events).values());
      println(({} | dict()) != events, {"a": []} == events);
      let cells: dict<int, bytearray> | str = {1: b"a"} | dict::fromkeys([2], b"b");
      if cells is dict<int, bytearray> {
        let data = {3: b"c"} | cells;
        println(data.keys(), data.values());
      }
      let initial: Week<(i32) => int> = {"ten": x => int(x) * 10};
      let mut ops = {"inc": x => int(x) + 1} | initial;
      ops |= {"neg": x => -int(x)};
      println(ops["ten"](7), ops["inc"](8), ops["neg"](9));
      let dynamic = {k: [] for k in ["Sat", "Sun"]} | events;
      println(dynamic.keys(), dynamic.values());
      let d: Week<[int]> | set<int> = {} | {};
      println(d is Week<[int]>);
    }
    "#,
    concat!(
      "[\"Fri\", \"Sat\", \"Sun\"] [\"Thu\", \"Sat\", \"Fri\", \"Sun\"] [[], [2], [9], []]\n",
      "[[1, 2], []] [[1, 2], [2], []]\n",
      "true false\n",
      "[3, 1, 2] [bytearray(b'c'), bytearray(b'a'), bytearray(b'b')]\n",
      "70 9 -9\n",
      "[\"Sat\", \"Sun\", \"Fri\"] [[2], [], [1, 2]]\n",
      "true\n",
    ),
  );
}

#[test]
fn effects_follow_source_order_and_indexed_updates_use_the_previous_snapshot() {
  expect(
    r#"
    fn mark(word: str, n: int) -> int {
      print(word);
      n
    }
    fn at(word: str) -> i32 {
      print(word);
      0
    }
    fn left_exit(s: set<int>) -> int {
      let _ = { print("L"); return 7; } | { print("never"); s };
    }
    fn right_exit(d: dict<str, [int]>) -> int {
      let _ = { print("R"); d } | { print("S"); return 8; };
    }

    fn main() {
      let p = { print("A"); {"t": []} } | { print("B"); {"t": [mark("C", 2)]} };
      println(p["t"]);
      let result = { print("D"); set() } | { print("E"); {mark("F", 1),} };
      println(result);
      let mut rows: [set<int>] = [{1,}];
      let before = () => rows;
      rows[at("i")] ^= {
        print("r");
        rows = [{99,}];
        frozenset([1, 8])
      };
      println(rows, before());
      let mut index: dict<str, dict<str, [int]>> = {"k": {"base": [1]}};
      let saved = index;
      index[{ print("a"); "k" }] |= {
        print("b");
        index = {};
        {"next": [], "base": [2]}
      };
      println(index["k"].values(), saved["k"].values());
      println(left_exit(set()), right_exit({}));
    }
    "#,
    concat!(
      "ABC[2]\n",
      "DEF{1,}\n",
      "ir[{8,}] [{1,}]\n",
      "ab[[2], []] [[1]]\n",
      "LRS7 8\n",
    ),
  );
}

#[test]
fn scalar_operations_and_empty_blocks_keep_their_meaning() {
  expect(
    r#"
    fn main() {
      let a: set<int> | int = 1 | 4;
      let b: frozenset<int> | i32 = 10 - 8;
      let c: dict<str, [int]> | int = 1 ^ 3;
      let bits: set<i32> | int = (1 << 65) & (7 << 63);
      let pairs: [(i32, int)] = [] + [(1, 2)];
      println(a, b, c, bits, pairs);
      println(1 < 2, {} == {}, () == {}, b"a" != b"b");
      println({"x": {2,}} == {"x": {2,}}, [set()] == [{3,}]);
    }
    "#,
    concat!(
      "5 2 2 36893488147419103232 [(1, 2)]\n",
      "true true true true\n",
      "true false\n",
    ),
  );
}

#[test]
fn unions_distinguish_explicit_constructors_and_projection_results() {
  expect(
    r#"
    fn main() {
      let s: set<int> | frozenset<str> = set() | frozenset([2]);
      let f: frozenset<int> | set<str> = frozenset() ^ set();
      println(s is set<int>, f is frozenset<int>);
      let check: frozenset<int> | bool = frozenset([1]);
      println(check == {1,}, {2,} != check);
      println({1n,} | frozenset([2]), frozenset([2]) | {1n,});
      println({1 + 2,} | {1n,}, {-2,} | {1n,});
      println((dict([(1, 2)]) | {3n: 4n}).items());
      let rows: [(str, [str])] = ({} | dict()).items();
      let values: [[str]] = ({"k": []} | {}).values();
      let keys: [int] = (dict::fromkeys([], [1]) | {}).keys();
      println(rows, values, keys);
    }
    "#,
    concat!(
      "true true\n",
      "true true\n",
      "{1, 2} frozenset({1, 2})\n",
      "{1, 3} {-2, 1}\n",
      "[(1, 2), (3, 4)]\n",
      "[] [[]] []\n",
    ),
  );
}

#[test]
fn a_failed_lookup_or_invalid_key_skips_later_effects() {
  for update in [
    r#"let _ = {nan,} | { print("skip"); present };"#,
    r#"let _ = {nan: []} | { print("skip"); data };"#,
    r#"rows[1] |= { print("skip"); set() };"#,
    r#"maps["absent"] |= { print("skip"); {} };"#,
  ] {
    let src = format!(
      r#"
      fn main() {{
        let nan = float("nan");
        let present = {{-0.0,}};
        let data: dict<float, [int]> = {{}};
        let mut rows: [set<int>] = [set()];
        let mut maps: dict<str, dict<int, [int]>> = {{}};
        print("start");
        {update}
      }}
      "#
    );
    for output in run(&src) {
      assert!(!output.status.success(), "{update}");
      assert_eq!(output.stdout, b"start", "{update}");
    }
  }
}

#[test]
fn keys_and_values_can_take_context_from_different_operands() {
  expect(
    r#"
    multi fn point(key: i32) -> [int] { [int(key)] }
    multi fn point(key: str) -> str { key }

    fn main() {
      let mut ids: set<int> = {1,};
      ids |= {2,}.frozenset();
      ids |= set({3: "time"});
      ids -= set(frozenset());
      ids ^= set(if true { [4] } else { [] });
      println(ids);
      let mut book: dict<int, [int]> = dict(list());
      book |= {1: []}.dict();
      book |= dict(dict());
      book |= dict(if true { [(2, [])] } else { [] });
      println(book.items());
      let a = {1n: []} | {2: [3n]};
      let b = dict::fromkeys([], [1n]) | dict::fromkeys([2], []);
      println(a.items(), b.items());
      println({1n: [2]} == {1: [2n]}, {1n: []} != {1: [3n]});
      let c = {4: [1]} | ({1n: [2]} | {2: [3n]});
      let d = {3: b"x"} | ({1n: b"y"} | {2: bytearray(b"z")});
      println(c.items(), d.items());
      let numbers: [int] = (dict::fromkeys([], point(0)) | {}).keys();
      let names: [str] = ({} | dict::fromkeys([], point("hi"))).keys();
      println(numbers, names);
    }
    "#,
    concat!(
      "{1, 2, 3, 4}\n",
      "[(1, []), (2, [])]\n",
      "[(1, []), (2, [3])] [(2, [])]\n",
      "true true\n",
      "[(4, [1]), (1, [2]), (2, [3])] [(3, bytearray(b'x')), (1, bytearray(b'y')), (2, bytearray(b'z'))]\n",
      "[] []\n",
    ),
  );
}
