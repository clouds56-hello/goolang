use super::expect;

#[test]
fn enumerate_and_zip_guide() {
  super::expect_guide(include_str!("../../rfcs/0030_enumerate_zip.md"));
}

#[test]
fn mixed_inputs_have_independent_cursors_and_stop_at_the_shortest() {
  expect(
    r#"
    fn main() {
      let chars = "雨a🍒";
      let keys = {"cat": 2, "tea": 3, "pear": 1};
      let sorted: frozenset<int> = {8, 1, 4};
      let data: bytearray = b"\0\xffz";
      let saved = zip(chars, "A🍋בx", data, keys, sorted, range(7, -5, -4));
      println(saved);
      println(saved[1], saved.len(), saved == zip(chars, "A🍋ב", data, keys, sorted, range(7, -5, -4)));
      for (i, (key, byte, ch)) in enumerate(zip(keys, memoryview(data), chars), -2) {
        if i == -1 { continue; }
        println(i, key, byte, ch);
      }
      println([n for (n,) in zip(range(3))], zip("水"), zip());
      println(zip(range(2147483647), b"ok"));
    }
    "#,
    concat!(
      "[(\"雨\", \"A\", 0, \"cat\", 1, 7), (\"a\", \"🍋\", 255, \"tea\", 4, 3), (\"🍒\", \"ב\", 122, \"pear\", 8, -1)]\n",
      "(\"a\", \"🍋\", 255, \"tea\", 4, 3) 3 true\n",
      "-2 cat 0 雨\n0 pear 122 🍒\n[0, 1, 2] [(\"水\",)] []\n[(0, 111), (1, 107)]\n",
    ),
  );
}

#[test]
fn arguments_run_once_in_source_order_and_saved_rows_keep_their_values() {
  expect(
    r#"
    fn mark(i: i32) -> i32 { print(i); i }
    fn read(i: i32) -> [i32] { print(i); if i == 0 { [] } else { [i, i + 1] } }
    fn main() {
      let empty = zip(read(0), read(1), read(2));
      println("=", empty);
      for _ in zip(read(3), read(0), read(4)) { println("bad"); }
      println("!");
      let pairs = read(5).enumerate(mark(6)).zip(read(7));
      println("=", pairs);
      let mut data: bytearray = b"goo";
      let before = data.zip({ data[0] = 71; data });
      data[1] = 0;
      println(before);
      let mut start = 2147483647;
      for (i, item) in "ab".enumerate(start) {
        start = 0;
        println(i, item);
      }
    }
    "#,
    "012= []\n304!\n567= [((6, 5), 7), ((7, 6), 8)]\n[(103, 71), (111, 111), (111, 111)]\n2147483647 a\n-2147483648 b\n",
  );
}

#[test]
fn nested_loops_and_comprehensions_consume_only_the_prefix_they_visit() {
  expect(
    r#"
    fn first() -> i32 {
      for (i, n) in range(2147483647).enumerate(10) {
        if n == 2 { return i; }
      }
      -1
    }
    fn main() {
      let mut sum = 0;
      for (i, (x, y)) in zip(range(1000000000), range(2000000000, 0, -2)).enumerate(-1) {
        if i == 0 { continue; }
        if i >= 3 { break; }
        println(i, x, y);
        sum += x;
      }
      let small = [n for ((_, n), _) in zip(enumerate(range(1000000000)), "abc")];
      println(sum, small, first());
      let readers = [() => f"{i}={c}" for (i, c) in "a猫b🍒".enumerate(4) if i != 5];
      println(readers[0](), readers[1](), readers[2]());
      let tags = {key: n for (key, n) in ["a", "b"].zip(range(2000000000))};
      println(tags);
    }
    "#,
    "-1 0 2000000000\n1 2 1999999996\n2 3 1999999994\n5 [0, 1, 2] 12\n4=a 6=b 7=🍒\n{\"a\": 0, \"b\": 1}\n",
  );
}

#[test]
fn saved_traversals_use_context_for_list_inputs_and_generic_items() {
  expect(
    r#"
    fn pairs<T, U>(left: [T], right: [U]) -> [(T, U)] {
      left.zip(right)
    }
    fn positions<T>(items: [T]) -> [(i32, T)] { enumerate(items) }
    fn main() {
      let a: [(str, int)] = zip([], []);
      let b: [(i32, bytearray)] = [b"ok"].enumerate();
      let c: [(i32, (Option<str>, int))] = zip([Option::None], [7]).enumerate();
      let d: [(int, str)] | None = zip(list(), ["a"]);
      let e: [(int, bytearray)] = [1, 2].zip([b"x" for i in 0..2]);
      let f: [(int, int)] | [(i32, str)] = enumerate([]);
      assert(f is [(i32, str)]);
      println(a, b, c, d, e);
      println(positions(["ok", "茶"]), pairs([3n], [false]));
      let kv = dict(zip(["a", "b", "a"], [1, 2, 3]));
      println(kv, kv.items().enumerate());
      println(zip(range(3), b"abc").map(row => row.0 + row.1));
    }
    "#,
    concat!(
      "[] [(0, bytearray(b'ok'))] [(0, (Option::None, 7))] [] [(1, bytearray(b'x')), (2, bytearray(b'x'))]\n",
      "[(0, \"ok\"), (1, \"茶\")] [(3, false)]\n",
      "{\"a\": 3, \"b\": 2} [(0, (\"a\", 3)), (1, (\"b\", 2))]\n[97, 99, 101]\n",
    ),
  );
}

#[test]
fn declarations_local_function_values_and_record_fields_keep_their_calls() {
  expect(
    r#"
    fn main() {
      println(zip(1, 2), 4.zip(3), enumerate(5));
      for x in zip(7, 8) { println(x); }
      println([x for x in 9.enumerate()]);
    }
    fn zip(a: i32, b: i32) -> [i32] { [a + b] }
    fn enumerate(n: i32) -> [i32] { [n, n] }
    "#,
    "[3] [7] [5, 5]\n15\n[9, 9]\n",
  );
  expect(
    r#"
    struct Fields { zip: (i32) => [i32], enumerate: () => [str] }
    fn fields() -> Fields {
      print("f");
      Fields { zip: x => [x], enumerate: () => ["field"] }
    }
    fn main() {
      {
        let zip = (n: i32) => [n + 1];
        let enumerate = (x: str) => x + "!";
        println(zip(1), "local".enumerate());
        for n in zip(2) { println(n); }
      };
      println("=", fields().zip(7), fields().enumerate());
      for v in fields().zip(9) { println("=", v); }
      println([1].zip("x"));
    }
    "#,
    "[2] local!\n3\nff= [7] [\"field\"]\nf= 9\n[(1, \"x\")]\n",
  );
}

#[test]
fn long_strings_and_nested_payloads_survive_collection() {
  expect(
    r#"
    fn main() {
      let data = "a茶🍋" * 10000;
      let xs = data.zip(range(30000), "π" * 30000).enumerate(1);
      println(xs.len(), xs[1], xs[29999]);
      let mut count = 0;
      for ((n, (c, i, p)), again) in zip(xs, data) {
        assert(n == i + 1 && c == again && p == "π");
        count += 1;
      }
      println(count, xs[0]);
    }
    "#,
    "30000 (2, (\"茶\", 1, \"π\")) (30000, (\"🍋\", 29999, \"π\"))\n30000 (1, (\"a\", 0, \"π\"))\n",
  );
}

#[test]
fn destructuring_preserves_saved_subtuples_and_original_payloads() {
  expect(
    r#"
    struct Track { name: str, seconds: i32 }
    fn main() {
      let songs = [Track { name: "A", seconds: 4 }, Track { name: "B", seconds: 5 }];
      let pairs = [pair for (_, pair) in songs.zip("海🌙").enumerate()];
      let whole = [row for row in songs.zip("海🌙").enumerate()];
      println(pairs[0], whole[1]);
      let readers = [() => pair for (_, pair) in songs.zip("海🌙").enumerate()];
      println(readers[1](), readers[0]());
      for (mut i, (Track { name, mut seconds }, mark)) in songs.zip("海🌙").enumerate() {
        i += 1;
        seconds += i;
        println(i, name, mark, seconds);
      }
      println(songs[1]);
    }
    "#,
    concat!(
      "(Track { name: \"A\", seconds: 4 }, \"海\") (1, (Track { name: \"B\", seconds: 5 }, \"🌙\"))\n",
      "(Track { name: \"B\", seconds: 5 }, \"🌙\") (Track { name: \"A\", seconds: 4 }, \"海\")\n",
      "1 A 海 5\n2 B 🌙 7\nTrack { name: \"B\", seconds: 5 }\n",
    ),
  );
}

#[test]
fn direct_query_guide() {
  super::expect_guide(include_str!("../../rfcs/0036_direct_queries.md"));
}

#[test]
fn direct_indices_match_saved_rows_for_all_zip_boundaries() {
  expect(
    r#"
    fn main() {
      let s = "aé月🌙abc";
      for n in 0..=9 {
        let saved = zip(s.reversed(), range(n), s, memoryview(b"12345678")).enumerate(2147483647).reversed();
        let count = zip(s.reversed(), range(n), s, memoryview(b"12345678")).enumerate(2147483647).reversed().len();
        assert(saved.len() == count);
        for i in -2..=9 {
          let direct = zip(s.reversed(), range(n), s, memoryview(b"12345678")).enumerate(2147483647).reversed().get(i);
          assert(direct == saved.get(i));
          if i >= 0 && i < count {
            let indexed = zip(s.reversed(), range(n), s, memoryview(b"12345678")).enumerate(2147483647).reversed()[i];
            assert(indexed == saved[i]);
          }
        }
      }
      println(zip().get(0), zip().len(), zip("x").get(0));
      println(get({"x": 3}, "x"), {"a": 9}.len(), {9, 8, 7}.get(1));
      println({"x": 3, "b": 4}.reversed()[0], frozenset([7, 2, 9]).enumerate()[1]);
      let mut buf: bytearray = b"abc";
      let x = buf.reversed()[{ buf[2] = 122; 0 }];
      println(x, buf[2]);
    }
    "#,
    concat!(
      "Option::None 0 Option::Some((\"x\",))\n",
      "Option::Some(3) 1 Option::Some(8)\nb (1, 7)\n99 122\n",
    ),
  );
}

#[test]
fn direct_callbacks_preserve_evaluation_order_and_stop_on_the_decisive_item() {
  expect(
    r#"
    fn input(n: i32) -> range { print("I"); range(n) }
    fn mark(n: i32) -> i32 { print(n); n }
    fn predicate() -> (i32) => bool { print("P"); x => mark(x) > 1 }
    fn step() -> (i32, i32) => i32 { print("S"); (a, x) => a * 10 + mark(x) }
    fn main() {
      println(input(0).zip(input(7)).enumerate(mark(2)).len());
      println(input(3).reversed().get(mark(2)));
      println(input(3).reversed()[mark(0)]);
      println(input(4).reversed().all(predicate()));
      println(input(4).reversed().any(predicate()));
      println(input(0).reversed().any(predicate()));
      println(fold(input(3).reversed(), mark(5), step()));
      println(input(4).reversed().filter(predicate()));
      println(input(4).reversed().map(mark).any(predicate()));
      println(range(2147483647).enumerate().reversed().all(p => p.1 < 0));
      let readers = zip("ab海🌙", range(4)).reversed().map(row => () => row);
      println(readers[0](), readers[3]());
      println(range(1000).reversed().sum(), b"ABC".reversed().sum());
    }
    "#,
    concat!(
      "II20\nI2Option::Some(0)\nI02\nIP321false\nIP3true\nIPfalse\n",
      "I5S2105210\nIP3210[3, 2]\nI3210P3true\nfalse\n",
      "(\"🌙\", 3) (\"a\", 0)\n499500 198\n",
    ),
  );
}

#[test]
fn direct_queries_honor_method_and_function_resolution() {
  expect(
    r#"
    struct Actions {
      get: () => str,
      len: (i32) => i32,
      any: (i32) => bool,
      fold: () => i32,
    }
    fn make() -> Actions {
      print("A");
      Actions { get: () => "ok", len: n => n + 1, any: n => n == 5, fold: () => 8 }
    }
    fn main() {
      let local_filter = {
        let filter = (s: str) => s + "!";
        filter("go")
      };
      println(make().get(), make().len(9), make().any(5), make().fold());
      println(local_filter, 4.sum(), zip("ab").get(1));
      println(zip("ab").map(r => r.0), [2, 1].reversed().filter(x => x > 0));
    }
    fn sum(n: i32) -> i32 { n * 3 }
    "#,
    "AAAAok 10 true 8\ngo! 12 Option::Some((\"b\",))\n[\"a\", \"b\"] [1, 2]\n",
  );
}

#[test]
fn direct_index_traps_after_evaluating_all_arguments() {
  for expr in [
    r#"zip(read("a"), read("bc"))[position(1)]"#,
    r#"zip(read("a"), read("bc")).reversed()[position(-1)]"#,
    r#"zip(read("a"), read("bc")).enumerate()[position(2147483647)]"#,
  ] {
    let source = format!(
      r#"
      fn read(s: str) -> str {{ print(s); s }}
      fn position(i: i32) -> i32 {{ print("!"); i }}
      fn main() {{ println({expr}); }}
      "#
    );
    for out in super::run(&source) {
      assert!(!out.status.success(), "{expr}");
      assert_eq!(out.stdout, b"abc!", "{expr}");
    }
  }
  for out in super::run("fn main() { println(zip()[0]); }") {
    assert!(!out.status.success());
  }
}
