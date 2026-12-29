use super::*;
use Op::*;

fn int(n: i64) -> S {
  S::Int(n.into())
}
fn eval(a: S, op: Op, b: S) -> S {
  a.apply(op, Some(b)).unwrap()
}

#[test]
fn wasm_and_native_scalar_layouts_follow_their_memory_models() {
  for (value, payload) in [
    (int(-257), &[0xff, 0xfe][..]),
    (S::Str("茶".into()), "茶".as_bytes()),
    (S::Bytes(vec![0, 1, 2, 255]), &[0, 1, 2, 255]),
  ] {
    let len = payload.len() as u32;
    let wasm = [len.to_le_bytes().as_slice(), payload].concat();
    let native = [len.to_ne_bytes().as_slice(), payload].concat();
    assert_eq!(value.wasm_storage().unwrap(), wasm);
    assert_eq!(value.native_storage().unwrap(), native);
  }
  let (a, b) = (1.25_f64, -0.125_f64);
  let pair = S::Complex(a.to_bits(), b.to_bits());
  assert_eq!(S::float(a).wasm_storage().unwrap(), a.to_le_bytes());
  assert_eq!(S::float(a).native_storage().unwrap(), a.to_ne_bytes());
  assert_eq!(
    pair.wasm_storage().unwrap(),
    [a.to_le_bytes(), b.to_le_bytes()].concat()
  );
  assert_eq!(
    pair.native_storage().unwrap(),
    [a.to_ne_bytes(), b.to_ne_bytes()].concat()
  );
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

#[test]
fn expandtabs_resets_on_cr_and_lf_and_counts_scalars_or_bytes() {
  for unicode in [false, true] {
    let method = TextMethod::ExpandTabs;
    let op = Text::new(method, unicode);
    assert_eq!(Text::from_code(op.encode()), Some(op));
    assert_eq!(TextMethod::named(method.name()), Some(method));
  }
  let mut state = 73_u32;
  let mut next = || {
    state = state.wrapping_mul(1664525).wrapping_add(1013904223);
    (state >> 16) as u8
  };
  let alphabet = [
    '\t', '\n', '\r', '\x0b', ' ', '🌿', '文', 'é', '\u{301}', '\u{2028}',
  ];
  for _ in 0..256 {
    let data: Vec<_> = (0..next()).map(|_| next()).collect();
    let text: String = data
      .iter()
      .map(|&b| alphabet[b as usize % alphabet.len()])
      .collect();
    for n in [i32::MIN, -1, 0, 1, 2, 4, 7, 8, 15] {
      let expand = |s: &str| {
        let mut out = String::new();
        let mut column = 0;
        for ch in s.chars() {
          match ch {
            '\t' => {
              if n > 0 {
                let spaces = n - column % n;
                out.extend(std::iter::repeat_n(' ', spaces as usize));
                column += spaces;
              }
            }
            _ => {
              out.push(ch);
              column = if matches!(ch, '\r' | '\n') {
                0
              } else {
                column + 1
              };
            }
          }
        }
        out
      };
      assert_eq!(
        S::Str(text.clone()).expand_tabs(n),
        Ok(S::Str(expand(&text)))
      );
      let raw: String = data.iter().copied().map(char::from).collect();
      let expected = expand(&raw).chars().map(|c| c as u8).collect();
      assert_eq!(
        S::Bytes(data.clone()).expand_tabs(n),
        Ok(S::Bytes(expected))
      );
    }
  }
}

#[test]
fn expandtabs_limits_apply_to_the_exact_encoded_result() {
  let s = |v: &str| S::Str(v.to_owned());
  assert_eq!(s("🌿").expand_tabs(i32::MAX), Ok(s("🌿")));
  assert_eq!(s("\t").expand_tabs(i32::MAX), Err(TOO_LARGE));
  assert_eq!(s("🌿\t").expand_tabs(MAX_BYTES as i32 - 2), Err(TOO_LARGE));
  assert_eq!(
    S::Bytes(vec![b'\t'; MAX_BYTES + 2]).expand_tabs(0),
    Ok(S::Bytes(vec![]))
  );
  assert_eq!(
    S::Bytes(vec![42; MAX_BYTES + 1]).expand_tabs(-1),
    Err(TOO_LARGE)
  );
  assert!(int(0).expand_tabs(8).is_err());
  assert!(int(0).expand_tabs(-1).is_err());
}

#[test]
fn decimal_midpoints_select_the_even_multiple_for_both_signs() {
  for value in -5000i32..=5000 {
    for places in 1..=4 {
      let unit = 10i32.pow(places);
      let below = value.div_euclid(unit) * unit;
      let above = below + unit;
      let expected = match (value - below).cmp(&(above - value)) {
        Ordering::Less => below,
        Ordering::Equal if (below / unit) % 2 == 0 => below,
        _ => above,
      };
      let rounded = eval(S::I32(value), Round, S::I32(-(places as i32)));
      assert_eq!(rounded, int(expected.into()));
    }
  }
}

#[test]
fn decimal_rounding_uses_the_exact_stored_float_and_preserves_zero_sign() {
  for (x, p, y) in [
    (2.675, 2, 2.67),
    (1.125, 2, 1.12),
    (1.375, 2, 1.38),
    (-0.5, 0, -0.0),
    (f64::from_bits(1), 323, 0.0),
    (f64::from_bits(1), 324, f64::from_bits(1)),
    (-f64::MAX, -309, -0.0),
    (-1.0, i32::MIN, -0.0),
    (f64::MAX, i32::MAX, f64::MAX),
    (f64::INFINITY, -3, f64::INFINITY),
  ] {
    assert_eq!(eval(S::float(x), Round, S::I32(p)), S::float(y));
  }
  for x in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
    assert!(S::float(x).apply(Round, None).is_err());
    assert!(S::float(x).apply(Round, Some(S::None)).is_err());
  }
  assert!(S::float(f64::MAX).apply(Round, Some(int(-308))).is_err());
  let huge = S::Int(-(BigInt::from(1) << 100usize));
  assert_eq!(eval(int(10), Round, huge.clone()), int(0));
  assert_eq!(eval(S::float(-1.0), Round, huge), S::float(-0.0));
  assert_eq!(eval(S::I32(i32::MAX), Round, int(-1)), int(2147483650));
  assert_eq!(S::float(2.5).apply(Round, None), Ok(int(2)));
  assert_eq!(S::float(3.5).apply(Round, Some(S::None)), Ok(int(4)));
}

#[test]
fn ascii_escaping_only_changes_non_ascii_scalars() {
  let text = "A\\t\"\n\u{7f}\u{80}ÿĀ\u{ffff}\u{10000}\u{10ffff}";
  let expected = "A\\t\"\n\u{7f}\\x80\\xff\\u0100\\uffff\\U00010000\\U0010ffff";
  let output = S::Str(text.into()).apply(EscapeAscii, None).unwrap();
  assert_eq!(output, S::Str(expected.into()));
  assert_eq!(output.clone().apply(EscapeAscii, None).unwrap(), output);
  assert!(S::Bytes(vec![255]).apply(EscapeAscii, None).is_err());
  assert!(S::I32(1).apply(EscapeAscii, None).is_err());
}
