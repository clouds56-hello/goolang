use super::{expect, run};

#[test]
fn tuple_truth_guide() {
  super::expect_guide(include_str!("../../rfcs/0127-tuple-truth.md"));
}

#[test]
fn a_tuple_value_needs_no_conversion_for_its_fields() {
  expect(
    r#"
    type Sample = (str, i32);
    struct Tag {}

    fn present<A, B>(pair: (A, B)) -> bool {
      bool(pair)
    }

    fn main() {
      let sample: Sample = ("", 0);
      let args = (sample,);
      let f: (Sample) => bool = bool;
      let test: ([Sample]) => bool = any;
      let values: [Sample] = [];
      println(f(sample), bool(...args), test(values), values.all());
      println(present(((), Tag {})), present(((x: i32) => x, None)));
      println((false,).bool(), ((),).bool(), (None, "").bool());
      println((sample, sample).any(), [sample].all(), sample.bool());
    }
    "#,
    "true true false true\ntrue true\ntrue true true\ntrue true true\n",
  );
}

#[test]
fn tuple_and_source_evaluation_precede_the_truth_test() {
  expect(
    r#"
    fn mark(n: i32) -> i32 {
      print(n);
      n
    }

    fn early() -> bool {
      bool((mark(7), { return false; }, mark(8)))
    }

    fn main() {
      println(bool((mark(1), mark(2))));
      println([(mark(3),), (mark(4),)].any());
      println(zip(range(mark(0)), [mark(5)]).all());
      println(bool(range(mark(6)).pairwise().take(mark(0))));
      println(early());
      let items = [0, 1, 2].map(x => (mark(x),));
      println(items.all());
    }
    "#,
    "12true\n34true\n05true\n60false\n7false\n012true\n",
  );
}

#[test]
fn predicate_factories_and_visits_keep_their_order() {
  expect(
    r#"
    type Pair = (i32, i32);
    fn test(target: i32) -> (Pair) => bool {
      print(f"<{target}>");
      ((a, b)) => { print(a); b == target }
    }

    fn main() {
      println(range(1).pairwise().all(test(5)));
      println(range(6).pairwise().any(test(3)));
      println(range(6).pairwise().all(test(1)));
      println(zip(["", "ok"], [0, 1]).any(((s, n)) => s.bool() && n.bool()));
    }
    "#,
    "<5>true\n<3>012true\n<1>01false\ntrue\n",
  );
}

#[test]
fn typed_predicates_accept_mixed_and_singleton_rows() {
  expect(
    r#"
    fn main() {
      let rows = [(0, ""), (1, "a")];
      println(rows.filter(bool), rows.take_while(bool), rows.drop_while(bool));
      println(rows.map(bool), rows.any(bool), rows.all(bool));
      println(rows.position(bool), rows.find_first(bool));
      assert([(0, 1)].any());
      println(zip([false]).any(), zip([()]).all(), zip().bool());
      println([false, false].pairwise().map(bool));
      let counts = {"": 0};
      println(counts.any(), counts.items().any(), counts.items().all());
    }
    "#,
    concat!(
      "[(0, \"\"), (1, \"a\")] [(0, \"\"), (1, \"a\")] []\n",
      "[true, true] true true\n",
      "Option::Some(0) Option::Some((0, \"\"))\n",
      "true true false\n",
      "[true]\n",
      "false true true\n",
    ),
  );
}

#[test]
fn built_in_truth_and_a_local_predicate_are_distinct() {
  expect(
    r#"
    fn main() {
      let rows = [(0, 0)];
      let bool = (p: (i32, i32)) => p.0 > 0;
      println(rows.any(), rows.all(), rows.all(bool), rows.any(bool));
      println((0, 0).bool(), bool((0, 0)), rows.map(bool));
    }
    "#,
    "true true false false\nfalse false [false]\n",
  );
}

#[test]
fn direct_truth_checks_large_inputs_without_collecting_rows() {
  expect(
    r#"
    fn main() {
      let n = 2147483647;
      println((0..n).pairwise().any(), (0..n).pairwise().all());
      println(bool(range(n).enumerate()), range(n).reversed().bool());
      println(bool(zip(range(n), range(0))), zip(range(0), range(n)).all());
      println(range(n).step_by(n).pairwise().any(), range(n).drop(n).bool());
      println((0..n).pairwise().all(((a, b)) => a == b));
    }
    "#,
    "true true\ntrue true\nfalse true\nfalse false\nfalse\n",
  );
}

#[test]
fn computed_receivers_keep_methods_and_callable_fields() {
  expect(
    r#"
    struct Record { n: i32 }
    impl Record {
      fn bool(self) -> i32 { self.n }
    }
    struct Handler { bool: () => str }

    fn record() -> Record { Record { n: 7 } }
    fn handler() -> Handler { Handler { bool: () => "field" } }

    fn main() {
      println(record().bool(), bool(record()), handler().bool());
      println((record(),).bool(), [handler()].enumerate().all());
    }
    "#,
    "7 7 field\ntrue true\n",
  );
}

#[test]
fn known_truth_does_not_skip_source_faults() {
  for expression in [
    "bool((1, 5 / zero))",
    "[(5 / zero,)].any()",
    "zip(range(0), [5 / zero]).all()",
    "range(1).enumerate().step_by(zero).all()",
    "bool(range(2).pairwise()[..2])",
    "bool(range(1).reversed().step_by(zero))",
    "bool([].extend(range(4194305)))",
    "bool(range(4194304).scan(0, (a, b) => a + b))",
  ] {
    let src = format!(r#"fn main() {{ let zero = 0; print("start"); println({expression}); }}"#);
    for output in run(&src) {
      assert!(!output.status.success(), "{expression}");
      assert_eq!(output.stdout, b"start", "{expression}");
    }
  }
}
