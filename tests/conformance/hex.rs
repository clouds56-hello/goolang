use super::{expect, run};

#[test]
fn hexadecimal_guide() {
  super::expect_guide(include_str!("../../rfcs/0059-hexadecimal.md"));
}

#[test]
fn aliases_constants_and_sliced_views_keep_the_requested_types() {
  expect(
    r#"
    const WIRE: Frame = Frame::fromhex(SOURCE);
    const LABEL: str = WIRE.hex(b":", -2);
    const SOURCE: str = hex(b"\x00\x7f\x80\xfe\xff", " ", 2);
    const SKIP: bool = true || bytes::fromhex("!").hex("") == "";
    const OTHER: bytes = bytes::fromhex(b" \x0b\t00\rff\n");

    fn main() {
      assert(SKIP && OTHER == b"\x00\xff");
      let mut data = Editable::fromhex(SOURCE.encode());
      let saved = memoryview(data)[1..4];
      data[2] = 1;
      println(SOURCE, LABEL, data.hex(".", 2), saved.hex(b"-"));
      let view = memoryview(b"!!Af\r\n00\x0bcd\x0c?")[2..12];
      let pair = bytes::fromhex(view);
      let array = bytearray::fromhex(bytearray(b"aF 00 Cd"));
      assert(pair == bytes(array));
      assert(bytes::fromhex("  \t\n") == b"" && bytearray::fromhex("") == bytearray());
      assert(b"ab".hex("\x00") == "61\x0062");
      assert(hex(b"", b".", 0) == "" && b"\xff".hex(" ", -2147483648) == "ff");
      println(pair.hex(" ", 0), array.hex("|", -2), memoryview(array).hex("-", 2));
      let frames = [[], [Frame::fromhex(b"cafe")]];
      let arrays = [Option::None, Option::Some("99" |> Editable::fromhex())];
      let tags = [[], [array |> hex(":", -2)]];
      println(frames, arrays, tags);
    }

    type Frame = bytes;
    type Editable = bytearray;
    "#,
    concat!(
      "00 7f80 feff 007f:80fe:ff 00.7f01.feff 7f-80-fe\n",
      "af00cd af00|cd af-00cd\n",
      "[[], [b'\\xca\\xfe']] [Option::None, Option::Some(bytearray(b'\\x99'))] [[], [\"af00:cd\"]]\n",
    ),
  );
}

#[test]
fn each_operand_runs_once_in_order_and_user_names_remain_available() {
  expect(
    r#"
    fn take() -> bytearray { print("t"); b"\xab\xcd\xef" }
    fn sep() -> bytes { print("s"); b"|" }
    fn group() -> i32 { print("g"); -2 }
    fn raw() -> str { print("r"); "AB cd EF" }
    fn main() {
      println(hex(take(), sep(), group()));
      println(take().hex(sep(), group()));
      println(take() |> hex(sep(), group()));
      println(bytes::fromhex(raw()).hex(), (raw() |> bytearray::fromhex).hex());
      let hex = (n: i32) => n + 1;
      let fromhex = (n: i32) => n * 2;
      println(hex(2), fromhex(3), Custom::fromhex(9).hex(), Flag::fromhex(4));
    }
    struct Custom { n: i32 }
    impl Custom {
      fn fromhex(n: i32) -> Custom { Custom { n } }
      fn hex(self) -> i32 { self.n }
    }
    enum Flag { fromhex(i32) }
    "#,
    "tsgabcd|ef\ntsgabcd|ef\ntsgabcd|ef\nrrabcdef abcdef\n3 6 9 Flag::fromhex(4)\n",
  );
}

#[test]
fn groups_and_digit_pairs_cross_input_blocks() {
  expect(
    r#"
    fn main() {
      for n in [8189, 8190, 8191, 8192, 8193, 16383, 16384] {
        let data = b"\xab" * n;
        let view = memoryview(b"!" + data + b"?")[1..n+1];
        let left = view.hex(" ", -3);
        let right = view.hex(b" ", 3);
        assert(left.len() == n * 2 + (n - 1) / 3);
        assert(left.startswith("ababab ") && right.endswith(" ababab"));
        assert(bytes::fromhex(left) == data && bytes::fromhex(right) == data);
        let packet = b"!" + b" " * n + b"Af 01?";
        let digits = memoryview(packet)[1..n+6];
        assert(bytes::fromhex(digits) == b"\xaf\x01");
      }
      println("ok");
    }
    "#,
    "ok\n",
  );
}

#[test]
fn hex_rejects_bad_data_and_counts_separators_in_the_limit() {
  expect(
    r#"
    fn main() {
      println(bytes(8_388_608).hex().len());
      println(memoryview(bytes(8_023_886)).hex(b"!", -11).len());
    }
    "#,
    "16777216\n16777216\n",
  );
  for expr in [
    r#"bytes(8_388_609).hex()"#,
    r#"bytearray(5_592_406).hex(":")"#,
    r#"b"a".hex("", 0)"#,
    r#"b"".hex(b"\xff")"#,
    r#"memoryview(b"").hex("é")"#,
    r#"bytes::fromhex("00 a")"#,
    r#"bytes::fromhex("0x41")"#,
    r#"bytearray::fromhex(b"a b")"#,
    r#"bytes::fromhex("\u{a0}ff")"#,
    r#"bytes::fromhex(memoryview(b"0\xff"))"#,
  ] {
    for output in run(&format!("fn main() {{ println(({expr}).len()); }}")) {
      assert!(!output.status.success(), "{expr} should fail");
      assert!(output.stdout.is_empty());
    }
  }
}
