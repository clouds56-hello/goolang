use super::expect;

#[test]
fn complex_formats_guide() {
  super::expect_guide(include_str!("../../rfcs/0079_complex_formats.md"));
}

#[test]
fn compact_values_keep_the_original_sign_bit_for_layout() {
  expect(
    r#"
    fn row(x: complex) -> str {
      f"|{x:>10}| {x:z} {x:+z#} {x:.3} {x:.2g} {x: .1f}"
    }
    fn main() {
      for x in [complex(), 2j, -2j, complex(0.0, -0.0), complex(0.0, -2.0),
        complex(-0.0, -0.0), complex(100.0, -1.125), complex(-1.75, 0.125)] {
        println(row(x));
      }
      println(f"{abs(2j):.1%} {2j!s:0>6s} {2j!r:^8s}");
    }
    "#,
    concat!(
      "|        0j| 0j +0.j 0j 0+0j  0.0+0.0j\n",
      "|        2j| 2j +2.j 2j 0+2j  0.0+2.0j\n",
      "|   (-0-2j)| (0-2j) (+0.-2.j) (-0-2j) -0-2j -0.0-2.0j\n",
      "|       -0j| 0j +0.j -0j 0-0j  0.0-0.0j\n",
      "|       -2j| -2j -2.j -2j 0-2j  0.0-2.0j\n",
      "|   (-0-0j)| (0+0j) (+0.+0.j) (-0-0j) -0-0j -0.0-0.0j\n",
      "|(100-1.125j)| (100-1.125j) (+100.-1.125j) (100-1.12j) 1e+02-1.1j  100.0-1.1j\n",
      "|(-1.75+0.125j)| (-1.75+0.125j) (-1.75+0.125j) (-1.75+0.125j) -1.8+0.12j -1.8+0.1j\n",
      "200.0% 00002j    2j   \n",
    ),
  );
}

#[test]
fn width_and_precision_apply_at_different_scales() {
  expect(
    r#"
    fn main() {
      for z in [complex(0.00009999, -999.99), complex(100.0, 9.99),
        complex(5e-324, -1.875), complex(12345, 6789.125)] {
        println(f"{z:.3} {z:.3g} {z:+#.2E} {z:*>+14,.2f} {z:🌙^14_.1f}");
      }
      let z = complex(-0.0001, -0.001);
      println(f"{z:.2f} {z:+z.2f} {z:🔹<13.2f} {z:#.0f}");
    }
    "#,
    concat!(
      "(0.0001-1e+03j) 0.0001-1e+03j +1.00E-04-1.00E+03j *+0.00-999.99j 🌙0.0-1_000.0j🌙\n",
      "(100+9.99j) 100+9.99j +1.00E+02+9.99E+00j *+100.00+9.99j 🌙100.0+10.0j🌙🌙\n",
      "(4.94e-324-1.88j) 4.94e-324-1.88j +4.94E-324-1.88E+00j ***+0.00-1.88j 🌙🌙🌙0.0-1.9j🌙🌙🌙\n",
      "(1.23e+04+6.79e+03j) 1.23e+04+6.79e+03j +1.23E+04+6.79E+03j +12,345.00+6,789.12j 12_345.0+6_789.1j\n",
      "-0.00-0.00j +0.00+0.00j -0.00-0.00j🔹🔹 -0.-0.j\n",
    ),
  );
}

#[test]
fn constants_and_dynamic_components_have_the_same_spelling() {
  expect(
    r#"
    const DESCRIPTION: str = f"{ITEM!s:>12} {ITEM:+z#,.2f} {ITEM:.2g}";
    const ITEM: complex = complex(RE, IM);
    const RE: float = -1234.125;
    const IM: float = -0.0001;
    const EMPTY: str = f"{complex(-0.0, 3.0):z}";
    const COMPACT: str = f"{2j:.16777216g}";
    const SKIP: bool = false && f"{ITEM:.16777216f}" == "";
    fn main() {
      let value = ITEM;
      assert(!SKIP && DESCRIPTION == f"{value!s:>12} {value:+z#,.2f} {value:.2g}");
      println(DESCRIPTION, EMPTY, COMPACT);
    }
    "#,
    "(-1234.125-0.0001j) -1,234.12+0.00j -1.2e+03-0.0001j (0+3j) 0+2j\n",
  );
}

#[test]
fn nonfinite_components_use_no_fractional_padding() {
  expect(
    r#"
    fn main() {
      let nan = float("-nan");
      let inf = float("inf");
      for x in [complex(nan, -inf), complex(inf, nan), complex(-0.0, nan),
        complex(0.0, -inf), complex(1.25, nan), complex(nan, 9.99)] {
        println(f"{x:+z} {x:+z#12.2G} {x: .0f} {x:*>15,.1E}");
      }
      println(f"{complex(inf, -inf):#.16777216F}");
    }
    "#,
    concat!(
      "(+nan-infj)    +NAN-INFj  nan-infj *******NAN-INFj\n",
      "(+inf+nanj)    +INF+NANj  inf+nanj *******INF+NANj\n",
      "(+0+nanj)    +0.0+NANj -0+nanj **-0.0E+00+NANj\n",
      "-infj    +0.0-INFj  0-infj ***0.0E+00-INFj\n",
      "(+1.25+nanj)    +1.2+NANj  1+nanj ***1.2E+00+NANj\n",
      "(+nan+9.99j)    +NAN+10.j  nan+10j ***NAN+1.0E+01j\n",
      "INF-INFj\n",
    ),
  );
}

#[test]
fn formatting_respects_early_exits_and_capture_order() {
  expect(
    r#"
    fn mark(x: complex) -> complex { print(x); x }
    fn render(item: Option<complex>) -> Option<str> {
      Option::Some(f"{mark(1j):.0f} {item?:.2g} {mark(2j):.0e}")
    }
    fn main() {
      println(render(Option::None));
      println(render(Option::Some(3 + 4j)));
      let calls = [() => f"{z:.2f}" for z in [1j, 1 - 2j, complex(-3.5, -0.0)]];
      println([call() for call in calls]);
      let complex = (n: i32) => n * 2;
      let str = () => "ok";
      println(f"{complex(4) + 1j:#.2g} {1j!s:>4s} {str()}");
    }
    "#,
    concat!(
      "1jOption::None\n",
      "1j2jOption::Some(\"0+1j 3+4j 0e+00+2e+00j\")\n",
      "[\"0.00+1.00j\", \"1.00-2.00j\", \"-3.50-0.00j\"]\n",
      "8.0+1.0j   1j ok\n",
    ),
  );
}
