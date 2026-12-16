use super::expect;

#[test]
fn callback_context_guide() {
  super::expect_guide(include_str!("../../rfcs/0046-callback-context.md"));
}

#[test]
fn generic_calls_retain_known_inputs_and_results() {
  expect(
    r#"
    type Checked<T> = Result<T, str>;

    fn mix<A, B, C>(a: A, f: (A, B) => C, b: B) -> C { f(a, b) }
    fn fixed<A, B>(fallback: B, transform: (A) => B, x: A) -> B { transform(x) }
    fn make<T, U>(v: T, convert: (T) => U) -> U { convert(v) }
    fn source(n: i32) -> Checked<i32> { if n == 0 { Checked::Err("bad") } else { Checked::Ok(n) } }
    fn parse(n: i32) -> Checked<i32> {
      fixed(Checked::<i32>::Ok(4), (x: i32) => {
        let value = source(x)?;
        if value == 1 { return Checked::Ok(9); }
        Checked::Ok(value + 2)
      }, n)
    }
    fn use<A>(x: A) -> A {
      mix(x, (a, b: bool) => if b { a } else { x }, true)
    }
    fn main() {
      println(mix(1, (n, s: str) => n + s.len(), "hi"));
      let f = false;
      println(mix(1, if f {
        (n, s: str) => n - s.len()
      } else {
        (n, s) => n + s.len()
      }, "🍏海"));
      println(mix([3], { let k = 5; (xs, v: [i32]) => append(xs, v.len() + k) }, []));
      println(fixed(0, (n: i32) => { return n + 1; }, 1));
      println(fixed(b"goo", (n: i32) => b"xy", 5));
      println(parse(0), parse(1), parse(7));
      println(use("ok"), use(3n));
      println(make(convert: { let n = 3; v => v.len() * n }, v: "abc"));
      println(7 |> make(if f { x => x - 1 } else { x => x * 3 }));
      println(8.make::<i32, str>({ let label = "n"; x => f"{label}{x}" }));
    }
    "#,
    "3\n3\n[3, 5]\n2\nb'xy'\nResult::Err(\"bad\") Result::Ok(9) Result::Ok(9)\nok 3\n9\n21\nn8\n",
  );
}

#[test]
fn only_the_selected_branch_builds_and_captures_the_callback() {
  expect(
    r#"
    fn announce(s: str) -> bool { print(s); true }
    fn values() -> [i32] { print("V"); [2, 4] }
    fn choose(key: str | None, skip: bool) -> [i32] {
      values().map(if skip {
        print("S");
        return [];
      } else if key is str {
        print("K");
        n => n + key.len()
      } else {
        print("N");
        n => n * n
      })
    }
    fn empty() -> [i32] {
      [].map({ print("E"); (n: i32) => n + 2 })
    }
    fn main() {
      println(choose("Goo", false), choose(None, false), choose(None, true));
      println([1, 2].map({
        let offset = 3;
        if announce("B") { print("Y"); x => x + offset } else { assert(false); x => x }
      }));
      let mut i = 10;
      let rows = [i].map({
        let i = i + 1;
        n => n + i
      });
      let next = [i].map({
        i += 1;
        n => n + i
      });
      println(rows, next, i);
      let pairs = [(1, 2), (3, 5)];
      println(pairs.map(match pairs.first() {
        Option::Some((a, b)) if a == 1 => { print("T"); p => p.0 + p.1 + a + b },
        _ => p => p.1,
      }));
      println([4, 1, 3].sorted_by(if false { x => x } else { x => -x }));
      println([1, 2].map({ let t = "hi"; x => [x].map({ let n = t.len(); y => x * y + n }) }));
      println(Option::Some(7).map({ let k = 5; n => k + n }));
      println(Option::Some(2).and_then(if true { n => Option::Some(n + 1) } else { n => Option::None }));
      println([1, 3].try_fold(0, { let k = 2; (a, n) => Option::Some(a + k * n) }));
      println(empty());
    }
    "#,
    concat!(
      "VKVNVS[5, 7] [4, 16] []\n",
      "BY[4, 5]\n",
      "[21] [21] 11\n",
      "T[6, 11]\n",
      "[4, 3, 1]\n",
      "[[3], [6]]\n",
      "Option::Some(12)\n",
      "Option::Some(3)\n",
      "Option::Some(8)\n",
      "E[]\n",
    ),
  );
}

#[test]
fn later_annotations_and_accumulators_supply_missing_context() {
  expect(
    r#"
    fn pair<A, B, C>(a: A, f: (A, B) => C, b: B) -> C { f(a, b) }
    fn main() {
      println(pair(1, if true { (a, b) => a + b.len() } else { (a, b: str) => a }, "abc"));
      println(pair(6, match 3 {
        3 => { let v = 2; (a, b) => if b { a + v } else { a } },
        _ => (a, b: bool) => a,
      }, true));
      let xs: [int] = [1, 2].fold([], (xs, n) => append(xs, int(n)));
      let ys = [3].fold([], { let d = 1; (xs: [int], n) => append(xs, int(n + d)) });
      println(xs, ys, [].fold([], (items: [str], text: str) => append(items, text)));
      println([1].try_fold(0, { print("N"); (sum, x) => Option::None }));
      println([2].try_fold(1, if true {
        (sum, x) => Result::Err("stop")
      } else {
        (sum, x) => Result::Ok(sum + x)
      }));
      println([2].try_fold(1, match 2 {
        1 => (sum, x) => Option::None,
        _ => (sum, x) => Option::Some(sum + x),
      }));
      println([].map(if true { x => x + 2 } else { (x: i32) => x }));
      println([].map(match false { true => x => x.len(), false => (x: str) => x.len() }));
      println([].zip([5]).map({ print("Z"); (x: (str, i32)) => x.0.len() + x.1 }));
      println([].enumerate().map({ (x: (i32, str)) => x.1 }));
      println([1].map({ n => { print(n); } }).len());
    }
    "#,
    "4\n8\n[1, 2] [4] []\nNOption::None\nResult::Err(\"stop\")\nOption::Some(3)\n[]\n[]\nZ[]\n[]\n11\n",
  );
}
