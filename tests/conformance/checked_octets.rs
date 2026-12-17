use super::{expect, run};

#[test]
fn checked_octets_guide() {
  super::expect_guide(include_str!("../../rfcs/0098-checked-octets.md"));
}

#[test]
fn constructors_follow_visible_rows_and_check_only_the_selected_octets() {
  expect(
    r#"
    type Code = int;
    fn main() {
      let ramp = range(2147483647).reversed().drop(2147483391);
      let reverse = range(2147483647).reversed().drop(2147483391).bytes();
      let all = bytearray(range(256));
      assert(reverse == all.reversed().bytes());
      assert(all == range(256).map(n => int(n)).bytearray());
      println(ramp.len(), reverse[0], reverse[255], all[0], all[255]);
      let one = bytearray(range(0, 2147483647).step_by(2147483646).take(1));
      let short = bytes(range(2147483647).reversed()[2147483644..]);
      let window = [256n, 65, -1].reversed().drop(1).take(1).bytes();
      println(one.hex(), short.hex(), window.decode());
      let keys = {67n: 65n, 66: 66, 65: 67};
      let seq = keys.bytearray();
      println(seq.decode(), bytes(keys).decode(), keys.values().bytes().decode());
      let table = {"a": 300n, "b": 65, "c": 66, "d": -1};
      println(table.values().reversed()[1..3].bytearray().decode(), table.values()[1..3].bytes().decode());
      let signed = {0n: 3, 1: 5, 255: 6};
      println(Code::from_bytes(signed, "little", true), int::from_bytes(keys.values().reversed()));
      println({67n, 65, 66}.bytes().decode(), frozenset([67n, 65, 66]).bytearray().decode());
      let words: dict<int, str> = {};
      println(bytes(set()).len(), bytearray({ [] }).len(), [].reversed().bytes().len());
      println(int::from_bytes([].take(3)), words.bytearray().len(), int::from_bytes(words));
    }
    "#,
    concat!(
      "256 255 0 0 255\n",
      "00 020100 A\n",
      "CBA CBA ABC\n",
      "BA AB\n",
      "-65280 4407873\n",
      "ABC ABC\n",
      "0 0 0\n",
      "0 0 0\n",
    ),
  );
}

#[test]
fn byte_context_keeps_generic_defaults_and_resolves_computed_integer_widths() {
  expect(
    r#"
    fn top<T>(xs: [T]) -> T { xs[0] }
    fn keep<T>(arg: T) -> T { arg }
    fn run<T>(f: () => T) -> T { f() }
    multi fn letter(s: str) -> int { print("S"); int(s) }
    multi fn letter(n: i32) -> i32 { print("N"); n }
    fn main() {
      let flag = false;
      let mut raw: bytearray = b"go";
      let view = raw.memoryview();
      raw[0] = { letter("71") };
      let word = raw.append(keep(letter("111")));
      let more = append(word, { let n = letter("100"); n });
      println(more.decode(), raw.decode(), view.decode());
      let a = with_byte(raw, 0, if flag { top([]) } else { letter(78) });
      let b = raw.with_byte(0, { let n = letter("84"); if flag { top([]) } else { n } });
      let c = raw.with_byte(0, { let n = letter("83"); if !flag { n } else { top([]) } });
      let d = raw.with_byte(0, run(() => match flag { true => top([]), false => letter(76) }));
      println(a.decode(), b.decode(), c.decode(), d.decode());
      let result = b"c".append(run(() => { if flag { return 98n; }; letter("97") }));
      let char = b"".append(run(() => { if flag { return 97; }; letter(65) }));
      let more_letters = char.append(run(() => {
        let other = () => if true { 4 } else { 6 };
        for x in [0] { if x == 0 { return 66n; }; }
        letter("68")
      }));
      println(result.append(116n).decode(), more_letters.append(run(() => { return 67n; })).decode());
    }
    "#,
    "SSSGood Go go\nNSSNNo To So Lo\nSNcat ABC\n",
  );
}

#[test]
fn octets_are_checked_after_their_inputs_and_use_saved_values() {
  expect(
    r#"
    fn part(n: i32) -> int { print(n); int(n + 64) }
    fn choose(n: i32) -> bytearray {
      let mut original: bytearray = b"a";
      let saved = original;
      original[{ print("I"); 0 }] = { print("V"); if n == 0 { return saved; }; int(n) };
      original
    }
    fn main() {
      let mut v = [1n, 2, 3];
      let low = int::from_bytes(v.reversed(), { print("O"); v = [0n]; "little" }, { print("S"); false });
      println(low, v);
      let bytes = int::from_bytes([1, 2].map(part).reversed(), { print("O"); "big" });
      println(bytes);
      let mut data: bytearray = b"go";
      let prev = data.memoryview();
      data = data.append({ data = b"x"; int("111") });
      data[{ print("I"); data = b"y"; 0 }] = { print("V"); data = b"z"; 71n };
      println(data.decode(), prev.decode());
      println(choose(0).decode(), choose(65).decode());
    }
    "#,
    "OS66051 [0]\n12O16961\nIVGoo go\nIVIVa A\n",
  );
}

#[test]
fn byte_names_resolve_members_and_lexical_callbacks_before_constructors() {
  expect(
    r#"
    struct Plate { n: i32 }
    impl Plate {
      fn bytes(self, amount: int = 1) -> int { int(self.n) + amount }
      fn bytearray(self) -> str { "plate" }
      fn append(self, x: str) -> str { x + "!" }
      fn with_byte(self) -> i32 { self.n }
    }
    struct Calls { bytes: (str) => str, bytearray: () => i32 }
    multi fn get_plate(n: i32) -> Plate { Plate { n: n } }
    multi fn get_plate(x: str) -> [int] { [int(x)] }
    fn keep<T>(x: T) -> T { x }
    fn main() {
      let a = get_plate(8);
      println(a.bytes(), bytes(a, 2), bytearray(a), a.with_byte(), append(a, "ok"));
      let fields = Calls { bytes: (s: str) => s.upper(), bytearray: () => 42 };
      println(fields.bytes("ab"), fields.bytearray(), get_plate("66").bytes().decode());
      let bytes = (xs: [int]) => xs.len();
      let bytearray = (s: str) => s;
      println([].bytes(), bytes([3n]), bytearray("text"), keep(a).bytes(), bytes(a, 3));
    }
    "#,
    "9 10 plate 8 ok!\nAB 42 B\n0 1 text 9 11\n",
  );
}

#[test]
fn invalid_bytes_fail_after_argument_effects_and_before_later_work() {
  for source in [
    r#"b"go".append({ print("B"); -1n })"#,
    r#"append(b"go", { print("B"); int("256") })"#,
    r#"b"go".with_byte(0, { print("B"); 1n << 140 })"#,
    r#"with_byte(b"go", 2, { print("B"); 0n })"#,
    r#"let mut w: bytearray = b"x"; w[0] = { print("B"); -4294967296n }"#,
    r#"let mut w: bytearray = b"x"; w[0] = { print("B"); 256n }"#,
    r#"bytes(range({ print("B"); 257 }).reversed())"#,
    r#"bytearray(range({ print("B"); 1 }, 257).take(256))"#,
    r#"bytes({ print("B"); {257n: true} })"#,
    r#"[1n, 255n, { print("B"); 256n }].bytearray()"#,
    r#"int::from_bytes([256n], { print("B"); "big" })"#,
    r#"int::from_bytes(range(257).reversed(), "big", { print("B"); true })"#,
    r#"int::from_bytes({"n": 1n << 99}.values(), { print("B"); "little" })"#,
  ] {
    let program = format!(r#"fn main() {{ print("A"); {source}; print("C"); }}"#);
    for output in run(&program) {
      assert!(!output.status.success(), "{source}");
      assert_eq!(output.stdout, b"AB", "{source}");
    }
  }
}
