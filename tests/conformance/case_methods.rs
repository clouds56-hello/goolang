use super::{expect, run};

#[test]
fn case_methods_guide() {
  super::expect_guide(include_str!("../../rfcs/0055-case-methods.md"));
}

#[test]
fn casefold_title_exceptions_and_uncased_inputs() {
  expect(
    r#"
    const TAG: bool = "ǅelta".istitle() && !"ǅ".isupper() && !"ǅ".islower();
    const KEY: str = "Straße ẞ Σςσ ﬃ ıİ ᾈ".casefold();
    const TITLE: str = "ǆ TEST'S ΟΣ AΣ.Σ".title();
    const RAW: bytes = b"hI-A\xffb".swapcase();
    fn main() {
      assert(TAG && KEY == "strasse ss σσσ ffi ıi\u{307} ἀι");
      assert(TITLE == "ǅ Test'S Ος Aσ.Σ" && RAW == b"Hi-a\xffB");
      assert("ǅ".swapcase() == "ǅ" && "\u{345}".islower());
      for s in ["", "123", "茶", "☀", "\u{301}"] {
        assert(!s.islower() && !s.isupper() && !s.istitle());
        assert(s.title() == s && s.swapcase() == s && s.casefold() == s && s.capitalize() == s);
      }
      assert("a12z!".islower() && "A B".istitle() && !"AB".istitle());
      assert("ΣΣ".isupper() && "AΣ".capitalize() == "Aς");
      assert("ΣσςΣ".swapcase() == "σΣΣς" && "ΣσςΣ".casefold() == "σσσσ");
      assert("Ꭰꭰ".casefold() == "ᎠᎠ" && !"é".casefold().isascii());
      assert("É".casefold() != "e\u{301}".casefold());
      assert("e\u{301}COLE".title() == "E\u{301}Cole" && "a1b".title() == "A1B");
      assert("ᲉΣ".istitle() == false && "ᲉΣ".swapcase() == "ᲊς");
      assert("\u{a7cb}".isupper() && "\u{a7cb}".casefold() == "ɤ");
      println("ßẞﬃ".capitalize(), "it's HERE".title(), "  HI".capitalize());
      println(KEY, TITLE, RAW.hex());
    }
    "#,
    "Ssßﬃ It'S Here   hi\nstrasse ss σσσ ffi ıi̇ ἀι ǅ Test'S Ος Aσ.Σ 48692d61ff42\n",
  );
}

#[test]
fn title_and_sigma_context_cross_block_boundaries() {
  expect(
    r#"
    fn main() {
      for n in [4093, 4094, 4095, 4096, 4097, 8188, 8189, 8190, 8191, 8192, 8193] {
        let gap = " " * n;
        let start = "B" + "a" * n;
        assert((start + "𐐨z").istitle() && !(start + "B").istitle());
        assert((start + "Σ").title() == start + "ς");
        assert((gap + "AΣ.Σ").swapcase() == gap + "aσ.ς");
        assert((gap + "AΣ.Σ").capitalize() == gap + "aσ.ς");
        assert((gap + "AΣ.Σ").title() == gap + "Aσ.Σ");
        let marks = "\u{301}" * n;
        assert(("A" + marks + "Σ").swapcase() == "a" + marks + "ς");
        assert(("AΣ" + marks + "B").title() == "Aσ" + marks + "B");
        assert(("AΣ" + marks + "!").title() == "Aς" + marks + "!");
        assert(("1" * n + "a").islower() && !("A" * n + "a").isupper());
        let v = memoryview(b"!" + b"A" + b"a" * n + b"B?")[1..n+3];
        assert(!v.istitle() && v[..n+1].istitle());
        assert(v.title() == b"A" + b"a" * n + b"b");
      }
      let group = "aΣ ǆA-ß ΣΣςΣ ";
      let expected = "Aς ǅa-Ss Σσςς ";
      assert((group * 10000).title() == expected * 10000);
      println("boundaries");
    }
    "#,
    "boundaries\n",
  );
}

#[test]
fn direct_and_dot_calls_check_each_input_once() {
  expect(
    r#"
    struct Display { title: (i32) => i32 }
    fn tag() -> bytearray { print("a"); b"TEst" }
    fn label() -> str { print("s"); "ß" }
    fn done() -> str { casefold({ return "exit"; }) }
    fn main() {
      let titles = [Option::None, Option::Some(tag().title())];
      let caps = [[], [memoryview(tag()).capitalize()]];
      let keys = [Option::None, Option::Some(label().casefold())];
      let flags = [[], [isupper(tag()), label().islower()]];
      println(titles, caps, keys, flags, done());
      let actions = Display { title: n => n * 2 };
      let local_title = {
        let title = (n: i32) => n + 1;
        title(3)
      };
      println(local_title, actions.title(3), "gOo".title());
      println("ok".swapcase(), 2.istitle());
    }
    fn swapcase(s: str) -> str { s + "!" }
    fn istitle(n: i32) -> i32 { n * n }
    "#,
    concat!(
      "aasas[Option::None, Option::Some(bytearray(b'Test'))] [[], [b'Test']] [Option::None, Option::Some(\"ss\")] [[], [false, true]] exit\n",
      "4 6 Goo\n",
      "ok! 4\n",
    ),
  );
}

#[test]
fn case_expansions_count_the_result_in_utf8_bytes() {
  expect(
    r#"
    fn main() {
      let exact = ("İ" * 5592405 + "A").casefold();
      println(exact.encode().len(), exact.endswith("i\u{307}a"));
    }
    "#,
    "16777216 true\n",
  );
  for expr in [
    r#"("ΰ" * 2796203).casefold()"#,
    r#"("ΰ" * 2796203).swapcase()"#,
  ] {
    for output in run(&format!("fn main() {{ println(({expr}).len()); }}")) {
      assert!(!output.status.success(), "{expr} should exceed 16 MiB");
      assert!(output.stdout.is_empty());
    }
  }
}
