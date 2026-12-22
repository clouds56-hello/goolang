use super::expect;

#[test]
fn field_formats_guide() {
  super::expect_guide(include_str!("../../rfcs/0077-field-formats.md"));
}

#[test]
fn text_width_precision_and_fill_count_scalars() {
  expect(
    r#"
    fn main() {
      let name = "A海🌙e\u{301}";
      println(f"|{name:8}|{name:>8.3}|{name:☕^8.2s}|{name:>2s}|");
      println(f"|{"Z":^6}|{"Z":06s}|{"abc":.0s}|{"hi":🦀<4}|");
      println(f"|{"x":\x7b<4}|{"y":\u{7d}>4}|{"z":\x3a^5s}|");
      println(f"|{"a\n":>5}|{"a\n"!r:^9s}|{"海"!s:🌙^4s}|");
      println(f"|{[1, 2]!s:>9}|{true!s:^8}|{None!r:.2}|{42!s:.1s}|");
      println(f"{1:}:{12!s}:{15!r:}:{b"\xff"!s:>10}");
      println(f"{"猫":\0^3}".encode().hex());
    }
    "#,
    concat!(
      "|A海🌙é   |     A海🌙|☕☕☕A海☕☕☕|A海🌙é|\n",
      "|  Z   |Z00000||hi🦀🦀|\n",
      "|x{{{|}}}y|::z::|\n",
      "|   a\n",
      "|  \"a\\n\"  |🌙海🌙🌙|\n",
      "|   [1, 2]|  true  |No|4|\n",
      "1:12:15:   b'\\xff'\n",
      "00e78cab00\n",
    ),
  );
}

#[test]
fn integer_presentations_apply_prefixes_grouping_and_signs() {
  expect(
    r#"
    fn main() {
      let n = -42;
      println(f"{n:06} {n:+08d} {n:0>6d} {n:=+6d} {n:*>7d}");
      println(f"|{0:+d}|{0: d}|{1:-d}|{255:#06X}|{42:#o}|{12:#b}|");
      println(f"{-2147483648:#x} {-2147483648:,} {2147483647:_}");
      println(f"{-255:#010x} {-255:#010_X} {123456789:012,d}");
      println(f"{1:04,d} {1:08_d} {1:010_x} {1:#012_b}");
      println(f"{(1n << 130) + 42:#_X}");
      println(f"{(1n << 100) + 42:,d}");
      println(f"|{0x8336:·^4c}|{127769n:04c}|");
    }
    "#,
    concat!(
      "-00042 -0000042 000-42 -   42 ****-42\n",
      "|+0| 0|1|0X00FF|0o52|0b1100|\n",
      "-0x80000000 -2,147,483,648 2_147_483_647\n",
      "-0x00000ff -0X00_00FF 0,123,456,789\n",
      "0,001 0_000_001 0_0000_0001 0b0_0000_0001\n",
      "0X4_0000_0000_0000_0000_0000_0000_0000_002A\n",
      "1,267,650,600,228,229,401,496,703,205,418\n",
      "|·茶··|000🌙|\n",
    ),
  );
}

#[test]
fn field_delimiters_preserve_expression_syntax() {
  expect(
    r#"
    fn add(x: i32, y: i32 = 2) -> i32 { x + y }
    fn main() {
      let u: i32 | str = 12;
      println(f"{add(y: 1, x: 4):03d} {int::from_bytes(b"\x01\xab"):#06x}");
      println(f"{if let n: i32 = u { n } else { 0 }:04d}");
      println(f"{'outer: loop { break 'outer 42; }:X}");
      println(f"{ { "foo": 4 }["foo"]:+03d} { { let x: i32 = 0; x }:04b}");
      println(f"{(1, 2).1 // format the second item
        :+03d}");
      println(f"{{{f"{2:04d}":.>7}}} {match u { x: i32 => x, _: str => -1 }:d}");
      println(f"{[1, 2].map((x: i32) => f"{x:02}")[1]:>4}");
    }
    "#,
    "005 0x01ab\n0012\n2A\n+04 0000\n+02\n{...0002} 12\n  02\n",
  );
}

#[test]
fn constant_formats_resolve_in_package_order_and_skip_dead_operations() {
  expect(
    r#"
    const KEY: str = f"{VALUE:#06x}:{TITLE:*<5.3s}:{STAR:c}";
    const TITLE: str = "Goolang";
    const STAR: int = 127769n;
    const VALUE: int = 42n;
    const QUOTED: str = f"{TITLE!r:>10}|{true!s:<7}";
    const SKIP: bool = true || f"{-1:c}" == "";
    fn main() {
      assert(SKIP);
      let value = VALUE;
      assert(f"{value:#06x}:{TITLE:*<5.3s}:{STAR:c}" == KEY);
      assert(f"{TITLE!r:>10}|{true!s:<7}" == QUOTED);
      println(KEY, QUOTED);
    }
    "#,
    "0x002a:Goo**:🌙  \"Goolang\"|true   \n",
  );
}

#[test]
fn fields_observe_effect_order_and_intrinsic_conversions() {
  expect(
    r#"
    fn mark(n: i32) -> i32 { print(n); n }
    fn render(x: Option<i32>) -> Option<str> {
      Option::Some(f"{mark(1):02}:{x!:#x}:{mark(2):03}")
    }
    fn stop() -> i32 {
      f"{mark(3):d}:{ { return 4; }:04d}:{mark(5):d}"
    }
    fn main() {
      let str = (x: i32) => x + 99;
      let repr = (x: i32) => x - 1;
      println(f"{8!s:>4} {8!r:<2} {8:d}", str(1), repr(1));
      println(render(Option::Some(7)), render(Option::None), stop());
      let funcs = [() => f"{i:03} {name:.<5}" for (i, name) in ["a", "海", "cat"].enumerate(1)];
      println([f() for f in funcs]);
      println(f"{2:#04x}");
    }
    fn format(x: i32) -> i32 { x }
    "#,
    concat!(
      "   8 8  8 100 0\n",
      "1213Option::Some(\"01:0x7:002\") Option::None 4\n",
      "[\"001 a....\", \"002 海....\", \"003 cat..\"]\n",
      "0x02\n",
    ),
  );
}
