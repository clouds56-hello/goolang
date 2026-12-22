use super::{expect, run};

#[test]
fn dictionary_lookups_guide() {
  super::expect_guide(include_str!("../../rfcs/0107-dictionary-lookups.md"));
}

#[test]
fn keys_initializers_and_eager_defaults_run_once_in_source_order() {
  expect(
    r#"
    multi fn key(name: str) -> str { print(f"k{name} "); name }
    multi fn key(n: i32) -> i32 { print(f"k{n} "); n }
    fn tag(label: str) -> str { print(f"v{label} "); label }

    fn main() {
      let mut n = 1;
      let chosen: [int] = dict::fromkeys([key("a"), key("a")], {
        print("init ");
        n = 4;
        []
      })[key("a")];
      println(chosen.append(8), n);
      let vacant: [int] = dict::fromkeys([], {
        print("empty ");
        n = 5;
        []
      }).get(key(n), { print("default "); n = 6; [9] });
      println(vacant, n);
      let f: (i32) => i32 = dict::fromkeys([key(n)], {
        let m = n;
        n = 8;
        x => x + m
      }).get(key(n - 2), { print("fallback "); n = 9; x => x * n });
      println(f(1), n);
      let alt: (i32) => i32 = dict().get(key(n), { print("alt "); x => x + n });
      n = 0;
      println(alt(4), n);
      let words: [str] = dict([(key(1), [tag("x")]), (key(1), [tag("y")])])[key(1)];
      println(words);
    }
    "#,
    concat!(
      "ka ka init ka [8] 4\n",
      "empty k5 default [9] 6\n",
      "k6 k6 fallback 7 9\n",
      "k9 alt 13 0\n",
      "k1 vx k1 vy k1 [\"y\"]\n",
    ),
  );
}

#[test]
fn early_exits_skip_the_remaining_lookup_expressions() {
  expect(
    r#"
    fn key() -> str { print("key "); "x" }
    fn hit(stop: bool) -> bytearray {
      let out: bytearray = dict::fromkeys([key()], {
        print("init ");
        if stop { return b"stop"; }
        b"hit"
      })[{ print("index "); "x" }];
      out
    }
    fn maybe(n: Option<i32>) -> Option<[int]> {
      let picked: [int] = dict::fromkeys([], { print("empty "); [] }).get(n!, { print("other "); [4] });
      Option::Some(picked)
    }
    fn skip(value: bool) -> [int] {
      let out: [int] = dict::fromkeys({ print("keys "); ["x"] }, [])[{
        if value { return [3]; }
        key()
      }];
      out.append(4)
    }

    fn main() {
      println(hit(true));
      println(hit(false));
      println(maybe(Option::None));
      println(maybe(Option::Some(2)));
      println(skip(true));
      println(skip(false));
    }
    "#,
    concat!(
      "key init bytearray(b'stop')\n",
      "key init index bytearray(b'hit')\n",
      "empty None\n",
      "empty other [4]\n",
      "keys [3]\n",
      "keys key [4]\n",
    ),
  );
}

#[test]
fn inferred_buffers_keep_snapshots_and_later_rows_agree() {
  expect(
    r#"
    fn main() {
      let mut word: bytearray = dict::fromkeys("ab", b" goo ".strip())["b"];
      let before = word.memoryview();
      word[0] = 71;
      let mut banner: bytearray = dict([(n, b"tea") for n in [3, 4]])[4];
      banner[0] = 84;
      let mut tag: bytearray = {"x": b"hi"}.get("y", b"lo");
      tag[0] = 76;
      println(before.decode(), word.decode(), banner.decode(), tag.decode());
      let queue: [int] = dict({"a": []})["a"];
      let status: Option<[int]> = get(dict::fromkeys([], []), "a");
      let seats: [int] = dict([("hall", []), ("door", [3])])["door"];
      println(queue.append(2), status, seats);
    }
    "#,
    "goo Goo Tea Lo\n[2] None [3]\n",
  );
}

#[test]
fn aliases_and_generic_results_keep_callback_and_method_resolution() {
  expect(
    r#"
    type Bins<V> = dict<str, V>;
    type Prices = dict<str, int>;
    struct Item { extra: i32 }
    impl Item {
      fn get(self, n: i32) -> i32 { self.extra + n }
      multi fn quote(self, n: i32) -> str { f"q{self.extra + n}" }
      multi fn quote(self, s: str) -> str { s.upper() }
    }
    multi fn plain(n: i32) -> str { str(n) }
    multi fn plain(s: str) -> str { s.lower() }
    fn keep<T>(x: T) -> T { x }
    fn bins<T>(keys: [str]) -> Bins<[T]> { Bins::fromkeys(keys, []) }
    multi fn show(f: (str) => str, n: i32) -> str { f(str(n)) }
    multi fn show(f: (str) => str, n: str) -> str { f(n) }

    fn main() {
      let item = Item { extra: 3 };
      let a: [int] = bins(keys: ["a"])["a"];
      let b: [int] = ["b"].bins()["b"];
      let c: int = Prices::fromkeys("abc", 1)["c"];
      println(a.append(2), b, c, get(item, 2), item.get(3));
      println([5].map(Bins::fromkeys("a", item.quote)["a"]));
      println([6].map({"a": item.quote}.get("b", plain)));
      println([7].map(get(dict::fromkeys([], plain), "a", item.quote)));
      println(["FOO"].map(dict().get(0, plain)));
      println(["FOO"].map(dict([("a", keep)])["a"]));
      println(show(n: "goo", f: [(1, item.quote)].dict()[1]));
      let plain = (n: i32) => f"local{n}";
      println([4].map(dict::fromkeys([1], plain)[1]));
    }
    "#,
    concat!(
      "[2] [] 1 5 6\n",
      "[\"q8\"]\n",
      "[\"6\"]\n",
      "[\"q10\"]\n",
      "[\"foo\"]\n",
      "[\"FOO\"]\n",
      "GOO\n",
      "[\"local4\"]\n",
    ),
  );
}

#[test]
fn computed_keys_and_values_keep_their_declared_width() {
  expect(
    r#"
    multi fn amount(n: i32) -> int { int(n) }
    multi fn amount(s: str) -> str { s }

    fn main() {
      println({amount(1): 9}.get(1), {"a": amount(2)}.get("a", 3));
      println(dict::fromkeys([amount(1)], amount(4)).get(1, 5));
      println(get(dict([(amount(1), amount(6))]), 1, 7));
      let f: (i32) => int = dict::fromkeys([amount(1)], amount).get(1, amount);
      println(f(8));
    }
    "#,
    "9 2\n4\n6\n8\n",
  );
}

#[test]
fn nullable_lookups_collapse_absence_but_preserve_membership_and_defaults() {
  expect(
    r#"
    fn main() {
      let a: Option<bytearray | None> = {"day": b"ok", "night": None}.get("day");
      let b: Option<bytearray | None> = dict([("day", b"ok"), ("night", None)]).get("night");
      let c: Option<bytearray | None> = dict([("day", b"ok") for k in "a"]).get("other");
      let d: Option<Option<int> | None> = dict::fromkeys("a", Option::None).get("a");
      let e: Option<bytearray | None> = get(dict::fromkeys([], b"ok"), "day");
      let f: Option<bytearray | None> = get(dict({"day": b"ok"}), "day");
      let g: Option<bytearray | None> = get(dict::fromkeys("abcd", None), "a");
      let h: Option<bytearray | None> = get(dict::fromkeys("abcd"), "a");
      println(a, b, c, d);
      println(e, f, g, h);
      let names: dict<str, str?> = {"a": None};
      println(names.get("a"), names.get("b"), "a" in names, "b" in names);
      println(names.get("a", "fallback"), names.get("b", "fallback"));
    }
    "#,
    concat!(
      "bytearray(b'ok') None None None\n",
      "None bytearray(b'ok') None None\n",
      "None None true false\nNone fallback\n",
    ),
  );
}

#[test]
fn a_value_context_does_not_widen_independently_computed_keys() {
  expect(
    r#"
    fn main() {
      let a: Option<bytearray> = dict::fromkeys([2147483647 + 1 + 0n], b"a").get(-2147483648n);
      let b: bytearray = dict([(2147483647 + 1 + 0n, b"b")])[-2147483648n];
      let c: Option<bytearray> = {2147483647 + 1 + 0n: b"c"}.get(-2147483648n);
      println(a.unwrap_or(b"").decode(), b.decode(), c.unwrap_or(b"").decode());
      let d: bytearray = {
        let s = 0n;
        dict::fromkeys([2147483647 + 1 + s], b"d")
      }[-2147483648n];
      let e: Option<bytearray> = (if true {
        {2147483647 + 1 + 0n: b"e"}
      } else { dict() }).get(-2147483648n);
      let f: bytearray = (loop { break {2147483647 + 1 + 0n: b"f"}; })[-2147483648n];
      let g: Option<bytearray> = (match true {
        true => dict([(2147483647 + 1 + 0n, b"g")]),
        false => dict(),
      }).get(-2147483648n);
      println(d.decode(), e.unwrap_or(b"").decode(), f.decode(), g.unwrap_or(b"").decode());
    }
    "#,
    "a b c\nd e f g\n",
  );
}

#[test]
fn callback_results_keep_their_original_evaluation_width() {
  expect(
    r#"
    fn store<A>(f: A) -> dict<str, A> { {"x": f} }

    type F = (i32) => int;

    fn main() {
      let a: F = dict::fromkeys("x", (n: i32) => 2147483647 + 1 + 0n)["x"];
      let b: F = dict([("x", (n: i32) => 2147483647 + 1 + 0n)])["x"];
      let c: F = store((n: i32) => 2147483647 + 1 + 0n)["x"];
      let d: F = {"x": (n: i32) => 2147483647 + 1 + 0n}.get("x", n => 0n);
      let e: F = dict::fromkeys("x", (n: i32) => 2147483647 + 1 + 0n).get("x", n => 0n);
      println(a(1), b(1), c(1), d(1), e(1));
    }
    "#,
    "-2147483648 -2147483648 -2147483648 2147483648 2147483648\n",
  );
}

#[test]
fn missing_or_invalid_keys_fail_after_the_required_effects() {
  for (body, trace) in [
    (
      r#"let x: [int] = dict::fromkeys([], { print("v"); [] })[{ print("k"); "a" }];"#,
      "vk",
    ),
    (r#"let x: int = {}[{ print("k"); 9 }];"#, "k"),
    (r#"let x = [dict::fromkeys([], 1)][0]["x"];"#, ""),
    (r#"let x = (dict::fromkeys([], 1), true).0["x"];"#, ""),
    (
      r#"let x = (if true { dict::fromkeys([], 1) } else { dict() })["x"];"#,
      "",
    ),
    (
      r#"let x = (loop { break dict::fromkeys([], 1); })["x"];"#,
      "",
    ),
    (r#"let x: bytearray = dict([("a", b"a")])["missing"];"#, ""),
    (
      r#"let x: bytearray = dict::fromkeys([], { print("v"); b"a" })
        .get({ print("k"); float("nan") }, { print("f"); b"b" });"#,
      "vkf",
    ),
    (
      r#"let x: Option<[int]> = dict::fromkeys([float("nan")], { print("v"); [] })
        .get({ print("k"); 1.0 });"#,
      "v",
    ),
  ] {
    let source = format!("fn main() {{ {body} println(42); }}");
    for output in run(&source) {
      assert!(!output.status.success(), "{body}");
      assert_eq!(output.stdout, trace.as_bytes(), "{body}");
    }
  }
}

#[test]
fn a_missing_key_type_leaves_the_initializer_in_charge_of_its_own_type() {
  expect(
    r#"
    multi fn amount(n: i32) -> int { print(f"v{n} "); int(n) }
    multi fn amount(s: str) -> str { print(f"v{s} "); s }
    multi fn key(n: i32) -> i32 { print(f"k{n} "); n }
    multi fn key(s: str) -> str { print(f"k{s} "); s }

    fn main() {
      let one = dict::fromkeys([], amount(1)).get(key("a"));
      println(one);
      let two = dict::fromkeys([], amount("x")).get(key(2), "other");
      println(two);
      let three = get(dict::fromkeys([], amount(3)), key("c"), 2147483647 + 1);
      println(three);
      let f = dict::fromkeys([], (x: i32) => amount(x)).get(key(4));
      println(f.is_none());
      let mut first: bytearray = dict(dict::fromkeys("ab", b"go"))["a"];
      first[0] = 71;
      let second: bytearray = {"k": b"ok"}.dict().dict().get("k", b"raw");
      println(first.decode(), second.decode());
      let copy = dict(dict::fromkeys([], amount(5))).get(key(5));
      let pairs = dict(zip([], [amount(6)])).get(key(6), 7);
      println(copy, pairs);
    }
    "#,
    concat!(
      "v1 ka None\n",
      "vx k2 other\n",
      "v3 kc 2147483648\n",
      "k4 true\n",
      "Go ok\n",
      "v5 k5 v6 k6 None 7\n",
    ),
  );
}

#[test]
fn fallback_callbacks_keep_independent_widths_and_supply_missing_parameters() {
  expect(
    r#"
    multi fn step(n: i32) -> i32 { n + 2 }
    multi fn step(s: str) -> str { s.upper() }

    fn main() {
      let f = dict::fromkeys([], (n: i32) => 2147483647 + 1)
        .get("a", (n: i32) => 0n);
      let g = dict::fromkeys([], (n: i32) => 2147483647 + 1 + 0n)
        .get("b", (n: i32) => 2147483647 + 1 + 0n);
      let h = dict::fromkeys([], (n: i32) => n + 1)
        .get("c", { let v: (i32) => i32 | None = n => n + 5; v });
      let chosen = dict::fromkeys([], (n: i32) => n).get("a", n => n + 1);
      let stored = {"a": (n: i32) => n + 3}.get("a", step);
      let missed = {"a": (n: i32) => n + 3}.get("b", step);
      println(f(1), g(1), h(1));
      println(chosen(1), stored(1), missed(1));
    }
    "#,
    "0 -2147483648 6\n2 4 3\n",
  );
}
