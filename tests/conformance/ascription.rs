use super::expect;

#[test]
fn ascription_guide() {
  super::expect_guide(include_str!("../../rfcs/0255-postfix-type-ascription.md"));
}

#[test]
fn static_checks_supply_context_and_continue_the_chain() {
  expect(
    r#"
    type Number = int;
    type Table<T> = dict<str, T>;
    const ANSWER: Number = "40".as::<Number>() + 2$int;
    fn nothing<T>() -> [T] { [] }
    fn identity<T>(x: T) -> T { x$T }
    fn main() {
      let increment = (x => x + 1)$((int) => int);
      let data = {"count": [increment(ANSWER)]}$Table<[Number]>;
      let empty = nothing()$[int];
      let mut buffer = b"goo"$bytearray;
      buffer[0] = 71;
      println(empty.len(), []$[str].len(), data$dict<str, [int]>["count"][0]);
      println(identity((1, 2)$(i32, int)).1 + 3n, buffer, ANSWER$int % 5n);
      let bound = 12n;
      let x = 3n;
      assert(x$int < bound >> 1);
      assert(x$int<bound);
      assert((x$int | 4n) == 7n);
      assert((1$(int | None)) is int);
    }
    "#,
    "0 0 43\n5 bytearray(b'Goo') 2\n",
  );
}

#[test]
fn conversions_and_typed_template_arguments_compose() {
  expect(
    r#"
    macro cast<$T>($value) { $value.as::<$T>() }
    macro typed<$T>($value) { $value$$$T }
    macro rows<$T>($arg) { #typed::<[$T]>($arg) }
    macro returns<$T>($f: FunctionDecl) { $f.body$$$T }
    macro after($x) { if false { println(0); } $x }
    #[returns::<int>]
    fn number() -> int { 91 }
    fn main() {
      let row = #rows::<int>([number(), 0]);
      let n = #cast::<int>("42");
      println(#after(row[0]), n.as::<i32>(), n.as::<str>().len());
      assert(n.as::<float>() == float(n));
      assert(n.as::<complex>() == complex(n));
      assert(n.as::<bool>() && !row[1].as::<bool>());
      assert(b"abc".as::<bytes>() == bytes(b"abc"));
      assert(bytearray(b"goo").as::<bytes>() == b"goo");
      assert([65, 66].as::<bytes>() == b"AB");
      assert([].as::<bytes>() == b"");
      assert(range(3).as::<bytes>() == bytes(range(3)));
      let f = #typed::<(int) => int>(x => x + 1);
      println(f(n));
    }
    "#,
    "91 42 2\n43\n",
  );
}
