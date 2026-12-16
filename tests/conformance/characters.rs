use super::{expect, run};

#[test]
fn character_code_guide() {
  super::expect_guide(include_str!("../../rfcs/0031-scalar-conversion.md"));
}

#[test]
fn ord_and_chr_round_trip_code_points_and_octets() {
  expect(
    r#"
    const LAST: str = chr(0x10ffffn);
    const CODE: i32 = LAST.ord();
    const RAW: i32 = b"\xff".ord();
    const SAFE: bool = true || chr(-1) == "";
    fn main() {
      let boundaries = [
        0, 1, 127, 128, 255, 0x300, 0x7ff, 0x800, 0xd7ff, 0xe000,
        0xfeff, 0xffff, 0x10000, 0x1f319, 0x10fffe, CODE,
      ];
      for value in boundaries {
        let c = chr(value);
        assert(c.len() == 1 && ord(c) == value);
        assert(int(value).chr() == c && c.encode().decode() == c);
      }
      for n in 0..256 {
        let raw = bytes([n]);
        let data: bytearray = bytearray(raw);
        assert(raw.ord() == n && ord(data) == n);
        assert(memoryview(data).ord() == n);
      }
      println(SAFE, RAW, CODE, LAST.encode().hex(), chr(0).encode().hex());
      println([ord(c) for c in "é"], [n for n in "é".encode()]);
      println([ord(c) for c in "é"]);
    }
    "#,
    "true 255 1114111 f48fbfbf 00\n[233] [195, 169]\n[101, 769]\n",
  );
}

#[test]
fn conversion_calls_use_normal_resolution_and_evaluate_once() {
  expect(
    r#"
    struct Functions { ord: (str) => str, chr: () => i32 }
    fn fns() -> Functions {
      print("f");
      Functions { ord: s => s + "!", chr: () => 9 }
    }
    fn read() -> str { print("r"); "海" }
    fn main() {
      let a = [Option::None, Option::Some(read().ord())];
      let b = [Option::None, Option::Some(chr(65))];
      let c = [Option::None, Option::Some(read() |> ord |> chr)];
      println(a, b, c);
      println(fns().ord("ok"), fns().chr());
      let ord = (s: str) => s + "!";
      let chr = (n: i32) => n * n;
      println(ord("ok"), chr(3));
    }
    "#,
    "rr[Option::None, Option::Some(28023)] [Option::None, Option::Some(\"A\")] [Option::None, Option::Some(\"海\")]\nffok! 9\nok! 9\n",
  );
  expect(
    r#"
    fn main() { println(ord("abc"), "abc".ord(), 3 |> chr); }
    pub fn ord(s: str) -> str { s + "?" }
    pub fn chr(n: i32) -> i32 { 2 * n }
    "#,
    "abc? abc? 6\n",
  );
}

#[test]
fn invalid_character_codes_and_lengths_fail_at_runtime() {
  for expression in [
    "chr(-1)",
    "chr(0xd800)",
    "chr(0xdfffn)",
    "chr(0x110000)",
    "chr((1n << 128) + 65)",
    r#"ord("")"#,
    r#"ord("é")"#,
    r#"ord(b"\xc3\xa9")"#,
    "ord(bytearray())",
    r#"memoryview(b"zz").ord()"#,
  ] {
    for output in run(&format!("fn main() {{ println({expression}); }}")) {
      assert!(!output.status.success(), "{expression} should fail");
      assert!(output.stdout.is_empty(), "{expression} printed output");
    }
  }
}
