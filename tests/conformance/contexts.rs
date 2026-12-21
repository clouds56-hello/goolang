use super::expect;

#[test]
fn core_context_guide() {
  super::expect_guide(include_str!("../../rfcs/0150-core-context-managers.md"));
}

#[test]
fn entry_and_exit_use_one_receiver_and_their_own_default_arguments() {
  expect(
    r#"
    struct Stage { id: i32 }
    fn factory(id: i32) -> Stage { print("f"); Stage { id } }
    fn observe(x: i32) -> i32 { print(x); x }
    impl Stage {
      fn enter(self, n: i32 = observe(self.id)) -> i32 { print("+"); n + 1 }
      fn exit(self, n: i32 = observe(self.id)) { print("-"); }
    }
    fn enter(s: Stage) -> bool { false }
    fn exit(s: Stage) { print("wrong"); }
    fn with(n: i32) -> i32 { n * 10 }
    fn main() {
      let enter = 0;
      let exit = 1;
      with exit = factory(3) { print(exit); }
      println(enter, exit);
      let mut saved = factory(6);
      with n = saved {
        saved = factory(9);
        print(n);
      }
      println(saved.id);
      with _ = (Stage { id: 2 }) { print("body"); }
      with (saved) {}
      with(6);
      println(with(3));
    }
    "#,
    "f3+43-0 1\nf6+f76-9\n2+body2-9+9-30\n",
  );
}

#[test]
fn only_scopes_crossed_by_a_loop_transfer_are_closed() {
  expect(
    r#"
    fn enter(x: i32) -> i32 { print(f"+{x}"); x }
    fn exit(x: i32) { print(f"-{x}"); }
    fn result() -> [str] { print("r"); ["done"] }
    fn main() {
      let answer = 'finish: loop {
        with (0) {
          'row: for row in 1..5 {
            with id = row {
              for j in 0..4 {
                if j == 0 { continue; }
                with (id + 5) {
                  if row == 1 { continue 'row; }
                  if row == 2 { break; }
                  break 'finish result();
                }
              }
              print("b");
            }
          }
        }
      };
      println(answer);
    }
    "#,
    "+0+1+6-6-1+2+7-7b-2+3+8r-8-3-0[\"done\"]\n",
  );
}

#[test]
fn propagation_skips_unentered_scopes_and_leaves_active_ones_in_order() {
  expect(
    r#"
    struct Gate { label: str }
    impl Gate {
      fn enter(self) -> str { print(self.label); self.label }
      fn exit(self) { print(self.label.upper()); }
    }
    fn read(value: Result<Gate, str>, word: Result<str, str>) -> Result<str, str> {
      with first = (Gate { label: "a" }) {
        with second = value? {
          return Result::Ok(first + second + word?);
        }
      }
    }
    fn maybe(opt: Option<i32>) -> Option<i32> {
      with (Gate { label: "c" }) { return Option::Some(10 + opt?); }
    }
    fn main() {
      let ready: Result<Gate, str> = Result::Ok(Gate { label: "b" });
      println(read(Result::Err("setup"), Result::Ok("ok")));
      println(read(ready, Result::Err("body")));
      println(read(ready, Result::Ok("ok")));
      println(maybe(Option::None), maybe(Option::Some(1)));
    }
    "#,
    "aAResult::Err(\"setup\")\nabBAResult::Err(\"body\")\nabBAResult::Ok(\"abok\")\ncCcCOption::None Option::Some(11)\n",
  );
}

#[test]
fn generic_contexts_preview_exit_values_and_capture_the_entry_result() {
  expect(
    r#"
    struct Cell<T> { item: T }
    impl<T> Cell<T> {
      fn enter(self) -> T { self.item }
      fn exit(self) { print("!"); }
    }
    fn apply<S, T>(s: S, enter: (S) => T, exit: (S) => ()) -> T {
      with item = s { return item; }
    }
    fn main() {
      let cell = Cell { item: "active" };
      let items = loop {
        if false { break []; }
        with item = cell { break [item]; }
      };
      println(items);
      let mut read = () => "";
      let item = "outer";
      with item = cell { read = () => item; }
      let mut xs = [""];
      for i in 0..1200 { xs = [str(i)]; }
      println(read(), item, xs[0]);
      println(apply(cell, v => v.item.len(), _ => print("callback")));
    }
    "#,
    "![\"active\"]\n!active outer 1199\ncallback6\n",
  );
}

#[test]
fn implicit_calls_follow_callback_scope_and_initializer_inputs() {
  expect(
    r#"
    struct Pair { enter: () => i32, exit: () => () }
    fn use_default(m: i32, enter: (i32) => i32, exit: (i32) => (), n: i32 = {
      let mut number = 0;
      with x = m { number = x; }
      number
    }) -> i32 { n }
    fn main() {
      let p = Pair { enter: () => 4, exit: () => print("field") };
      with value = p { print(value); }
      let enter = (p: Pair) => p.enter() + 3;
      let mut exit = (p: Pair) => print("old");
      let run = () => { with value = p { print(value); } };
      exit = _ => print("new");
      run();
      with value = p { print(value); }
      println(use_default(5, n => n * 2, n => print(n)));
    }
    "#,
    "4field7old7new510\n",
  );
}

#[test]
fn implicit_methods_in_defaults_can_request_callbacks_from_earlier_parameters() {
  expect(
    r#"
    enum Mode { Train, Eval }
    impl Mode {
      fn enter(self, using describe: (Mode) => str) -> str { describe(self) }
      fn exit(self, using finish: (Mode) => ()) { finish(self); }
    }
    fn observe(
      mode: Mode, describe: (Mode) => str, finish: (Mode) => (),
      observed: str = {
        let mut text = "";
        with label = mode {
          let finish = 12;
          print(finish);
          text = label;
        }
        text
      }
    ) -> str { observed }
    fn main() {
      let describe = (mode: Mode) => if mode == Mode::Train { "train" } else { "eval" };
      let finish = (mode: Mode) => print("done");
      with label = Mode::Train { print(label); }
      println(observe(Mode::Eval, describe, finish));
    }
    "#,
    "traindone12doneeval\n",
  );
}

#[test]
fn a_guard_returning_from_a_context_narrows_the_only_remaining_path() {
  expect(
    r#"
    fn enter(x: i32) { print("begin"); }
    fn exit(x: i32) { print("end"); }
    fn run(value: str | i32) {
      let words = loop {
        if false { break []; }
        if value is i32 { with value { return; } }
        break [value];
      };
      println(words[0].upper());
    }
    fn main() { run(3); run("typed"); }
    "#,
    "beginendTYPED\n",
  );
}

#[test]
fn pending_results_survive_recursive_calls_and_collection_during_exit() {
  expect(
    r#"
    struct Step { name: str }
    impl Step {
      fn enter(self) -> str { self.name + "!" }
      fn exit(self, label: str = self.name.upper()) {
        let mut words = [""];
        for i in 0..1500 { words = [str(i)]; }
        print(label, words[0]);
      }
    }
    fn descend(n: i32) -> [str] {
      with label = (Step { name: f"s{n}" }) {
        if n > 0 { return descend(n - 1); }
        return [label, label + "done"];
      }
    }
    fn main() {
      println(descend(2));
      let read = loop {
        with label = (Step { name: "last" }) { break () => label; }
      };
      println(read());
    }
    "#,
    "S0 1499S1 1499S2 1499[\"s0!\", \"s0!done\"]\nLAST 1499last!\n",
  );
}

#[test]
fn multiple_context_guide() {
  super::expect_guide(include_str!("../../rfcs/0224-multiple-context-managers.md"));
}

#[test]
fn context_bindings_shadow_after_entry_and_distinguish_equality() {
  expect(
    r#"
    fn enter(flag: bool) -> i32 { if flag { 1 } else { 0 } }
    fn exit(flag: bool) { print(if flag { "+" } else { "-" }); }
    fn ready(value: i32) -> bool { value == 1 }
    fn main() {
      let value = 42;
      with value = value == 42, ready(value: value) {
        print(value);
      }
      with _ = (value == 0), value == 42 {
        print(value);
      }
      println(value);
    }
    "#,
    "1++42+-42\n",
  );
}

#[test]
fn a_header_can_shadow_bindings_and_only_unwinds_entered_managers() {
  expect(
    r#"
    fn enter(x: i32) -> i32 { print(f"+{x}"); x }
    fn exit(x: i32) { print(f"-{x}"); }
    fn sum(a: i32, b: i32) -> i32 { a + b }
    fn run(opt: Option<i32>) -> Option<i32> {
      let n = 1;
      with x = n, x = sum(x, opt?), y = (x + 1) {
        return Option::Some(x + y);
      }
    }
    fn main() {
      println(run(Option::None));
      println(run(Option::Some(2)));
      let n = 7;
      let mut saved = () => 0;
      'rows: for i in 1..4 {
        with n = i, j = (n + 4) {
          if i == 1 { continue 'rows; }
          saved = () => n + j;
          break 'rows;
        }
      }
      println(saved(), n);
    }
    "#,
    "+1-1Option::None\n+1+3+4-4-3-1Option::Some(7)\n+1+5-5-1+2+6-6-28 7\n",
  );
}

#[test]
fn a_grouped_manager_template_preserves_argument_hygiene() {
  expect(
    r#"
    fn enter(n: i32) -> i32 { print(n); n }
    fn exit(n: i32) { print(-n); }
    macro next($n) { $n + 1 }
    macro observe($first, $last) {
      with v = $first, w = @next(v), z = $last {
        print(v + w + z);
      }
    }
    fn main() {
      let v = 7;
      @observe(1, v);
      println(v);
    }
    "#,
    "12710-7-2-17\n",
  );
}
