use super::expect;

#[test]
fn private_callbacks_keep_escaping_rows_and_the_original_evaluation_order() {
  expect(
    concat!(
      include_str!("../fixtures/row_callbacks.goo"),
      r#"
      fn main() {
        println(whole(3), retained(3), first(3), partial(3));
        println(public_call(4), unknown(3, score), shared(4), many_sites(3));
        println(two_uses(5, 11), intervening(9), constructor(4));
        println(reduce(6, 2), nested(5), branch(5), named_values(4));
        println(middle(1, 2, 3, 4), select(28));
        let actions = delayed(11, 8);
        let stored = capture(11);
        println(evaluate(actions, 10), actions[3](), stored[6]());
      }
      "#,
    ),
    concat!(
      "[(0, 0), (1, 1), (2, 2)] [(0, 0), (1, 1), (2, 2)] Option::Some((0, 0)) [(0, 0), (1, 1), (2, 2)]\n",
      "[0, 2, 4, 6] [0, 2, 4] [0, 2, 4, 6, 1, 3, 5, 7] [0, 1, 4, 30]\n",
      "5 29 4\n",
      "42 [2, 5, 8, 11, 14] [0, 2, 2, 6, 4] [0, 0, 0, 0]\n",
      "4321 Option::Some(26)\n",
      "38 17 (6, 6)\n",
    ),
  );
}

#[test]
fn discarded_effects_captures_and_early_returns_survive_flattening() {
  expect(
    r#"
    fn mark(v: i32) -> i32 { println(v); v }
    fn outcome(n: i32) -> Result<[i32], str> {
      range(n).zip(range(n)).enumerate().try_map(((i, (a, b))) => {
        if i == 3 { return Result::Err("stop"); }
        Result::Ok(mark(a + b))
      })
    }
    fn main() {
      let mut bias = 7;
      let f = ((x, _): (i32, i32)) => x + bias;
      bias += 2;
      println(f((mark(3), mark(9))), bias);
      println(outcome(5), outcome(2));
      let hits = range(10).zip(range(10)).any(((x, y)) => {
        let mut i = 0;
        while i < x {
          if i + y == 3 { break; }
          i += 1;
        }
        mark(x) == 2 && i == 1
      });
      println(hits);
    }
    "#,
    "3\n9\n10 9\n0\n2\n4\n0\n2\nResult::Err(\"stop\") Result::Ok([0, 2])\n0\n1\n2\ntrue\n",
  );
}

#[test]
fn several_tuple_inputs_and_nested_rows_keep_their_field_numbers() {
  let mut input = String::from("range(5)");
  let mut pattern = String::from("x");
  let mut result = String::from("s + x");
  for i in 1..=12 {
    input.push_str(&format!(".enumerate({i})"));
    pattern = format!("(n{i}, {pattern})");
    result.push_str(&format!(" + n{i}"));
  }
  let source = format!(
    "fn main() {{
      let combine = ((a, b): (i32, i32), (c, d): (i32, i32), e: i32) =>
        a + 10*b + 100*c + 1000*d + 10000*e;
      let last = 5;
      println(combine((1, 2), (3, 4), last));
      let value = {input}.fold(0, (s, {pattern}) => {result});
      println(value);
    }}"
  );
  expect(&source, "54321\n520\n");
}
