use super::{expect, run};

#[test]
fn character_code_guide() {
  super::expect_guide(include_str!("../../rfcs/0031_scalar_conversion.md"));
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
      let c = [Option::None, Option::Some(read().ord().chr())];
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
    fn main() { println(ord("abc"), "abc".ord(), 3.chr()); }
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

#[test]
fn case_conversion_guide() {
  super::expect_guide(include_str!("../../rfcs/0032_case_conversion.md"));
}

#[test]
fn case_conversion_uses_exact_unicode_16_mappings_and_context() {
  expect(
    r#"
    const STREET: str = upper("Straße ﬀ ﬁ ﬃ ﬄ");
    const DOTTED: str = "İ".lower();
    const NEW: str = "\u{1c89}Σ".lower();
    const RAW: bytes = b"gOo\x80\xff".upper();
    fn main() {
      println(STREET, DOTTED.encode().hex(), RAW.hex());
      let samples = [
        "", "Σ", "ΣΣ", "ΣΣΣ", "Α.Σ", "AΣ'B", "AΣ ", "ΟΣΑ", "ΣΟΣ",
        "\u{345}Σ", "A\u{345}Σ", "AΣ\u{345}", "AΣ\u{345}B",
        "\u{1c89}Σ", "AΣ\u{1c8a}", "\u{a7cb}Σ", "A\u{10d50}Σ",
      ];
      for s in samples {
        print(s.lower() + "|");
      }
      println();
      assert(NEW == "\u{1c8a}ς" && NEW == samples[13].lower());
      assert("\u{1c8a}".upper() == "\u{1c89}");
      assert("\u{10d70}".upper() == "\u{10d50}");
      assert("İ".lower() == DOTTED);
      assert("Straße ﬀ ﬁ ﬃ ﬄ".upper() == STREET);
      assert("e\u{301}🍒".upper() == "E\u{301}🍒");
      let marks = "\u{301}" * 50000;
      assert(("A" + marks + "Σ" + marks).lower() == "a" + marks + "ς" + marks);
      assert(("AΣ" + marks + "Z").lower() == "aσ" + marks + "z");
    }
    "#,
    concat!(
      "STRASSE FF FI FFI FFL 69cc87 474f4f80ff\n",
      "|σ|σς|σσς|α.ς|aσ'b|aς |οσα|σος|",
      "\u{345}σ|a\u{345}ς|aς\u{345}|aσ\u{345}b|",
      "\u{1c8a}ς|aσ\u{1c8a}|\u{264}ς|a\u{10d70}ς|\n",
    ),
  );
}

#[test]
fn case_operations_preserve_binary_sequences_and_old_views() {
  expect(
    r#"
    fn original() -> bytearray { print("read"); b"gOo\xfc" }
    fn main() {
      let data = bytes(range(256));
      let mut array = bytearray(data);
      let view = memoryview(array);
      let caps: bytes = view.upper();
      let small: bytearray = lower(array);
      array = array.upper();
      array[0] = 42;
      assert(view.tobytes() == data);
      assert(data.lower() == bytes(small));
      for n in 0..256 {
        let u = if n >= 97 && n <= 122 { n - 32 } else { n };
        let l = if n >= 65 && n <= 90 { n + 32 } else { n };
        assert(caps[n] == u && small[n] == l);
        if n != 0 { assert(array[n] == u); }
      }
      let rows = [Option::None, Option::Some(original().upper())];
      println("=", rows.len(), b"aB\xff".upper().hex(), memoryview(b"ABC")[1..].lower().hex());
      println(b"".lower().len(), memoryview(b"").upper().len());
    }
    "#,
    "read= 2 4142ff 6263\n0 0\n",
  );
}

#[test]
fn case_operations_keep_declared_names_and_field_calls() {
  expect(
    r#"
    struct Actions { upper: () => str }
    fn main() {
      let actions = Actions { upper: () => "field" };
      let local_upper = {
        let upper = (s: str) => s + "!";
        upper("ok")
      };
      println(actions.upper(), local_upper, "abc".upper(), "ok".lower(), lower(12));
    }
    multi fn lower(x: str) -> str { x + "?" }
    multi fn lower(x: i32) -> i32 { x * 2 }
    "#,
    "field ok! ABC ok? 24\n",
  );
}

#[test]
fn case_expansion_limit_counts_utf8_bytes() {
  expect(
    r#"
    fn main() {
      let exact = ("İ" * 5592405 + "A").lower();
      println(exact.len(), exact.encode().len(), exact.endswith("i\u{307}a"));
    }
    "#,
    "11184811 16777216 true\n",
  );
  for expr in [r#"("İ" * 5592406).lower()"#, r#"("ΐ" * 2796203).upper()"#] {
    for output in run(&format!("fn main() {{ println(({expr}).len()); }}")) {
      assert!(!output.status.success(), "{expr} should exceed 16 MiB");
      assert!(output.stdout.is_empty());
    }
  }
}

#[test]
fn every_unicode_scalar_agrees_with_both_folded_case_mappings() {
  // Separate scalars so even expansions cannot hide a neighbouring error.
  // Include original code points outside Unicode 16's assigned repertoire.
  let mut source = String::from("const INPUT: str = \"");
  for c in '\0'..=char::MAX {
    if matches!(c, '\\' | '"') {
      source.push('\\');
    }
    source.push(c);
    source.push('\0');
  }
  source.push_str(
    r#"";
    const CAPS: str = INPUT.upper();
    const SMALL: str = INPUT.lower();
    fn main() {
      assert(INPUT.upper() == CAPS);
      assert(INPUT.lower() == SMALL);
      println(INPUT.len());
    }
    "#,
  );
  expect(&source, "2224128\n");
}
