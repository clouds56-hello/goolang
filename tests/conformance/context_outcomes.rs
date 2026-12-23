use super::expect;

#[test]
fn manager_guide() {
  super::expect_guide(include_str!("../../rfcs/0301-context-outcomes.md"));
}

#[test]
fn a_status_distinguishes_checked_failure_from_the_same_exception() {
  expect(
    r#"
    use std::core::Outcome as Exit;
    struct Trace {}
    impl Trace {
      fn enter(self) {}
      #[protocol(exit)]
      fn finish(self, outcome: Exit<Exception>) -> Result<(), str> {
        match outcome {
          Exit::Success => print("success "),
          Exit::Failure(e) => print("checked " + e.name + " "),
          Exit::Exception(e) => Result::Err("raised " + e.name),
        }
      }
    }
    fn read(n: i32) -> Result<i32, str> {
      with (Trace {}) {
        if n == 1 { return #try(1 / (1 - n))!; }
        if n == 2 { return #try(1 / (2 - n)); }
        if n == 3 { #try(1 / (3 - n)) } else { return 4 / n; }
      }
      99
    }
    fn main() {
      for i in 0..5 { println(read(i)); }
    }
    "#,
    concat!(
      "Result::Err(\"raised ZeroDivisionError\")\n",
      "checked ZeroDivisionError Result::Ok(99)\n",
      "checked ZeroDivisionError Result::Ok(99)\n",
      "checked ZeroDivisionError Result::Ok(99)\n",
      "success Result::Ok(1)\n"
    ),
  );
}

#[test]
fn lexical_names_and_qualified_prelude_types_can_coexist() {
  expect(
    r#"
    type Outcome<T> = Result<T, str>;
    struct ValueError { text: str }
    fn enter(n: i32) {}
    fn exit(n: i32, status: std::core::Outcome<str>) -> Result<(), str> {
      match status {
        std::core::Outcome::Success => print("ok "),
        std::core::Outcome::Failure(s) => print(s),
        std::core::Outcome::Exception(e) => print(e.name),
      }
    }
    fn run() -> Outcome<i32> {
      let n = 1;
      with n { int("no"); }
      Outcome::Ok(2)
    }
    fn main() {
      let v = ValueError { text: "local" };
      println(v.text, int("x").#try(std::core::ValueError).is_err());
      println(run());
    }
    "#,
    "local true\nValueErrorResult::Ok(2)\n",
  );
}

#[test]
fn a_result_status_handles_only_representable_exceptions() {
  expect(
    r#"
    struct Recover {}
    impl Recover {
      fn enter(self) {}
      fn exit(self, status: Result<(), str | LookupError | ValueError>) -> Result<(), str> {
        match status {
          Result::Ok(_) => { print("commit "); },
          Result::Err(e: LookupError) => { print("lookup " + e.name + " "); },
          Result::Err(e: ValueError) => { print("value "); },
          Result::Err(text: str) => Result::Err(text),
        }
      }
    }
    fn read(n: i32) -> Result<i32, str> {
      with (Recover {}) {
        if n == 0 { return 1 / n; }
        if n == 1 { return [42][n]; }
        if n == 2 { int("bad"); }
        if n == 3 { return Result::Err("checked"); }
        return n;
      }
      99
    }
    fn main() {
      println(read(0).#try(ZeroDivisionError).is_err());
      for i in 1..5 { println(read(i)); }
    }
    "#,
    concat!(
      "true\nlookup IndexError Result::Ok(99)\nvalue Result::Ok(99)\n",
      "Result::Err(\"checked\")\ncommit Result::Ok(4)\n"
    ),
  );
}

#[test]
fn cleanup_runs_once_even_when_a_hook_interrupts_a_pending_transfer() {
  expect(
    r#"
    struct Scope { tag: str, fail: bool }
    impl Scope {
      fn enter(self) { print(self.tag); }
      fn exit(self) { print(self.tag.upper()); assert(!self.fail); }
    }
    fn enter_scope(n: i32) -> i32 {
      with _ = (Scope { tag: "a", fail: false }), (Scope { tag: "b", fail: n != 0 }) {
        if n == 1 { return 5; }
        if n == 2 { #try({ return 7; }); }
        if n == 3 { return 4 / (3 - n); }
        return 2 / n;
      }
    }
    fn main() {
      for n in 0..4 {
        if let Result::Err(e) = #try(enter_scope(n)) { println(e.name); }
      }
    }
    "#,
    "abBAZeroDivisionError\nabBAAssertionError\nabBAAssertionError\nabBAAssertionError\n",
  );
}

#[test]
fn catching_a_cleanup_exception_cancels_the_interrupted_transfer() {
  expect(
    r#"
    struct Cleanup {}
    impl Cleanup {
      fn enter(self) {}
      fn exit(self) { print("exit "); assert(false); }
    }
    struct Session {}
    impl Session {
      fn enter(self) {}
      fn exit(self, status: Outcome<str>) -> Result<(), str> {
        match status {
          Outcome::Success => print("success "),
          Outcome::Failure(reason) => print(reason),
          Outcome::Exception(e) => print(e.name),
        }
      }
    }
    fn work(mode: i32, result: Result<i32, str>) -> Result<i32, str> {
      for i in 0..1 {
        with (Session {}) {
          let saved = #try({
            with (Cleanup {}) {
              if mode == 0 { return 41; }
              if mode == 1 { break; }
              if mode == 2 { continue; }
              result!;
            }
          }, AssertionError);
          assert(saved.is_err());
        }
        return 42;
      }
      43
    }
    fn main() {
      for mode in 0..4 { println(work(mode, Result::Err("interrupted"))); }
    }
    "#,
    &"exit success Result::Ok(42)\n".repeat(4),
  );
}

#[test]
fn header_lookup_checks_generic_receivers_fields_and_shadowed_callbacks() {
  expect(
    r#"
    struct Guard<E> { code: E }
    impl<E> Guard<E> {
      fn enter(self) -> E { self.code }
      #[protocol(exit)]
      fn close(self, status: Result<(), E>) { status!; }
    }
    fn generic<E>(guard: Guard<E>) {
      let exit = 0;
      with code = guard { Result::Err(code) }
      exit
    }
    struct Pair { enter: () => i32, exit: (Result<(), i32>) => Result<(), str> }
    fn field() {
      let pair = Pair {
        enter: () => 7,
        exit: status => { println(status); Result::Err("field") },
      };
      with v = pair { Result::Err(v) }
      12
    }
    fn local(n: i32, exit: (i32, Result<(), i32>) => Result<(), str>) {
      let enter = (x: i32) => x + 1;
      with exit = n { Result::Err(exit) }
      12
    }
    fn main() {
      println(generic(Guard { code: 4 }), generic(Guard { code: "bad" }));
      println(field());
      println(local(4, (n, status) => { println(n, status); Result::Err("local") }));
    }
    "#,
    concat!(
      "Result::Err(4) Result::Err(\"bad\")\n",
      "Result::Err(7)\nResult::Err(\"field\")\n",
      "4 Result::Err(5)\nResult::Err(\"local\")\n",
    ),
  );
}

#[test]
fn a_break_payload_leaves_the_inner_manager_before_the_loop_reports_it() {
  expect(
    r#"
    struct Guard<E> { item: E }
    impl<E> Guard<E> {
      fn enter(self) {}
      fn exit(self, status: Result<(), E>) -> Result<(), i32> {
        if status.is_ok() { print("ok "); } else { print("err "); }
      }
    }
    struct Maker {}
    impl Maker {
      fn Ok() -> Result<i32, i32> { Result::Err(7) }
    }
    fn direct() -> Result<i32, i32> {
      with (Guard { item: 1 }) { return Maker::Ok(); }
      42
    }
    fn returning() -> Result<i32, i32> {
      with (Guard { item: 1 }) {
        return loop {
          with (Guard { item: "inner" }) { break Result::Err(5); }
        };
      }
      42
    }
    fn run() {
      let outer = Guard { item: 1 };
      let inner = Guard { item: "a" };
      with outer {
        loop {
          with inner { break Result::Err(5); }
        }
      }
      with outer { loop { break Result::Ok("normal"); } }
      3
    }
    fn main() {
      println(run());
      println(direct());
      println(returning());
    }
    "#,
    "ok err ok Result::Ok(3)\nerr Result::Ok(42)\nok err Result::Ok(42)\n",
  );
}

#[test]
fn cleanup_only_managers_forward_tail_failures_but_never_suppress_returns() {
  expect(
    r#"
    struct Close {}
    impl Close {
      fn enter(self) {}
      fn exit(self) { print("close "); }
    }
    fn run(x: Result<i32, str>) {
      with (Close {}) { x }
      9
    }
    fn save(x: Result<i32, str>) {
      with (Close {}) { x; }
      with (Close {}) { 1 }
    }
    fn main() {
      let failure: Result<i32, str> = Result::Err("bad");
      let saved: () = save(failure);
      println(saved);
      println(run(failure));
      println(run(Result::Ok(2)));
    }
    "#,
    "close close None\nclose Result::Err(\"bad\")\nclose Result::Ok(9)\n",
  );
}

#[test]
fn nested_exits_handle_only_the_error_from_the_next_inner_scope() {
  expect(
    r#"
    struct Plain {}
    impl Plain {
      fn enter(self) { print("p"); }
      fn exit(self) { print("P"); }
    }
    struct Inner { fail: bool }
    impl Inner {
      fn enter(self) { print("i"); }
      fn exit(self, status: Result<(), i32>) -> Result<(), str> {
        print("I");
        match status {
          Result::Ok(_) => { if self.fail { return Result::Err("commit"); } },
          Result::Err(0) => (),
          Result::Err(_) => Result::Err("rollback"),
        }
      }
    }
    struct Outer {}
    impl Outer {
      fn enter(self) { print("o"); }
      fn exit(self, status: Result<(), str>) -> Result<(), bool> {
        print("O");
        if let Result::Err(msg) = status {
          print(msg);
          if msg == "rollback" { return Result::Err(false); }
        }
      }
    }
    fn run(item: Result<i32, i32>, fail: bool) {
      with (Outer {}) {
        with _ = (Inner { fail }), (Plain {}) {
          return item;
        }
        print("inside");
      }
      99
    }
    fn main() {
      let a: Result<i32, bool> = run(Result::Ok(4), false);
      println(a);
      println(run(Result::Ok(4), true));
      println(run(Result::Err(0), false));
      println(run(Result::Err(2), false));
    }
    "#,
    concat!(
      "oipPIOResult::Ok(4)\n",
      "oipPIOcommitResult::Ok(99)\n",
      "oipPIinsideOResult::Ok(99)\n",
      "oipPIOrollbackResult::Err(false)\n",
    ),
  );
}

#[test]
fn cleanup_failure_replaces_pending_loop_transfers_and_success_returns() {
  expect(
    r#"
    struct Gate { n: i32, fail: i32 }
    impl Gate {
      fn enter(self) -> i32 { print(self.n); self.n }
      fn exit(self, status: Result<(), str>) -> Result<(), i32> {
        assert(status.is_ok());
        print("!");
        if self.fail == self.n { return Result::Err(self.n); }
      }
    }
    fn observe(n: i32) -> i32 { print("v"); n + 10 }
    fn run(fail: i32) -> Result<i32, i32> {
      let mut n = 0;
      let result = 'row: loop {
        n += 1;
        with v = (Gate { n, fail }) {
          if v == 1 { continue; }
          for j in range(2) {
            if j == 0 { continue; }
            if v == 2 { continue 'row; }
            if v == 3 { break; }
            break 'row observe(v);
          }
          print("b");
        }
      };
      with (Gate { n: 5, fail }) { return observe(result); }
    }
    fn main() {
      for i in range(6) { println(run(i)); }
    }
    "#,
    concat!(
      "1!2!3b!4v!5v!Result::Ok(24)\n",
      "1!Result::Err(1)\n",
      "1!2!Result::Err(2)\n",
      "1!2!3b!Result::Err(3)\n",
      "1!2!3b!4v!Result::Err(4)\n",
      "1!2!3b!4v!5v!Result::Err(5)\n",
    ),
  );
}

#[test]
fn inference_keeps_input_errors_local_and_observes_only_propagated_results() {
  expect(
    r#"
    struct Guard {}
    fn enter(g: Guard) {}
    fn exit(g: Guard, status: Result<(), NoneError>) -> Result<(), str> {
      if let Result::Err(err) = status { return Result::Err(err.message); }
    }
    fn before(n: i32?) { let result = after(n)!; result + 1 }
    fn after(n: i32?) {
      with (Guard {}) {
        let inner = (x: i32?) => x!;
        let saved = inner(None);
        assert(saved.is_err());
        return n! + 1;
      }
      -1
    }
    fn main() {
      let a: Result<i32, str> = before(None);
      println(a, before(0));
      let f = (input: Result<i32, NoneError>) => {
        with (Guard {}) { input }
        "done"
      };
      let b: Result<str, str> = f(Result::Err(NoneError { message: "missing" }));
      println(b, f(Result::Ok(1)));
    }
    "#,
    "Result::Err(\"n is None\") Result::Ok(2)\nResult::Err(\"missing\") Result::Ok(\"done\")\n",
  );
}

#[test]
fn normal_and_failed_tails_are_distinct_even_for_none() {
  expect(
    r#"
    struct Guard {}
    impl Guard {
      fn enter(self) -> i32 { 42 }
      fn exit(self, status: Result<(), ()>) -> Result<(), str> {
        println(status);
      }
    }
    fn check(x: Result<i32, ()>) -> Result<i32, str> {
      let g = Guard {};
      with id = g { id }
      with g { x; }
      with g { x }
      with g { Result::Err(None) }
      with g { Result::Ok(12) }
      with g { if true { x } else { "ok" } }
      with g { return x; }
      10
    }
    fn main() {
      println(check(Result::Err(None)));
      println(check(Result::Ok(3)));
    }
    "#,
    concat!(
      "Result::Ok(None)\nResult::Ok(None)\nResult::Err(None)\nResult::Err(None)\n",
      "Result::Ok(None)\nResult::Err(None)\nResult::Err(None)\nResult::Ok(10)\n",
      "Result::Ok(None)\nResult::Ok(None)\nResult::Ok(None)\nResult::Err(None)\n",
      "Result::Ok(None)\nResult::Ok(None)\nResult::Ok(None)\nResult::Ok(3)\n",
    ),
  );
}
