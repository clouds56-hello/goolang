use super::expect;

#[test]
fn guard_guide() {
  super::expect_guide(include_str!("../../rfcs/0232-short-circuit-narrowing.md"));
}

#[test]
fn evaluation_order_negation_and_other_paths() {
  expect(
    r#"
    fn inspect(name: str) -> bool { print(name.len()); name.len() > 1 }
    fn label(name: str | None) -> str {
      if name is not None && inspect(name) { name.upper() }
      else if name is None { "none" }
      else { name }
    }
    fn inverse(name: str | None) -> str {
      if !(name is None || !inspect(name)) { name.upper() }
      else if name is None { "missing" }
      else { name.lower() }
    }
    fn main() {
      let names: [str | None] = [None, "X", "go"];
      for name in names {
        let usable = !(name is None) && (inspect(name) || name.len() == 1);
        println(label(name), inverse(name), usable, name is None || name.len() > 0);
      }
      println([x.upper() for x in names if x is not None && x.len() > 1]);
    }
    "#,
    "none missing false true\n111X x true true\n222GO GO true true\n[\"GO\"]\n",
  );
}

#[test]
fn successive_tag_remapping_repeated_tests_and_multiple_survivors() {
  expect(
    r#"
    type Item = i32 | str | bool | None;
    fn describe(x: Item, suffix: str | None) -> str {
      if x is None || x is bool || x is i32 || suffix is None || suffix.len() == 0 {
        return "skip";
      }
      x.upper() + suffix.lower()
    }
    fn narrow(x: Item) -> str {
      if x is not None && (x is not bool && x is not i32) && x.len() > 1 {
        let read = () => x.upper();
        read()
      } else if x is None { "absent" }
      else if x is bool { str(x) }
      else if x is i32 { str(x + 1) }
      else { x }
    }
    fn repeated(x: Item) -> bool {
      x is None || x is None || x is bool || x is i32 || x is str
    }
    fn survive(x: Item, suffix: str | None) -> str {
      if x is str && suffix is not None && suffix.len() > 0 {
        let x = 3;
        let suffix = 4;
        println(x, suffix);
      } else { return "-"; }
      x.lower() + suffix.upper()
    }
    fn simple(x: str | i32) -> (bool, bool, bool) {
      (x is str || x is i32, x is i32 && x is str, x is not i32 && x is str)
    }
    fn main() {
      let data: [Item] = [true, 6, None, "Tea", "t"];
      for x in data {
        println(describe(x, "AB"), describe(x, None), narrow(x), repeated(x));
      }
      println(survive("UP", "id"), survive(false, "end"));
      println(simple("x"), simple(3));
    }
    "#,
    concat!(
      "skip skip true true\nskip skip 7 true\nskip skip absent true\n",
      "TEAab skip TEA true\nTab skip t true\n3 4\nupID -\n",
      "(true, false, true) (true, false, false)\n",
    ),
  );
}

#[test]
fn lexical_shadowing_and_guarded_loop_exits() {
  expect(
    r#"
    type Name = str | None;
    fn shadow(x: Name) -> str {
      let f = () => x is not None && x.len() > 0;
      if (x is not None && f()) && let [x] = x.split(" ")
        && let [x] = [x.len()] && x > 1 {
        return str(x);
      }
      if x is None { return "-"; }
      x.lower()
    }
    fn guarded(x: Name) -> [Name] {
      let result = match x {
        v if v is not None && v.len() > 0 => [v],
        _ => [],
      };
      result
    }
    fn via_loop(x: Name) -> [str] {
      let result = 'outer: loop {
        if false { break []; }
        while x is not None && { break 'outer [x]; } {}
        break [];
      };
      result
    }
    fn main() {
      let names: [Name] = [None, "", "A", "Bcd"];
      for x in names {
        println(shadow(x), guarded(x), via_loop(x));
        if x is None || x.len() < 2 { continue; }
        println(x.upper());
      }
    }
    "#,
    "- [] []\n [] [\"\"]\na [\"A\"] [\"A\"]\n3 [\"Bcd\"] [\"Bcd\"]\nBCD\n",
  );
}

#[test]
fn related_literals_callbacks_and_overloads() {
  expect(
    r#"
    type Value = i32 | None;
    multi fn pick(x: Value) -> str { "union" }
    multi fn pick(x: i32) -> str { "integer" }
    fn choose(x: Value, flag: bool) -> [i32] {
      let rows = if flag { [] } else {
        if x is None || x < 0 { return []; };
        [x]
      };
      rows
    }
    fn main() {
      let data: [Value] = [None, 4, -1];
      for x in data {
        let names = if x is not None && pick(x) == "integer" { [x] } else { [] };
        let callbacks = [1, 2].map(if x is None || x < 0 { n => n } else { n => n + x });
        let saved = x is not None && pick(x) == "integer";
        println(choose(x, false), names, callbacks, saved, pick(x));
      }
    }
    "#,
    "[] [] [1, 2] false union\n[4] [4] [5, 6] true integer\n[] [-1] [1, 2] true integer\n",
  );
}

#[test]
fn unproved_or_mutable_members_stay_unavailable() {
  for body in [
    "x is None && x.len() > 0;",
    "x is str || x.len() > 0;",
    "if x is None || flag { x.len(); }",
    "if x is not None && flag {} else { x.len(); }",
    "if x is not None && flag { return; } x.len();",
    "if x is not None && flag {} x.len();",
    "if x is None || flag {} else { return; } x.len();",
    "x is not None && x.len() > 0; x.len();",
    "let yes = x is not None; if yes && x.len() > 0 {}",
    "let mut y = x; if y is str && y.len() > 0 {}",
    "let mut y = x; if y is None || flag { return; } y.len();",
    "if (x is not None && flag) && let [x] = [1] { x.len(); }",
    "if (x is not None && flag) && let [v] = [1] {} else { x.len(); }",
    "if (x is not None && flag) && let [v] = [1] {} else { return; } x.len();",
    "if { x is str } && x.len() > 0 {}",
    "if (x is str) == true && x.len() > 0 {}",
    "while x is not None && flag { x.len(); break; }",
    "match x { v if v is not None && flag => { v.len(); }, _ => {} };",
    "if false && x.len() > 0 {}",
  ] {
    let pkg = goolang::Package::single(format!("fn bad(x: str | None, flag: bool) {{ {body} }}"));
    let error = pkg.check().unwrap_err();
    assert!(
      error.message.contains("len") || error.message.contains("sequence"),
      "{body} should reject the length access\n{}",
      pkg.render(&error)
    );
  }
}
