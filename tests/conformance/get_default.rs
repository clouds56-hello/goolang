use super::{expect, run};

#[test]
fn get_default_guide() {
  super::expect_guide(include_str!("../../rfcs/0088-get-default.md"));
}

#[test]
fn a_present_value_wins_even_when_false_empty_or_none() {
  expect(
    r#"
    fn main() {
      let h: dict<str, i32 | None> = {"empty": None, "zero": 0};
      println(h.get("empty", 7), h.get("zero", 7), h.get("absent", 7), h.get("absent", None));
      println(h.get("empty"), h.get("absent"), h.len());
      let table: dict<bytes, bool> = {b"bad": false};
      println(table.get(b"bad", true), get(table, b"ok", true), table.len());
      println({2n: ""}.get(2, "missing").len(), {0.0: 12}.get(-0.0, 9));
      let values: [Option<str>] = [Option::None, Option::Some("hi")];
      println(values.get(0, Option::Some("x")), values.get(2, Option::None), values.get(0));
      let f: dict<i32, (i32) => i32> = {1: n => n + 10};
      let factor = 3;
      let a = f.get(1, n => n * factor);
      let b = get(f, 2, n => n * factor);
      println(a(4), b(4));
      let v: [i32 | str] = [1, "two"];
      let missing: i32 | str = 23;
      println(v.get(1, missing), get(v, 2, "done"));
    }
    "#,
    concat!(
      "None 0 7 None\nOption::Some(None) Option::None 2\nfalse true 1\n0 12\n",
      "Option::None Option::None Option::Some(Option::None)\n14 12\ntwo done\n",
    ),
  );
}

#[test]
fn the_default_runs_once_after_the_key_and_before_lookup() {
  expect(
    r#"
    fn name(s: str) -> str { print(s); s }
    fn code(n: i32) -> i32 { print(n); n }
    fn row() -> dict<str, i32> { print("d"); {"a": 11} }
    fn index() -> i32 { row().get({ return 9; }, code(5)) }
    fn early() -> i32 { row().get(name("a"), { return 8; }) }
    fn source() -> i32 { { return 7; }.get(code(3), code(7)) }
    fn stop(s: Option<i32>) -> Option<i32> { Option::Some([9].get(code(0), s!)) }
    fn main() {
      println(row().get(name("a"), code(7)));
      println(get(row(), name("b"), code(6)));
      println(index(), early(), source(), stop(Option::None), stop(Option::Some(3)));
      let mut m = {"a": 7};
      let mut k = "a";
      let v = m.get({ m["a"] = 11; k }, { k = "b"; 0 });
      println(v, m, k);
      let mut xs = [7];
      let mut i = 0;
      let y = xs.get({ xs = [12]; i }, { i = 7; 0 });
      println(xs, i, y);
      println({ print("u"); [] }.get(code(1), code(2)));
      println({ print("e"); dict() }.get(name("k"), code(3)));
    }
    "#,
    concat!(
      "da711\ndb66\ndda009 8 7 Option::None Option::Some(9)\n",
      "7 {\"a\": 11} b\n[12] 7 7\nu122\nek33\n",
    ),
  );
}

#[test]
fn retrieved_buffers_and_callback_defaults_keep_snapshots() {
  expect(
    r#"
    fn saved(n: i32) -> () => i32 {
      let mut counters = {1: [n]};
      let old = counters.get(1, []).get(0, 7);
      let f = () => counters.get(1, []).get(0, 0);
      counters[1] = [0];
      () => old + f() + counters.get(1, []).get(0, -1)
    }
    fn main() {
      let base: bytearray = b"x";
      let d: dict<str, bytearray> = {"z": b"yes"};
      let mut a = d.get("z", b"missing");
      let mut b = d.get("y", base);
      a[0] = 33;
      b[0] = 42;
      println(a, b, d["z"], base);
      let f = saved(5);
      println(f());
      let mut n = 4;
      let a1 = [9].get(0, { n = 5; 10 });
      let result = dict().get(0, () => n);
      n = 11;
      println(a1, result(), n);
    }
    "#,
    "bytearray(b'!es') bytearray(b'*') bytearray(b'yes') bytearray(b'x')\n10\n9 5 11\n",
  );
}

#[test]
fn collection_context_reaches_missing_fields_and_stops_at_known_inputs() {
  expect(
    r#"
    fn echo<T>(x: T) -> T { x }
    fn main() {
      let a: int = [1].get(0, 2);
      let b: bytearray = [].get(1, b"x");
      let c: dict<str, int> = {}.get(0, {"ok": 1});
      let d: [i32] = dict().get("key", []);
      let e: [i32] = {"key": []}.get("key", [1]);
      let f: Option<[i32]> = dict().get(1);
      let g: bytearray = zip([bytearray(b"x")], [true]).map(pair => pair.0).get(0, b"y");
      let x: [str] = echo({"x": ["yes"]}).get("x", []);
      println(a, b, c, d, e, f, g, x);
      println(zip([], [1n]).get(1, ("x", 2)));
      println([[], []].get(3, [9]), [].enumerate().get(20, (7, "x")));
      println([[] for _ in range(2)].get(1, [42]), [[]].get(0, [42]), {}.get(0, "n"));
      println({"a": [b"x"]}.get("a", []), dict().get(1, 2), get({}, "y", 12));
      let counts: dict<str, int> = {};
      let answer = counts.get("missing", 5);
      println(answer, range(3).reversed().get(0, 0), b"goo".get(3, -1));
    }
    "#,
    concat!(
      "1 bytearray(b'x') {\"ok\": 1} [] [] Option::None bytearray(b'x') [\"yes\"]\n",
      "(\"x\", 2)\n[9] (7, \"x\")\n[] [] n\n[b'x'] 2 12\n5 2 -1\n",
    ),
  );
}

#[test]
fn computed_types_do_not_move_the_written_operand_effects() {
  expect(
    r#"
    multi fn arg(n: i32) -> i32 { print(n); n }
    multi fn arg(s: str) -> str { print(s); s }
    fn main() {
      let mut x = 4;
      println({ print("x"); x = 7; [] }.get(arg(0), arg(x)));
      println(get({ print("d"); dict() }, arg("key"), arg(9)));
      println(get([[]], arg(0), [arg(12)]));
      println(get(zip([], [1n], [bytearray()]), arg(1), (arg(10), 3, b"x")));
      println({ let _ = 1; dict() }.get(arg(1), arg("x")));
      println(get(dict([]), arg(3), arg(4)));
      println({ print("l"); [1] }.get(arg(0), arg(10)));
      println(get(set(), arg(22), arg("r")));
      println(frozenset().get(1, 7));
    }
    "#,
    "x077\ndkey99\n012[]\n110(10, 3, bytearray(b'x'))\n1xx\n344\nl0101\n22rr\n7\n",
  );
}

#[test]
fn get_checks_logical_positions_before_offset_stride_and_reversal() {
  expect(
    r#"
    fn main() {
      let high = 2147483647;
      let low = -2147483648;
      let r = range(low, high - 1, 2);
      println(r.get(0, 0), r.get(high - 1, 0), r.get(high, 42));
      println(r.reversed().get(low, 9), r.reversed().get(-1, 8), r.reversed().get(0, 7));
      println(r.drop(high - 3).step_by(2).reversed().get(1, 0));
      println(range(high).enumerate(high).reversed().get(0, (-1, -1)));
      println(zip(range(high), r.reversed()).get(high - 1, (-1, -1)));
      println(zip(range(high), r.reversed()).get(high, (-1, -1)));
      let chars = "a🌙猫";
      let buf: bytearray = b"xA\x00\xffy";
      let view = buf.memoryview()[1..4];
      println(chars.get(1, "-"), get(chars, 3, "-"), chars.reversed().get(0, "-"));
      println(view.get(0, -1), view.get(2, -1), buf.get(5, -1), b"".get(0, -1));
      println({7, 3, 1}.get(0, -1), frozenset([3, 1]).get(2, 9));
      println(zip().get(4, ()), [].reversed().get(2, "end"));
      let rows = zip(view, chars).enumerate(17).step_by(2).reversed();
      for i in [low, -1, 0, 1, 2, high] {
        let fallback = (-1, (0, "?"));
        let item = zip(view, chars).enumerate(17).step_by(2).reversed().get(i, fallback);
        assert(item == get(rows, i, fallback));
        println(item);
      }
    }
    "#,
    concat!(
      "-2147483648 2147483644 42\n9 8 2147483644\n2147483640\n",
      "(-3, 2147483646)\n(2147483646, -2147483648)\n(-1, -1)\n",
      "🌙 - 猫\n65 255 -1 -1\n1 9\nNone end\n",
      "(-1, (0, \"?\"))\n(-1, (0, \"?\"))\n(19, (255, \"猫\"))\n",
      "(17, (65, \"a\"))\n(-1, (0, \"?\"))\n(-1, (0, \"?\"))\n",
    ),
  );
}

#[test]
fn the_returned_type_selects_its_own_receiver_methods() {
  expect(
    r#"
    struct Row { value: i32 }
    impl Row {
      fn total(self) -> i32 { self.value }
      fn get(self) -> i32 { self.value + 1 }
    }
    fn total(v: [i32]) -> i32 { v.len() }
    multi fn build(n: i32) -> Row { Row { value: n } }
    multi fn build(s: str) -> str { s }
    fn later(
      m: dict<str, Row>, name: str, other: Row = build(42),
      n: i32 = m.get(name, other).total()
    ) -> i32 { n }
    fn main() {
      let seed = build(8);
      println([].get(0, build(9)).total(), total({}.get("x", build(10))));
      println([seed].get(0, build(3)).total(), get(dict(), 0, seed).total());
      println(dict().get(0, seed).get(), get([].get(1, seed)));
      println(later({"n": seed}, "n"), later({}, "n"));
      let before = {"x": 12};
      println({ let get = (n: i32, _: i32) => n * 4; 3.get(2) }, before.get("z", 1));
    }
    "#,
    "9 10\n8 8\n9 9\n8 42\n12 1\n",
  );
}

#[test]
fn methods_lexical_bindings_and_fields_come_before_builtin_get() {
  expect(
    r#"
    struct Item { value: i32 }
    impl Item {
      fn get(self, n: i32 = 5, m: i32 = 2) -> i32 { self.value + n + m }
      fn weight(self) -> i32 { self.value }
    }
    fn weight(xs: [str]) -> i32 { xs.len() }
    struct Field { get: (i32, i32) => i32 }
    fn main() {
      let it = Item { value: 9 };
      let f = Field { get: (x, y) => x * y };
      println(it.get(), get(it, 3, 9), f.get(7, 8));
      println([it].get(0, it).weight(), weight({"key": it}.get("key", it)));
      println([].get(0, it).weight(), weight(dict().get("x", it)), get({}, 9, it).weight());
      let get = (xs: [i32], k: i32, x: i32) => x * k;
      println([1].get(7, 4), get([], 9, 5), it.get(2, 2), get(it, 1, 7));
    }
    "#,
    "16 21 56\n9 9\n9 9 9\n28 45 13 17\n",
  );
}

#[test]
fn invalid_keys_and_failed_defaults_preserve_prior_effects() {
  for (expr, trace) in [
    (
      r#"table().get({ print("k"); float("nan") }, other())"#,
      "tko",
    ),
    ("table().get(1.0, bad())", "tb"),
    ("[2].get(0, bad())", "b"),
    ("get(range(3).reversed(), 9, bad())", "b"),
  ] {
    let program = format!(
      r#"
      fn table() -> dict<float, i32> {{ print("t"); {{1.0: 7}} }}
      fn other() -> i32 {{ print("o"); 42 }}
      fn bad() -> i32 {{ print("b"); [0][1] }}
      fn main() {{ println({expr}); }}
      "#
    );
    for output in run(&program) {
      assert!(!output.status.success(), "{expr}");
      assert_eq!(output.stdout, trace.as_bytes(), "{expr}");
    }
  }
}
