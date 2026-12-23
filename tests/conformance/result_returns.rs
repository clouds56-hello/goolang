use super::expect;

#[test]
fn propagation_guide() {
  super::expect_guide(include_str!("../../rfcs/0299-failure-propagation.md"));
  super::expect_guide(include_str!("../../rfcs/0302-python-result-propagation.md"));
}

#[test]
fn flatten_joins_one_pair_of_results_and_retags_only_the_active_error() {
  expect(
    r#"
    type Inner = Result<i32, bool | str>;
    type Nested = Result<Inner, i32 | str>;
    type Triple = Result<Result<Inner, str>, str>;
    type Flat = Result<i32, bool | str | i32>;
    fn read(n: i32) -> Nested {
      print("read ");
      match n {
        0 => Nested::Ok(Inner::Ok(7)),
        1 => Nested::Ok(Inner::Err(false)),
        2 => Nested::Ok(Inner::Err("inside")),
        3 => Nested::Err("outside"),
        _ => Nested::Err(n),
      }
    }
    fn combine<T, E>(r: Result<Result<T, E>, E>) -> Result<T, E> { r.flatten() }
    fn show(x: Flat) -> str {
      match x {
        Result::Ok(i) => f"ok {i}",
        Result::Err(b: bool) => str(b),
        Result::Err(s: str) => s,
        Result::Err(i: i32) => f"error {i}",
      }
    }
    fn main() {
      let reduce: (Nested) => Flat = flatten;
      for i in 0..5 { println(show(read(i).flatten())); }
      println(show(reduce(read(2))), show(std::iter::flatten(read(4))));
      let r = Triple::Ok(Result::Ok(Inner::Err("twice")));
      println(combine(r).is_ok(), r.flatten().flatten().is_err());
    }
    "#,
    concat!(
      "read ok 7\nread false\nread inside\nread outside\nread error 4\n",
      "read read inside error 4\ntrue true\n"
    ),
  );
}

#[test]
fn omitted_results_collect_return_and_propagation_paths_in_dependency_order() {
  expect(
    r#"
    fn a(x: i32?, y: Result<i32, bool>) {
      if x.is_none() { return Result::Err("empty"); }
      let z = later(x)!;
      match z {
        0 => Result::Ok(y!),
        1 => y,
        _ => z,
      }
    }
    fn later(x: i32?, by: i32 = 1) { require(x)! - by }
    fn require<T>(x: T?) { x! }
    fn unit(x: i32?) { x!; }
    fn absent() { None! }
    fn describe(value: Result<i32, bool | NoneError | str>) -> str {
      match value {
        Result::Ok(n) => str(n),
        Result::Err(e: str) => e,
        Result::Err(e: bool) => str(e),
        Result::Err(_: NoneError) => "missing",
      }
    }
    fn main() {
      let failure = Result::<i32, bool>::Err(false);
      println(describe(a(None, failure)), describe(a(1, failure)), describe(a(2, failure)));
      println(describe(a(1, Result::Ok(7))), describe(a(5, failure)));
      println(require(Some("value")), later(None).is_err());
      println(unit(2), unit(None).is_err(), absent().err()?.message);
    }
    "#,
    "empty false false\n7 4\nResult::Ok(\"value\") true\nResult::Ok(None) true value is None\n",
  );
}

#[test]
fn inferred_returns_accept_generic_callbacks_and_narrower_aliases() {
  expect(
    r#"
    type Checked<T> = Result<T, str>;
    fn apply(x: i32?) {
      let get: (i32?) => Result<i32, NoneError> = require;
      if x.is_none() { return Checked::Err("missing"); }
      Checked::Ok(get(x)!)
    }
    fn require<T>(x: T?) { x! }
    fn main() {
      let result: Result<i32, str | NoneError> = apply(None);
      println(result.is_err(), apply(0));
    }
    "#,
    "true Result::Ok(0)\n",
  );
}

#[test]
fn inference_stops_at_lambda_boundaries_and_respects_context() {
  expect(
    r#"
    fn outer(x: i32?) {
      let read = (y: i32?) => { if y.is_none() { return Result::Err("bad"); } x! + y! };
      read(3)! + 1
    }
    fn loop_result(x: i32?) {
      loop {
        if x.is_none() { break Result::Err("no"); }
        break x!;
      }
    }
    fn main() {
      let f = (n: Option<i32>) => Option::Some(n!);
      let g: (i32?) => i32? = n => n! + 1;
      println(f(2), f(None).is_err(), g(2), g(None));
      println([1].map({ n => Option::Some(Option::Some(n)!) }));
      println(outer(2), outer(None).is_err(), loop_result(8), loop_result(None).is_err());
    }
    "#,
    "Result::Ok(2) true 3 None\n[Result::Ok(1)]\nResult::Ok(6) true Result::Ok(8) true\n",
  );
}

#[test]
fn successes_are_lifted_at_returns_and_explicit_results_keep_their_tags() {
  expect(
    r#"
    type Reply = Result<str, str>;
    fn choose(i: i32) -> Reply {
      if i < 0 { return "negative"; }
      match i {
        0 => Reply::Err("same"),
        1 => "same",
        2 => Reply::Ok("other"),
        _ => if i == 3 { choose(0) } else { "last" },
      }
    }
    fn nested(r: Reply) -> Result<Reply, str> { r }
    fn tail(flag: bool) -> Result<[int], str> {
      loop {
        if flag { break []; }
        break Result::Err("stop");
      }
    }
    fn action(flag: bool) -> Result<(), str> {
      if flag { return; }
    }
    fn main() {
      for i in -1..5 { println(choose(i)); }
      let saved = choose(0);
      println("continued", saved == choose(1), saved.err());
      println(nested(saved), nested(choose(1)));
      println(tail(true), tail(false), action(true), action(false));
      let label = (x: i32) -> Reply { if x > 0 { "one" } else { Reply::Err("zero") } };
      println(label(1), label(0));
    }
    "#,
    concat!(
      "Result::Ok(\"negative\")\nResult::Err(\"same\")\nResult::Ok(\"same\")\n",
      "Result::Ok(\"other\")\nResult::Err(\"same\")\nResult::Ok(\"last\")\n",
      "continued false same\nResult::Ok(Result::Err(\"same\")) Result::Ok(Result::Ok(\"same\"))\n",
      "Result::Ok([]) Result::Err(\"stop\") Result::Ok(None) Result::Ok(None)\n",
      "Result::Ok(\"one\") Result::Err(\"zero\")\n",
    ),
  );
}

#[test]
fn forwarding_a_narrow_result_through_a_generic_call_widens_only_at_return() {
  expect(
    r#"
    fn keep<T>(x: T) -> T { x }
    fn pass<T, E>(x: Result<T, E>) -> Result<T, E> { x }
    fn implied(input: Result<i32, str>, x: i32?) {
      if x.is_none() { return pass(input); }
      x!
    }
    fn widen(input: Result<i32, str>) -> Result<bool | i32, bool | str> { keep(input) }
    fn make<T>(x: T) -> Result<T, str> { x }
    fn contextual() -> Result<[int], bool | str> { make([]) }
    fn literal() -> Result<int, bool | str> { make(7) }
    fn main() {
      println(implied(Result::Err("err"), None), implied(Result::Ok(1), 0));
      println(widen(Result::Err("err")), widen(Result::Ok(1)));
      println(contextual(), literal());
    }
    "#,
    concat!(
      "Result::Err(\"err\") Result::Ok(0)\n",
      "Result::Err(\"err\") Result::Ok(1)\n",
      "Result::Ok([]) Result::Ok(7)\n",
    ),
  );
}

#[test]
fn propagation_uses_the_signature_and_remaps_wider_error_unions() {
  expect(
    r#"
    type Error = NoneError | str | bool;
    type Answer = Result<int, Error>;
    fn checked(x: int?) -> Result<int, str> { x.ok_or("empty")! }
    fn required(x: int?) -> Result<int, NoneError> { x! }
    fn missing() -> Result<int, NoneError> { None! }
    fn maybe(x: int?) -> int? { x! + 1n }
    fn widen(x: int?) -> Answer { checked(x) }
    fn forward(x: int?) -> Answer { required(x)! }
    fn add(a: int?, b: int?, c: Result<int, bool>) -> Answer {
      checked(a)! + b! + c!
    }
    fn describe(result: Answer) -> str {
      match result {
        Result::Err(e: NoneError) => e.message,
        Result::Err(e: str) => e,
        Result::Err(e: bool) => str(e),
        Result::Ok(n) => str(n),
      }
    }
    fn main() {
      let original = Result::<int, bool>::Err(false);
      let error = NoneError { message: "x is None" };
      println(required(None).err() == Some(error), required(0).is_ok(), missing().is_err());
      println(describe(forward(None)));
      println(maybe(None), maybe(4), describe(widen(None)), describe(widen(8)));
      println(describe(add(None, None, original)), describe(add(1, None, original)));
      println(describe(add(1, 2, original)), describe(add(1, 2, Result::Ok(3))));
    }
    "#,
    "true true true\nx is None\nNone 5 empty 8\nempty b is None\nfalse 6\n",
  );
}

#[test]
fn none_error_identifies_the_first_failed_operand_without_repeating_it() {
  expect(
    r#"
    fn lookup(users: dict<i32, str>, id: i32) { users.get(id)! }
    fn read(n: i32?) -> i32? { print("read "); n }
    fn add(a: i32?, b: i32?) -> Result<i32, NoneError> {
      read(a)! + read(b)!
    }
    fn forward(a: i32?, b: i32?) { add(a, b)! }
    fn main() {
      let saved = lookup({}, 42);
      println(saved.err()?.message);
      println(saved.map_err(e => e.message));
      println(forward(None, None).err()?.message);
      println(forward(0, None).err()?.message);
      println(forward(0, 1));
    }
    "#,
    concat!(
      "users.get(id) is None\nResult::Err(\"users.get(id) is None\")\n",
      "read read(a) is None\nread read read(b) is None\nread read Result::Ok(1)\n",
    ),
  );
}

#[test]
fn none_error_preserves_short_source_spelling_and_omits_complex_snippets() {
  expect(
    &r#"
    struct User { name: str? }
    macro require($arg) { $arg! }
    fn expanded(user: User?) { #require(user) }
    fn label(用户: User?) { f"{用户?.name!!r}" }
    fn multi_line(xs: [str]) {
      xs.get(
        0
      )!
    }
    fn comment(xs: [str]) { xs.get(/* internal note */ 0)! }
    fn long(users: dict<str, str>) { users.get("KEY")! }
    fn main() {
      println(expanded(None).err()?.message);
      println(label(None).err()?.message);
      println(multi_line([]).err()?.message);
      println(comment([]).err()?.message);
      println(long({}).err()?.message);
    }
    "#
    .replace("KEY", &"字".repeat(50)),
    "user is None\n用户?.name is None\nvalue is None\nvalue is None\nvalue is None\n",
  );
}

#[test]
fn stored_errors_continue_and_propagation_runs_cleanup_innermost_first() {
  expect(
    r#"
    fn enter(n: i32) { print("+", n); }
    fn exit(n: i32) { print("-", n); }
    fn value(n: i32?) -> Result<i32, NoneError> { print("read"); n! }
    fn after() -> i32 { print("after"); 1 }
    fn compute(n: i32?) -> Result<i32, str> {
      with (1) {
        let saved = value(n);
        print("saved", saved.is_err());
        with (2) {
          return saved.map_err(e => "missing")! + after();
        }
      }
    }
    fn main() {
      println(compute(None));
      println(compute(0));
    }
    "#,
    "+ 1readsaved true+ 2- 2- 1Result::Err(\"missing\")\n+ 1readsaved false+ 2after- 2- 1Result::Ok(1)\n",
  );
}

#[test]
fn delayed_propagation_preserves_effects_and_allows_earlier_transfers() {
  expect(
    r#"
    fn read(n: i32) -> Result<i32, str> {
      print("read");
      if n < 0 { return Result::Err("negative"); }
      n
    }
    fn delayed(n: i32) -> Result<i32, str> {
      let saved = read(n);
      print(" finished ");
      let content = saved!;
      content + 1
    }
    fn tail(n: i32) -> Result<i32, str> {
      let saved = read(n);
      print(" tail ");
      saved
    }
    fn mapped(n: i32) -> Result<i32, str> {
      let saved = read(n);
      let first = saved.map(x => x + 2);
      let second = first.map(x => x * 2);
      second!
    }
    fn callback() -> (i32) => i32 {
      print(" build ");
      n => n + 1
    }
    fn eager(n: i32) -> Result<i32, str> { read(n).map(callback()) }
    fn choose(n: i32, other: i32) -> Result<i32, str> {
      let saved = read(n);
      if other == 0 { return 8; }
      if other < 0 { return Result::Err("later"); }
      let value = read(other)!;
      let content = saved!;
      assert(saved.is_ok());
      value + content
    }
    fn main() {
      println(delayed(-1));
      println(delayed(41));
      println(tail(-1));
      println(tail(42));
      println(mapped(-1));
      println(mapped(19));
      println(eager(-1));
      println(eager(41));
      println(choose(-1, 0));
      println(choose(-1, -2));
      println(choose(-1, 5));
      println(choose(2, 5));
    }
    "#,
    concat!(
      "read finished Result::Err(\"negative\")\nread finished Result::Ok(42)\n",
      "read tail Result::Err(\"negative\")\nread tail Result::Ok(42)\n",
      "readResult::Err(\"negative\")\nreadResult::Ok(42)\n",
      "read build Result::Err(\"negative\")\nread build Result::Ok(42)\n",
      "readResult::Ok(8)\nreadResult::Err(\"later\")\n",
      "readreadResult::Err(\"negative\")\nreadreadResult::Ok(7)\n",
    ),
  );
}

#[test]
fn first_class_results_keep_their_tags_through_indirect_calls_and_reassignment() {
  expect(
    r#"
    type Check = Result<i32, i32>;
    fn check(n: i32) -> Check {
      if n < 0 { return Result::Err(-n); }
      n
    }
    fn same<T>(v: T) -> T { v }
    fn consume(r: Check) -> i32 {
      match r { Result::Ok(n) => n, Result::Err(e) => -e }
    }
    fn apply<T>(f: (i32) => T, value: i32) -> T { f(value) }
    fn nested(n: i32) -> Result<Check, i32> { Result::Ok(check(n)) }
    fn repeated(n: i32) -> Check {
      let saved = check(n);
      let mut total = 0;
      for i in 0..4 {
        if i == 1 { continue; }
        total += saved!;
      }
      total
    }
    fn swap(flag: bool, offset: i32) -> Check {
      let mut f = check;
      if flag { f = (n: i32) -> Check { check(n + offset) }; }
      f(-1)!
    }
    fn select(n: i32) -> Check {
      let mut result = check(n);
      let saved = result;
      if result.is_err() { result = check(1); }
      let value = result!;
      println(saved, result, value);
      saved
    }
    fn main() {
      let saved = check(-3);
      let get = () => saved;
      println([check(3), saved], consume(get()), same(saved));
      println(nested(-1), nested(1));
      println(repeated(-2), repeated(14));
      println(apply(check, -2), apply(check, 2));
      println(swap(true, 3), swap(false, 3));
      println(select(-4));
      println(select(5));
      let mut previous = check(-1);
      for n in -2..3 {
        let next = check(n);
        if n == 0 { continue; }
        print(consume(previous));
        previous = next;
      }
      println(consume(previous));
    }
    "#,
    concat!(
      "[Result::Ok(3), Result::Err(3)] -3 Result::Err(3)\n",
      "Result::Ok(Result::Err(1)) Result::Ok(Result::Ok(1))\n",
      "Result::Err(2) Result::Ok(42)\n",
      "Result::Err(2) Result::Ok(2)\n",
      "Result::Ok(2) Result::Err(1)\n",
      "Result::Err(4) Result::Ok(1) 1\nResult::Err(4)\n",
      "Result::Ok(5) Result::Ok(5) 5\nResult::Ok(5)\n-1-2-112\n",
    ),
  );
}
