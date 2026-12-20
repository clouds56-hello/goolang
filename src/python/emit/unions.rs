//! Python sees a plain object. Goo uses a (tag, payload) pair.
//! Check the kind before conversion so a failing check is never
//! mistaken for a request to try a different member.

use super::*;

impl Builder {
  pub(in crate::python) fn union_input(
    &mut self,
    value: Reg,
    members: &[Ty],
    message: &str,
    mut payload: impl FnMut(&mut Self, &Ty),
  ) {
    let done = self.asm.label();
    let mut classes = Vec::new();
    for (index, ty) in members.iter().enumerate() {
      if ty.is_python() {
        classes.push((index, ty));
        continue;
      }
      let next = self.asm.label();
      inputs::test(self, ty, value);
      self.asm.jump(PopJumpIfFalse, next);
      // Payload checks may raise. Keep the stack at the handler's
      // entry depth until they finish, then put the tag under the value.
      payload(self, ty);
      self.int(index as i64);
      self.asm.op(Swap, 2);
      self.asm.jump(JumpForward, done);
      self.asm.mark(next);
    }
    match classes.as_slice() {
      [] => self.raise("$TypeError", message),
      [(index, ty)] => {
        inputs::require(self, ty, value, message);
        self.int(*index as i64);
        self.load(value);
      }
      _ => {
        // Instance checks can have side effects. Save the matching tag
        // instead of repeating a check when extracting the payload.
        let tag = self.code.locals;
        self.code.locals += 1;
        self.int(-1);
        self.asm.op(StoreFast, tag);
        for (index, ty) in classes {
          let next = self.asm.label();
          let first = self.asm.label();
          inputs::test(self, ty, value);
          self.asm.jump(PopJumpIfFalse, next);
          self.load(tag);
          self.int(-1);
          self.asm.op(CompareOp, EQ);
          self.asm.jump(PopJumpIfTrue, first);
          self.raise("$TypeError", "ambiguous Python union member");
          self.asm.mark(first);
          self.int(index as i64);
          self.asm.op(StoreFast, tag);
          self.asm.mark(next);
        }
        let found = self.asm.label();
        self.load(tag);
        self.int(-1);
        self.asm.op(CompareOp, EQ);
        self.asm.jump(PopJumpIfFalse, found);
        self.raise("$TypeError", message);
        self.asm.mark(found);
        self.load(tag);
        self.load(value);
      }
    }
    self.asm.mark(done);
    self.asm.op(BuildTuple, 2);
  }
}
