use super::*;
use crate::{
    ir::{self, Reg},
    syntax::{Binary, Unary},
};
use wasm_encoder::BlockType::Empty;

pub(super) fn function(func: &ir::Function, layout: &Layout, types: &mut Types) -> Function {
    // Immutable aggregates cannot escape a function that returns a scalar.
    // Such calls can reclaim all allocations made since their entry.
    let frame = matches!(func.result, Ty::I32 | Ty::Bool | Ty::Unit).then_some(func.locals);
    let nlocals = func.locals - func.params.len() as u32 - 1 + u32::from(frame.is_some());
    let mut body = Function::new([(nlocals, ValType::I32)]);
    let w = &mut body.instructions();
    if let Some(base) = frame {
        w.global_get(0).local_set(base);
    }
    let mut emitter = Codegen {
        layout,
        types,
        frame,
    };
    emitter.block(w, &func.body, 0);
    // All well-typed paths return explicitly, including both arms of a
    // diverging conditional. The validator still needs a polymorphic tail.
    w.unreachable().end();
    body
}

struct Codegen<'a> {
    layout: &'a Layout,
    types: &'a mut Types,
    frame: Option<Reg>,
}

impl Codegen<'_> {
    fn block(&mut self, w: &mut InstructionSink<'_>, code: &[Inst], depth: u32) {
        for inst in code {
            match inst {
                Inst::Set(dest, op) => {
                    self.expression(w, *dest, op);
                    w.local_set(*dest);
                }
                Inst::If(test, yes, no) => {
                    w.local_get(*test).if_(Empty);
                    self.block(w, yes, depth + 1);
                    if !no.is_empty() {
                        w.else_();
                        self.block(w, no, depth + 1);
                    }
                    w.end();
                }
                Inst::Loop(body) => {
                    // break targets the outer block, continue the inner loop.
                    w.block(Empty).loop_(Empty);
                    self.block(w, body, 0);
                    w.br(0).end().end();
                }
                Inst::Break => {
                    w.br(depth + 1);
                }
                Inst::Continue => {
                    w.br(depth);
                }
                Inst::Return(r) => {
                    if let Some(base) = self.frame {
                        w.local_get(base).global_set(0);
                    }
                    w.local_get(*r).return_();
                }
                Inst::Push(list, item) => {
                    w.local_get(*list)
                        .local_get(*item)
                        .call(self.layout.helpers[&Helper::Push]);
                }
                Inst::Write(s) => {
                    w.local_get(*s).call(self.layout.helpers[&Helper::Write]);
                }
                Inst::Trap(_) => {
                    w.unreachable();
                }
            }
        }
    }

    fn pack(&self, w: &mut InstructionSink<'_>, dest: Reg, tag: Option<i32>, fields: &[Reg]) {
        let offset = u64::from(tag.is_some());
        let words = fields.len() as i32 + offset as i32;
        w.i32_const(4 * words.max(1))
            .call(self.layout.helpers[&Helper::Alloc])
            .local_set(dest);
        if let Some(tag) = tag {
            w.local_get(dest).i32_const(tag).i32_store(WORD);
        }
        for (i, field) in fields.iter().enumerate() {
            w.local_get(dest).local_get(*field).i32_store(MemArg {
                offset: (offset + i as u64) * 4,
                ..WORD
            });
        }
        w.local_get(dest);
    }

    fn expression(&mut self, w: &mut InstructionSink<'_>, dest: Reg, op: &Op) {
        let helpers = &self.layout.helpers;
        match op {
            Op::Unit => {
                w.i32_const(0);
            }
            Op::Int(n) => {
                w.i32_const(*n);
            }
            Op::Bool(b) => {
                w.i32_const(i32::from(*b));
            }
            Op::Str(s) => {
                w.i32_const(self.layout.literals[s]);
            }
            Op::Copy(r) => {
                w.local_get(*r);
            }
            Op::Unary(Unary::Neg, r) => {
                w.i32_const(0).local_get(*r).i32_sub();
            }
            Op::Unary(Unary::Not, r) => {
                w.local_get(*r).i32_eqz();
            }
            Op::Unary(Unary::BitNot, r) => {
                w.local_get(*r).i32_const(-1).i32_xor();
            }
            Op::Binary(op, a, b) => {
                w.local_get(*a).local_get(*b);
                match op {
                    Binary::Add => w.i32_add(),
                    Binary::Sub => w.i32_sub(),
                    Binary::Mul => w.i32_mul(),
                    Binary::Div => w.i32_div_s(),
                    Binary::Rem => w.i32_rem_s(),
                    Binary::BitAnd => w.i32_and(),
                    Binary::BitOr => w.i32_or(),
                    Binary::BitXor => w.i32_xor(),
                    Binary::Shl => w.i32_shl(),
                    Binary::Shr => w.i32_shr_s(),
                    Binary::Eq => w.i32_eq(),
                    Binary::Ne => w.i32_ne(),
                    Binary::Lt => w.i32_lt_s(),
                    Binary::Gt => w.i32_gt_s(),
                    Binary::Le => w.i32_le_s(),
                    Binary::Ge => w.i32_ge_s(),
                    Binary::Pipe | Binary::And | Binary::Or => {
                        unreachable!("desugared in the checker")
                    }
                };
            }
            Op::Call(id, args) => {
                w.i32_const(0);
                for r in args {
                    w.local_get(*r);
                }
                w.call(self.layout.user(*id));
            }
            Op::Closure(id, fields) => self.pack(w, dest, Some(*id as i32), fields),
            Op::Invoke(closure, args) => {
                w.local_get(*closure);
                for r in args {
                    w.local_get(*r);
                }
                w.local_get(*closure)
                    .i32_load(WORD)
                    .call_indirect(0, self.types.id(args.len() + 1, true));
            }
            Op::Pack(fields) => self.pack(w, dest, None, fields),
            Op::Field(r, field) => {
                w.local_get(*r).i32_load(MemArg {
                    offset: *field as u64 * 4,
                    ..WORD
                });
            }
            Op::Length(r) => {
                w.local_get(*r).i32_load(WORD);
            }
            Op::ListWithCapacity(r) => {
                w.local_get(*r).call(helpers[&Helper::List]);
            }
            Op::StrLength(r) => {
                w.local_get(*r).call(helpers[&Helper::StrLength]);
            }
            Op::IntToStr(r) => {
                w.local_get(*r).call(helpers[&Helper::ToStr]);
            }
            Op::ReadScalar(s, cursor) => {
                w.local_get(*s)
                    .i32_const(4)
                    .i32_add()
                    .local_get(*cursor)
                    .i32_add()
                    .call(helpers[&Helper::Scalar]);
            }
            Op::Index(a, b) | Op::StrIndex(a, b) | Op::StrEqual(a, b) | Op::Concat(a, b) => {
                let helper = match op {
                    Op::Index(..) => Helper::Index,
                    Op::StrIndex(..) => Helper::StrIndex,
                    Op::StrEqual(..) => Helper::Equal,
                    _ => Helper::Concat,
                };
                w.local_get(*a).local_get(*b).call(helpers[&helper]);
            }
        }
    }
}
