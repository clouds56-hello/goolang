use super::expect;

#[test]
fn ascii_guide() {
  super::expect_guide(include_str!("../../rfcs/0108-ascii-display.md"));
}

#[test]
fn ascii_covers_each_escape_width_and_formats_the_converted_text() {
  expect(
    r#"
    const SOURCE: str = "\0\t\n\r\"\\\x01\x7f\u{85}\u{a0}ÿĀ\u{2028}\u{2029}\u{ffff}🌙\u{10ffff}";
    const DOT: str = SOURCE.ascii();
    const FIELD: str = f"{SOURCE!a}";
    const DIRECT: str = ascii(SOURCE);

    fn main() {
      let sample = SOURCE;
      let rendered = sample.ascii();
      assert(DOT == DIRECT && DOT == FIELD && rendered == FIELD);
      assert(rendered == f"{sample!a}" && ascii(sample) == rendered);
      println(rendered, rendered.isascii());
      let word = "é";
      println(f"|{word!a:界>8s}| |{word!a:.3}| |{word!a:^10}|");
      println(ascii(""), ascii("\\xe9"), ascii(b"\xff"), ascii(bytearray(b"\xff")));
      println(ascii(true), ascii(false), ascii(42n), ascii(-0.0), ascii(None), ascii(()));
    }
    "#,
    r#""\0\t\n\r\"\\\x01\x7f\x85\xa0\xff\u0100\u{2028}\u{2029}\uffff\U0001f319\U0010ffff" true
|界界"\xe9"| |"\x| |  "\xe9"  |
"" "\\xe9" b'\xff' bytearray(b'\xff')
true false 42 -0.0 None None
"#,
  );
}

#[test]
fn ascii_uses_the_same_nested_display_order_and_quotes_as_repr() {
  expect(
    r#"
    struct Place { name: str, note: Option<str> }
    enum Stop { End, City(Place) }

    fn main() {
      let row = Place { name: "東京", note: Option::Some("café 🌙") };
      let list: [Stop | None | str] = [Stop::City(row), None, "e\u{301}", Stop::End];
      println(ascii(list));
      let rows = {"東京": ["é", "🌙"], "z": ["yes"]};
      println(f"{rows!a}");
      let value = ({"a", "á"}, frozenset(["🌙"]), memoryview(b"a\xff")[1..]);
      println(value.ascii());
      println(ascii(row).isascii(), repr(row).isascii(), ascii(1j));
      let texts = [[], [ascii(row)]];
      println(texts[1].len());
    }
    "#,
    r#"[Stop::City(Place { name: "\u6771\u4eac", note: Option::Some("caf\xe9 \U0001f319") }), None, "e\u0301", Stop::End]
{"\u6771\u4eac": ["\xe9", "\U0001f319"], "z": ["yes"]}
({"a", "\xe1"}, frozenset({"\U0001f319",}), memoryview(b'\xff'))
true false 1j
1
"#,
  );
}

#[test]
fn ascii_calls_use_receiver_priority_and_fields_are_intrinsic() {
  expect(
    r#"
    struct Label { text: str }

    impl Label {
      fn ascii(self) -> str { self.text }
    }

    fn main() {
      let label = Label { text: "東京" };
      let word = "café";
      let ascii = (x: str) => "local";
      println(ascii(label), label.ascii(), ascii(word), word.ascii());
      println(f"{label!a} {word!a}");
    }
    "#,
    r#"東京 東京 local local
Label { text: "\u6771\u4eac" } "caf\xe9"
"#,
  );
}

#[test]
fn ascii_preserves_effects_and_early_exits() {
  expect(
    r#"
    fn marked(n: i32) -> str {
      print(n);
      "🌙"
    }

    fn report(stop: bool) -> str {
      f"{marked(1)!a} {if stop { return "done"; } else { marked(2) }!a} {marked(3)!a}"
    }

    fn direct(stop: bool) -> str {
      ascii(if stop { return "done"; } else { marked(4) })
    }

    fn exit() -> str { ascii({ return "left"; }) }
    fn exit_dot() -> str { { return "right"; }.ascii() }
    fn text() -> i32 { str({ return 1; }) }
    fn quoted() -> i32 { { return 2; }.repr() }
    fn never_writes() -> i32 {
      println(marked(5), ascii({ return 3; }), marked(6))
    }

    fn main() {
      println(report(true));
      println(report(false));
      println(direct(false), direct(true), exit(), exit_dot());
      println(text(), quoted(), never_writes());
    }
    "#,
    r#"1done
123"\U0001f319" "\U0001f319" "\U0001f319"
4"\U0001f319" done left right
51 2 3
"#,
  );
}

#[test]
fn ascii_escapes_type_and_field_names_and_supplies_a_string_default() {
  expect(
    r#"
    struct 市 { 駅: str }
    enum 場所 { 都市(市), 海 }
    fn main() {
      let stop = 場所::都市(市 { 駅: "雪" });
      let message = dict().get(0, ascii(stop));
      let records = [dict().get(2, "é".ascii()), ascii("雪")];
      println(message, records[0], records[1]);
      println(repr(stop), ascii(stop), f"{場所::海!a}");
    }
    "#,
    r#"\u5834\u6240::\u90fd\u5e02(\u5e02 { \u99c5: "\u96ea" }) "\xe9" "\u96ea"
場所::都市(市 { 駅: "雪" }) \u5834\u6240::\u90fd\u5e02(\u5e02 { \u99c5: "\u96ea" }) \u5834\u6240::\u6d77
"#,
  );
}
