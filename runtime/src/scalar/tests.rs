use super::*;
use Op::*;

fn int(n: i64) -> S {
  S::Int(n.into())
}
fn eval(a: S, op: Op, b: S) -> S {
  a.apply(op, Some(b)).unwrap()
}

#[test]
fn integer_operations_and_real_comparisons() {
  let big = eval(int(2), Pow, int(2000));
  assert_eq!(eval(big.clone(), Div, big), S::float(1.0));
  assert_eq!(eval(int(3), Div, int(-2)), S::float(-1.5));
  assert_eq!(eval(int(0), Div, int(-1)), S::float(-0.0));
  assert_eq!(eval(int(-7), FloorDiv, int(3)), int(-3));
  assert_eq!(eval(int(-7), Rem, int(3)), int(2));
  assert_eq!(eval(int(7), Rem, int(-3)), int(-2));
  assert_eq!(eval(S::float(1.0), FloorDiv, S::float(0.1)), S::float(9.0));
  assert_eq!(eval(S::float(7.5), Rem, S::float(-2.0)), S::float(-0.5));
  let x = int(9007199254740993);
  let rounded = S::float(9007199254740992.0);
  assert_eq!(eval(x.clone(), Gt, rounded.clone()), S::Bool(true));
  assert_eq!(eval(rounded, Eq, x), S::Bool(false));
  assert_eq!(eval(int(-2), Gt, S::float(-2.5)), S::Bool(true));
  assert_eq!(eval(S::float(-0.0), Eq, S::float(0.0)), S::Bool(true));
  assert_eq!(eval(S::float(f64::NAN), Ge, int(0)), S::Bool(false));
  assert_eq!(eval(S::complex(5.0, 0.0), Eq, int(5)), S::Bool(true));
  assert_eq!(eval(S::complex(5.0, 1.0), Ne, int(5)), S::Bool(true));
  assert_eq!(
    eval(S::complex(2.0, 4.0), Div, S::complex(1.0, -1.0)),
    S::complex(-1.0, 3.0)
  );
}

#[test]
fn display_matches_native_forms() {
  for (value, expected) in [
    (S::float(-0.0), "-0.0"),
    (S::float(f64::INFINITY), "inf"),
    (S::float(1e-5), "1e-05"),
    (S::float(-1.255e-6), "-1.255e-06"),
    (S::float(1e-4), "0.0001"),
    (S::float(1e16), "1e+16"),
    (S::float(1e15), "1000000000000000.0"),
    (S::complex(0.0, -1.0), "-1j"),
    (S::complex(-0.0, -0.0), "(-0-0j)"),
    (S::complex(1.5, 2.0), "(1.5+2j)"),
    (
      S::Bytes(vec![0, 39, 255, 10, 92]),
      "b\"\\x00'\\xff\\n\\\\\"",
    ),
    (S::None, "None"),
  ] {
    assert_eq!(value.display(), expected);
  }
}

#[test]
fn conversions_and_invalid_operations_are_checked() {
  let parse = |s: &str, op| S::Str(s.to_owned()).apply(op, None);
  assert_eq!(parse(" 1_234 ", ToInt), Ok(int(1234)));
  assert_eq!(parse("(1.5e-4-j)", ToComplex), Ok(S::complex(1.5e-4, -1.0)));
  assert_eq!(parse(" 2e+9 ", ToFloat), Ok(S::float(2e9)));
  assert_eq!(S::float(-1.99).apply(ToInt, None), Ok(int(-1)));
  assert!(parse("_3", ToInt).is_err());
  assert!(parse("1__3", ToFloat).is_err());
  assert!(int(2147483648).apply(ToI32, None).is_err());
  assert!(int(1).apply(Div, Some(int(0))).is_err());
  assert!(int(2).apply(Pow, Some(int(-1))).is_err());
  assert!(int(2).apply(Shl, Some(int(1 << 50))).is_err());
  assert!(S::complex(1.0, 1.0).apply(Lt, Some(int(2))).is_err());
  assert!(S::Bytes(vec![255]).apply(Decode, None).is_err());
}

#[test]
fn every_declared_signature_round_trips_and_evaluates() {
  // Use one digit that is valid in base two so every declared signature
  // succeeds on this representative pair of operands.
  let values = [
    S::I32(2),
    int(2),
    S::float(2.0),
    S::complex(2.0, 1.0),
    S::Bool(true),
    S::Str("1".into()),
    S::Bytes(b"1".to_vec()),
    S::None,
  ];
  for op in (0..=u8::MAX).filter_map(Op::decode) {
    for a in &values {
      for b in std::iter::once(None).chain(values.iter().map(Some)) {
        let p = Primitive::new(op, a.kind(), b.map(S::kind));
        assert_eq!(Primitive::decode(p.encode()), Some(p));
        let result = a.clone().apply(op, b.cloned());
        assert_eq!(
          p.result(),
          result.as_ref().ok().map(S::kind),
          "{p:?}: {result:?}"
        );
      }
    }
  }
}

#[test]
fn search_codes_keep_the_method_representation_and_tuple_width() {
  use TextMethod::*;
  use TextPattern as P;
  for unicode in [false, true] {
    for method in [
      Find, RFind, Count, Index, RIndex, StartsWith, EndsWith, Split, Join,
    ] {
      let default = Text::new(method, unicode);
      assert_eq!(
        default.encode().to_le_bytes(),
        [method as u8, unicode as u8, 0, 3]
      );
      for pattern in [
        P::Sequence,
        P::I32,
        P::Int,
        P::View,
        P::Mixed,
        P::Tuple(0),
        P::Tuple(1),
        P::Tuple(256),
        P::Tuple(16384),
      ] {
        let op = Text { pattern, ..default };
        let valid = match pattern {
          P::Sequence => true,
          P::I32 | P::Int => !unicode && matches!(method, Find | RFind | Count | Index | RIndex),
          P::View => !unicode && method.search(),
          P::Mixed => !unicode && method.affix(),
          P::Tuple(_) => matches!(method, StartsWith | EndsWith),
        };
        assert_eq!(Text::from_code(op.encode()), valid.then_some(op));
        if !unicode {
          let view = Text {
            source: TextSource::View,
            ..op
          };
          assert_eq!(
            Text::from_code(view.encode()),
            (valid && method.search()).then_some(view)
          );
        }
      }
    }
  }
}

const KINDS: [Kind; 8] = [
  Kind::I32,
  Kind::Int,
  Kind::Float,
  Kind::Complex,
  Kind::Bool,
  Kind::Str,
  Kind::Bytes,
  Kind::NoneType,
];

#[test]
fn divmod_accepts_only_real_operands_and_round_trips_the_signature() {
  for lhs in KINDS {
    for rhs in KINDS {
      let op = Divmod::new(lhs, rhs);
      let a = lhs.default_value();
      let b = match rhs {
        Kind::I32 => S::I32(1),
        Kind::Int => int(1),
        Kind::Float => S::float(1.0),
        _ => rhs.default_value(),
      };
      let code = u32::from_le_bytes([lhs as u8, rhs as u8, 0, 8]);
      assert_eq!(Divmod::from_code(code), op);
      assert_eq!(Primitive::decode(code), None);
      if let Some(signature) = op {
        assert_eq!(signature.encode(), code);
        let part = if [lhs, rhs].contains(&Kind::Float) {
          S::float(0.0)
        } else {
          int(0)
        };
        assert_eq!(signature.component(), part.kind());
        assert_eq!(a.divmod(b), Ok((part.clone(), part)));
      } else {
        assert!(!lhs.real() || !rhs.real());
        assert!(a.divmod(b).is_err());
      }
    }
  }
  for bytes in [[255, 0, 0, 8], [0, 255, 0, 8], [0, 0, 1, 8], [0, 0, 0, 0]] {
    assert_eq!(Divmod::from_code(u32::from_le_bytes(bytes)), None);
  }
}

#[test]
fn divmod_widens_before_dividing_and_preserves_zero_signs() {
  let cases = (i32::MIN..=i32::MIN + 1)
    .chain(-32..=32)
    .chain(i32::MAX - 1..=i32::MAX);
  for x in cases.clone() {
    for y in cases.clone() {
      let pair = S::I32(x).divmod(S::I32(y));
      if y == 0 {
        assert_eq!(pair, Err(ZERO));
        continue;
      }
      let (a, b) = (i64::from(x), i64::from(y));
      let q = a / b - i64::from(a % b != 0 && (a < 0) != (b < 0));
      assert_eq!(pair, Ok((int(q), int(a - q * b))));
    }
  }
  for (a, b, q, r) in [
    (0.0, -1.0, -0.0, -0.0),
    (-0.0, 1.0, -0.0, 0.0),
    (-0.0, -1.0, 0.0, -0.0),
    (6.0, -3.0, -2.0, -0.0),
    (1.0, 0.1, 9.0, 0.09999999999999995),
    (-5e-324, 1.0, -1.0, 1.0),
  ] {
    let pair = S::float(a).divmod(S::float(b));
    assert_eq!(pair, Ok((S::float(q), S::float(r))));
  }
  for zero in [S::I32(0), int(0), S::float(0.0), S::float(-0.0)] {
    assert_eq!(S::float(1.0).divmod(zero), Err(ZERO));
  }
}

#[test]
fn modular_power_checks_all_three_operand_kinds_before_conversion() {
  for a in KINDS {
    for b in KINDS {
      for c in KINDS {
        let valid = a.integer() && b.integer() && c.integer();
        let op = ModularPower::new(a, b, c);
        assert_eq!(op.is_some(), valid);
        let code = u32::from_le_bytes([a as u8, b as u8, c as u8, 9]);
        assert_eq!(ModularPower::from_code(code), op);
        assert!(Divmod::from_code(code).is_none());
        assert!(Primitive::decode(code).is_none());
        let modulus = match c {
          Kind::I32 => S::I32(-7),
          Kind::Int => int(-7),
          _ => c.default_value(),
        };
        let result = a.default_value().modular_power(b.default_value(), modulus);
        if let Some(sig) = op {
          assert_eq!(sig.encode(), code);
          assert_eq!(result, Ok(int(-6)));
        } else {
          assert!(result.is_err());
        }
      }
    }
  }
  for fields in [[0, 0, 0, 8], [0, 0, 255, 9], [0, 255, 0, 9], [255, 0, 0, 9]] {
    assert!(ModularPower::from_code(u32::from_le_bytes(fields)).is_none());
  }
}

#[test]
fn modular_power_agrees_with_small_signed_residue_classes() {
  use num_integer::Integer;
  for base in -10_i64..=10 {
    for m in -12_i64..=12 {
      if m == 0 {
        assert!(int(base).modular_power(int(0), int(m)).is_err());
        continue;
      }
      let inverse = (0..m.abs()).find(|v| (base * v - 1) % m == 0);
      for e in -8_i64..=9 {
        let result = int(base).modular_power(int(e), int(m));
        let factor = if e < 0 { inverse } else { Some(base) };
        let Some(factor) = factor else {
          assert!(result.is_err());
          continue;
        };
        let power = factor.pow(e.unsigned_abs() as u32);
        assert_eq!(result, Ok(int(power.mod_floor(&m))), "{base}, {e}, {m}");
      }
    }
  }
}

#[test]
fn modular_power_handles_signed_widths_and_large_magnitudes() {
  let large = BigInt::from(1) << 32768_usize;
  let huge = S::Int(&large + 1);
  assert_eq!(int(7).modular_power(int(3), huge.clone()), Ok(int(343)));
  assert_eq!(S::Int(large).modular_power(int(2), huge), Ok(int(1)));
  assert_eq!(
    S::I32(i32::MIN).modular_power(S::I32(i32::MIN), S::I32(-i32::MAX)),
    Ok(int(-2147483646))
  );
  for sign in [-1, 1] {
    let exponent = S::Int(BigInt::from(sign) << 4096_usize);
    assert_eq!(int(0).modular_power(exponent.clone(), int(-1)), Ok(int(0)));
    assert_eq!(
      int(2).modular_power(exponent, int(97)),
      Ok(int(if sign == 1 { 61 } else { 35 }))
    );
  }
}

#[test]
fn padding_keeps_exact_code_points_and_preserves_the_fill_unit() {
  use TextMethod::*;
  let s = |v: &str| S::Str(v.to_owned());
  let b = |raw: &[u8]| S::Bytes(raw.to_vec());
  for (method, input, width, fill, expected) in [
    (LJust, s("é"), 3, None, s("é  ")),
    (RJust, s("é"), 3, Some(s("🌿")), s("🌿é")),
    (Center, s("ab"), 5, Some(s("🐍")), s("🐍🐍ab🐍")),
    (Center, s("a"), 4, Some(s("点")), s("点a点点")),
    (ZFill, s("-1"), 4, None, s("-001")),
    (ZFill, s("+"), 3, None, s("+00")),
    (ZFill, s("−1"), 4, None, s("00−1")),
    (Center, b(b"a"), 4, Some(b(&[255])), b(&[255, 97, 255, 255])),
    (ZFill, b(b"-\0"), 5, None, b(b"-000\0")),
    (RJust, b(b"+1"), 3, Some(b(b"0")), b(b"0+1")),
  ] {
    let op = Text::new(method, input.kind() == Kind::Str);
    assert_eq!(Text::from_code(op.encode()), Some(op));
    assert_eq!(TextMethod::named(method.name()), Some(method));
    assert_eq!(
      input.clone().padded(method, width, fill.clone()),
      Ok(expected)
    );
    assert_eq!(
      input.clone().padded(method, i32::MIN, fill.clone()),
      Ok(input.clone())
    );
    assert_eq!(input.padded(method, i32::MAX, fill), Err(TOO_LARGE));
  }
  for fill in [s(""), s("ab"), s("é"), b(b" ")] {
    assert!(s("x").padded(Center, 0, Some(fill)).is_err());
  }
  for fill in [b(b""), b(b"ab"), s(" ")] {
    assert!(b(b"xy").padded(LJust, -1, Some(fill)).is_err());
  }
  assert!(s("x").padded(ZFill, 3, Some(s("0"))).is_err());
  assert!(s("x").padded(Strip, 2, None).is_err());
  assert!(int(1).padded(RJust, 4, None).is_err());
}
