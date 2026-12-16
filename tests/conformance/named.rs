use super::{expect, run};

#[test]
fn named_arguments_guide() {
  super::expect_guide(include_str!("../../rfcs/0043-named-arguments.md"));
}

#[test]
fn a_guard_in_an_earlier_written_argument_narrows_later_arguments() {
  expect(
    r#"
    fn pair(first: i32, second: i32) -> i32 { first * 10 + second }
    fn test(v: str | None) -> i32 {
      pair(second: if v is None { return 9; } else { 2 }, first: v.len())
    }
    fn main() { println(test("abc"), test(None)); }
    "#,
    "32 9\n",
  );
}

#[test]
fn arguments_preserve_effects_snapshots_loop_control_and_propagation() {
  expect(
    r#"
    type Maybe<T> = Option<T>;

    fn digits(a: i32, b: i32, c: i32) -> i32 { a * 100 + b * 10 + c }
    fn tap(n: i32) -> i32 { print(f"<{n}>"); n }
    fn pick(n: i32) -> Maybe<i32> { print(f"<{n}>"); if n < 0 { Maybe::None } else { Maybe::Some(n) } }
    fn probe(n: i32) -> Maybe<i32> {
      Maybe::Some(digits(c: pick(3)?, b: pick(n)?, a: pick(1)?))
    }
    fn leave(n: i32) -> i32 {
      digits(c: tap(3), b: { if n == 0 { return 99; } tap(2) }, a: tap(1))
    }
    fn capture(value: i32, f: () => i32) -> (i32, i32) { (value, f()) }
    fn main() {
      println(digits(c: tap(3), a: tap(1), b: tap(2)));
      println(tap(1).digits(c: tap(3), b: tap(2)));
      println(tap(1) |> digits(c: tap(3), b: tap(2)));
      println(digits(tap(1), c: tap(3), b: tap(2)));
      println(probe(2));
      println(probe(-2));
      println(leave(0));
      println(leave(1));
      let mut i = 1;
      println(digits(c: i, b: { i += 1; i }, a: { i += 1; i }), i);
      println(capture(f: () => i, value: { i += 1; i }), i);
      let mut seen = 0;
      for k in 0..4 {
        let value = digits(c: tap(k), b: {
          if k == 1 { continue; }
          if k == 3 { break; }
          k
        }, a: tap(k));
        seen += value;
      }
      println(seen);
    }
    "#,
    concat!(
      "<3><1><2>123\n",
      "<1><3><2>123\n",
      "<1><3><2>123\n",
      "<1><3><2>123\n",
      "<3><2><1>Option::Some(123)\n",
      "<3><-2>Option::None\n",
      "<3>99\n",
      "<3><2><1>123\n",
      "321 3\n",
      "(4, 3) 4\n",
      "<0><0><1><2><2><3>222\n",
    ),
  );
}

#[test]
fn named_generics_infer_earlier_callbacks_and_typed_literals() {
  expect(
    r#"
    type Maybe<T> = Option<T>;
    type MaybeCount = int | None;

    fn run<T, U>(value: T, f: (T) => U) -> U { f(value) }
    fn project<T, U>(xs: [T], f: (T) => U) -> [U] { xs.map(f) }
    fn choose<T>(seed: T, other: Maybe<T>, prefer: bool) -> T {
      if prefer { other.unwrap_or(seed) } else { seed }
    }
    fn packet(tag: MaybeCount, data: bytearray, flags: [bool]) -> (MaybeCount, bytearray, [bool]) {
      (tag, data, flags)
    }
    fn identity<T>(x: T) -> T { x }

    fn main() {
      println(run(f: n => n + 2, value: 7));
      println(project(f: name => name.len(), xs: ["é", "海🌙"]));
      println(project::<str, int>(f: s => 1 << s.len(), xs: []));
      println(choose(other: Maybe::None, prefer: true, seed: [2n]));
      println(packet(flags: [], data: b"goo", tag: 1 << 70));
      println([1n, 2n].project::<int, int>(f: identity::<int>));
      println([3] |> project(f: n => n * n));
      let seed = 5;
      println(choose(prefer: true, seed: seed, other: Maybe::Some(3),));
      println(choose(Option::Some(1), prefer: true, other: Maybe::Some(Maybe::None)));
      println(run(value: 2, f: (x: i32) => x + seed));
      let x = f"{run(f: s => s.upper(), value: "Ada")}";
      println(x);
    }
    "#,
    concat!(
      "9\n",
      "[1, 2]\n",
      "[]\n",
      "[2]\n",
      "(1180591620717411303424, bytearray(b'goo'), [])\n",
      "[1, 2]\n",
      "[9]\n",
      "3\n",
      "Option::None\n",
      "7\n",
      "ADA\n",
    ),
  );
}

#[test]
fn overloads_match_labels_and_compare_specificity_in_call_order() {
  expect(
    r#"
    multi fn mark(x: i32, s: str) -> str { f"exact {x} {s}" }
    multi fn mark<T>(s: str, x: T) -> str { f"fallback {s}" }
    multi fn convert(value: str, radix: i32) -> str { value + str(radix) }
    multi fn convert(value: i32, offset: i32) -> str { str(value + offset) }
    multi fn group(input: [i32], code: i32) -> str { f"numbers {code} {input.len()}" }
    multi fn group(input: [str], label: str) -> str { f"strings {label} {input.len()}" }

    fn main() {
      println(mark(s: "A", x: 7));
      println(mark(x: true, s: "B"));
      println(mark::<bool>(x: true, s: "C"));
      println(convert(radix: 10, value: "base"), convert(offset: 1, value: 3));
      println(2.convert(offset: 1), "base" |> convert(radix: 2));
      println(group(label: "name", input: []), group(code: 3, input: []));
    }
    "#,
    "exact 7 A\nfallback B\nfallback C\nbase10 4\n3 base2\nstrings name 0 numbers 3 0\n",
  );
}

#[test]
fn a_trap_stops_the_remaining_written_arguments() {
  for out in run(
    r#"
    fn note(n: i32) -> i32 { print(n); n }
    fn digits(a: i32, b: i32, c: i32) -> i32 { a * 100 + b * 10 + c }
    fn main() { println(digits(c: note(3), b: [1][note(2)], a: note(1))); }
    "#,
  ) {
    assert!(!out.status.success());
    assert_eq!(out.stdout, b"32");
  }
}

#[test]
fn declared_call_results_supply_context_to_peers_pipes_and_nested_callbacks() {
  expect(
    r#"
    fn wrap<T>(x: T, copy: bool) -> Option<T> {
      if copy { Option::Some(x) } else { Option::None }
    }

    fn apply<T, U>(input: T, change: (T) => U) -> U { change(input) }
    fn identity<T>(x: T) -> T { x }
    fn scalar(a: i32, b: i32) -> i32 { a + b }
    fn main() {
      let items = [Option::None, wrap(copy: true, x: 3)];
      let more = [Option::None, wrap::<int>(copy: true, x: 1 << 60)];
      let moved = [Option::None, "abc".wrap(copy: true)];
      let piped = [Option::None, "def" |> wrap(copy: true)];
      let a = apply(change: v => v + 1, input: identity(4));
      let b = apply(change: v => v * 2, input: scalar(b: 4, a: 1));
      let c = apply(change: v => v * 3, input: apply(change: x => x.len(), input: "hi"));
      assert(apply(change: n => n + 1, input: 7.identity::<i32>()) == 8);
      println(items, more, moved, piped, a, b, c);
      println(Option::None.unwrap_or(scalar(b: 2, a: 1)));
    }
    "#,
    concat!(
      "[Option::None, Option::Some(3)] [Option::None, Option::Some(1152921504606846976)] [Option::None, Option::Some(\"abc\")] [Option::None, Option::Some(\"def\")] 5 10 6\n",
      "3\n",
    ),
  );
}

#[test]
fn named_tail_calls_permute_live_parameters_without_growing_the_stack() {
  expect(
    r#"
    fn rotate(a: i32, b: i32, c: i32, n: i32) -> i32 {
      if n == 0 { a * 100 + b * 10 + c } else { rotate(n: n - 1, c: a, b: c, a: b) }
    }
    fn main() {
      println(rotate(1, 2, 3, n: 500000), rotate(b: 2, a: 1, n: 499999, c: 3));
    }
    "#,
    "312 231\n",
  );
}

#[test]
fn an_early_exit_does_not_fix_a_generic_parameter_to_the_bottom_type() {
  expect(
    r#"
    fn both<T>(a: T, b: T) -> T { b }
    fn note() -> i32 { print("unexpected"); 7 }
    fn exit() -> i32 { both(a: { return 5; }, b: note()) }
    fn main() { println(exit()); }
    "#,
    "5\n",
  );
}
