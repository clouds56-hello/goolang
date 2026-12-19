//! Skip unused entry snapshots and pass the parts of a freshly built tuple
//! straight to a private callback that only reads its fields. Check logical
//! register uses before slot reuse.

use super::{locals, walk};
use crate::{
  ir::{Code, Function, Inst, Op, Program, Reg},
  types::Ty,
};
use std::collections::BTreeMap;

// Bound both the width of a new call and the number of times we inspect
// a nested row. Wider calls keep the original representation.
const MAX_ARGS: usize = 16;
const MAX_PACKS: usize = 8;

pub(super) fn lower(program: &mut Program, references: &[usize]) {
  let functions = &mut program.functions;
  for caller in 0..functions.len() {
    let function = &mut functions[caller];
    let mut sites = Sites::default();
    let (mut packs, mut invokes, mut entries) = (false, false, false);
    walk(&mut function.body, &mut |inst| match inst {
      Inst::Set(_, Op::Pack(_)) => packs = true,
      Inst::Set(_, Op::Entries(goo_runtime::Collection::Dict, _)) => entries = true,
      Inst::Set(_, Op::Invoke(..)) => invokes = true,
      Inst::Set(out, Op::Closure(id, _))
        if references[*id] == 1 && Some(*id) != program.entry && *id != caller =>
      {
        sites.closures.insert(*out, *id);
      }
      _ => (),
    });
    if !entries && (!packs || !invokes || sites.closures.is_empty()) {
      continue;
    }
    sites.mentions.resize(function.locals as usize, 0);
    walk(&mut function.body, &mut |inst| {
      locals::registers(inst, |reg| {
        let count = &mut sites.mentions[*reg as usize];
        *count = count.saturating_add(1);
      });
    });
    let mut body = std::mem::take(&mut function.body);
    sites.rewrite(&mut body, functions);
    functions[caller].body = body;
  }
}

#[derive(Default)]
struct Sites {
  closures: BTreeMap<Reg, usize>,
  // Both the assignment and the read count. A register mentioned exactly
  // twice by a matching producer and consumer cannot be shared or reassigned.
  mentions: Vec<u8>,
}

impl Sites {
  fn rewrite(&self, code: &mut Code, functions: &mut [Function]) {
    let mut out = Vec::with_capacity(code.len());
    for mut inst in std::mem::take(code) {
      match &mut inst {
        Inst::If(_, a, b)
        | Inst::Finally(a, b)
        | Inst::TryPython {
          body: a,
          handler: b,
          ..
        } => {
          self.rewrite(a, functions);
          self.rewrite(b, functions);
        }
        Inst::Loop(inner) | Inst::With(_, _, inner) => self.rewrite(inner, functions),
        // len(d.keys()) needs the original dictionary's length. Only
        // replace an adjacent snapshot whose sole read is this length.
        Inst::Set(_, Op::Length(input))
          if self.mentions[*input as usize] == 2
            && let Some(Inst::Set(rows, Op::Entries(goo_runtime::Collection::Dict, dict))) =
              out.last()
            && rows == input =>
        {
          *input = *dict;
          out.pop();
        }
        Inst::Set(_, Op::Invoke(closure, args))
          if self.mentions[*closure as usize] == 2
            && let Some(&id) = self.closures.get(closure)
            && !functions[id].public =>
        {
          self.forward(&mut out, args, &mut functions[id]);
        }
        _ => (),
      }
      out.push(inst);
    }
    *code = out;
  }

  fn forward(&self, before: &mut Code, args: &mut Vec<Reg>, target: &mut Function) {
    // Adjacency in the same block ensures no field register can change
    // between packing the tuple and using it. Preserve every computation.
    for _ in 0..MAX_PACKS {
      let Some(Inst::Set(packed, Op::Pack(fields))) = before.last() else {
        return;
      };
      if self.mentions[*packed as usize] != 2 || args.len() != target.params.len() {
        return;
      }
      let Some(index) = args.iter().position(|reg| reg == packed) else {
        return;
      };
      if !expand(target, index, fields.len()) {
        return;
      }
      args.splice(index..=index, fields.iter().copied());
      before.pop();
    }
  }
}

fn expand(target: &mut Function, index: usize, width: usize) -> bool {
  let Ty::Tuple(fields) = &target.params[index] else {
    return false;
  };
  if width == 0 || width != fields.len() || target.params.len() - 1 + width > MAX_ARGS {
    return false;
  }

  let input = index as Reg + 1; // register zero holds captures
  let mut uses = Vec::new();
  let mut writes = vec![0u8; target.locals as usize];
  let mut whole = false;
  walk(&mut target.body, &mut |inst| {
    if let Inst::Set(out, op) = inst {
      let count = &mut writes[*out as usize];
      *count = count.saturating_add(1);
      if let Op::Field(base, i) = op
        && *base == input
        && *out as usize > target.params.len()
        && (*i as usize) < width
      {
        uses.push((*out, *i));
        return;
      }
    }
    locals::registers(inst, |reg| whole |= *reg == input);
  });
  if whole || uses.iter().any(|&(reg, _)| writes[reg as usize] != 1) {
    return false;
  }

  // Shift later parameters and temporaries. Every projected value now has
  // an immutable argument slot, including values used in nested closures.
  let shift = width as Reg - 1;
  let mut slots: Vec<_> = (0..target.locals)
    .map(|reg| if reg > input { reg + shift } else { reg })
    .collect();
  for (reg, field) in uses {
    slots[reg as usize] = input + field;
  }
  remove_fields(&mut target.body, input);
  locals::rename(&mut target.body, &slots);
  let Ty::Tuple(fields) = target.params.remove(index) else {
    unreachable!()
  };
  target.params.splice(index..index, fields);
  target.locals += shift;
  true
}

fn remove_fields(code: &mut Code, input: Reg) {
  code.retain_mut(|inst| {
    match inst {
      Inst::Set(_, Op::Field(reg, _)) if *reg == input => return false,
      Inst::If(_, a, b)
      | Inst::Finally(a, b)
      | Inst::TryPython {
        body: a,
        handler: b,
        ..
      } => {
        remove_fields(a, input);
        remove_fields(b, input);
      }
      Inst::Loop(inner) | Inst::With(_, _, inner) => remove_fields(inner, input),
      _ => (),
    }
    true
  });
}
