use super::expect;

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
    fn add(a: int?, b: int?, c: Result<int, bool>) -> Answer {
      checked(a)! + b! + c!
    }
    fn describe(result: Answer) -> str {
      match result {
        Result::Err(_: NoneError) => "none",
        Result::Err(e: str) => e,
        Result::Err(e: bool) => str(e),
        Result::Ok(n) => str(n),
      }
    }
    fn main() {
      let original = Result::<int, bool>::Err(false);
      println(required(None).err() == Some(NoneError {}), required(0).is_ok(), missing().is_err());
      println(maybe(None), maybe(4), describe(widen(None)), describe(widen(8)));
      println(describe(add(None, None, original)), describe(add(1, None, original)));
      println(describe(add(1, 2, original)), describe(add(1, 2, Result::Ok(3))));
    }
    "#,
    "true true true\nNone 5 empty 8\nempty none\nfalse 6\n",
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
