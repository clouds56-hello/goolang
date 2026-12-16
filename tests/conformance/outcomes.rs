use super::{expect, run};

#[test]
fn defaults_guide() {
  super::expect_guide(include_str!("../../rfcs/0040-option-result-defaults.md"));
}

#[test]
fn defaults_supply_context_for_incomplete_constructors_and_lookups() {
  expect(
    r#"
    type Maybe<T> = Option<T>;
    type Checked<T> = Result<T, str>;

    fn or_value<T>(input: Maybe<T>, fallback: T) -> T {
      input |> unwrap_or(fallback)
    }

    fn recover<U, E>(input: Result<U, E>, f: (E) => U) -> U {
      input.unwrap_or_else(f)
    }

    fn main() {
      println(Option::None.unwrap_or(7), Maybe::None |> unwrap_or_else(() => 9));
      println(Result::Err(4).unwrap_or("no"), Checked::Err("oops").unwrap_or_else(e => e));
      println([].first().unwrap_or(42), get_default(), [].get(0).unwrap_or(8));
      let mut data: bytearray = Option::None.unwrap_or(b"goo");
      let mut other: bytearray = Option::Some(b"goo").unwrap_or(b"?");
      data[0] = 71;
      other[1] = 79;
      println(data.decode(), other.decode());
      let none: Checked<[int]> = Maybe::None.ok_or("missing");
      let big: Result<int, bytearray> = Option::Some(1 << 65).ok_or(b"E");
      let small: Result<int, bytearray> | None = Option::None.ok_or_else(() => b"bad");
      println(none, big, small);
      let missing: Maybe<bool> = Maybe::None;
      println(or_value(missing, true), recover(none, e => [e.len().int()]));
      let mixed = Option::Some(Option::<int>::None);
      println(mixed.unwrap_or(Option::Some(5)), mixed.is_some());
    }
    fn get_default() -> int {
      [].last().unwrap_or(1 << 45)
    }
    "#,
    concat!(
      "7 9\n",
      "no oops\n",
      "42 35184372088832 8\n",
      "Goo gOo\n",
      "Result::Err(\"missing\") Result::Ok(36893488147419103232) Result::Err(bytearray(b'bad'))\n",
      "true [7]\n",
      "Option::None true\n",
    ),
  );
}

#[test]
fn default_arguments_are_eager_and_callbacks_are_conditional() {
  expect(
    r#"
    fn read(i: i32) -> Option<i32> { print("r"); [0].get(i) }
    fn value() -> i32 { print("v"); 9 }
    fn make() -> () => i32 { print("m"); () => { print("c"); 7 } }
    fn error() -> str { print("e"); "missing" }
    fn recover() -> (str) => i32 {
      print("f");
      e => { print(e); -1 }
    }
    fn main() {
      for i in 0..2 {
        println(read(i).unwrap_or(value()));
        println(read(i).unwrap_or_else(make()));
        println(unwrap_or_else(ok_or(read(i), error()), recover()));
        println(read(i) |> ok_or_else(error));
      }
      let mut x = Option::Some(3);
      println(x.unwrap_or({ x = Option::None; 9 }), x);
      let expected: Result<i32, str> = Result::Ok(0);
      println(expected.unwrap_or_else(e => [0][1]), expected.err());
      println(Option::Some(false).unwrap_or_else(() => [true][1]));
    }
    "#,
    concat!(
      "rv0\n",
      "rm0\n",
      "ref0\n",
      "rResult::Ok(0)\n",
      "rv9\n",
      "rmc7\n",
      "refmissing-1\n",
      "reResult::Err(\"missing\")\n",
      "3 Option::None\n",
      "0 Option::None\n",
      "false\n",
    ),
  );
}

#[test]
fn named_recovery_functions_and_peer_expressions_supply_evidence() {
  expect(
    r#"
    fn fallback() -> str { "fallback" }
    fn error() -> str { "error" }
    fn identity<T>(x: T) -> T { x }
    fn main() {
      let a = Option::None.unwrap_or_else(fallback);
      let b = Result::Err(5).unwrap_or_else(identity::<i32>);
      let options = [Option::None, Option::Some(7).ok_or_else(error).ok()];
      let results = [Result::Ok(2), Option::Some(3).ok_or("no")];
      println(a, b, options, results);
    }
    "#,
    "fallback 5 [Option::None, Option::Some(7)] [Result::Ok(2), Result::Ok(3)]\n",
  );
}

#[test]
fn presence_is_independent_of_payload_truth() {
  expect(
    r#"
    type Number = Option<i32>;
    type Check<T> = Result<T, str>;

    fn main() {
      let plain: i32 | None = Number::Some(2).unwrap_or(1);
      let choice: i32 | None = Option::None.unwrap_or(3);
      let nothing = Option::Some(None);
      let empty: Check<[i32]> = Option::Some([]).ok_or("empty");
      let none = Number::None;
      let error = none.ok_or("");
      println(plain, choice, nothing.is_some(), nothing.is_none(), nothing.unwrap_or(None));
      println(empty.is_ok(), empty.is_err(), empty.ok(), empty.err(), empty.unwrap_or([1]));
      println(is_some(none), none |> is_none, error |> is_err, is_ok(error), ok(error), err(error));
      let done: Result<None, bool> = nothing.ok_or_else(() => false);
      println(done, done.ok(), done.err());
      let have = Option::Some(0).ok_or_else(() => [true][1]);
      println(have, have.unwrap_or(1), have.is_ok());
      let value: [int] = Option::Some([]).unwrap_or([42]);
      println(value, Option::Some([]).unwrap_or([42]));
    }
    "#,
    concat!(
      "2 3 true false None\n",
      "true false Option::Some([]) Option::None []\n",
      "false true true false Option::None Option::Some(\"\")\n",
      "Result::Ok(None) Option::Some(None) Option::None\n",
      "Result::Ok(0) 0 true\n",
      "[] []\n",
    ),
  );
}

#[test]
fn defaults_preserve_local_function_overload_and_field_resolution() {
  expect(
    r#"
    struct Methods {
      is_some: (str) => str,
      ok_or: () => i32,
    }

    fn fields() -> Methods {
      print("f");
      Methods { is_some: x => x + "!", ok_or: () => 9 }
    }

    fn main() {
      let unwrap_or = (n: i32) => n + 2;
      println(4 |> unwrap_or, unwrap_or(7), fields().is_some("ok"), fields().ok_or());
      println("one" |> is_err, is_err(5), "abc".is_err());
      println([5].last().unwrap_or(7), [1, 2].map(x => x + 1));
    }

    multi fn is_err(n: i32) -> i32 { n * 3 }
    multi fn is_err(s: str) -> str { s.upper() }
    "#,
    "ff6 9 ok! 9\nONE 15 ABC\n5 [2, 3]\n",
  );
}

#[test]
fn eager_defaults_and_selected_callbacks_preserve_faults() {
  for expression in [
    "Option::Some(1).unwrap_or(fault())",
    "Option::Some(1).ok_or(fault())",
    "Option::<i32>::None.unwrap_or_else(fault)",
    "Option::<i32>::None.ok_or_else(fault)",
    "Result::<i32, str>::Err(\"e\").unwrap_or_else(e => fault())",
  ] {
    let src = format!(
      r#"fn fault() -> i32 {{ print("fault"); [1][1] }}
      fn main() {{ let item = {expression}; }}"#
    );
    for (name, out) in ["CPython", "Wasm"].into_iter().zip(run(&src)) {
      assert!(!out.status.success(), "{name} accepted {expression}");
      assert_eq!(out.stdout, b"fault", "{name}: {expression}");
    }
  }
}
