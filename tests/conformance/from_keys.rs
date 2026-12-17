use super::{expect, run};

#[test]
fn from_keys_guide() {
  super::expect_guide(include_str!("../../rfcs/0090_dict_fromkeys.md"));
}

#[test]
fn key_sources_preserve_first_positions_and_native_iteration_order() {
  expect(
    r#"
    fn main() {
      println(dict::fromkeys("éé🌗é", 4).keys());
      println(dict::fromkeys(b"x\x00b\xffb"[1..].memoryview().reversed(), True));
      println(dict::fromkeys(bytearray([7, 9, 7]), 0));
      let days = {"Tue": 1, "Fri": 2, "Tue": 3};
      println(dict::fromkeys(days, "open"));
      println(dict::fromkeys(frozenset([13, 11, 11, 2]), -2).keys());
      let items = range(2147483647).drop(2).step_by(1073741824).reversed();
      let map = dict::fromkeys(range(2147483647).drop(2).step_by(1073741824).reversed(), 5);
      println(map.keys(), dict::fromkeys(items, 5) == map);
      println(dict::fromkeys([None, None]), dict::fromkeys([true, false, false], 8));
      println(dict::fromkeys([b"k", b"x", b"k"], 1).keys());
      println(dict::fromkeys([0.0, -0.0, 2.5, 2.5], 6).keys());
    }
    "#,
    concat!(
      "[\"e\", \"́\", \"é\", \"🌗\"]\n",
      "{98: true, 255: true, 0: true}\n",
      "{7: 0, 9: 0}\n",
      "{\"Tue\": \"open\", \"Fri\": \"open\"}\n",
      "[2, 11, 13]\n",
      "[1073741826, 2] true\n",
      "{None: None} {true: 8, false: 8}\n",
      "[b'k', b'x']\n",
      "[0.0, 2.5]\n",
    ),
  );
}

#[test]
fn owner_arguments_and_result_context_reach_keys_and_initializers() {
  expect(
    r#"
    type Counts = dict<str, int>;
    type ByID<V> = dict<int, V>;
    type Swapped<T, K> = dict<K, [T]>;
    type Mirror<T> = dict<T, T>;
    fn seeded<T>(init: T) -> dict<i32, T> { dict::<i32, T>::fromkeys(range(2), init) }

    fn main() {
      let empty: dict<str, i32> = dict::fromkeys([], 0);
      let a = dict::<str, [int]>::fromkeys("aba", []);
      let b: dict<int, bytearray> = dict::fromkeys([1, 2], b"ok");
      println(empty, a, b[1].decode());
      let none: dict<str, str | None> = dict::fromkeys(["go"]);
      println(none, none.get("go"), none.get("no"));
      println(Counts::fromkeys("abba", 3), ByID::fromkeys([4, 2], "here"));
      let index = ByID::<bytearray>::fromkeys([1], b"buf");
      println(index[1].decode(), Mirror::fromkeys([1n, 2n], 3));
      println(Swapped::<int, str>::fromkeys("ΩxΩ", [1, 2]), seeded([7, 8]));
      println(dict::fromkeys([], 0).get("hey", 3));
      println(dict::fromkeys([1], []).get(2, [9]));
      println(ByID::fromkeys(set(), 2), ByID::fromkeys(frozenset(), 3));
      println(ByID::fromkeys(if true { [1] } else { [] }, 4));
      println(ByID::fromkeys(dict::fromkeys([2, 3]), 5));
      let val: dict<str, [i32]> | None = dict::fromkeys("a", []);
      println(val);
    }
    "#,
    concat!(
      "{} {\"a\": [], \"b\": []} ok\n",
      "{\"go\": None} Option::Some(None) Option::None\n",
      "{\"a\": 3, \"b\": 3} {4: \"here\", 2: \"here\"}\n",
      "buf {1: 3, 2: 3}\n",
      "{\"Ω\": [1, 2], \"x\": [1, 2]} {0: [7, 8], 1: [7, 8]}\n",
      "3\n",
      "[9]\n",
      "{} {}\n",
      "{1: 4}\n",
      "{2: 5, 3: 5}\n",
      "{\"a\": []}\n",
    ),
  );
}

#[test]
fn the_initializer_runs_once_after_the_source_even_for_no_keys() {
  expect(
    r#"
    fn keys(n: i32) -> [i32] {
      print("K");
      [i % 2 for i in range(n)]
    }
    fn init(n: i32) -> i32 { print("V"); n }
    fn fail() -> Option<i32> { print("F"); Option::None }
    fn early_keys() -> i32 {
      dict::fromkeys({ print("A"); return 10; }, init(3))
    }
    fn early_value() -> i32 {
      dict::fromkeys(keys(0), { print("B"); return 20; })
    }
    fn first_none() -> Option<i32> {
      let counts = dict::fromkeys(keys(fail()?), init(7));
      counts.get(1)
    }
    fn second_none() -> Option<i32> {
      let counts = dict::fromkeys(keys(2), init(fail()?));
      counts.get(0)
    }
    fn main() {
      println(dict::fromkeys(keys(0), init(0)));
      println(dict::fromkeys(keys(5), init(4)));
      println(early_keys(), early_value());
      println(first_none(), second_none());
      let mut item = 7;
      let map = dict::fromkeys({ item += 2; keys(2) }, { item += 3; init(item) });
      println(map, item);
    }
    "#,
    concat!(
      "KV{}\n",
      "KV{0: 4, 1: 4}\n",
      "AKB10 20\n",
      "FKFOption::None Option::None\n",
      "KV{0: 12, 1: 12} 12\n",
    ),
  );
}

#[test]
fn shared_arrays_and_closures_retain_their_original_snapshots() {
  expect(
    r#"
    fn main() {
      let mut buffer: bytearray = b"ab";
      let mut files = dict::fromkeys("eye", buffer);
      let saved = () => files["e"];
      let mut first = files["e"];
      first[0] = 88;
      files["e"] = first;
      buffer[1] = 89;
      println(files["e"].decode(), files["y"].decode(), buffer.decode(), saved().decode());
      let mut fee = 4;
      let callbacks: dict<str, (i32) => i32> = dict::fromkeys("ac", n => fee + n);
      fee += 2;
      println(callbacks["a"](8), callbacks["c"](2), fee);
      let mut queues: dict<int, [str]> = dict::fromkeys([1, 2], []);
      queues[1] = queues[1].append("ok");
      println(queues[1], queues[2]);
    }
    "#,
    "Xb ab aY ab\n12 6 6\n[\"ok\"] []\n",
  );
}

#[test]
fn an_overloaded_initializer_keeps_receiver_priority_through_projections() {
  expect(
    r#"
    struct Ticket { n: i32 }
    impl Ticket { fn sum(self) -> i32 { self.n + 10 } }
    multi fn lookup(x: i32) -> Ticket { Ticket { n: x } }
    multi fn lookup(x: str) -> i32 { x.len() }
    fn sum(t: Ticket) -> i32 { -1 }

    fn main() {
      println(dict::fromkeys("a", lookup(9))["a"].sum());
      println(sum(dict::fromkeys("a", lookup(9))["a"]));
      println(dict::fromkeys("a", lookup(9)).get("a", lookup(3)).sum());
      println(sum(dict::fromkeys("a", lookup(9)).values()[0]));
      let sum = (t: Ticket) => -2;
      println(dict::fromkeys("a", lookup(9)).items()[0].1.sum());
      println(sum(dict::fromkeys("a", lookup(9)).items()[0].1));
      println(dict::fromkeys("a", lookup(9)).get("a").unwrap_or(lookup(2)).sum());
    }
    "#,
    "19\n19\n19\n19\n19\n19\n19\n",
  );
}

#[test]
fn an_invalid_key_fails_after_the_arguments_run() {
  for (expr, trace) in [
    (
      r#"dict::fromkeys({ print("k"); [float("nan")] }, start())"#,
      "kv",
    ),
    ("dict::fromkeys([1][5..], start())", ""),
    ("dict::fromkeys(range(0), { print(\"v\"); [1][5] })", "v"),
  ] {
    let source = format!(
      r#"
      fn start() -> i32 {{ print("v"); 3 }}
      fn main() {{ println({expr}); }}
      "#
    );
    for output in run(&source) {
      assert!(!output.status.success(), "{expr}");
      assert_eq!(output.stdout, trace.as_bytes(), "{expr}");
    }
  }
}
