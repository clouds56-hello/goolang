use goolang::{
  Package,
  ir::{Function, Inst, Op, Program},
};

fn sample() -> Program {
  let pkg = Package::single(include_str!("fixtures/row_callbacks.goo"));
  pkg
    .check()
    .unwrap_or_else(|err| panic!("{}", pkg.render(&err)))
}

fn function<'a>(program: &'a Program, name: &str) -> &'a Function {
  program.functions.iter().find(|f| f.name == name).unwrap()
}

#[derive(Default, Debug)]
struct Costs {
  packs: usize,
  arities: Vec<usize>,
  targets: Vec<usize>,
}

impl Costs {
  fn visit(&mut self, body: &[Inst]) {
    for inst in body {
      match inst {
        Inst::Set(_, Op::Pack(_)) => self.packs += 1,
        Inst::Set(_, Op::Invoke(_, args)) => self.arities.push(args.len()),
        Inst::Set(_, Op::Closure(id, _)) => self.targets.push(*id),
        Inst::If(_, yes, no) => {
          self.visit(yes);
          self.visit(no);
        }
        Inst::Loop(body) => self.visit(body),
        _ => (),
      }
    }
  }
}

#[test]
fn private_callbacks_take_the_components_of_fresh_rows() {
  let program = sample();
  for (name, width) in [
    ("reduce", 3),
    ("nested", 3),
    ("branch", 2),
    ("named_values", 2),
    ("middle", 4),
    ("delayed", 2),
  ] {
    let mut cost = Costs::default();
    cost.visit(&function(&program, name).body);
    assert_eq!(cost.packs, 0, "{name}: {cost:?}");
    assert_eq!(cost.arities, [width], "{name}");
    assert_eq!(cost.targets.len(), 1);
    let target = &program.functions[cost.targets[0]];
    assert!(!target.public);
    assert_eq!(target.params.len(), width);
  }

  // Keep just the inner pair that is returned from the callback.
  let mut partial = Costs::default();
  partial.visit(&function(&program, "partial").body);
  assert_eq!(partial.packs, 1);
  assert_eq!(partial.arities, [2]);
}

#[test]
fn observable_or_shared_tuples_keep_their_original_representation() {
  let program = sample();
  for (name, packs, arities) in [
    ("public_call", 1, vec![1]),
    ("unknown", 1, vec![1]),
    ("capture", 1, vec![1]),
    ("whole", 1, vec![1]),
    ("retained", 1, vec![1]),
    ("shared", 2, vec![1, 1]),
    ("many_sites", 2, vec![1]),
    ("two_uses", 1, vec![1]),
    ("intervening", 1, vec![2]),
    ("constructor", 1, vec![1]),
  ] {
    let mut cost = Costs::default();
    cost.visit(&function(&program, name).body);
    assert_eq!(cost.packs, packs, "{name}: {cost:?}");
    assert_eq!(cost.arities, arities, "{name}");
  }
  assert_eq!(function(&program, "score").params.len(), 1);
  assert_eq!(function(&program, "extra").params.len(), 1);
}

#[test]
fn a_wide_tuple_can_still_be_passed_as_one_value() {
  let values = (1..=64)
    .map(|v| v.to_string())
    .collect::<Vec<_>>()
    .join(", ");
  let types = vec!["i32"; 64].join(", ");
  let pkg = Package::single(format!(
    "pub fn wide() -> i32 {{
      let f = (v: ({types})) => v.0 + v.63;
      f(({values}))
    }}"
  ));
  let program = pkg.check().unwrap();
  let mut cost = Costs::default();
  cost.visit(&function(&program, "wide").body);
  assert_eq!(cost.packs, 1);
  assert_eq!(cost.arities, [1]);
}
