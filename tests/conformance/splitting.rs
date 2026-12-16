use super::{expect, run};

#[test]
fn splitting_guide() {
  super::expect_guide(include_str!("../../rfcs/0051-splitting.md"));
}

#[test]
fn right_splits_choose_the_last_non_overlapping_match() {
  expect(
    r#"
    fn main() {
      println("aaaaa".rsplit("aa"), "aaaaa".rsplit("aa", 1), "aaa".rpartition("aa"));
      println("🐟🐟🐟".rsplit("🐟🐟"), "🐟🐟🐟".partition("🐟🐟"));
      println("x   y  ".rsplit(None, 1), " x y \t".rsplit(None, 0), "  ".rsplit(None, 0));
      println(" \u{1f}é \u{2000}  猫 \u{85}".rsplit(None, 1), " a  b ".rsplit(None, -2147483648));
      println("".rsplit(":"), "".rsplit(), "a::b::".rsplit("::", 2), "z".rsplit("zz"));
      println("".partition("-"), "abc".partition("-"), "abc".rpartition("-"), "a:".partition(":"));
      println(b"\xff\x00\xff".rsplit(b"\xff", 2147483647), b" \t\xff \x85 \r ".rsplit(None, 1));
      println(b"abc".partition(b"abc"), b"ab".rpartition(b"b"), b"abc".rpartition(b"bcx"));
    }
    "#,
    concat!(
      "[\"a\", \"\", \"\"] [\"aaa\", \"\"] (\"a\", \"aa\", \"\")\n",
      "[\"🐟\", \"\"] (\"\", \"🐟🐟\", \"🐟\")\n",
      "[\"x\", \"y\"] [\" x y\"] []\n",
      "[\" \\x1fé\", \"猫\"] [\"a\", \"b\"]\n",
      "[\"\"] [] [\"a\", \"b\", \"\"] [\"z\"]\n",
      "(\"\", \"\", \"\") (\"abc\", \"\", \"\") (\"\", \"\", \"abc\") (\"a\", \":\", \"\")\n",
      "[b'', b'\\x00', b''] [b' \\t\\xff', b'\\x85']\n",
      "(b'', b'abc', b'') (b'a', b'b', b'') (b'', b'', b'abc')\n",
    ),
  );
}

#[test]
fn text_and_binary_have_distinct_line_boundaries() {
  expect(
    r#"
    fn main() {
      let raw = "\n\r\n\r\u{b}\u{c}\u{1c}\u{1d}\u{1e}\u{1f}\u{85}\u{2028}\u{2029}茶";
      let lines = raw.splitlines();
      println(lines.len(), lines.map(s => s.encode().hex()));
      println(raw.splitlines(true).map(s => s.encode().hex()));
      println("".splitlines(), "".splitlines(true), "\n".splitlines(), "content".splitlines(true));
      println("x\r\n\r\ny\n\r".splitlines(), splitlines("\r\r\n\n", true));
      let data = b"X\x85\x1e\x0b\x0c\xff\r\nY\n\r\x00";
      println(data.splitlines().map(s => s.hex()), data.splitlines(true).map(s => s.hex()));
      assert("".join(raw.splitlines(true)) == raw);
      assert(b"".join(data.splitlines(true)) == data);
    }
    "#,
    concat!(
      "12 [\"\", \"\", \"\", \"\", \"\", \"\", \"\", \"\", \"1f\", \"\", \"\", \"e88cb6\"]\n",
      "[\"0a\", \"0d0a\", \"0d\", \"0b\", \"0c\", \"1c\", \"1d\", \"1e\", \"1fc285\", \"e280a8\", \"e280a9\", \"e88cb6\"]\n",
      "[] [] [\"\"] [\"content\"]\n",
      "[\"x\", \"\", \"y\", \"\"] [\"\\r\", \"\\r\\n\", \"\\n\"]\n",
      "[\"58851e0b0cff\", \"59\", \"\", \"00\"] [\"58851e0b0cff0d0a\", \"590a\", \"0d\", \"00\"]\n",
    ),
  );
}

#[test]
fn directional_methods_keep_snapshots_types_and_argument_order() {
  expect(
    r#"
    fn log(x: str) -> str { print(x); x }
    fn keep() -> bool { print("K"); true }
    fn limit() -> i32 { print("N"); 1 }
    fn main() {
      println(log("a/b/c").rsplit(log("/"), limit()));
      println(log("x") |> splitlines(keep()));
      println(partition(log("1=2"), log("=")));
      println(1.rpartition(2), rpartition(2, 3));
      let mut record: bytearray = b"k=v=u\n";
      let view = memoryview(record);
      let sep = memoryview(b"=");
      let (a, b, c): (bytearray, bytearray, bytearray) = record.partition(sep);
      let parts: [bytes] = rsplit(view, bytearray(b"="), 1);
      let lines: [bytearray] = splitlines(record);
      let raw: (bytes, bytes, bytes) = view |> partition(bytearray(b"="));
      record[0] = 78;
      println(a, b, c, parts, lines, raw, record);
      let choices = [[], record.splitlines(true), record.rsplit(sep)];
      let chunks = [[], rsplit(view, None, 1), view |> splitlines()];
      println(choices, chunks);
    }
    fn rpartition(n: i32, value: i32) -> i32 { n * 10 + value }
    "#,
    concat!(
      "a/b/c/N[\"a/b\", \"c\"]\n",
      "xK[\"x\"]\n",
      "1=2=(\"1\", \"=\", \"2\")\n",
      "12 23\n",
      "bytearray(b'k') bytearray(b'=') bytearray(b'v=u\\n') [b'k=v', b'u\\n'] [bytearray(b'k=v=u')] (b'k', b'=', b'v=u\\n') bytearray(b'N=v=u\\n')\n",
      "[[], [bytearray(b'N=v=u\\n')], [bytearray(b'N'), bytearray(b'v'), bytearray(b'u\\n')]] [[], [b'k=v=u'], [b'k=v=u']]\n",
    ),
  );
}

#[test]
fn large_line_inputs_merge_crlf_and_count_the_final_line_once() {
  expect(
    r#"
    fn main() {
      let text = "🌍" * 1048576 + "\u{85}\r\ntea\u{2029}";
      println(text.splitlines().map(s => s.len()));
      let raw = b"\xff" * 1048576 + b"\x85\r\n\r\nX";
      println(raw.splitlines(true).map(s => s.len()));
      println(("\r\n" * 1048576).splitlines().len());
    }
    "#,
    "[1048576, 0, 3]\n[1048579, 2, 1]\n1048576\n",
  );
}

#[test]
fn reject_empty_separators_and_excess_fields() {
  for body in [
    r#""a".rsplit("", 0)"#,
    r#"b"".partition(memoryview(b""))"#,
    r#""".rpartition("")"#,
    r#"("\r\n" * 1048576 + "a").splitlines(true)"#,
    r#"("\u{2029}" * 1048577).splitlines()"#,
    r#"bytearray(b"\r\n" * 1048576 + b"\x00").splitlines()"#,
    r#"("a " * 1048577).rsplit()"#,
    r#"(b"aa" * 1048576 + b"a").rsplit(b"aa", -1)"#,
  ] {
    for output in run(&format!("fn main() {{ {body}; println(42); }}")) {
      assert!(!output.status.success(), "{body} should fail");
      assert!(output.stdout.is_empty(), "{body} continued after failure");
    }
  }
}
