//! Python sees a plain object. Goo uses a (tag, payload) pair.
//! Check the kind before conversion so a failing check is never
//! mistaken for a request to try a different member.

use super::*;

impl Builder {
  // Leave the outer tag and payload on the stack for the common join.
  fn union_tags(&mut self, path: &[usize]) {
    for (depth, &tag) in path.iter().enumerate().rev() {
      self.int(tag as i64);
      self.asm.op(Swap, 2);
      if depth != 0 {
        self.asm.op(BuildTuple, 2);
      }
    }
  }

  pub(in crate::python) fn union_input(
    &mut self,
    value: Reg,
    members: &[Ty],
    message: &str,
    mut payload: impl FnMut(&mut Self, &Ty),
  ) {
    let done = self.asm.label();
    let mut classes = Vec::new();
    let choices = Ty::python_choices(members);
    for (index, (path, ty)) in choices.iter().enumerate() {
      let ty = *ty;
      if ty.python_reference() {
        classes.push((index, ty));
        continue;
      }
      if self.dictionaries.contains(ty) {
        // A matching shared table is already a Goo value. Leave the
        // exact built-in check below for incoming plain dictionaries.
        let plain = self.asm.label();
        inputs::test_exact(self, value, &dictionaries::class_name(ty));
        self.asm.jump(PopJumpIfFalse, plain);
        self.load(value);
        self.union_tags(path);
        self.asm.jump(JumpForward, done);
        self.asm.mark(plain);
      }
      let next = self.asm.label();
      inputs::test(self, ty, value);
      self.asm.jump(PopJumpIfFalse, next);
      // Payload checks may raise. Keep the stack at the handler's
      // entry depth until they finish, then put the tag under the value.
      payload(self, ty);
      self.union_tags(path);
      self.asm.jump(JumpForward, done);
      self.asm.mark(next);
    }
    match classes.as_slice() {
      [] => self.raise("$TypeError", message),
      [(index, ty)] => {
        inputs::require(self, ty, value, message);
        self.load(value);
        self.union_tags(&choices[*index].0);
      }
      _ => {
        // Instance checks can have side effects. Save the matching tag
        // instead of repeating a check when extracting the payload.
        let tag = self.code.locals;
        self.code.locals += 1;
        self.int(-1);
        self.asm.op(StoreFast, tag);
        for &(index, ty) in &classes {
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
        if choices.len() == members.len() {
          self.load(tag);
          self.load(value);
        } else {
          // More than one class may have an instance check. Select
          // the path only after checking for ambiguity across all arms.
          for (index, _) in classes {
            let next = self.asm.label();
            self.load(tag);
            self.int(index as i64);
            self.asm.op(CompareOp, EQ);
            self.asm.jump(PopJumpIfFalse, next);
            self.load(value);
            self.union_tags(&choices[index].0);
            self.asm.jump(JumpForward, done);
            self.asm.mark(next);
          }
          self.raise("$TypeError", message);
        }
      }
    }
    self.asm.mark(done);
    self.asm.op(BuildTuple, 2);
  }
}
