use super::expect;

#[test]
fn exception_guide() {
  super::expect_guide(include_str!("../../rfcs/0304-runtime-exceptions.md"));
}

#[test]
fn narrower_exceptions_widen_at_value_and_return_boundaries() {
  expect(
    r#"
    fn label(e: Exception) -> str { e.name }
    fn narrow(n: i32) -> Result<i32, str | Exception> {
      (1 / n).#try(ZeroDivisionError)!
    }
    fn wider(n: i32) -> Result<i32, Exception> {
      (1 / n).#try(ValueError | ZeroDivisionError)
    }
    fn tag(e: LookupError | Exception | str) -> str {
      match e {
        e: LookupError => label(e),
        _: Exception => "other",
        text: str => text,
      }
    }
    fn main() {
      if let Result::Err(e) = (1 / 0).#try(ZeroDivisionError) { println(label(e)); }
      println(narrow(0).is_err(), wider(0).is_err());
      if let Result::Err(e) = #try([1][2], IndexError | ValueError) { println(tag(e)); }
    }
    "#,
    "ZeroDivisionError\ntrue true\nIndexError\n",
  );
}

#[test]
fn exception_unions_support_common_properties_and_hierarchy_tests() {
  expect(
    r#"
    type Fault = KeyError | ValueError;
    fn label(e: Fault) -> str {
      assert(e.message == str(e));
      assert(e is Exception);
      if e is LookupError && e is KeyError { return "missing " + e.name; }
      if e is not KeyError { return "invalid " + e.name; }
      "other"
    }
    fn main() {
      let table = {"age": "bad"};
      for key in ["age", "id"] {
        let r = int(table[key]).#try(Fault);
        println(r.map_err(e => e.name));
        println(r.map_err(label));
      }
      let data = b"\xff";
      if let Result::Err(e) = #try(data.decode(), KeyError | ValueError) {
        assert(e is UnicodeError);
        println(e.name, e is KeyError, e is ValueError);
      }
    }
    "#,
    concat!(
      "Result::Err(\"ValueError\")\nResult::Err(\"invalid ValueError\")\n",
      "Result::Err(\"KeyError\")\nResult::Err(\"missing KeyError\")\n",
      "UnicodeDecodeError false true\n",
    ),
  );
}

#[test]
fn common_operations_cross_calls_and_keep_their_normal_success_type() {
  expect(
    r#"
    fn divide(n: i32) -> i32 { 12 / n }
    fn real(n: float) -> float { 3.0 / n }
    fn display<T>(r: Result<T, Exception>) -> str {
      match r {
        Result::Ok(_) => "ok",
        Result::Err(e) => e.name,
      }
    }
    fn main() {
      let table: dict<str, i32> = {"yes": 1};
      let call: (i32) => i32 = divide;
      let i = 5;
      println(display(#try(call(0))), display(real(0.0).#try()));
      println(display(#try(42n / 0n)), display(#try(12 % 0)));
      println(display(table["no"].#try()), display(#try(table["yes"])));
      println(display(#try([1][i])), display(#try((1, 2)[i])));
      println(display(#try("hi"[i])), display(#try(b"abc"[i])));
      println(display(int("bad").#try()), display(#try(assert(false))));
      println(#try(divide(2), ArithmeticError), #try(int("4"), ValueError));
    }
    "#,
    concat!(
      "ZeroDivisionError ZeroDivisionError\nZeroDivisionError ZeroDivisionError\n",
      "KeyError ok\nIndexError IndexError\nIndexError IndexError\n",
      "ValueError AssertionError\nResult::Ok(6) Result::Ok(4)\n"
    ),
  );
}

#[test]
fn selective_filters_distinguish_invalid_values_from_overflow() {
  expect(
    r#"
    fn main() {
      let inf = float("inf");
      let nan = float("nan");
      assert(int(inf).#try(OverflowError).is_err());
      assert(int(nan).#try(ValueError).is_err());
      assert(i32(-inf).#try(OverflowError).is_err());
      assert(round(inf).#try(OverflowError).is_err());
      assert(round(nan).#try(ValueError).is_err());
      assert(inf.as_integer_ratio().#try(OverflowError).is_err());
      assert(nan.as_integer_ratio().#try(ValueError).is_err());
      assert(256.to_bytes(1).#try(OverflowError).is_err());
      assert((-1).to_bytes(2).#try(OverflowError).is_err());
      assert(1.to_bytes(-1).#try(ValueError).is_err());
      assert(1.to_bytes(0).#try(OverflowError).is_err());
      assert(1.to_bytes(2, "bad").#try(ValueError).is_err());
      assert(range(-2147483648, 1).#try(OverflowError).is_err());
      assert(range(0, 3, 0).#try(ValueError).is_err());
      assert(ord("xy").#try(TypeError).is_err());
      assert(chr(-1).#try(ValueError).is_err());
      assert(b"\xff".decode().#try(UnicodeDecodeError).is_err());
      assert(float::fromhex("0x1p+1024").#try(OverflowError).is_err());
      assert(float(2n ** 1030).#try(OverflowError).is_err());
      assert(#try(-2147483648 / -1, OverflowError).is_err());
      assert(#try(-2147483648 % -1).is_ok());
      assert("a".index("b").#try(ValueError).is_err());
      assert([1].index(2).#try(ValueError).is_err());
      assert(i32("4294967296").#try(OverflowError).is_err());
    }
    "#,
    "",
  );
}

#[test]
fn typed_and_qualified_filters_cover_subclasses_and_rethrow_unmatched_errors() {
  expect(
    r#"
    use std::core::try as capture;
    use std::core::ValueError as Invalid;
    type Errors = ArithmeticError | Invalid;
    macro guard($e, $kind) { #try($e, $kind) }
    fn parse(x: str, n: i32) -> Result<int, Errors> {
      #guard(int(x) % int(n), Invalid | ArithmeticError)
    }
    fn show(r: Result<int, Errors>) -> str {
      match r {
        Result::Ok(n) => str(n),
        Result::Err(e: Invalid) => e.name,
        Result::Err(e: ArithmeticError) => e.name,
      }
    }
    fn describe(r: Result<i32, Exception>) -> str {
      match r {
        Result::Ok(_) => "ok",
        Result::Err(e: LookupError) => e.name,
        Result::Err(e) => if e is ZeroDivisionError { "zero" } else { "other" },
      }
    }
    fn main() {
      println(show(parse("x", 1)), show(parse("7", 0)), show(parse("9", 5)));
      let x = #capture((1 / 0).#try(Invalid), ArithmeticError);
      let y = #std::core::try([1][2].#capture(std::core::ValueError));
      println(x.is_err(), y.is_err());
      println(describe(#try([1][2])), describe(#try(1 / 0)), describe(#try(1)));
      println(int("no").#try(Errors).is_err());
    }
    "#,
    "ValueError ZeroDivisionError 4\ntrue true\nIndexError zero ok\ntrue\n",
  );
}

#[test]
fn returning_a_checked_error_and_raising_the_same_exception_stay_distinct() {
  expect(
    r#"
    type Read = Result<i32, Exception>;
    fn read(n: i32) -> Read {
      if n == 0 { return #try(1 / n); }
      Read::Ok(1 / (n - 1))
    }
    fn direct(n: i32) { #try(read(n)!)! }
    fn saved(n: i32) -> Read {
      let saved = #try(read(n)!);
      print("saved ");
      saved!
    }
    fn describe(x: Result<Read, Exception>) -> str {
      match x {
        Result::Ok(Read::Ok(_)) => "ok",
        Result::Ok(Read::Err(e)) => "returned " + e.name,
        Result::Err(e) => "raised " + e.name,
      }
    }
    fn main() {
      for i in [0, 1, 2] {
        let captured = read(i).#try();
        println(describe(captured), captured.flatten().is_err(), direct(i).is_err());
        println(saved(i).is_err());
      }
    }
    "#,
    concat!(
      "returned ZeroDivisionError true true\ntrue\n",
      "raised ZeroDivisionError true true\nsaved true\n",
      "ok false false\nsaved false\n"
    ),
  );
}

#[test]
fn the_same_class_in_a_checked_union_and_a_filter_keeps_its_origin() {
  expect(
    r#"
    type ReadError = str | ValueError;
    type Read = Result<int, ReadError>;
    fn read(path: str) -> Read {
      if path == "" { return Result::Err("empty"); }
      if path == "zero" { return int("zero").#try(ValueError)!; }
      int(path)
    }
    fn propagating(path: str) { #try(read(path)!, ValueError)! }
    fn describe(result: Result<Read, ValueError>) -> str {
      match result {
        Result::Ok(Read::Ok(n)) => str(n),
        Result::Ok(Read::Err(s: str)) => "checked " + s,
        Result::Ok(Read::Err(e: ValueError)) => "checked " + e.name,
        Result::Err(e) => "raised " + e.name,
      }
    }
    fn main() {
      for key in ["", "zero", "many", "42"] {
        let result = read(key).#try(ValueError);
        let flat: Read = result.flatten();
        let forwarded: Read = propagating(key);
        println(describe(result), flat.is_err(), forwarded.is_err());
      }
    }
    "#,
    concat!(
      "checked empty true true\nchecked ValueError true true\n",
      "raised ValueError true true\n42 false false\n",
    ),
  );
}

#[test]
fn capture_leaves_nullable_propagation_and_later_callbacks_outside_its_handler() {
  expect(
    r#"
    fn maybe(n: i32?) -> i32? {
      #try(1 / n!).unwrap_or(42)
    }
    fn checked(n: i32?) -> Result<i32, NoneError | Exception> {
      #try(1 / n!)!
    }
    fn label(n: i32?) -> str {
      match checked(n) {
        Result::Ok(v) => str(v),
        Result::Err(e: NoneError) => e.message,
        Result::Err(e: Exception) => e.name,
      }
    }
    fn main() {
      println(maybe(None), maybe(0), maybe(1));
      println(label(None), label(0), label(1));
      let r = #try(#try(0).map(n => 1 / n), ZeroDivisionError);
      assert(r.is_err());
    }
    "#,
    "None 42 1\nn is None ZeroDivisionError 1\n",
  );
}

#[test]
fn capture_is_inline_and_evaluates_the_protected_receiver_once() {
  expect(
    r#"
    fn run(n: i32) -> i32 {
      let mut total = 0;
      for i in 0..6 {
        let r = #try({
          total += 1;
          if i == n { return 90; }
          if i == 1 { continue; }
          if i == 3 { break; }
          2 / i
        });
        total += r.unwrap_or(10);
      }
      total
    }
    fn receiver(n: i32) -> [i32] { print("receiver "); [3 / n] }
    fn index() -> i32 { print("index "); 2 }
    fn main() {
      println(run(0), run(9));
      println(receiver(0)[index()].#try().is_err());
      println(receiver(1)[index()].#try(IndexError).is_err());
    }
    "#,
    "90 15\nreceiver true\nreceiver index true\n",
  );
}

#[test]
fn a_local_macro_named_try_keeps_its_own_argument_rules() {
  expect(
    r#"
    macro try($expr, $default) { $default }
    fn main() {
      println((1 / 0).#try(5), #try(2, 7), #std::core::try(1 / 0).is_err());
    }
    "#,
    "5 7 true\n",
  );
}
