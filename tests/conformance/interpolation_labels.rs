use super::{expect, run};

#[test]
fn interpolation_label_guide() {
  super::expect_guide(include_str!("../../rfcs/0109-interpolation-labels.md"));
}

#[test]
fn conversions_and_formats_apply_to_the_value_only() {
  expect(
    r#"
    fn main() {
      let name = "café";
      let mut café = "雪";
      let str = 4;
      let repr = "user";
      let ascii = (x: str) => "local";
      println(f"{name=} { name = } {name=:} {name = !r:>9} {name=!s:.2} {name=!a}");
      println(f"{café=!a:>11} {repr=} {str=} {ascii(name)=} {name.ascii()=}");
      let show = () => f"{{{café=}}}";
      café = "changed";
      println(show(), f"{café=:} {café=!s}");
      println(f"{1_000 + 0xF = :06d} {-12=:=+6d} {3.14159=:.2f} {2j=:g}");
      println(f"{[name]=} {[name]=!s:>10} {[name]=:}");
    }
    "#,
    r#"name="café"  name = "café" name=café name =    "café" name=ca name="caf\xe9"
café=   "\u96ea" repr="user" str=4 ascii(name)="local" name.ascii()="local"
{café="雪"} café=changed café=changed
1_000 + 0xF = 001015 -12=-   12 3.14159=3.14 2j=0+2j
[name]=["café"] [name]=  ["café"] [name]=["café"]
"#,
  );
}

#[test]
fn labels_follow_complete_expressions() {
  expect(
    r#"
    fn add(x: i32, y: i32) -> i32 { x + y }
    fn main() {
      let n = 3;
      println(f"{n==3=} {n != 4 =} {1<=n=} {n>=2=} {!false=} {2 << 1=}");
      println(f"{add(y: 2, x: n)=} {[1, 2].map(x => x + n)=}");
      println(f"{ { let mut k = n; k += 1; k } =} { {"a": n}["a"]=}");
      println(f"{if let Option::Some(value) = Option::Some(n) { value } else { 0 }=}");
      println(f"{[k for k in 1..=n]=}");
      println(f"{match n { 3 => "yes", _ => "no" }=}");
      println(f"{[2, 4, 6][0..2]=} {b"\xff"=} {1.e2=:g}");
    }
    "#,
    concat!(
      r#"n==3=true n != 4 =true 1<=n=true n>=2=true !false=true 2 << 1=4"#,
      "\n",
      r#"add(y: 2, x: n)=5 [1, 2].map(x => x + n)=[4, 5]"#,
      "\n",
      r#" { let mut k = n; k += 1; k } =4  {"a": n}["a"]=3"#,
      "\n",
      r#"if let Option::Some(value) = Option::Some(n) { value } else { 0 }=3"#,
      "\n",
      r#"[k for k in 1..=n]=[1, 2, 3]"#,
      "\n",
      r#"match n { 3 => "yes", _ => "no" }="yes""#,
      "\n",
      r#"[2, 4, 6][0..2]=[2, 4] b"\xff"=b'\xff' 1.e2=100"#,
      "\n",
    ),
  );
}

#[test]
fn comments_braces_and_nested_strings_keep_literal_spelling() {
  expect(
    r#"
    fn main() {
      let x = "茶";
      println(f"{{{f"<{x=}>":s}}} {f"[{x=!a}]"=}");
      println(f"{ /* α /* } */ */ (1 + 2) /* = */ = /* : ! */ !s}");
      println(f"{ "\u{96ea}\n\"\\{" = !r} {"{{x}}"=}");
      println(f"{"🌙".isascii()=} {f"{x=}{x=}"=!s}");
    }
    "#,
    concat!(
      r#"{<x="茶">} f"[{x=!a}]"="[x=\"\\u8336\"]""#,
      "\n",
      r#" /* α /* } */ */ (1 + 2) /* = */ = /* : ! */ 3"#,
      "\n",
      r#" "\u{96ea}\n\"\\{" = "雪\n\"\\{" "{{x}}"="{{x}}""#,
      "\n",
      r#""🌙".isascii()=false f"{x=}{x=}"=x="茶"x="茶""#,
      "\n",
    ),
  );
}

#[test]
fn type_angles_and_trailing_equals_keep_separate_roles() {
  expect(
    r#"
    struct Box<T> { item: T }
    fn keep<T>(x: T) -> T { x }
    fn main() {
      let v: Box<i32> | None = Box { item: 42 };
      println(f"{v is Box<i32>=} {v is Box<i32> =} {keep::<str>("葉")=}");
    }
    "#,
    r#"v is Box<i32>=true v is Box<i32> =true keep::<str>("葉")="葉"
"#,
  );
}

#[test]
fn early_exits_and_effects_run_once_in_order() {
  expect(
    r#"
    fn read(n: i32) -> i32 { print(n); n * 10 }
    fn note(value: Option<str>) -> Option<str> {
      Option::Some(f"{read(1)=} {value! =} {read(2)=}")
    }
    fn exit() -> i32 {
      f"{read(3)=}{ { return 7; } =}{read(4)=}"
    }
    fn main() {
      if let Option::Some(msg) = note(Option::Some("tea")) { println(msg); }
      let missing = note(Option::None);
      println(missing, exit());
      println(f"{false && read(8) == 80=} {read(9)=}");
      for i in 0..3 {
        if i == 0 { f"{ { continue; } =}{read(5)=}"; }
        if i == 2 { f"{ { break; } =}{read(6)=}"; }
        println(f"{i=}");
      }
    }
    "#,
    r#"12read(1)=10 value! ="tea" read(2)=20
13Option::None 7
9false && read(8) == 80=false read(9)=90
i=1
"#,
  );
}

#[test]
fn forward_constants_and_runtime_fields_agree() {
  expect(
    r#"
    const LABEL: str = f"{{{A=}}} {A=!s:>6} {A=!a} {A=:} {B + 0x10=:04x} {1!=2=}";
    const SKIPPED: bool = true || f"{1 / 0=}" == "";
    fn main() {
      let value = f"{{{A=}}} {A=!s:>6} {A=!a} {A=:} {B + 0x10=:04x} {1!=2=}";
      println(LABEL, LABEL == value, SKIPPED);
    }
    const B: i32 = 240;
    const A: str = "月";
    "#,
    r#"{A="月"} A=     月 A="\u6708" A=月 B + 0x10=0100 1!=2=true true true
"#,
  );
}

#[test]
fn line_comments_and_crlf_remain_inside_the_label() {
  expect(
    concat!(
      "fn main() {\r\n",
      "  let n = 4;\r\n",
      "  println(f\"{ // } hidden brace\r\n",
      "    n + 1 = // tail\r\n",
      "  !s}\");\r\n",
      "}",
    ),
    " // } hidden brace\r\n    n + 1 = // tail\r\n  5\n",
  );
}

#[test]
fn adjacent_labels_use_one_join_and_count_the_entire_text() {
  let fields = "{42=}".repeat(2048);
  let src = format!("fn main() {{ println(f\"{fields}\".len()); }}");
  expect(&src, "10240\n");
}

#[test]
fn labels_count_against_the_byte_budget_before_evaluating_the_expression() {
  expect(
    r#"
    fn main() {
      let s = "🌙" * 4194303;
      let 月 = "";
      println(f"{s}{月=!s}".len());
    }
    "#,
    "4194305\n",
  );
  // The first field leaves three bytes. The label alone takes four.
  for output in run(
    r#"
    fn x() -> str { println("unexpected"); "" }
    fn main() {
      let s = "🌙" * 4194303 + "a";
      println(f"{s}{x()=!s}");
    }
    "#,
  ) {
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
  }
}
