use super::expect;

#[test]
fn guard_binding_guide() {
  super::expect_guide(include_str!("../../rfcs/0071-match-guard-bindings.md"));
}

#[test]
fn a_failed_guard_skips_the_other_pattern_alternative() {
  expect(
    r#"
    fn odd(x: i32) -> Option<i32> {
      print(x);
      if x % 2 == 1 { Option::Some(x + 10) } else { Option::None }
    }

    fn route(row: (i32, i32)) -> i32 {
      let x = -1;
      let mut runs = 0;
      let result = match row {
        (x, 1) | (2, x) if { runs += 1; x > 0 }
          && let Option::Some(n) = odd(x)
          && let [x, y] = [x, n]
          && y > 12 => x + y,
        (a, b) if a > b && let Option::Some(n) = odd(b) => n,
        _ => x,
      };
      println(" runs", runs, "outer", x);
      result
    }

    fn main() {
      for pair in [(2, 1), (2, 5), (4, 1), (3, 1), (1, 1), (0, 1), (5, 3), (0, 0)] {
        println(route(pair));
      }
    }
    "#,
    concat!(
      "21 runs 1 outer -1\n",
      "11\n",
      "5 runs 1 outer -1\n",
      "20\n",
      "41 runs 1 outer -1\n",
      "11\n",
      "3 runs 1 outer -1\n",
      "16\n",
      "1 runs 1 outer -1\n",
      "-1\n",
      " runs 1 outer -1\n",
      "-1\n",
      "3 runs 0 outer -1\n",
      "13\n",
      " runs 0 outer -1\n",
      "-1\n",
    ),
  );
}

#[test]
fn outer_effects_and_captures_survive_failed_guards() {
  expect(
    r#"
    fn main() {
      let name = "outside";
      let mut sum = 0;
      let mut saved: [() => str] = [];
      for row in [["a", "b"], [], ["c"], ["d", "e"]] {
        let s = match row {
          [name, ..] if let [mut name, tail] = row
            && { saved = saved.append(() => name + tail); name += "!"; sum += 1; name != "d!" }
            && let Option::Some(ch) = tail.get(0) => name + ch,
          [x, ..] => name + "/" + x,
          _ => name,
        };
        println(s);
      }
      println(name, sum, saved[0](), saved[1]());
    }
    "#,
    "a!b\noutside\noutside/c\noutside/d\noutside 2 ab de\n",
  );
}

#[test]
fn typed_patterns_and_union_tests_refine_successful_arms() {
  expect(
    r#"
    type Value = str | i32 | None;
    fn show(v: Option<Value>) -> str {
      match v {
        x if let Option::Some(entry) = x && entry is str && entry.len() > 0 => entry.upper(),
        Option::Some(x) if let n: i32 = x && n >= 0 => str(n),
        Option::Some(x) if let None = x => "null",
        Option::Some(_) => "other",
        Option::None => "absent",
      }
    }
    fn main() {
      let items: [Option<Value>] = [Option::Some("a"), Option::Some(""), Option::Some(3), Option::Some(-5), Option::Some(None), Option::None];
      for row in items { println(show(row)); }
    }
    "#,
    "A\nother\n3\nother\nnull\nabsent\n",
  );
}

#[test]
fn alternatives_pipelines_and_traversals_bind_guard_fields() {
  expect(
    r#"
    enum Event { Text(str), Count(i32), End }
    fn key(x: str) -> [str] { x.split("=") }
    fn parse(e: Event) -> str {
      match e {
        Event::Text(line) if let ["name" | "title", v] = (line |> key())
          && (v == "tea" || v == "cake") => v,
        Event::Text(line) if let [(0, part), ..] = line.split("=").enumerate() => part,
        Event::Count(n) if let 1 | 2 = n => "pair",
        _ => "other",
      }
    }
    fn main() {
      for item in [Event::Text("title=tea"), Event::Text("name=cake"), Event::Text("key=4"), Event::Count(2), Event::End] {
        println(parse(item));
      }
      let s = match [7, 4] {
        xs if let [0, x] | [x, 4] = xs && x > 3 => x,
        _ => -1,
      };
      println(s);
    }
    "#,
    "tea\ncake\nkey\npair\nother\n7\n",
  );
}

#[test]
fn guards_keep_propagation_returns_loop_results_and_tail_calls() {
  expect(
    r#"
    fn filter(value: Result<Option<i32>, str>, flag: bool) -> Result<i32, str> {
      match flag {
        true if let Option::Some(n) = value? && n > 0 => Result::Ok(n),
        _ => Result::Ok(0),
      }
    }
    fn tail(n: i32, acc: i32) -> i32 {
      match n {
        k if k > 0 && let Option::Some(i) = Option::Some(k - 1) => tail(i, acc + 1),
        _ => acc,
      }
    }
    fn jump(n: i32) -> i32 {
      match n {
        k if let [x] = [k] && { if x < 0 { return -1; } x > 0 } => x,
        _ => 0,
      }
    }
    fn main() {
      let inputs: [Result<Option<i32>, str>] = [
        Result::Ok(Option::Some(4)), Result::Ok(Option::None), Result::Err("stop"),
      ];
      for r in inputs { println(filter(r, true), filter(r, false)); }
      println(tail(100000, 0), jump(-2), jump(0), jump(5));
      let result = 'search: loop {
        if false { break []; }
        for row in [[], [1], [3], [5]] {
          match row {
            xs if let [n] = xs
              && { if n < 2 { continue; } true }
              && let [x] = [n]
              && { break 'search [x]; } => println("bad"),
            _ => (),
          }
        }
        break [];
      };
      let another = loop {
        if false { break []; }
        match [4] {
          xs if let [n] = xs => { break [n]; },
          _ => { break []; },
        }
      };
      println(result, another);
    }
    "#,
    concat!(
      "Result::Ok(4) Result::Ok(0)\n",
      "Result::Ok(0) Result::Ok(0)\n",
      "Result::Err(\"stop\") Result::Ok(0)\n",
      "100000 -1 0 5\n",
      "[3] [4]\n",
    ),
  );
}

#[test]
fn default_arguments_and_lambdas_capture_guard_bindings() {
  expect(
    r#"
    fn label(show: str, row: [str], prices: dict<str, i32>, limit: i32,
      chosen: str = match row {
        [name] if let Option::Some(n) = prices.get(name) && n <= limit => show + "/" + name,
        _ => "-",
      }) -> str { chosen }
    fn change(input: [i32], n: i32,
      f: (i32) => i32 = match input {
        xs if let [x] = xs && x > n => a => a + x,
        _ => a => a - n,
      }) -> i32 { f(5) }
    fn main() {
      let prices = {"tea": 4};
      println(label("a", ["tea"], prices, 4), label("b", [], prices, 4));
      println(label("c", ["tea"], prices, 3), label("d", [], {}, 0, "given"));
      println(change([6], 3), change([], 3), change([6], 3, a => 2 * a));
      let callbacks = [match row {
        ns if let [n] = ns && n > 1 => (x: i32) => x + n,
        _ => (x: i32) => x,
      } for row in [[7], [], [9]]];
      println(callbacks[0](1), callbacks[1](1), callbacks[2](1));
    }
    "#,
    "a/tea -\n- given\n11 2 10\n8 1 10\n",
  );
}

#[test]
fn nested_matches_supply_evidence_to_related_literals() {
  expect(
    r#"
    fn pick(row: [i32]) -> [i32] {
      let xs = match row {
        [] => [],
        r if let [x] = r => [x],
        _ => [],
      };
      xs
    }
    fn main() {
      let all = [[], match [1] {
        row if let [n] = row => [n],
        _ => [],
      }];
      let some = [Option::None, match [3] {
        row if let [x] = row && let [y] = [x] => Option::Some(y),
        _ => Option::None,
      }];
      println(pick([7]), pick([]), all, some);
    }
    "#,
    "[7] [] [[], [1]] [Option::None, Option::Some(3)]\n",
  );
}

#[test]
fn previews_narrow_immutable_locals_and_preserve_mutable_unions() {
  expect(
    r#"
    type Value = str | i32;

    fn pick(xs: [Value]) -> [str] {
      let out = match xs {
        [] => [],
        row if let [v] = row && v is str => [v],
        _ => [],
      };
      out
    }

    fn changed(xs: [Value]) -> [Value] {
      let v = "outer";
      let out = match xs {
        [] => [],
        row if let [mut v] = row && v is str && { v = 5; true } => [v],
        _ => [],
      };
      assert(v == "outer");
      out
    }

    fn pairs(xs: [Value]) -> [str] {
      let rows = [[], match xs {
        [v] if v is str && let [name, _] = v.split("/") => [name, v],
        _ => [],
      }];
      rows[1]
    }

    fn main() {
      println(pick(["a"]), pick([4]), changed(["a"]), changed([4]));
      println(pairs(["tea/2"]), pairs([2]));
    }
    "#,
    "[\"a\"] [] [5] []\n[\"tea\", \"tea/2\"] []\n",
  );
}

#[test]
fn plain_boolean_guards_and_while_tests_keep_the_declared_union() {
  expect(
    r#"
    type Value = str | i32;
    fn guarded(x: Value) -> [Value] {
      let out = match x {
        1: i32 => [],
        v if v is str => [v],
        _ => [],
      };
      out
    }
    fn collects(x: Value) -> [Value] {
      let out = 'group: loop {
        if false { break []; }
        while x is str { break 'group [x]; }
        break [];
      };
      out
    }
    fn main() {
      println(guarded("x"), guarded(6));
      println(collects("x"), collects(6));
    }
    "#,
    "[\"x\"] []\n[\"x\"] []\n",
  );
}
