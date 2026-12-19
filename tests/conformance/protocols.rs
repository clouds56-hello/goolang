use super::expect;

#[test]
fn protocol_guide() {
  super::expect_guide(include_str!("../../rfcs/0151-protocol-methods.md"));
}

#[test]
fn receiver_aliases_share_visibility_precedence_and_type_arguments() {
  expect(
    r#"
    fn main() {
      let scores = Series { data: [4, 6] };
      let count = scores.len;
      let len = (x: Series<i32>) => false;
      println(len(scores), scores.len(), count(), Series::size(scores));
      let iter = (x: Series<i32>) => [0];
      let enter = 0;
      with scores as rows {
        println([x + 1 for x in rows], rows.iter());
      }
      let fallback = iter;
      println(enter, fallback(scores));
    }
    fn exit(x: Series<i32>) { print("wrong"); }
    impl<T> Series<T> {
      #[protocol(len)]
      fn size(self) -> i32 { self.data.len() }
      #[protocol(iter)]
      fn values(self) -> [T] { self.data }
      #[protocol(enter)]
      fn open(self) -> Self { self }
      #[protocol(exit)]
      fn close(self, n: i32 = self.size()) { println("done", n); }
    }
    struct Series<T> { data: [T] }
    "#,
    "2 2 2 2\n[5, 7] [4, 6]\ndone 2\n0 [0]\n",
  );
}

#[test]
fn using_callbacks_in_default_expressions_follow_both_method_names() {
  expect(
    r#"
    enum Stage { Start }
    impl Stage {
      #[protocol(len)]
      fn size(self, using measure: (i32) => i32) -> i32 { measure(3) }
      #[protocol(enter)]
      fn begin(self) -> i32 { 2 }
      #[protocol(exit)]
      fn finish(self, using record: (str) => ()) { record("end"); }
      #[protocol(str)]
      fn str(self) -> str { "start" }
    }
    fn report(s: Stage, measure: (i32) => i32, record: (str) => (),
      count: i32 = len(s), again: i32 = s.size(),
      value: i32 = { let mut v = 0; with s as n { v = n; } v }
    ) { println(str(s), count, again, value); }
    fn main() {
      report(Stage::Start, x => x + 10, label => println(label));
    }
    "#,
    "end\nstart 13 13 2\n",
  );
}
