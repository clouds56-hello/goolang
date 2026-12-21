use super::{expect, expect_guide, run};

#[test]
fn type_requirements_guide() {
  expect_guide(include_str!("../../rfcs/0294-type-requirements.md"));
  expect_guide(
    include_str!("../../docs/language.md")
      .split_once("### Inferred type requirements")
      .unwrap()
      .1,
  );
}

#[test]
fn local_dictionary_inference_respects_scope_and_evaluates_each_input_once() {
  expect(
    r#"
    fn tap<K>(label: str, x: K) -> K { println(label); x }
    fn check<K>(k: K) -> bool {
      let mut d: dict<_, bool> = {};
      let mut other = dict::<_, _>();
      if true {
        let mut d: dict<_, i32> = {};
        d[1] = 2;
      }
      for (x, y) in tap("rows", [(k, 3)]) {
        d[tap("key", x)] = tap("value", true);
        other[x] = y;
      }
      let first: dict<_, bool> = {tap("entry", k): d[k]};
      first[k] && other[k] == 3
    }
    fn main() { println(check("x")); }
    "#,
    "rows\nkey\nvalue\nentry\ntrue\n",
  );
}

#[test]
fn direct_key_operands_and_default_values_identify_local_columns() {
  expect(
    r#"
    fn reads<K>(key: K, run: bool) -> bool {
      let a: dict<_, bool> = {};
      let b = dict::<_, _>();
      let c: dict<_, bool> = dict();
      let d: dict<_, bool> = {};
      let e: dict<_, _> = {};
      let f: dict<_, _> = {};
      let g: dict<_, bool> = {};
      let h: dict<_, bool> = {};
      let x = if run { a[key] } else { true };
      x && b.get(key, true) && !(key in c) && d.remove(key).len() == 0 &&
        e.insert(key, true)[key] && get(f, key, true) && !g.contains(key) && !contains(h, key)
    }
    fn main() {
      let numbers: dict<_, int> = if true { {"big": 1 << 70} } else { {} };
      let mut labels: dict<int, _> = {};
      match Option::Some("ok") {
        Option::Some(x) => { labels[1 << 70] = x; },
        Option::None => {}
      }
      println(reads("abc", false), reads(1.5, false), labels[numbers["big"]]);
    }
    "#,
    "true true ok\n",
  );
}

#[test]
fn a_lexical_function_named_get_does_not_constrain_the_key() {
  expect(
    r#"
    fn get(d: dict<str, bool>, x: i32) -> i32 { d.len() + x }
    fn main() {
      let mut d: dict<_, bool> = {};
      println(d.get(7));
      d["x"] = true;
      println(d["x"]);
    }
    "#,
    "7\ntrue\n",
  );
}

#[test]
fn one_body_handles_every_scalar_key_and_preserves_values() {
  expect(
    r#"
    fn read<K, V>(items: dict<K, V>, key: K) -> V { items[key] }
    fn round_trip<K>(key: K) -> bool {
      let first = {key: [1]};
      let mut items = first.insert(key, [2]);
      items[key] = [3];
      let removed = items.remove(key);
      let members = set([key, key]);
      let frozen = frozenset([key]);
      items.len() == 1 && first[key][0] == 1 && read(items, key)[0] == 3 &&
        items.get(key, [0])[0] == 3 && removed.get(key, [4])[0] == 4 &&
        key in members && key in frozen && members.remove(key).len() == 0 &&
        key in (members & frozen) && !(key in (members - frozen))
    }
    fn main() {
      println(round_trip(true), round_trip(42), round_trip(100000000000000000000000n));
      println(round_trip(1.25), round_trip("🍐"), round_trip(b"goo"), round_trip(None));
      println(read({-0.0: 3, 0.0: 4}, -0.0));
    }
    "#,
    "true true true\ntrue true true true\n4\n",
  );
}

#[test]
fn inferred_keys_reach_aliases_method_values_and_structural_equality() {
  expect(
    r#"
    struct Bag<K, V> { items: dict<K, V> }
    type Reversed<V, K> = Bag<K, V>;
    impl<K, V> Bag<K, V> {
      fn get(self, key: K) -> V { self.items[key] }
      fn pair<U>(key: K, v: V, u: U) -> (V, bool) where set<U> {
        let d = {key: v};
        (d[key], u in {u,})
      }
    }
    fn compare<K>(a: K, b: K) -> bool {
      let x = Bag { items: {a: true} };
      let y = Bag { items: {b: true} };
      [x] == [y]
    }
    fn main() {
      let bag: Reversed<i32, str> = Bag { items: {"a": 3} };
      let get = bag.get;
      let pair = Reversed::<i32, str>::pair::<int>;
      println(get("a"), Reversed::<i32, str>::pair("b", 2, false), pair("a", 3, 4n));
      println(compare("a", "a"), compare(1n, 2n));
    }
    "#,
    "3 (2, true) (3, true)\ntrue false\n",
  );
}

#[test]
fn transitive_calls_defaults_and_nested_closures_keep_their_tags() {
  expect(
    r#"
    fn first<K>(key: K, n: i32) -> bool {
      if n == 0 { key in {key: true} } else { second(key, n - 1) }
    }
    fn second<T>(value: T, n: i32) -> bool { first(value, n) }
    fn save<T>(x: T) -> () => () => bool { () => () => second(x, 2) }
    fn present<K>(k: K, check: bool = k in {k: true}) -> bool { check }
    fn forward<T>(x: T) -> bool {
      let test: (T) => bool = via_reference;
      test(x)
    }
    fn via_reference<K>(k: K) -> bool { present(k) }
    fn main() {
      println(save("x")()(), save(12345n)()(), forward(b"z"), present(42, false));
      println([1.5, 2.0].map(via_reference));
    }
    "#,
    "true true true false\n[true, true]\n",
  );
}

#[test]
fn bound_methods_and_keyed_adapters_have_independent_capture_slots() {
  expect(
    r#"
    interface Read<K, V> {
      #[protocol(getitem)] fn at(self, key: K) -> V;
    }
    fn check<K, V, R: Read<K, V>>(x: R, k: K) -> V where dict<K, bool> {
      let create: ([K]) => dict<K, None> = dict::fromkeys;
      let make: ([K]) => set<K> = set;
      assert(k in create([k]));
      assert(k in make([k]));
      x[k]
    }
    fn read<K, V>(source: dict<K, V>, key: K) -> (V, V) {
      let view: Read<K, V> = source;
      let saved = () => check::<K, V, _>(source, key);
      assert(key in source);
      (saved(), view[key])
    }
    fn main() {
      let (a, b) = read({"a": 3}, "a");
      let (c, d) = read({7n: "wide"}, 7n);
      println(a, b, c, d);
    }
    "#,
    "3 3 wide wide\n",
  );
}

#[test]
fn tail_calls_forward_key_kinds_in_the_new_parameter_order() {
  expect(
    r#"
    fn step<K, V>(k: K, v: V, n: i32) -> bool {
      if n == 0 { k in {k: true} } else { step(v, k, n - 1) }
    }
    fn first<K, V>(k: K, v: V, n: i32) -> bool {
      if n == 0 { k in {k: true} } else { second(v, k, n - 1) }
    }
    fn second<A, B>(a: A, b: B, n: i32) -> bool {
      if n == 0 { a in {a: true} } else { first(b, a, n - 1) }
    }
    fn main() {
      println(step("pear", 4, 20001), step(4, "pear", 20001));
      println(first("pear", 4, 10001), second(3n, "key", 10000));
    }
    "#,
    "true true\ntrue true\n",
  );
}

#[test]
fn tail_calls_can_alternate_a_concrete_wrapper_and_a_generic_default() {
  expect(
    r#"
    fn lookup<K>(k: K, n: i32, d: dict<K, bool> = {k: true}) -> bool {
      if n == 0 { d[k] } else { again(n - 1) }
    }
    pub fn again(n: i32) -> bool {
      if n == 0 { false } else { lookup("entry", n - 1) }
    }
    fn main() {
      let run: (i32) => bool = again;
      println(run(20001), again(20000), lookup(1.25, 10000), lookup(2, 0, {2: false}));
    }
    "#,
    "true false true false\n",
  );
}

#[test]
fn implicit_callbacks_and_operator_implementations_forward_body_requirements() {
  expect(
    r#"
    struct Token<K> { key: K }
    impl<K> Token<K> {
      #[protocol(eq)]
      fn same(self, other: Token<K>) -> bool { self.key in {other.key,} }
    }
    struct Row<K> { item: Token<K> }
    fn same<K>(x: K, y: K) -> bool {
      Row { item: Token { key: x } } == Row { item: Token { key: y } }
    }
    fn project<K>(x: K, using check: (K) => bool) -> bool { check(x) }
    fn delegate<K>(x: K) -> bool { project(x) }
    fn check<T>(y: T) -> bool { y in {y,} }
    fn main() {
      println(same("a", "a"), same(1, 2), delegate("k"), delegate(8n));
    }
    "#,
    "true false true true\n",
  );
}

#[test]
fn generic_keys_reject_nan_in_construction_lookup_and_removal() {
  for expr in [
    "{bad: 1}.len()",
    "set([bad]).len()",
    "frozenset([bad]).len()",
    "bad in {good: 1}",
    "{good: 1}.get(bad, 0)",
    "{good: 1}.remove(bad).len()",
    "set([good]).remove(bad).len()",
  ] {
    let src = format!(
      r#"fn use_key<K>(good: K, bad: K) {{ {expr}; }}
      fn main() {{ use_key(0.0, float("nan")); }}"#
    );
    for output in run(&src) {
      assert!(!output.status.success(), "{expr}");
    }
  }
}
