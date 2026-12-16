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
  // Exercise the operation table independently of the front end. Numeric
  // conversion of empty strings and bytes is intentionally fallible.
  let values = [
    S::I32(2),
    int(2),
    S::float(2.0),
    S::complex(2.0, 1.0),
    S::Bool(true),
    S::Str("2".into()),
    S::Bytes(b"2".to_vec()),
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
