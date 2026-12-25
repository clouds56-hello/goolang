//! Compile once per case. Both external runtimes must agree with the oracle.

use goolang::{Package, python, wasm};
use std::{
  fs,
  process::{Command, Output},
};
use tempfile::tempdir;
mod support;

fn run(source: &str) -> [Output; 2] {
  let pkg = Package::single(source);
  let program = pkg.check().unwrap_or_else(|e| panic!("{}", pkg.render(&e)));
  let temp = tempdir().unwrap();
  let pyc = temp.path().join("run.pyc");
  let binary = temp.path().join("run.wasm");
  let bytes = wasm::emit(&program).unwrap();
  wasmparser::Validator::new().validate_all(&bytes).unwrap();
  fs::write(&binary, bytes).unwrap();
  fs::write(
    &pyc,
    python::emit_for(&program, support::python_version().parse().unwrap()).unwrap(),
  )
  .unwrap();
  let results = [
    Command::new(python::interpreter())
      .args(["-I", "-S"])
      .arg(pyc)
      .output()
      .unwrap(),
    Command::new("bun")
      .args(["-e", include_str!("../src/wasm/run.js")])
      .arg(binary)
      .output()
      .unwrap(),
  ];
  #[cfg(all(target_os = "linux", target_endian = "little"))]
  if std::env::var_os("GOO_TEST_NATIVE").is_some() {
    let native = goolang::native::compile(&program).unwrap();
    let output = Command::new(&native).output().unwrap();
    assert_eq!(
      output.status.success(),
      results[1].status.success(),
      "native status {}: {}\n{source}",
      output.status,
      String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(output.stdout, results[1].stdout, "native output\n{source}");
  }
  results
}

fn expect_guide(guide: &str) {
  let section = |fence: &str| {
    guide
      .split_once(fence)
      .expect("opening RFC fence")
      .1
      .split_once("```")
      .expect("closing RFC fence")
      .0
  };
  expect(section("```rust\n"), section("```text\n"));
}

fn expect(src: &str, expected: &str) {
  for (name, output) in ["CPython", "Wasm"].into_iter().zip(run(src)) {
    assert!(
      output.status.success(),
      "{name}: {}",
      String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
      String::from_utf8(output.stdout).unwrap(),
      expected,
      "{name}"
    );
  }
}

#[test]
fn tail_recursion_preserves_arguments_and_uses_bounded_stack() {
  expect(
    "
    fn even(n: i32) -> bool { n == 0 || odd(n - 1) }
    fn odd(n: i32) -> bool { n != 0 && even(n - 1) }
    fn rotate(a: i32, b: i32, n: i32) -> i32 {
      if n == 0 { return a; }
      rotate(b, a, n - 1)
    }
    fn total(n: i32, sum: i32) -> i32 {
      if n == 0 { sum } else { total(n - 1, sum + n) }
    }
    fn fact(n: i32) -> i32 { if n == 0 { 1 } else { n * fact(n - 1) } }
    fn main() {
      println(even(500000), odd(500001), odd(500000), even(500001));
      println(rotate(4, 7, 30001), total(5000, 0), fact(6));
    }
  ",
    "true true false false\n7 12502500 720\n",
  );
}

#[test]
fn evaluation_order_and_short_circuiting() {
  expect(
    r#"
    struct Pair { a: i32, b: i32 }
    fn note(x: i32) -> i32 { print(x); x }
    fn combine(a: i32, b: i32) -> i32 { 10 * a + b }
    fn main() {
      println(note(1).combine(note(2)));
      let p = Pair { b: note(3), a: note(4) };
      println(p.a, p.b);
      let mut x = 1;
      let y = (x, { x += 1; x });
      let f = (n: i32) => n + x;
      x += 1;
      println(y.0, y.1, f(4), x);
      assert(false || true);
      assert(!(false && 1 / 0 > 1));
      assert(true || 1 / 0 == 0);
      assert([1, 0].any(d => 1 / d == 1));
      assert(![1, 0].all(d => 1 / d == 0));
      let fs = [1,2,3].map(k => (p: i32) => p + k);
      println(fs[0](4), fs[2](4));
    }
  "#,
    "1212\n344 3\n1 2 6 3\n5 7\n",
  );
}

#[test]
fn loop_boundaries_and_nested_branches() {
  expect(
    "
    fn main() {
      let mut count = 0;
      for i in 2147483646..=2147483647 { count += 1; continue; }
      for i in 4..4 { count += 1000; }
      for i in 5..=4 { count += 1000; }
      for i in 0..5 {
        if i == 2 { continue; }
        let mut n = 0;
        while true {
          n += 1;
          if n == 2 { continue; }
          if n > 3 { break; }
          count += i;
        }
      }
      let empty: [i32] = [];
      println(count, empty.sum(), empty.all(i => false), empty.any(i => true));
    }
  ",
    "18 0 true false\n",
  );
}

#[test]
fn strings_cover_all_utf8_widths_and_embedded_zeroes() {
  expect(
    r#"
    fn main() {
      let s = "a\0é星\u{1f431}";
      println(s.len(), s[0], s[1], s[2], s[3], s[4]);
      let mut out = "";
      for c in s { out += c; }
      println(s == out, s != out + "!", "".len(), str(-2147483648) + "!");
      println("\\\n\t\"");
    }
  "#,
    "5 a \0 é 星 🐱\ntrue true 0 -2147483648!\n\\\n\t\"\n",
  );
}

#[test]
fn nested_data_and_dispatch() {
  expect(
    r#"
    enum Chain { End, More(i32, Chain) }
    fn sum_nodes(xs: Chain) -> i32 {
      match xs {
        Chain::End => 0,
        Chain::More(n, next) => n + sum_nodes(next),
      }
    }
    type Input = i32 | str;
    multi fn f(x: Input) -> i32 { if x is i32 { x + 100 } else { x.len() } }
    multi fn f(x: i32) -> i32 { x + 1 }
    fn main() {
      let xs = Chain::More(7, Chain::More(8, Chain::End));
      let value: Input = 4;
      println(sum_nodes(xs), f(value), f(4), f("hi"));
      let words: [Input] = [0, "ok", 7];
      let texts = words.map(x => match x {
        n: i32 if n == 0 => "zero",
        n: i32 => str(n),
        s: str => s,
      });
      println(texts[0], texts[1], texts[2]);
    }
  "#,
    "15 5 5 2\nzero ok 7\n",
  );
}

#[test]
fn bounds_arithmetic_and_assertion_traps() {
  for bad in [
    "1 / 0",
    "2 % 0",
    "-2147483648 / -1",
    "[1][-1]",
    "[1][1]",
    "\"é\"[1]",
    "assert(false)",
  ] {
    let src = format!("fn main() {{ {bad}; println(42); }}");
    for output in run(&src) {
      assert!(!output.status.success(), "{bad} should fail");
      assert!(output.stdout.is_empty(), "{bad} continued after failure");
    }
  }
}

#[test]
fn generated_signed_arithmetic_matches_a_rust_oracle() {
  use std::fmt::Write;
  let mut source = String::from(
    "
    fn sample(a: i32, b: i32) {
      println(a + b, a - b, a * b, -a, ~a, a / b, a % b, a & b,
          a | b, a ^ b, a << b, a >> b, a < b, a >= b, a == b, a != b);
    }
    fn main() {
  ",
  );
  let mut seed = 0x2345abcdu32;
  let mut next = || {
    seed ^= seed << 13;
    seed ^= seed >> 17;
    seed ^= seed << 5;
    seed as i32
  };
  let fixed = [
    i32::MIN,
    -2147483647,
    -100,
    -32,
    -7,
    -1,
    0,
    1,
    2,
    31,
    32,
    i32::MAX,
  ];
  let mut expected = String::new();
  for (a, b) in fixed
    .iter()
    .flat_map(|&x| fixed.iter().map(move |&y| (x, y)))
    .chain((0..256).map(|_| (next(), next())))
  {
    if b == 0 || (a == i32::MIN && b == -1) {
      continue;
    }
    writeln!(source, "sample({a}, {b});").unwrap();
    writeln!(
      expected,
      "{} {} {} {} {} {} {} {} {} {} {} {} {} {} {} {}",
      a.wrapping_add(b),
      a.wrapping_sub(b),
      a.wrapping_mul(b),
      a.wrapping_neg(),
      !a,
      a / b,
      a % b,
      a & b,
      a | b,
      a ^ b,
      a.wrapping_shl(b as u32),
      a.wrapping_shr(b as u32),
      a < b,
      a >= b,
      a == b,
      a != b
    )
    .unwrap();
  }
  source.push('}');
  expect(&source, &expected);
}

#[test]
fn generic_data_and_typed_failures() {
  expect(
    r#"
    enum Tree<T> { Leaf(T), Branch(Tree<T>, Tree<T>) }
    fn first<T>(root: Tree<T>) -> T {
      match root {
        Tree::Leaf(item) => item,
        Tree::Branch(left, _) => first(left),
      }
    }
    fn find(xs: [str], i: i32) -> Option<str> {
      let word = xs.get(i)!;
      word.get(1)
    }
    fn show(x: Option<str>) -> str {
      match x { Option::Some(s) => s, Option::None => "-" }
    }
    fn reciprocal(n: i32) -> Result<i32, str> {
      if n == 0 { Result::Err("zero") } else { Result::Ok(100 / n) }
    }
    fn describe(n: i32) -> Result<str, str> {
      let x = reciprocal(n)!;
      print("ok ");
      Result::Ok(str(x))
    }
    fn main() {
      let tree = Tree::Branch(Tree::Leaf("left"), Tree::Leaf("right"));
      println(first(tree));
      let xs = ["猫🐟", "a"];
      println(show(find(xs, 0)), show(find(xs, 1)), show(find(xs, -1)), show(find(xs, 2)));
      for n in [0, 10] {
        match describe(n) {
          Result::Ok(s) => println(s),
          Result::Err(e) => println("error", e),
        }
      }
    }
  "#,
    "left\n🐟 - - -\nerror zero\nok 10\n",
  );
}

#[test]
fn deep_loops_work_beyond_the_python_static_block_limit() {
  let mut source = "fn main() { let mut sum = 0;".to_owned();
  source.push_str(&"while true { ".repeat(25));
  source.push_str("for i in 0..6 { if i == 2 { continue; } sum += i; }");
  source.push_str(&"sum += 1; break; }".repeat(25));
  source.push_str("println(sum); }");
  expect(&source, "38\n");
}

#[test]
fn scalar_cursors_advance_across_utf8_widths_and_continue() {
  expect(
    r#"
    fn main() {
      let s = "a🐈ß海";
      let mut result = "";
      for ch in s {
        if ch == "🐈" { continue; }
        result += ch;
      }
      println(result, s.map(ch => ch.len()).sum(), s.filter(ch => ch != "a")[2]);
    }
  "#,
    "aß海 4 海\n",
  );
}

#[test]
fn long_jumps_cross_cache_and_extended_argument_boundaries() {
  // The loop and the skipped branch each span over 65,535 CPython code units.
  let mut source = String::from("fn main() { let mut n = 0; for i in 0..2 { if i == 1 {\n");
  for i in 0..2500 {
    source.push_str(&format!("n += {i};\n"));
  }
  source.push_str("} } println(n); }");
  expect(&source, "3123750\n");
}

#[test]
fn nested_closures_capture_once_at_creation_even_when_a_branch_is_skipped() {
  expect(
    r#"
    fn main() {
      let mut base = 10;
      let unused = [1, 2, 3, 4];
      let build: (i32) => (bool) => i32 = offset => high => {
        if high { base * 2 + offset } else { base + offset }
      };
      base = 20;
      let add = build(4);
      let shadow: (i32) => i32 = base => base + 1;
      println(add(false), add(true), base, shadow(2));
    }
  "#,
    "14 24 20 3\n",
  );
}

#[test]
fn union_tags_and_overload_specificity_survive_declaration_order() {
  let guide = include_str!("../rfcs/0007-union-dispatch.md")
    .split_once("```rust\n")
    .unwrap()
    .1
    .split_once("```")
    .unwrap()
    .0;
  expect(guide, "4 9 blue boolean\n");
  let mut items = [
    "multi fn width(x: i32 | str | bool) -> i32 { 1 }",
    "multi fn width(x: i32 | str) -> i32 { 2 }",
    "multi fn width(x: str) -> i32 { 3 }",
    "multi fn shape<T>(x: T) -> i32 { 0 }",
    "multi fn shape<T>(xs: [T]) -> i32 { xs.len() }",
    "multi fn same<T>(x: T, y: T) -> bool { true }",
    "multi fn same<T, U>(x: T, y: U) -> bool { false }",
    r#"fn text(x: i32 | str | bool | ()) -> str {
      if x is () { "unit" }
      else if x is bool { str(x) }
      else if x is i32 { str(x) }
      else { x }
    }"#,
    r#"fn main() {
      let n: i32 | str = 3;
      let t: bool | str = true;
      let s: i32 | str = "hello";
      println(text(n), text(s), text(t), text(()));
      println(width(t), width(2), width("hey"), width(s));
      println(shape(true), shape([9,8,7]), same(1, 2), same(1, "x"));
    }"#,
  ];
  for _ in 0..2 {
    expect(
      &items.join("\n"),
      "3 hello true unit\n1 2 3 3\n0 3 true false\n",
    );
    items.reverse();
  }
}

#[test]
fn recursive_match_arms_are_tail_positions_including_guards() {
  expect(
    r#"
    enum Chain<T> { End, Link(T, Chain<T>) }

    fn length<T>(xs: Chain<T>, n: i32) -> i32 {
      match xs {
        Chain::End => n,
        Chain::Link(_, tail) => length(tail, n + 1),
      }
    }

    fn first(n: i32) -> i32 {
      return match n {
        k if k > 0 => second(k - 1),
        _ => 1,
      };
    }

    fn second(n: i32) -> i32 {
      if n < 0 { 0 } else {
        match n {
          0 => 2,
          k => first(k - 1),
        }
      }
    }

    fn main() {
      let mut xs: Chain<i32> = Chain::End;
      for x in 0..15000 {
        xs = Chain::Link(x, xs);
      }
      println(length(xs, 0), first(20001), second(20001));
    }
  "#,
    "15000 2 1\n",
  );
}

#[test]
fn large_list_literals_reuse_temporary_slots() {
  let source = format!(
    "fn main() {{ let values = [{}]; println(values[0], values.len(), values.sum()); }}",
    "42,".repeat(54_000),
  );
  let program = Package::single(source.clone()).check().unwrap();
  assert!(program.functions[0].locals < 20);
  expect(&source, "42 54000 2268000\n");
}

#[test]
fn values_read_in_nested_loops_stay_live_across_back_edges() {
  expect(
    r#"
    fn main() {
      let per_round = 7;
      let mut total = 0;
      for row in 0..5 {
        let base = row + 1;
        for col in 0..4 {
          if col == 2 { continue; }
          total += per_round + base;
          let scratch = (row, col, [col, row]);
          assert(scratch.2[0] == col);
        }
        let scratch = [row, row + 1];
        assert(scratch[1] == row + 1);
      }
      println(total);
    }
  "#,
    "150\n",
  );
}

#[test]
fn wide_direct_and_indirect_calls_preserve_all_arguments() {
  for count in [999, 1000, 1050] {
    let params = (0..count)
      .map(|i| format!("x{i}: i32"))
      .collect::<Vec<_>>()
      .join(",");
    let args = (1..=count)
      .map(|i| i.to_string())
      .collect::<Vec<_>>()
      .join(",");
    let named = (0..count)
      .rev()
      .map(|i| format!("x{i}: {}", i + 1))
      .collect::<Vec<_>>()
      .join(",");
    let last = count - 1;
    let src = format!(
      "fn f({params}) -> i32 {{ x0 + x500 + x{last} }}
      struct Base {{ n: i32 }}
      impl Base {{
        fn add(self, {params}) -> i32 {{ self.n + x0 + x500 + x{last} }}
      }}
      fn main() {{
        let g = f;
        let add = Base {{ n: 17 }}.add;
        println(f({args}), g({args}), f({named}), add({args}));
      }}"
    );
    let n = count + 502;
    expect(&src, &format!("{n} {n} {n} {}\n", n + 17));
  }
}

#[test]
fn automatic_memory_management_preserves_captures_and_tail_arguments() {
  let guide = include_str!("../rfcs/0008-managed-values.md")
    .split_once("```rust\n")
    .unwrap()
    .1
    .split_once("```")
    .unwrap()
    .0;
  expect(guide, "sun 2 3\n");
  expect(
    r#"
    struct Item { label: str }
    fn churn(n: i32, saved: [Item]) -> str {
      if n == 0 { return saved[0].label; }
      assert(("step " + str(n)).len() > 5);
      churn(n - 1, saved)
    }
    fn check(f: () => str, saved: [Item]) {
      println(churn(100000, saved), f());
    }
    fn main() {
      let first = Item { label: "a" + str(23) };
      let item = Item { label: "b" + str(99) };
      check(() => item.label, [first]);
      println(first.label, item.label);
    }
  "#,
    "a23 b99\na23 b99\n",
  );
}

#[path = "conformance/primitives.rs"]
mod primitives;

#[path = "conformance/collections.rs"]
mod collections;

#[path = "conformance/destructuring.rs"]
mod destructuring;

#[path = "conformance/ascii_display.rs"]
mod ascii_display;

#[path = "conformance/display.rs"]
mod display;

#[path = "conformance/sequences.rs"]
mod sequences;

#[path = "conformance/patterns.rs"]
mod patterns;

#[path = "conformance/conditions.rs"]
mod conditions;

#[path = "conformance/aliases.rs"]
mod aliases;
#[path = "conformance/ascription.rs"]
mod ascription;

#[path = "conformance/result_context.rs"]
mod result_context;
#[path = "conformance/result_returns.rs"]
mod result_returns;
#[path = "conformance/specialization.rs"]
mod specialization;
#[path = "conformance/transparent.rs"]
mod transparent;

#[path = "conformance/text.rs"]
mod text;

#[path = "conformance/hex.rs"]
mod hex;

#[path = "conformance/integer_bytes.rs"]
mod integer_bytes;

#[path = "conformance/ratios.rs"]
mod ratios;

#[path = "conformance/hex_floats.rs"]
mod hex_floats;

#[path = "conformance/integer_bases.rs"]
mod integer_bases;

#[path = "conformance/splitting.rs"]
mod splitting;

#[path = "conformance/bounds.rs"]
mod bounds;

#[path = "conformance/search_patterns.rs"]
mod search_patterns;

#[path = "conformance/interpolation.rs"]
mod interpolation;

#[path = "conformance/interpolation_labels.rs"]
mod interpolation_labels;

#[path = "conformance/comprehensions.rs"]
mod comprehensions;

#[test]
fn mutually_recursive_functions_can_swap_argument_types_in_tail_position() {
  expect(
    r#"
    pub fn words(n: i32, label: str) -> str {
      if n <= 0 { return label; }
      numbers(label, n - 1)
    }
    pub fn numbers(label: str, n: i32) -> str {
      if n <= 0 { return label + "!"; }
      words(n - 1, label)
    }
    fn main() {
      println(words(50000, "茶"), numbers("cat", 40000), numbers("dog", 30001));
    }
    "#,
    "茶 cat! dog\n",
  );
}

#[path = "conformance/equality.rs"]
mod equality;

#[path = "conformance/alternatives.rs"]
mod alternatives;

#[path = "conformance/inference.rs"]
mod inference;

#[path = "conformance/traversal.rs"]
mod traversal;

#[path = "conformance/case_methods.rs"]
mod case_methods;
#[path = "conformance/character_tests.rs"]
mod character_tests;
#[path = "conformance/characters.rs"]
mod characters;

#[path = "conformance/ordering.rs"]
mod ordering;

#[path = "conformance/reductions.rs"]
mod reductions;

#[path = "conformance/list_patterns.rs"]
mod list_patterns;

#[path = "conformance/literal_selection.rs"]
mod literal_selection;

#[path = "conformance/dictionary_lookups.rs"]
mod dictionary_lookups;

#[path = "conformance/windows.rs"]
mod windows;

#[path = "conformance/exceptions.rs"]
mod exceptions;
#[path = "conformance/outcomes.rs"]
mod outcomes;

#[path = "conformance/search.rs"]
mod search;

#[path = "conformance/named.rs"]
mod named;

#[path = "conformance/named_callbacks.rs"]
mod named_callbacks;
#[path = "conformance/prelude_callbacks.rs"]
mod prelude_callbacks;
#[path = "conformance/qualified_callbacks.rs"]
mod qualified_callbacks;
#[path = "conformance/range_expressions.rs"]
mod range_expressions;
#[path = "conformance/tuple_sequences.rs"]
mod tuple_sequences;

#[path = "conformance/tuple_add.rs"]
mod tuple_add;

#[path = "conformance/defaults.rs"]
mod defaults;

#[path = "conformance/fallible.rs"]
mod fallible;

#[path = "conformance/callbacks.rs"]
mod callbacks;

#[path = "conformance/record_updates.rs"]
mod record_updates;

#[path = "conformance/list_ops.rs"]
mod list_ops;

#[path = "conformance/lambda_patterns.rs"]
mod lambda_patterns;

#[path = "conformance/row_callbacks.rs"]
mod row_callbacks;

#[path = "conformance/associated.rs"]
mod associated;

#[path = "conformance/multi.rs"]
mod multi;
#[path = "conformance/uniform.rs"]
mod uniform;

#[path = "conformance/methods.rs"]
mod methods;

#[path = "conformance/bound_methods.rs"]
mod bound_methods;

#[path = "conformance/context_outcomes.rs"]
mod context_outcomes;
#[path = "conformance/contexts.rs"]
mod contexts;
#[path = "conformance/macros.rs"]
mod macros;
#[path = "conformance/mir.rs"]
mod mir;
#[path = "conformance/protocols.rs"]
mod protocols;

#[path = "conformance/loop_expressions.rs"]
mod loop_expressions;

#[path = "conformance/loop_labels.rs"]
mod loop_labels;

#[path = "conformance/divmod.rs"]
mod divmod;

#[path = "conformance/modular_powers.rs"]
mod modular_powers;

#[path = "conformance/padding.rs"]
mod padding;

#[path = "conformance/expandtabs.rs"]
mod expandtabs;

#[path = "conformance/condition_chains.rs"]
mod condition_chains;
#[path = "conformance/short_circuit.rs"]
mod short_circuit;

#[path = "conformance/match_guards.rs"]
mod match_guards;

#[path = "conformance/at_bindings.rs"]
mod at_bindings;

#[path = "conformance/range_patterns.rs"]
mod range_patterns;

#[path = "conformance/round.rs"]
mod round;

#[path = "conformance/identifiers.rs"]
mod identifiers;

#[path = "conformance/sampling.rs"]
mod sampling;

#[path = "conformance/field_formats.rs"]
mod field_formats;

#[path = "conformance/format_calls.rs"]
mod format_calls;

#[path = "conformance/real_formats.rs"]
mod real_formats;

#[path = "conformance/complex_formats.rs"]
mod complex_formats;

#[path = "conformance/indexed_updates.rs"]
mod indexed_updates;

#[path = "conformance/shift_assignments.rs"]
mod shift_assignments;

#[path = "conformance/slice_assignment.rs"]
mod slice_assignment;

#[path = "conformance/inclusive_slices.rs"]
mod inclusive_slices;

#[path = "conformance/value_search.rs"]
mod value_search;

#[path = "conformance/translation.rs"]
mod translation;

#[path = "conformance/get_default.rs"]
mod get_default;

#[path = "conformance/from_keys.rs"]
mod from_keys;

#[path = "conformance/dictionary_projections.rs"]
mod dictionary_projections;

#[path = "conformance/set_relations.rs"]
mod set_relations;

#[path = "conformance/keyed_operators.rs"]
mod keyed_operators;

#[path = "conformance/binary_operators.rs"]
mod binary_operators;

#[path = "conformance/append_context.rs"]
mod append_context;

#[path = "conformance/extend.rs"]
mod extend;

#[path = "conformance/sequence_insert.rs"]
mod sequence_insert;

#[path = "conformance/checked_octets.rs"]
mod checked_octets;

#[path = "conformance/argument_context.rs"]
mod argument_context;

#[path = "conformance/join.rs"]
mod join;

#[path = "conformance/binary_context.rs"]
mod binary_context;

#[path = "conformance/shared_parameters.rs"]
mod shared_parameters;

#[path = "conformance/keyed_updates.rs"]
mod keyed_updates;

#[path = "conformance/sequence_remove.rs"]
mod sequence_remove;

#[path = "conformance/tuple_repeat.rs"]
mod tuple_repeat;

#[path = "conformance/tuple_rest.rs"]
mod tuple_rest;

#[path = "conformance/reduce.rs"]
mod reduce;

#[path = "conformance/scan.rs"]
mod scan;

#[path = "conformance/flatten.rs"]
mod flatten;
#[path = "conformance/literal_exits.rs"]
mod literal_exits;
#[path = "conformance/pairwise.rs"]
mod pairwise;
#[path = "conformance/predicate_windows.rs"]
mod predicate_windows;
#[path = "conformance/tuple_arguments.rs"]
mod tuple_arguments;
#[path = "conformance/tuple_truth.rs"]
mod tuple_truth;
#[path = "conformance/unzip.rs"]
mod unzip;

#[path = "conformance/iterable.rs"]
mod iterable;
#[path = "conformance/lazy_flat_map.rs"]
mod lazy_flat_map;
#[path = "conformance/lazy_iteration.rs"]
mod lazy_iteration;

#[path = "conformance/fn_patterns.rs"]
mod fn_patterns;

#[path = "conformance/lambda_results.rs"]
mod lambda_results;

#[path = "conformance/using.rs"]
mod using;

#[path = "conformance/context_inputs.rs"]
mod context_inputs;
#[path = "conformance/exhaustive_bindings.rs"]
mod exhaustive_bindings;
#[path = "conformance/type_defaults.rs"]
mod type_defaults;
#[path = "conformance/type_holes.rs"]
mod type_holes;
#[path = "conformance/type_requirements.rs"]
mod type_requirements;
#[path = "conformance/using_result.rs"]
mod using_result;

#[test]
fn standard_library_guide() {
  expect_guide(include_str!("../rfcs/0140-standard-library.md"));
  let guide = include_str!("../rfcs/0297-standard-namespace.md");
  assert!(guide.contains(include_str!("../examples/call_selection.goo")));
  expect_guide(guide);
  expect_guide(include_str!("../rfcs/0157-lexical-paths.md"));
  expect(
    include_str!("../examples/shard_paths.goo"),
    "/data/train/shard.01.txt -> cache/train/shard.01.idx\n/data/eval/第一.txt -> cache/eval/第一.idx\n",
  );
}

#[test]
fn standard_library_callbacks_run_once_and_windows_keep_order() {
  expect(
    r#"
    use std::iter::{flat_map, chunks};
    use mod std::iter as seq;
    use std::stats::{mean, variance};

    fn trace(n: i32) -> [i32] {
      print(n);
      if n == 2 { [] } else { [n, n + 10] }
    }
    fn main() {
      let items = [1, 2, 3].flat_map(trace);
      println(items);
      println(items.chunks(3), seq::windows(items, 2));
      println(items.chunks(2147483647), items.windows(2147483647));
      println(mean([]), variance([3.0, 5.0]));
      use std::iter::windows;
    }
    "#,
    "123[1, 11, 3, 13]\n[[1, 11, 3], [13]] [[1, 11], [11, 3], [3, 13]]\n[[1, 11, 3, 13]] []\nNone 1.0\n",
  );
}

#[test]
fn standard_library_streaming_windows() {
  expect_guide(include_str!("../rfcs/0155-streaming-training.md"));
  expect_guide(include_str!("../rfcs/0168-byte-windows.md"));
  expect(include_str!("fixtures/window_blocks.goo"), "7350\n");
}

#[test]
fn byte_windows_preserve_list_calls_and_require_a_snapshot() {
  expect(
    r#"
      use std::iter::{windows as rows, window_blocks as pack};
      fn main() {
        let source: bytearray = b"abcd";
        let select: (bytes, i32) => [bytes] = rows;
        assert(select(bytes(source), 2) == [b"ab", b"bc", b"cd"]);
        assert(bytes(memoryview(source)).pack(2, 2) == ([b"abc"], b"cd"));
        assert(rows::<i32>([1, 2], 2) == [[1, 2]]);
        assert(pack::<i32>([1, 2], 2, 3) == ([], [1, 2]));
      }
    "#,
    "",
  );
  for source in ["bytearray(b\"x\")", "memoryview(b\"x\")", "\"x\""] {
    let package = Package::single(format!(
      "use std::iter::window_blocks; fn main() {{ {source}.window_blocks(2, 1); }}"
    ));
    assert!(package.check().is_err(), "{source}");
  }
  for call in ["windows(0)", "window_blocks(-1, 1)", "window_blocks(1, 0)"] {
    for output in run(&format!(
      "use std::iter::{{windows, window_blocks}}; fn main() {{ b\"\".{call}; }}"
    )) {
      assert!(!output.status.success());
    }
  }
}

#[test]
fn standard_library_rejects_non_positive_widths() {
  for (function, size) in [
    ("chunks", "0"),
    ("windows", "-1"),
    ("window_blocks", "0, 1"),
    ("window_blocks", "1, -1"),
    ("chunk_iter", "-1"),
    ("window_iter", "0"),
  ] {
    for output in run(&format!(
      "use std::iter::{function}; fn main() {{ let xs: [i32] = []; xs.{function}({size}); }}"
    )) {
      assert!(!output.status.success());
    }
  }
}

#[test]
fn standard_library_documentation() {
  expect_guide(include_str!("../docs/standard_library.md"));
  expect_guide(
    include_str!("../docs/standard_library.md")
      .split_once("## Seeded sampling")
      .unwrap()
      .1,
  );
  expect_guide(
    include_str!("../docs/standard_library.md")
      .split_once("## JSON")
      .unwrap()
      .1,
  );
}

#[test]
fn shuffle_training_offsets_follow_the_generator_across_passes() {
  expect_guide(include_str!("../rfcs/0164-shuffled-training.md"));
}
