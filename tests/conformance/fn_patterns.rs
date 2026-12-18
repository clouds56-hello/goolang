use super::expect;

#[test]
fn parameter_pattern_guide() {
  super::expect_guide(include_str!("../../rfcs/0132-parameter-patterns.md"));
}

#[test]
fn unit_singleton_and_repeated_discards_each_keep_their_slot() {
  expect(
    r#"
    fn ignore(_: str, (x, _): (i32, i32), _: bool, (): (), (n,): (i32,)) -> i32 {
      x + n
    }
    fn main() { println(ignore("x", (3, 4), true, (), (7,))); }
    "#,
    "10\n",
  );
}

#[test]
fn named_arguments_run_once_before_defaults_in_parameter_order() {
  expect(
    r#"
    fn mark(n: i32) -> i32 { print(n); n }
    fn point(n: i32) -> (i32, i32) { print(n); (n, n + 1) }
    fn total(p @ (x, y): (i32, i32), bonus: i32 = mark(x + y), scale: i32 = mark(2)) -> i32 {
      (x + y + bonus) * scale
    }
    fn main() {
      println(total(scale: mark(3), p: point(1)));
      println(point(2).total());
    }
    "#,
    "31318\n25220\n",
  );
}

#[test]
fn receiver_methods_keep_their_arity_when_saved_or_called_directly() {
  expect(
    r#"
    struct Grid { start: i32 }
    impl Grid {
      fn at(self, (x, y): (i32, i32), scale: i32 = self.start + y) -> i32 {
        self.start + x * scale
      }
    }
    fn main() {
      let grid = Grid { start: 2 };
      let f = grid.at;
      println(grid.at((3, 4)), at(grid, (4, 3)), Grid::at(grid, (2, 3), 8), f((2, 3), 7));
    }
    "#,
    "20 22 18 16\n",
  );
}

#[test]
fn generic_methods_and_associated_functions_accept_tuple_patterns() {
  expect(
    r#"
    struct Boxed<T> { value: T }
    impl<T> Boxed<T> {
      fn map_pair<U>(self, (f, n): ((T) => U, i32)) -> [U] {
        [f(self.value) for _ in 0..n]
      }
      fn from_pair((first, _): (T, T)) -> Self { Self { value: first } }
    }
    fn twice(n: i32) -> i32 { n * 2 }
    fn main() {
      let box = Boxed::from_pair((7, 3));
      println(box.map_pair((twice, 3)));
      println(map_pair(box, ((n: i32) => str(n), 2)));
    }
    "#,
    "[14, 14, 14]\n[\"7\", \"7\"]\n",
  );
}

#[test]
fn overloads_use_whole_input_types_and_outer_labels() {
  expect(
    r#"
    multi fn show((x, y): (i32, i32)) -> i32 { x + y }
    multi fn show(parts @ (key, n): (str, i32)) -> str { f"{key} {n}" }
    fn main() {
      println(show((2, 4)), show(parts: ("part", 7)));
      println([(3, 4), (1, 2)].map(show));
    }
    "#,
    "6 part 7\n[7, 3]\n",
  );
}

#[test]
fn a_default_can_use_several_projections_and_the_same_whole_input() {
  expect(
    r#"
    struct Pair<T> { left: T, right: T }
    type Point = (i32, i32);
    fn sums(points @ Pair { left: both @ (x, y), right: (u, v) }: Pair<Point>,
      shift: i32 = points.left.0 + both.1 + x + y + u + v) -> i32 {
      shift
    }
    fn main() {
      let row = Pair { left: (1, 2), right: (3, 4) };
      println(row.sums(), sums(shift: 7, points: row));
    }
    "#,
    "13 7\n",
  );
}

#[test]
fn later_labels_skip_optional_positional_inputs() {
  expect(
    r#"
    type Point = (i32, i32);
    fn pack(n: i32, (x, y): Point = (n, n + 1), scale: i32 = x * y, add: i32 = x + y) -> i32 {
      scale + add
    }
    fn main() {
      println(pack(3), pack(1, add: 7), pack(7, (4, 6), scale: 2));
      println(pack(...(5, (8, 9)), add: 4));
    }
    "#,
    "19 9 12\n76\n",
  );
}

#[test]
fn a_default_can_use_an_earlier_pattern_binding_as_an_implicit_iterator() {
  expect(
    r#"
    struct Word { text: str }
    fn values<S, T>((input, iter): (S, (S) => [T]), out: [T] = [x for x in input]) -> [T] {
      out
    }
    fn main() {
      let show = (word: Word) => [word.text, word.text];
      println(values((Word { text: "go" }, show)));
    }
    "#,
    "[\"go\", \"go\"]\n",
  );
}

#[test]
fn a_callback_default_captures_projections_of_a_single_argument() {
  expect(
    r#"
    type Expand = (i32) => i32;
    fn run((x, f): (i32, Expand), g: Expand = n => f(n + x)) -> i32 { g(f(x)) }
    fn main() {
      println(run((2, n => n * 3)));
      println(run((2, n => n * 3), n => n + 1));
    }
    "#,
    "24\n7\n",
  );
}

#[test]
fn rest_bindings_keep_their_tuple_or_list_type() {
  expect(
    r#"
    type Event = (i32, str, bool, i32);
    fn split(event @ (id, ..info, count): Event, suffix: str = info.0) -> str {
      assert((id, info.0, info.1, count) == event);
      f"{id} {suffix} {info.1} {count}"
    }
    fn vals([..ns]: [i32], shift: i32 = ns.len()) -> [i32] {
      [n + shift for n in ns]
    }
    fn main() {
      println(split(event: (12, "ok", true, 5)));
      println(vals([]), vals([2, 4]));
    }
    "#,
    "12 ok true 5\n[] [4, 6]\n",
  );
}

#[test]
fn return_in_a_pattern_default_finishes_that_initializer() {
  expect(
    r#"
    fn work((point, scale): ((i32, i32), i32),
      (a, b): (i32, i32) = { if scale == 0 { return point; }; (point.0 * scale, point.1 * scale) },
      result: i32 = a + b) -> i32 { result }
    fn main() { println(work(((3, 4), 2)), work(((5, 6), 0))); }
    "#,
    "14 11\n",
  );
}

#[test]
fn literal_context_flows_to_the_complete_tuple() {
  expect(
    r#"
    fn buffers((head, tail): (bytearray, [bytearray])) -> bytearray {
      let mut data = head;
      data[0] = 71;
      data + tail[0]
    }
    fn main() { println(buffers((b"g", [b"oo"]))); }
    "#,
    "bytearray(b'Goo')\n",
  );
}

#[test]
fn tail_calls_unpack_each_new_input_before_using_the_fields() {
  expect(
    r#"
    fn advance((n, a, b): (i32, i32, i32)) -> i32 {
      if n == 0 { a } else { advance((n - 1, b, a + 1)) }
    }
    fn main() { println(advance((100001, 7, 9))); }
    "#,
    "50009\n",
  );
}

#[test]
fn inputs_and_projections_stay_separate_in_wide_default_calls() {
  let fields: Vec<_> = (0..1000)
    .map(|i| format!("(x{i}, y{i}): (i32, i32)"))
    .collect();
  let args: Vec<_> = (0..1000).map(|i| format!("({i}, 1)")).collect();
  let terms: Vec<_> = (0..1000).map(|i| format!("x{i} + y{i}")).collect();
  expect(
    &format!(
      r#"
      fn total({}, n: i32 = [{}].sum()) -> i32 {{ n + x999 + y0 }}
      fn main() {{ println(total({})); }}
      "#,
      fields.join(", "),
      terms.join(", "),
      args.join(", "),
    ),
    "501500\n",
  );
}
