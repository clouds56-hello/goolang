use super::expect;

#[test]
fn contextual_result_inference_guide() {
  super::expect_guide(include_str!("../../rfcs/0135-callback-result-inference.md"));
}

#[test]
fn later_inputs_constrain_an_overloaded_reference_when_they_can() {
  expect(
    r#"
    multi fn key(n: i32) -> i32 { n }
    multi fn key<T>(n: T) -> str { "fallback" }
    fn read<X, Y>(x: X, using key: (X) => Y) -> Y { x.key() }
    fn first<T>(x: T, other: T) -> T { x }
    fn main() {
      let fixed: str = read(3);
      println(fixed, read(3), first(read(3), "later"));
      println(first(other: "later", x: read(3)), first((read(3), 1), ("later", 2)));
    }
    "#,
    "fallback 3 fallback\nfallback (\"fallback\", 1)\n",
  );
}

#[test]
fn an_inferred_record_gets_receiver_priority_in_both_spellings() {
  expect(
    r#"
    struct Row { n: i32 }
    impl Row { fn score(self) -> i32 { self.n } }
    multi fn key(x: i32) -> Row { Row { n: x } }
    multi fn key<T>(x: T) -> str { "text" }
    fn get<X, Y>(x: X, using key: (X) => Y) -> Y { key(x) }
    fn score(row: Row) -> i32 { 0 }
    fn main() {
      println(get(7).score(), score(get(7)));
      let score = false;
      println(get(8).score(), score(get(8)));
    }
    "#,
    "7 7\n8 8\n",
  );
}

#[test]
fn nullary_and_generic_references_supply_nested_results() {
  expect(
    r#"
    fn build<T>(using make: () => T) -> T { make() }
    fn make() -> str { "seed" }
    fn pair<S, T>(x: S, using key: (S) => (S, T)) -> T { key(x).1 }
    fn key<X>(x: X) -> (X, [X]) { (x, [x]) }
    fn main() {
      println(build(), pair(42), "tea".pair());
      let make = () => 4;
      println(build());
    }
    "#,
    "seed [42] [\"tea\"]\n4\n",
  );
}

#[test]
fn inference_revisits_dependent_callbacks_without_executing_them() {
  expect(
    r#"
    fn evaluate<T, U, R>(
      x: T, using step: (U) => R, using prepare: (T) => U
    ) -> R { x.prepare().step() }

    fn prepare(raw: str) -> i32 { print("p"); raw.len() }
    fn step(n: i32) -> [i32] { print("s"); [n * 2] }
    fn input() -> str { print("i"); "tea" }
    fn main() {
      println(evaluate(input()));
      println(evaluate("tea", prepare: s => s.len() + 1));
    }
    "#,
    "ips[6]\ns[8]\n",
  );
}

#[test]
fn a_prelude_callback_can_provide_the_missing_integer_type() {
  expect(
    r#"
    fn size<T, U>(x: T, using len: (T) => U) -> U { x.len() }
    fn main() {
      let n = size([2, 5]);
      println(n, size("茶"));
      let len = (x: [i32]) => "pair";
      println(size([2, 5]));
    }
    "#,
    "2 1\npair\n",
  );
}

#[test]
fn the_inferred_result_can_be_a_closure_or_a_tuple() {
  expect(
    r#"
    fn project<S, T>(x: S, using key: (S) => T) -> T { x.key() }
    fn key(x: i32) -> (i32) => i32 { n => x + n }
    fn main() {
      let add = project(3);
      println(add(4), project(10)(1));
      let key = (name: str) => (name, name.len());
      let (name, length) = "Tea".project();
      println(name, length);
    }
    "#,
    "7 11\nTea 3\n",
  );
}

#[test]
fn a_method_on_a_specialized_alias_can_return_an_unknown_payload() {
  expect(
    r#"
    type Transform<X, Y> = (X) => Option<Y>;
    struct Session<T> { mark: T }
    impl<T> Session<T> {
      fn project<Y>(self, using key: Transform<T, Y>) -> Option<Y> { self.mark.key() }
    }
    type Keyed = Session<str>;
    fn key(s: str) -> Option<i32> { Option::Some(s.len()) }
    fn main() {
      let v = Keyed { mark: "ok" };
      println(v.project(), Keyed::project(v));
    }
    "#,
    "Option::Some(2) Option::Some(2)\n",
  );
}

#[test]
fn callbacks_can_retain_type_parameters_of_the_caller() {
  expect(
    r#"
    fn project<S, T>(x: S, using key: (S) => T) -> T { x.key() }
    fn key<T>(x: T) -> (T, T) { (x, x) }
    fn repeat<T>(x: T) -> [T] {
      let pair = project(x);
      [pair.0, pair.1]
    }
    fn main() { println(repeat("two"), repeat(3)); }
    "#,
    "[\"two\", \"two\"] [3, 3]\n",
  );
}

#[test]
fn an_inferred_result_can_complete_a_peer_literal_in_a_closure() {
  expect(
    r#"
    fn project<S, T>(x: S, using key: (S) => T) -> T { x.key() }
    fn key(n: i32) -> i32 { n + 1 }
    fn main() {
      let banner = (z: i32) => {
        let key = (n: i32) => [n + z];
        [[], project(3)]
      };
      println(banner(10), project(0));
    }
    "#,
    "[[], [13]] 1\n",
  );
}

#[test]
fn an_earlier_binding_can_provide_the_result_in_a_default() {
  expect(
    r#"
    fn project<S, T>(x: S, using key: (S) => T) -> T { x.key() }
    fn wrap(
      x: i32, key: (i32) => [i32],
      sum: i32 = { let row = x.project(); row.sum() }
    ) -> i32 { sum }
    fn main() { println(wrap(4, n => [n, n + 1])); }
    "#,
    "9\n",
  );
}

#[test]
fn inference_leaves_argument_effects_and_capture_order_unchanged() {
  expect(
    r#"
    fn project<S, T>(x: S, using key: (S) => T) -> T { x.key() }
    fn main() {
      let mut key = (x: i32) => x * 3;
      let old = () => project(3);
      let n = project({ key = x => x + 4; 12 });
      println(n, old(), 5.project());
    }
    "#,
    "16 9 9\n",
  );
}

#[test]
fn a_call_with_an_inferred_option_propagates_normally() {
  expect(
    r#"
    fn project<S, T>(x: S, using key: (S) => T) -> T { x.key() }
    fn key(x: i32) -> Option<i32> {
      if x < 0 { return Option::None; }
      Option::Some(x + 1)
    }
    fn read(x: i32) -> Option<i32> {
      let n = project(x)!;
      Option::Some(n * 2)
    }
    fn main() { println(read(7), read(-1)); }
    "#,
    "Option::Some(16) Option::None\n",
  );
}
