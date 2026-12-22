use super::expect;

#[test]
fn ssa_guide() {
  super::expect_guide(include_str!("../../rfcs/0303-ssa-mir.md"));
}

#[test]
fn block_arguments_and_mutable_snapshots_survive_lowering() {
  expect(
    r#"
    fn pair(x: i32, y: i32) -> i32 { x * 10 + y }

    fn choose(flag: bool, a: i32, b: i32) -> i32 {
      let x = if flag { a } else { b };
      x + 1
    }

    fn main() {
      let mut x = 1;
      let before = () => x;
      let a = pair(x, { x = 2; x });
      let b = pair(x, { x = 3; x });
      let mut y = 5;
      let mut i = 0;
      while i < 5 {
        let old = x;
        x = y;
        y = old;
        i += 1;
      }
      println(a, b, before(), x, y);
      println(choose(true, x, y), choose(false, x, y));
    }
    "#,
    "12 23 1 5 3\n6 4\n",
  );
  expect(include_str!("../../site/examples/ssa.goo"), "25\n");
}

#[test]
fn transparent_projections_can_guard_the_same_storage_as_a_result() {
  expect(
    r#"
    type R = Result<i32, str>;
    #[transparent]
    enum Wrap { Value(R) }
    #[transparent]
    enum Outer { Inside(Wrap) }
    #[transparent]
    enum Flag { Value(bool) }
    fn choose(Flag::Value(flag): Flag, a: Wrap, b: Wrap) -> Wrap {
      if flag { a } else { b }
    }
    fn work(w: Wrap) -> R {
      match w { Wrap::Value(result) => result! + 1 }
    }
    fn project(Outer::Inside(Wrap::Value(result)): Outer) -> R {
      result.map(n => n + 2)
    }
    fn main() {
      let ok = Wrap::Value(Result::Ok(1));
      let failed = Wrap::Value(Result::Err("no"));
      println(work(choose(true, ok, failed)), work(choose(false, ok, failed)));
      println(project(Outer::Inside(ok)), project(Outer::Inside(failed)));
    }
    "#,
    "Result::Ok(2) Result::Err(\"no\")\nResult::Ok(3) Result::Err(\"no\")\n",
  );
}

#[test]
fn nested_cleanup_runs_once_on_each_kind_of_transfer() {
  expect(
    r#"
    fn enter(n: i32) { print(f"+{n}"); }
    fn exit(n: i32) { print(f"-{n}"); }
    fn work(stop: i32) -> i32 {
      let mut n = 0;
      'outer: while n < 4 {
        n += 1;
        with (1) {
          with (2) {
            if n == 1 { continue 'outer; }
            if n == stop { return n; }
            if n == 3 { break 'outer; }
          }
        }
      }
      n + 10
    }
    fn main() {
      println(work(2));
      println(work(4));
    }
    "#,
    "+1+2-2-1+1+2-2-12\n+1+2-2-1+1+2-2-1+1+2-2-113\n",
  );
}

#[test]
fn mutable_result_calls_and_joined_closures_keep_their_targets() {
  expect(
    r#"
    type R = Result<i32, str>;
    fn one() -> R { print("a"); 1 }
    fn two() -> R { print("b"); 2 }
    fn fail() -> R { print("c"); Result::Err("stop") }
    fn run(flag: bool) -> R {
      let mut f = one;
      let x = f()!;
      f = two;
      let y = f()!;
      if flag { f = fail; }
      let saved = f();
      print("d");
      x + y + saved!
    }
    fn main() { println(run(false)); println(run(true)); }
    "#,
    "abbdResult::Ok(5)\nabcdResult::Err(\"stop\")\n",
  );
}
