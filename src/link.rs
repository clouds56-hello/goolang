//! Assemble just the package functions reachable from entry points and the
//! public interface. Semantic checking has already visited every item.

use crate::ir::{Inst, Op, Program};
mod tail;

fn targets(code: &mut [Inst], visit: &mut impl FnMut(&mut usize)) {
    for inst in code {
        match inst {
            Inst::Set(_, Op::Call(id, _) | Op::Closure(id, _)) => visit(id),
            Inst::If(_, yes, no) => {
                targets(yes, visit);
                targets(no, visit);
            }
            Inst::Loop(body) => targets(body, visit),
            _ => (),
        }
    }
}

pub(crate) fn link(mut program: Program) -> Program {
    let mut work = program
        .functions
        .iter()
        .enumerate()
        .filter(|(id, f)| f.public || Some(*id) == program.entry)
        .map(|(id, _)| id)
        .collect::<Vec<_>>();
    let mut live = vec![false; program.functions.len()];
    while let Some(id) = work.pop() {
        if !live[id] {
            live[id] = true;
            targets(&mut program.functions[id].body, &mut |callee| {
                work.push(*callee)
            });
        }
    }

    // Compact in canonical signature order for deterministic function IDs.
    let mut ids = vec![0; live.len()];
    let mut functions = vec![];
    for (id, function) in program.functions.into_iter().enumerate() {
        if live[id] {
            ids[id] = functions.len();
            functions.push(function);
        }
    }
    for function in &mut functions {
        targets(&mut function.body, &mut |id| *id = ids[*id]);
    }
    let mut linked = Program {
        functions,
        entry: program.entry.map(|id| ids[id]),
    };
    tail::lower(&mut linked);
    linked
}

#[cfg(test)]
mod tests {
    use crate::Package;

    #[test]
    fn follow_calls_and_escaping_closures_and_drop_unreachable_cycles() {
        let p = Package::single(
            "
            fn a() { b(); }
            fn b() { a(); }
            pub fn choose(b: bool) -> (i32) => i32 {
                if b { increment } else { x => x - 1 }
            }
            fn increment(x: i32) -> i32 { x + 1 }
            fn main() { println(choose(true)(1)); }
        ",
        )
        .check()
        .unwrap();
        assert_eq!(p.functions.len(), 4);
        assert_eq!(p.entry, Some(2));
        assert_eq!(p.functions[0].name, "choose");
        assert_eq!(p.functions[1].name, "increment");
    }
}
