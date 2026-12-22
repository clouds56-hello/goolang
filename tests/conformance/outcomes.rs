use super::{expect, run};

#[test]
fn nullable_guide() {
  super::expect_guide(include_str!("../../rfcs/0298-nullable-values.md"));
}

#[test]
fn safe_access_short_circuits_one_receiver_and_flattens_its_result() {
  expect(
    r#"
    struct Counter { pair: (i32, str)?, n: i32 }
    fn get_counter(enabled: bool) -> Counter? {
      println("get", enabled);
      if enabled { Counter { pair: (5, "value"), n: 0 } } else { None }
    }
    fn next() -> i32 { println("argument"); 3 }
    fn plus(counter: Counter, value: i32) -> i32? { counter.n + value }
    fn main() {
      println(get_counter(false)?.plus(next()), "continued");
      println(get_counter(true)?.plus(next()));
      let c = get_counter(true);
      let empty: Counter? = None;
      println(c?.pair?.1?.upper(), empty?.pair?.1, c?.n);
      let callbacks: [i32?] = [true, false].map(flag => get_counter(flag)?.n);
      println(callbacks);
    }
    "#,
    "get false\nNone continued\nget true\nargument\n3\nget true\nVALUE None 0\nget true\nget false\n[0, None]\n",
  );
}

#[test]
fn presence_tests_accept_the_singleton_and_evaluate_receivers_once() {
  expect(
    r#"
    fn missing() { println("once"); }
    fn main() {
      println(None.is_none(), None.is_some(), ().is_none(), is_none(None));
      println(missing().is_none(), Option::Some(0).is_some(), Option::Some(false).is_none());
      println(Some(None).is_none(), Option::Some(()).is_some(), [None].first().is_none());
    }
    "#,
    "true false true true\nonce\ntrue true false\ntrue false true\n",
  );
}

#[test]
fn singleton_chains_infer_the_same_callbacks_as_qualified_none() {
  expect(
    r#"
    fn increment(n: i32) -> i32 { println("called"); n + 1 }
    fn recover() -> i32? { println("recovered"); 7 }
    fn main() {
      let missing = None;
      println(None.map(increment), missing.map((n: i32) => n + 1));
      println(None.and_then((n: i32) => Some(increment(n))), ().filter((s: str) => true));
      println(missing.or_else(recover), Option::None.or_else(() => Some(8)));
      let fill: int? = None.or_else(() => 9);
      println(fill, Some(None).or_else(() => 0), None.or_else(() => None));
    }
    "#,
    "None None\nNone None\nrecovered\n7 8\n9 0 None\n",
  );
}

#[test]
fn nullable_inference_handles_either_order_and_does_not_test_truth() {
  expect(
    r#"
    fn main() {
      let a = [None, 0, 1];
      let b = [0, None, 2];
      let c = if true { None } else { false };
      let d = match false { true => "", false => None };
      let names = {0: "", 1: None};
      let convert: (i32) => i32? = Some;
      println(a, b, c, d, names, convert(0));
      println([false, true].map(Some), [1].filter_map(x => None), [1].find_map(x => None));
      println([None].try_collect(), [1].try_map(x => None), [1].try_fold(None, (a, x) => None));
      let empty: [i32] = [];
      println(Option::None.is_none(), Some("").is_some(), Some(empty).is_some());
    }
    "#,
    "[None, 0, 1] [0, None, 2] None None {0: \"\", 1: None} 0\n[false, true] [] None\nNone None None\ntrue true true\n",
  );
}

#[test]
fn nullable_layout_reaches_defaults_nested_closures_and_typed_patterns() {
  expect(
    r#"
    fn later<T>(item: T, empty: T? = None) -> (bool) => T? {
      let keep = () => Some(item);
      yes => if yes { keep() } else { empty }
    }
    fn absent<T>(value: T?) -> bool {
      match value {
        n: None => n.is_none(),
        Some(_) => false,
      }
    }
    fn main() {
      let input: str | bool = false;
      let with_null: str | bool | None = false;
      let missing: str | bool | None = None;
      println(later(1)(false), later(input)(true), later(with_null)(true), later(missing)(true));
      println(later(None)(true), later(None)(false), later::<i32?>(None, 4)(false));
      println(absent::<None>(None), absent::<str | bool>(with_null), absent(missing));
      println(absent::<str | bool | None>(missing), absent::<i32?>(0));
    }
    "#,
    "None false false None\nNone None 4\ntrue false true\ntrue false\n",
  );
}

#[test]
fn optional_spelling_and_representation_survive_generic_substitution() {
  expect(
    r#"
    type Maybe<T> = T?;
    fn wrap<T>(value: T) -> Option<T> { value }
    fn head<T>(values: [T]) -> T | None { values.first() }
    fn outer<T>(v: T?) -> Maybe<T> { wrap(v) }
    fn fallback<T>(v: T?, other: T) -> T {
      match v { Some(value) => value, None => other }
    }
    fn guard<T>(v: T?, other: T) -> T {
      if v is None { other } else { v }
    }
    fn main() {
      let a: i32?? = Some(0);
      let b: Option<Maybe<i32>> = None;
      let c: i32 | None = Option::Some(a);
      let d: str | bool | None = false;
      println(a, b, c, a.is_some(), b.is_none());
      println(wrap(a), wrap(b), wrap(0), wrap(None), head([b]), head([None]));
      println(wrap(d), head([d]), head([1]), head::<i32?>([]));
      println(outer(a), outer(b), outer::<i32?>(a), outer::<None>(None));
      println(fallback(a, 4), fallback(b, 4), fallback::<i32?>(a, b), fallback::<None>(None, None));
      println(guard(a, 4), guard(b, 4), guard::<i32?>(a, b), guard::<None>(None, None));
      match d {
        Some(item) => println(item),
        () => println("missing"),
      }
    }
    "#,
    "0 None 0 true true\n0 None 0 None None None\nfalse false 1 None\n0 None 0 None\n0 4 0 None\n0 4 0 None\nfalse\n",
  );
}

#[test]
fn postfix_propagation_precedes_access_and_keeps_prefix_and_format_operators() {
  expect(
    r#"
    fn read(x: Option<(bool, i32)>) -> Option<str> {
      let n = x!.1;
      let flag = !x!.0;
      Option::Some(f"{flag!s} {n != 2} {x!.1!r}")
    }
    fn main() {
      println(read(Option::Some((false, 3))).unwrap_or("missing"));
      println(read(Option::None).is_none());
    }
    "#,
    "true true 3\ntrue\n",
  );
}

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
      input.unwrap_or(fallback)
    }

    fn recover<U, E>(input: Result<U, E>, f: (E) => U) -> U {
      input.unwrap_or_else(f)
    }

    fn main() {
      println(Option::None.unwrap_or(7), Maybe::None.unwrap_or_else(() => 9));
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
      println(mixed.unwrap_or(5), mixed.is_some());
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
      "5 false\n",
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
        println(read(i).ok_or_else(error));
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
      "3 None\n",
      "0 None\n",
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
    "fallback 5 [None, 7] [Result::Ok(2), Result::Ok(3)]\n",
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
      println(is_some(none), none.is_none(), error.is_err(), is_ok(error), ok(error), err(error));
      let done: Result<None, bool> = nothing.ok_or_else(() => false);
      println(done, done.ok(), done.err());
      let have = Option::Some(0).ok_or_else(() => [true][1]);
      println(have, have.unwrap_or(1), have.is_ok());
      let value: [int] = Option::Some([]).unwrap_or([42]);
      println(value, Option::Some([]).unwrap_or([42]));
    }
    "#,
    concat!(
      "2 3 false true None\n",
      "true false [] None []\n",
      "false true true false None \n",
      "Result::Err(false) None false\n",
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
      {
        let unwrap_or = (n: i32) => n + 2;
        println(4.unwrap_or(), unwrap_or(7), fields().is_some("ok"), fields().ok_or());
      };
      println("one".is_err(), is_err(5), "abc".is_err());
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

#[test]
fn chains_guide() {
  super::expect_guide(include_str!("../../rfcs/0041-outcome-chains.md"));
}

#[test]
fn chain_factories_run_in_order_and_callbacks_see_only_active_payloads() {
  expect(
    r#"
    type Checked<T> = Result<T, str>;

    fn read(i: i32) -> Option<i32> { print("r"); [1, 0].get(i) }
    fn positive() -> (i32) => bool { print("p"); n => { print("P"); n > 0 } }
    fn twice() -> (i32) => i32 { print("m"); n => { print("M"); n * 2 } }
    fn boxed() -> (i32) => Checked<i32> {
      print("a");
      n => { print("A"); Checked::Ok(n + 1) }
    }
    fn message() -> (str) => str {
      print("e");
      e => { print("E"); e + "?" }
    }
    fn rescue() -> (str) => Result<i32, bool> {
      print("o");
      e => { print("O"); Result::Ok(e.len()) }
    }

    fn main() {
      for i in 0..3 {
        let outcome = read(i)
          .filter(positive())
          .map(twice())
          .ok_or("no")
          .and_then(boxed())
          .map_err(message())
          .or_else(rescue());
        println(outcome);
      }

      let x = Option::<i32>::None;
      println(x.map(n => [n][1]).filter(n => [true][1]).and_then(n => Option::Some([n][1])));
      println(Option::Some(0).or_else(() => Option::Some([0][1])));
      let pass: Checked<i32> = Checked::Ok(0);
      let fail: Checked<i32> = Checked::Err("");
      println(pass.map_err(e => [e][1]).or_else(e => Checked::<i32>::Err([e][1])));
      println(fail.map(n => [n][1]).and_then(n => Checked::<i32>::Ok([n][1])));
      let mut saved = Option::Some(2);
      let moved = saved.map({ saved = Option::None; (n: i32) => n + 2 });
      println(moved, saved);
    }
    "#,
    concat!(
      "rpPmMaAeoResult::Ok(3)\n",
      "rpPmaeEoOResult::Ok(3)\n",
      "rpmaeEoOResult::Ok(3)\n",
      "None\n",
      "0\n",
      "Result::Ok(0)\n",
      "Result::Err(\"\")\n",
      "4 None\n",
    ),
  );
}

#[test]
fn chains_accept_generic_callbacks_and_context_through_each_call_style() {
  expect(
    r#"
    fn identity<T>(v: T) -> T { v }

    fn flatten<T>(outer: Option<Option<T>>) -> Option<T> {
      outer.and_then(x => Option::Some(identity::<T>(x)))
    }

    fn apply<T, U, E>(v: Result<T, E>, f: (T) => Result<U, E>) -> Result<U, E> {
      and_then(v, f)
    }

    fn main() {
      println([].get(0).unwrap_or(8), unwrap_or(get([], 0), 8), get([], 0).unwrap_or(8));
      let mut a: bytearray = Option::Some(1).map(n => b"goo").unwrap_or(b"");
      let mut b: bytearray = [b"goo"].first().unwrap_or(b"");
      let mut c: bytearray = Option::Some(1).map(n => b"goo").unwrap_or_else(() => b"");
      let mut d: bytearray = [b"goo"].first().or_else(() => Option::Some(b"?")).unwrap_or(b"");
      a[0] = 71;
      b[1] = 79;
      c[2] = 79;
      d[0] = 66;
      println(a.decode(), b.decode(), c.decode(), d.decode());
      let parts = [Option::None, Option::Some(2).map(x => x + 1)];
      println(parts, parts.map(x => x.unwrap_or(1)));
      println(flatten(Option::Some(Option::Some(5))), flatten(Option::Some(Option::<int>::None)));
      let sample = apply(Result::<i32, str>::Ok(2), n => Result::<int, str>::Ok(int(n)));
      println(map_err(sample, e => e.len()).map(n => n + 5n));
      println(filter(Option::Some(0), n => n == 1), or_else(Option::None, () => [0].first()));
    }
    "#,
    concat!(
      "8 8 8\n",
      "Goo gOo goO Boo\n",
      "[None, 3] [1, 3]\n",
      "5 None\n",
      "Result::Ok(7)\n",
      "None 0\n",
    ),
  );
}

#[test]
fn chains_preserve_overloads_local_bindings_callable_fields_and_list_methods() {
  expect(
    r#"
    struct Handlers {
      or_else: (str) => str,
      filter: () => bool,
      map_err: () => i32,
    }

    fn handlers() -> Handlers {
      print("h");
      Handlers { or_else: s => s.upper(), filter: () => true, map_err: () => 5 }
    }

    fn main() {
      {
        let map = (x: i32) => x + 9;
        println(2.map(), handlers().or_else("ok"), handlers().filter(), handlers().map_err());
      };
      println(2.and_then(), and_then("m"), [2, 3].map(x => x * x).filter(x => x > 4));
      println(Option::Some(2).map(x => x * x).filter(x => x > 4));
    }

    multi fn and_then(n: i32) -> i32 { n + 7 }
    multi fn and_then(s: str) -> str { s + s }
    "#,
    "hhh11 OK true 5\n9 mm [9]\nNone\n",
  );
}

#[test]
fn optional_and_result_chains_agree_with_explicit_matches() {
  expect(
    r#"
    type Maybe = Option<i32>;
    type Answer = Result<i32, i32>;

    fn choose(n: i32) -> Maybe {
      if n % 3 == 0 { Maybe::None } else { Maybe::Some(n) }
    }

    fn classify(n: i32) -> Answer {
      if n % 5 == 0 { Answer::Err(n) } else { Answer::Ok(n) }
    }

    fn main() {
      for n in -500..=500 {
        let x = choose(n);
        let y = classify(n);
        let right: Maybe = match x {
          Maybe::None => Maybe::None,
          Maybe::Some(k) => if k < 0 { Maybe::None } else { choose(k + 1) },
        };
        assert(x.filter(k => k >= 0).map(k => k + 1).and_then(choose) == right);
        assert(x.or_else(() => choose(n + 1)) == match x {
          Maybe::None => choose(n + 1),
          Maybe::Some(k) => Maybe::Some(k),
        });
        let normal: Answer = match y {
          Answer::Ok(k) => classify(k + 1),
          Answer::Err(e) => Answer::Err(e * 2),
        };
        let actual = y.map(k => k + 1).map_err(e => e * 2).and_then(classify);
        assert(actual == normal);
        assert(actual.or_else(e => classify(e + 1)) == match normal {
          Answer::Ok(k) => Answer::Ok(k),
          Answer::Err(e) => classify(e + 1),
        });
      }
      println("ok");
    }
    "#,
    "ok\n",
  );
}

#[test]
fn chain_inference_uses_unchanged_payloads_and_scopes_return_to_the_callback() {
  expect(
    r#"
    type Maybe<T> = Option<T>;
    type Checked<T> = Result<T, str>;

    fn add<T>(x: T) -> Maybe<T> { Option::Some(x) }
    fn only(n: i32) -> Checked<i32> {
      if n > 0 { Checked::Ok(n) } else { Checked::Err("negative") }
    }

    fn main() {
      let a = Option::None.map((n: i32) => n + 1);
      let b = Maybe::None.and_then(add::<str>);
      let c = Result::Err("no").map((n: int) => n + 1n);
      let d = Result::Ok(2).and_then(only);
      let e = Result::Ok(5).map_err((msg: str) => msg.len());
      let f = Option::None.or_else(() => Option::Some(7));
      let g = Result::Err("hi").or_else(msg => Result::<i32, bool>::Ok(msg.len()));
      println(a, b, c, d, e, f, g);
      let code = only(3).and_then(n => Result::Ok(n + 4));
      let message = only(-1).or_else(msg => Result::Err(msg.len()));
      println(code, message, message.err());
      let numbers: Option<[int]> = Maybe::None.filter(ns => ns.len() > 0);
      let empty: Option<[int]> | None = Maybe::Some(7).map(x => []);
      let data: Checked<bytearray> = Result::Ok(0).map(n => b"goo");
      let wrong: Result<[int], bytearray> = Result::Err(3).map_err(n => b"!");
      println(numbers, empty, data, wrong);
      let values = [Maybe::None, Maybe::Some(7).map(n => n + 1)];
      let items = [Result::Ok(3), only(-1).map_err(e => e.len())];
      println(values, items, checked_pair([2, 7]), checked_pair([]), checked_pair([0]));
      println(Option::Some(None).map(x => Option::Some(x)));
      println(Option::Some(false).filter(v => !v).or_else(() => Option::None));
    }

    fn checked_pair(xs: [i32]) -> Checked<i32> {
      let input: Checked<i32> = only(2).and_then(n => {
        let item = xs.first().ok_or("missing")!;
        if item == 0 { return Checked::Err("zero"); }
        Checked::Ok(item * n)
      });
      Checked::Ok(input! + 1)
    }
    "#,
    concat!(
      "None None Result::Err(\"no\") Result::Ok(2) Result::Ok(5) 7 Result::Ok(2)\n",
      "Result::Ok(7) Result::Err(8) 8\n",
      "None [] Result::Ok(bytearray(b'goo')) Result::Err(bytearray(b'!'))\n",
      "[None, 8] [Result::Ok(3), Result::Err(8)] Result::Ok(5) Result::Err(\"missing\") Result::Err(\"zero\")\n",
      "None\n",
      "false\n",
    ),
  );
}
