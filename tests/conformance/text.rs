use super::{expect, run};

#[test]
fn text_method_guide() {
  let guide = include_str!("../../rfcs/0021-text-methods.md");
  let program = guide
    .split_once("```rust\n")
    .unwrap()
    .1
    .split_once("```")
    .unwrap()
    .0;
  let output = guide
    .split_once("```text\n")
    .unwrap()
    .1
    .split_once("```")
    .unwrap()
    .0;
  expect(program, output);
}

#[test]
fn patterns_measure_scalars_or_octets_and_replace_without_rescanning() {
  expect(
    r#"
    fn main() {
      let s = "🍓ab🍰éé🍓é";
      println(find(s, "é"), s.rfind("🍓"), s.find("x"), s.rfind(""), s.count(""));
      println(s.startswith("🍓"), s.endswith("é"), s.count("é"), s.encode().count(b""));
      println("aaaaa".count("aa"), "aaaaa".replace("aa", "🫖"), "aba".replace("a", "aa"));
      println(s.replace("", "|"), "".replace("", "*"), "a".replace("x", "ok"));
      println("aaa".rfind("aa"), "aaa".find("aa"), "".count(""), "xy".rfind("xxy"));
      println("é".startswith(""), "".endswith(""), "x".startswith("xy"), "".endswith("x"));
      println(b"\xff\x00a\xff".rfind(b"\xff"), b"\x00\x00".replace(b"", b"\xfe").hex());
      println("e\u{301}".find("é"), "e\u{301}".count(""), "é".encode().rfind(b"\xa9"));
    }
    "#,
    "4 6 -1 8 9\ntrue true 3 21\n2 🫖🫖a aabaa\n|🍓|a|b|🍰|é|é|🍓|é| * a\n\
      1 0 1 -1\ntrue true false false\n3 fe00fe00fe\n-1 3 1\n",
  );
}

#[test]
fn trimming_handles_character_sets_and_exact_affixes() {
  expect(
    r#"
    fn main() {
      let s = "🐟🟢abc🟢🐟";
      println(s.strip("🟢🐟"), s.lstrip("🟢🐟"), s.rstrip("🟢🐟"));
      println("abcd".strip(""), "yyyxy".strip("xy").len(), "🥟".strip());
      println("\t\u{85}\u{a0}\u{2000}\u{1f}猫\n".strip(), b"\t\x85\xa0\x1f\n".strip().hex());
      println(b"\x00\xff0\x00".strip(b"\x00\xff").hex(), b"\xff".rstrip(b"\xff").len());
      println("ababx".removeprefix("ab"), "xabab".removesuffix("ab"), "xxxx".removesuffix(""));
      println("cat".removeprefix("cafe"), "tea".removesuffix("tt"), "🐟".removeprefix("🐟").len());
      println(b"cat".removeprefix(b"c").decode(), b"cat".removesuffix(b"at").decode());
    }
    "#,
    "abc abc🟢🐟 🐟🟢abc\nabcd 0 🥟\n猫 85a01f\n30 0\nabx xab xxxx\ncat tea 0\nat c\n",
  );
}

#[test]
fn splitting_preserves_fields_and_limits_without_losing_whitespace() {
  expect(
    r#"
    fn main() {
      println("".split(), "".split("/"), "a,,b,".split(",", 2), " x y ".split(None, 0));
      println(" \t\u{2000}\u{1c}x\u{a0} y  ".split(None, -1), "  \t".split(None, 0));
      println("a b   ".split(None, 1), "   abc  ".split(None, 4), "x".split("xyz"));
      println("🐟🐟z🐟".split("🐟"), "aaaaa".split("aa"), "a,b".split(",", 0));
      println("u||v||".split("||", -2147483648), "a/b/c".split("/", 2147483647));
      println(b" \t\x1c\xa0 \x0b\x0c\n".split(), b"\xff--\x00--".split(b"--"));
      println("::".join(["", "🌛", ""]).len(), b"".join([]).len(), "empty".join([]).len());
      println("".join("🐟xy".split("y")), "abc".join(["one"]), b":".join([b"a", b"b"]));
    }
    "#,
    r#"[] [""] ["a", "", "b,"] ["x y "]
["x", "y"] []
["a", "b   "] ["abc"] ["x"]
["", "", "z", ""] ["", "", "a"] ["a,b"]
["u", "v", ""] ["a", "b", "c"]
[b'\x1c\xa0'] [b'\xff', b'\x00', b'']
5 0 0
🐟x one b'a:b'
"#,
  );
}

#[test]
fn binary_patterns_lists_and_views_keep_their_result_types() {
  expect(
    r#"
    fn main() {
      let mut a: bytearray = b"\xff\x00--cat--";
      let m = memoryview(a);
      let pieces: [bytearray] = a.split(memoryview(b"--"));
      a[0] = 61;
      let sep: bytearray = b"/";
      let again: bytearray = sep.join(pieces);
      let other: bytes = m.replace(memoryview(b"\x00"), b"x");
      let fields: [bytes] = m.split(sep);
      let trimmed: bytearray = a.strip(bytearray(b"-"));
      let left: bytearray = a.removeprefix(b"=");
      println(again.hex(), other.hex(), fields.len(), trimmed.hex(), left.hex());
      println(m.find(b"-"), m.rfind(b"-"), m.startswith(bytearray(b"\xff")));
      println(b"a".join([m[0..2], m[4..7]]).hex(), m[2..4].join(pieces).hex());
      println(sep.join([b"1", b"2"]), sep.join([]), sep.replace(b"/", bytearray(b"-")));
    }
    "#,
    "ff002f6361742f ff782d2d6361742d2d 1 3d002d2d636174 002d2d6361742d2d\n\
      2 8 true\nff0061636174 ff002d2d6361742d2d\n\
      bytearray(b'1/2') bytearray(b'') bytearray(b'-')\n",
  );
}

#[test]
fn methods_evaluate_operands_once_and_respect_package_functions() {
  expect(
    r#"
    fn mark(x: str) -> str { print(x); x }
    fn limit() -> i32 { print("cut"); 1 }
    fn main() {
      println(mark("a") |> replace(mark("a"), mark("ok")));
      println(mark("1,2,3").split(mark(","), limit()));
      println(mark("/").join([mark("1"), mark("2")]));
      println(123.count("12"), count(42, "x"));
    }
    fn count(value: i32, suffix: str) -> i32 { value + suffix.len() }
    "#,
    "aaokok\n1,2,3,cut[\"1\", \"2,3\"]\n/121/2\n125 43\n",
  );
}

#[test]
fn long_search_and_collection_keep_fields_live() {
  expect(
    r#"
    fn main() {
      let s = "a" * 100000 + "b";
      let p = "a" * 50000 + "b";
      println(s.find(p), s.rfind(p), s.count(p), s.replace(p, "").len());
      let fields = ("猫|" * 18000 + "end").split("|");
      let mut total = 0;
      for part in fields {
        total += (part + "!").len();
      }
      println(fields.len(), fields[0], fields[17999], fields[18000], total);
      println("🐟".join(fields).len(), b"\x00".join([b"x" * 10000, b"y"]).len());
    }
    "#,
    "50000 50000 1 50000\n18001 猫 猫 end 36004\n36003 10002\n",
  );
}

#[test]
fn reject_empty_separators_and_excessive_growth_on_both_targets() {
  for body in [
    r#""data".split("", 0)"#,
    r#"b"".split(b"")"#,
    r#"("a" * 65536).replace("a", "🐟" * 16384)"#,
    r#"(b"\x00" * 65536).replace(b"", bytes(65536))"#,
    r#"let big = "🍓" * 2097152; " ".join([big, big])"#,
    r#"let big = bytes(8388608); b"".join([big, big, b"x"])"#,
    r#"("," * 1048576).split(",")"#,
    r#"("a " * 1048577).split()"#,
  ] {
    for output in run(&format!("fn main() {{ {body}; println(42); }}")) {
      assert!(!output.status.success(), "{body} should fail");
      assert!(output.stdout.is_empty(), "{body} continued after failure");
    }
  }
}

#[test]
fn varied_patterns_and_limits_match_native_methods() {
  let outputs = run(
    r#"
    fn inspect(s: str, p: str, n: i32) {
      let data = s.encode();
      let pat = p.encode();
      let fields = if p == "" { s.split(None, n) } else { s.split(p, n) };
      let chunks = if p == "" { data.split(None, n) } else { data.split(pat, n) };
      if p != "" {
        assert(p.join(fields) == s);
        assert(pat.join(chunks) == data);
      }
      println(s.find(p), s.rfind(p), s.count(p), s.startswith(p), s.endswith(p),
        s.strip(p).encode().hex(), s.replace(p, "🐟").encode().hex(), fields);
      println(data.find(pat), data.rfind(pat), data.count(pat), data.strip(pat).hex(),
        data.replace(pat, b"\x00\xff").hex(), chunks);
    }
    fn main() {
      for s in ["", "x", "xx", "xyxyx", "x x x", "xy yx", " \t  ", "  xy   yx  ",
                "\u{1c} x\u{2003}y ", "🐟", "🐟🐟x🐟", "🐟 xy 🐟", "\0x\0", "éxyé",
                "x\u{301}y", "xxyxx", "x\u{85}y", "y\ny\r\n", " \u{a0} \t x ", "猫猫"] {
        for p in ["", "x", "y", "xx", "xy", "xyx", "yx", " ", "  ", "🐟", "\0", "é", "猫"] {
          for n in [-1, 0, 1, 2, 3] { inspect(s, p, n); }
        }
      }
    }
    "#,
  );
  for output in &outputs {
    assert!(
      output.status.success(),
      "{}",
      String::from_utf8_lossy(&output.stderr)
    );
  }
  let python = String::from_utf8_lossy(&outputs[0].stdout);
  let wasm = String::from_utf8_lossy(&outputs[1].stdout);
  assert_eq!(python.lines().count(), 2600);
  assert_eq!(python.lines().count(), wasm.lines().count());
  for (i, (a, b)) in python.lines().zip(wasm.lines()).enumerate() {
    assert_eq!(a, b, "result {i}");
  }
}

#[test]
fn exact_byte_limit_is_inclusive() {
  expect(
    r#"
    fn main() {
      let part = "🐟" * 2097152;
      println("".join([part, part]).len());
      println(("a" * 4096).replace("a", b"x".decode() * 4096).len());
      println(b"-".join([bytes(8388608), bytes(8388607)]).len());
    }
    "#,
    "4194304\n16777216\n16777216\n",
  );
}
