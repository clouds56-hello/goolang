use super::{expect, run};

#[test]
fn none_and_empty_parentheses_are_one_singleton() {
  expect(
    r#"
    const EMPTY: NoneType = ();
    fn done(x: None) -> () { x }
    fn main() {
      let keys: dict<(), str> = {None: "same"};
      println(() == None, done(EMPTY), keys[()]);
      println(bool(()), any([()]), zip().any(), zip().map(bool));
      println(round(1, ()), match EMPTY { () => "empty" });
    }
    "#,
    "true None same\nfalse false false []\n1 empty\n",
  );
}

#[test]
fn rfc_0009() {
  super::expect_guide(include_str!("../../rfcs/0009-python-primitives.md"));
}

#[test]
fn integer_widths_lanes_and_mixed_operations() {
  expect(
    r#"
    multi fn kind(x: i32) -> str { "i32" }
    multi fn kind(x: int) -> str { "int" }
    multi fn kind(x: float) -> str { "float" }
    multi fn kind(x: complex) -> str { "complex" }
    fn main() {
      println(kind(-2147483648), kind(2147483648), kind(2n), kind(2.0), kind(2J));
      let power: int = 1 << 96;
      let small: int = 2147483647 + 1;
      println(power, small, 2147483647 + 1);
      println(0xFFn, 0b10n, 0o10n, 18446744073709551617, 0xff_ff_ff_ff);
      println(2 ** 3 ** 2, -2 ** 2, (-2) ** 2, 0n ** 0);
      println((1n << 100) >> 98, ~1n, 2n | 5, -2n & 12, 123n ^ 42);
      println(-3n >> 10000000000000000n, -7n / 2, floor_div(7, -3n), 7n % -3);
      let x = 2n ** 2000;
      println(x / x, -x / x, 0n / -x, x == x + 1);
      println(9007199254740993n > 9007199254740992.0, 2n == 2.0, 3n != 3j);
      let mut counter: int = 0;
      for i in 0..5 { counter += i; }
      println(counter, abs(-2147483648), i32(-2147483648n));
    }
    "#,
    concat!(
      "i32 int int float complex\n",
      "79228162514264337593543950336 2147483648 -2147483648\n",
      "255 2 8 18446744073709551617 4294967295\n",
      "512 -4 4 1\n4 -2 7 12 81\n-1 -3.5 -3 -2\n",
      "1.0 -1.0 -0.0 false\ntrue true true\n10 2147483648 -2147483648\n",
    ),
  );
}

#[test]
fn decimal_syntax_complex_arithmetic_and_signed_zero() {
  expect(
    r#"
    fn j(x: i32) -> i32 { x + 1 }
    fn e2(x: i32) -> i32 { x * 2 }
    fn main() {
      let pair = ((2, 3), (4.5, .75));
      println(1.e2, 5.E-1, 3.j, 1.e+2J, 1.j(), 3.e2());
      println(pair.0.1, pair.1.0, 0.125 + .875, 1_2.3_4e+1, 3E-2);
      println(-0.0, -0.0 == 0.0, 1e-5, 1e-4, 1e16, 1.23e100);
      let z = complex(3, 4);
      println(z, z.real, z.imag, z.conjugate(), abs(z));
      println(1 + 0.5j, z + 2n, z * 2, z / 2, z * z.conjugate());
      println(complex("(1.25e-1-2j)"), complex("j"), complex(2n), complex());
      println(1.0 % 0.1, floor_div(1.0, 0.1), -7.5 % 2.0, 4.0 % -2.0);
      let nan = float("NaN");
      println(nan, nan == nan, nan != nan, nan > 0, float("inf"), float("-infinity"));
      println([0.5, 1.25, -0.25].sum(), [2j, 3j].sum(), [1n, 2, 3].sum());
    }
    "#,
    concat!(
      "100.0 0.5 3j 100j 2 6\n",
      "3 4.5 1.0 123.4 0.03\n-0.0 true 1e-05 0.0001 1e+16 1.23e+100\n",
      "(3+4j) 3.0 4.0 (3-4j) 5.0\n(1+0.5j) (5+4j) (6+8j) (1.5+2j) (25+0j)\n",
      "(0.125-2j) 1j (2+0j) 0j\n0.09999999999999995 9.0 0.5 -0.0\n",
      "nan false true false inf -inf\n1.5 5j 6\n",
    ),
  );
}

#[test]
fn byte_sequences_are_distinct_from_unicode_strings() {
  expect(
    r#"
    fn main() {
      let raw = b"\x00\xffA\n\t\"";
      println(raw, raw.len(), raw[1], raw.hex());
      let mut total = 0;
      for byte in raw { total += byte; }
      println(total, raw.map(b => b + 1).sum(), raw == b"\0\xFFA\n\t\"", raw > b"");
      assert(bytes([0, 255, 65, 10, 9, 34]) == raw);
      assert(bytes([1n, 2n, 255n]) == b"\x01\x02\xff");
      assert(bytes([]) == b"");
      let text = "海🦀\x00";
      println(text.len(), text.encode().len(), text.encode().decode() == text);
      println(b"ab" * 2 + 2n * b"!", bytes(2), bytes(), bytes(raw) == raw);
      println(raw.get(-1).show(), raw.get(2).show(), raw.get(6).show());
      println("a" * 3, 2 * "π", "foo" < "goo", b"'" , b"\\");
    }
    fn show(value: Option<i32>) -> i32 {
      match value { Option::Some(n) => n, Option::None => -1 }
    }
    "#,
    concat!(
      "b'\\x00\\xffA\\n\\t\"' 6 255 00ff410a0922\n373 379 true true\n3 8 true\n",
      "b'abab!!' b'\\x00\\x00' b'' true\n-1 65 -1\naaa ππ true b\"'\" b'\\\\'\n",
    ),
  );
}

#[test]
fn singleton_narrowing_patterns_and_generic_captures() {
  expect(
    r#"
    struct Hold<T> { value: T }
    fn value<T>(x: Hold<T>) -> T { x.value }
    fn keep<T>(x: T) -> () => T { () => x }
    fn lookup(v: int | None) -> int {
      match v { None => 0, x: int => x }
    }
    fn choose(v: int | str | None) -> str {
      if v is None { return "empty"; }
      if v is str { v } else { str(v + 1) }
    }
    fn nothing() -> NoneType { None }
    fn main() {
      let both: [int | None] = [None, 4, nothing(), 8n];
      println(both.map(lookup).sum(), choose(41), choose(None), choose("ok"));
      let singleton = value(Hold { value: nothing() });
      println(singleton, singleton == None, bool(None), match singleton { None => true });
      println(match -42n { -42 => 1, _ => 0 }, match 1.5 { 1.5 => 2, _ => 0 });
      println(match b"hey" { b"hey" => 3, _ => 0 }, match 1j { 1j => 4, _ => 0 });
      let captured = keep(1n << 256);
      let mut n: int = 0;
      for i in 0..20000 { n += i; }
      println(captured() >> 256, n, True, False);
    }
  "#,
    "12 42 empty ok\nNone true false true\n1 2\n3 4\n1 199990000 true false\n",
  );
}

#[test]
fn conversions_and_constant_folding_match_runtime_values() {
  expect(
    r#"
    fn main() {
      println(int(), float(), complex(), bool(), bytes(), str().len());
      println(int(" -4_200 "), int(-3.7), int(b"+42"), i32("17"), float(b"2.5"));
      println(bool(0n), bool(-0.0), bool(1j), bool(b""), bool("0"), bool([1]));
      println(int(true), float(False), complex(True), str(true), bool(500000000000n));
      let n = 1n << 130;
      assert(LARGE == n + 23);
      assert(RATIO == float(n) / 2);
      assert(Z == complex(2, -1).conjugate());
      assert(ENCODED == "🙂".encode() + b"\xff");
      println(Z, ZERO, READY, LABEL, ENCODED.hex(), VALUE, MASK, NO_VALUE);
    }
    pub const READY: bool = 1.0 == 1n && -0.0 == 0.0;
    pub const LARGE: int = (1 << SHIFT) + 23;
    pub const RATIO: float = float(LARGE - 23) / 2;
    pub const ZERO: float = -0.0;
    pub const MASK: int = ~0n & 0xFF;
    pub const Z: complex = complex(2, -1).conjugate();
    pub const VALUE: float = Z.imag;
    pub const ENCODED: bytes = LABEL.encode() + b"\xff";
    pub const LABEL: str = "🙂";
    pub const NO_VALUE: None = None;
    const SHIFT: i32 = 130;
    const UNUSED: bool = false && 10n / 0 == 1.0;
  "#,
    concat!(
      "0 0.0 0j false b'' 0\n-4200 -3 42 17 2.5\n",
      "false false true false true true\n1 0.0 (1+0j) true true\n",
      "(2+1j) -0.0 true 🙂 f09f9982ff 1.0 255 None\n"
    ),
  );
}

#[test]
fn invalid_operations_trap_on_each_target() {
  for source in [
    "1n / 0",
    "1.0 / -0.0",
    "3j / 0j",
    "abs(complex(1.7e308, 1.7e308))",
    "1n % 0",
    "floor_div(1, 0n)",
    "2n ** -1",
    "2n << -1",
    "i32(2147483648n)",
    "i32(-2147483649n)",
    r#"int("1_")"#,
    r#"int("²")"#,
    r#"float("①")"#,
    r#"int(b"\xef\xbc\x91")"#,
    r#"float("a")"#,
    r#"complex("1 + 2j")"#,
    r#"b"\xff".decode()"#,
    r#"b"x"[-1]"#,
    r#"b"x"[1]"#,
    "bytes(-1)",
    "bytes([0, 256])",
    "bytes([-1n])",
  ] {
    for (name, result) in ["CPython", "Wasm"]
      .into_iter()
      .zip(run(&format!("fn main() {{ println({source}); }}")))
    {
      assert!(!result.status.success(), "{name} accepted {source}");
      assert!(
        result.stdout.is_empty(),
        "{name} printed a result for {source}"
      );
    }
  }
}

#[test]
fn surviving_guard_projections_use_the_original_binding() {
  expect(
    r#"
    fn clean(v: int | None) -> int {
      if v is int { let v = 0n; assert(v == 0); } else { return 0; }
      let read: () => int = () => v;
      read()
    }
    fn text(x: int | str) -> str {
      if x is int { return "n" + str(x); }
      x
    }
    fn main() {
      println(clean(5), clean(None), text(("a" + "b") + "c"));
      let xs: [int | None] = [None, 2, 3, None];
      let mut count: int = 0;
      for x in xs {
        if x is None { continue; }
        count += x;
      }
      println(count);
    }
  "#,
    "5 0 abc\n5\n",
  );
}

#[test]
fn signed_zero_promotion_exact_equality_and_float_boundaries() {
  expect(
    r#"
    const DIFFERENCE: complex = 1.0 - 0j;
    const MIXED: complex = -1 * 0j;
    const LIMIT: float = 1e400;
    fn main() {
      println(DIFFERENCE, 1.0 - 0j, 1 - 0j, MIXED, -1 * 0j, 1n + -0j, -0j - 1n);
      println(0n / -7n, 7n / -(10 ** 400), 0.000001, 1e-308, 4.9406564584124654e-324, LIMIT);
      println(9007199254740993n == complex(9007199254740992.0, 0), -0.0 == 0.0, 0j == -0j);
      println(match -0.0 { 0.0 => "zero", _ => "other" }, match -0j { 0j => "zero", _ => "other" });
      println(1j / complex(LIMIT, LIMIT), complex(1, LIMIT) * 0j, 1j / float("nan"));
    }
    "#,
    concat!(
      "(1+0j) (1+0j) (1+0j) (-0+0j) (-0+0j) (1+0j) (-1-0j)\n",
      "-0.0 -0.0 1e-06 1e-308 5e-324 inf\nfalse true true\nzero zero\n",
      "(nan+nanj) (nan+nanj) (nan+nanj)\n"
    ),
  );
}

#[test]
fn complex_operations_agree_for_finite_and_nonfinite_components() {
  let [python, wasm] = run(
    r#"
    fn main() {
      let xs = [0.0, -0.0, 1.0, -1.0, 1.5e308, 5e-324, 1e999, -1e999, float("nan")];
      for a in xs {
        for b in xs {
          let z = complex(a,b);
          for c in xs {
            for d in xs {
              let w = complex(c,d);
              println("mul", z, w, z * w);
              if w != 0j { println("div", z, w, z / w); }
            }
          }
        }
      }
    }
    "#,
  );
  for output in [&python, &wasm] {
    assert!(
      output.status.success(),
      "{}",
      String::from_utf8_lossy(&output.stderr)
    );
  }
  let actual = String::from_utf8(python.stdout).unwrap();
  let expected = String::from_utf8(wasm.stdout).unwrap();
  assert_eq!(expected.lines().count(), 12798);
  assert_eq!(actual.lines().count(), expected.lines().count());
  for (n, (a, b)) in actual.lines().zip(expected.lines()).enumerate() {
    assert_eq!(a, b, "result {n}");
  }
}

#[test]
fn unicode_numeric_text_uses_the_same_decimal_groups_everywhere() {
  let groups = goo_runtime::DECIMAL_ZEROES;
  assert_eq!(groups.len(), 76);
  let digits: String = groups
    .iter()
    .flat_map(|&zero| (zero..zero + 10).map(|n| char::from_u32(n).unwrap()))
    .collect();
  let source = format!(
    r#"
    const COUNT: int = int("４_२");
    const RATE: float = float("٠.٠١");
    const VECTOR: complex = complex("٢-٣j");
    fn main() {{
      println(int("1{digits}"));
      println(COUNT, RATE, VECTOR, i32("𝟜𝟚"));
      println(int("４_२"), float("٠.٠١"), complex("٢-٣j"), int("\u{{10d41}}\u{{10d42}}"));
    }}
    "#
  );
  let pattern = "0123456789".repeat(groups.len());
  expect(
    &source,
    &format!("1{pattern}\n42 0.01 (2-3j) 42\n42 0.01 (2-3j) 12\n"),
  );
}

#[test]
fn scalar_expansion_guide_and_exact_limit() {
  super::expect_guide(include_str!("../../rfcs/0012-scalar-expansion.md"));
  expect(
    r#"
    fn main() {
      let huge = 1n << 100;
      println((huge * b"").len(), (b"abc" * -huge).len(), (3n * "海").len());
      println(bytes(16777216).len());
    }
    "#,
    "0 0 3\n16777216\n",
  );
}

#[test]
fn oversized_expansions_fail_before_producing_a_value() {
  for expr in [
    "1n << 134217728",
    "0n << -1",
    "2 ** 134217728",
    "bytes(16777217)",
    "bytearray(16777217n)",
    r#""🌙" * 4194305"#,
    r#"8388609n * b"ab""#,
  ] {
    let src = format!("fn main() {{ let value = {expr}; println(1); }}");
    for (name, result) in ["CPython", "Wasm"].into_iter().zip(run(&src)) {
      assert!(!result.status.success(), "{name} accepted {expr}");
      assert!(
        result.stdout.is_empty(),
        "{name} produced output for {expr}"
      );
      if name == "CPython" {
        let message = String::from_utf8_lossy(&result.stderr);
        let reason = if expr == "0n << -1" {
          "negative shift count"
        } else {
          "resource limit"
        };
        assert!(message.contains(reason), "{expr}: {message}");
      }
    }
  }
}
