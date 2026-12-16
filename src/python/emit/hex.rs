//! Use native hexadecimal operations. Compute the formatted length in
//! Python integers so that even the minimum i32 has a positive magnitude.

use super::*;
use goo_runtime::{Hex, HexOutput};

const MAX_BYTES: i64 = goo_runtime::MAX_SCALAR_BYTES as i64;
const TEXT_CHECK: &str = "$check_hex_text";
const BINARY_CHECK: &str = "$check_hex_bytes";

impl Builder {
  pub(super) fn hex(&mut self, spec: Hex, args: &[Reg], dest: Reg) {
    if spec.output == HexOutput::Text {
      return self.format_hex(spec.source, args);
    }

    let mut data = args[0];
    if spec.source == TextSource::View {
      // Native fromhex requires a contiguous buffer, including on 3.14.
      self.sequence(Sequence::ViewBytes, args, dest);
      self.asm.op(StoreFast, dest);
      data = dest;
    }
    let text = spec.source == TextSource::Str;
    let fits = self.asm.label();
    self.hex_length(data, false);
    self.int(2 * MAX_BYTES);
    self.asm.op(CompareOp, GT);
    self.asm.jump(PopJumpIfFalse, fits);
    self.global(if text { TEXT_CHECK } else { BINARY_CHECK }, true);
    self.load(data);
    self.asm.op(Call, 1);
    self.asm.op(PopTop, 0);
    self.asm.mark(fits);

    self.callable(|f| {
      f.global(
        if spec.output == HexOutput::Bytes {
          "$bytes"
        } else {
          "$bytearray"
        },
        false,
      );
      f.attr("fromhex");
    });
    if text || self.asm.version == Version::Py314 {
      self.load(data);
    } else {
      self.callable(|f| {
        f.load(data);
        f.attr("decode");
      });
      self.text("ascii");
      self.asm.op(Call, 1);
    }
    self.asm.op(Call, 1);
  }

  fn hex_length(&mut self, data: Reg, view: bool) {
    if view {
      self.load(data);
      self.attr("nbytes");
    } else {
      self.global("$len", true);
      self.load(data);
      self.asm.op(Call, 1);
    }
  }

  pub(super) fn format_hex(&mut self, source: TextSource, args: &[Reg]) {
    let data = args[0];
    let view = source == TextSource::View;
    self.hex_length(data, view);
    self.at_most(MAX_BYTES / 2);
    if let [_, _, group] = *args {
      // More than three output characters per input byte is impossible.
      let fits = self.asm.label();
      self.hex_length(data, view);
      self.int(MAX_BYTES / 3);
      self.asm.op(CompareOp, GT);
      self.asm.jump(PopJumpIfFalse, fits);
      self.load(group);
      self.asm.op(ToBool, 0);
      self.asm.jump(PopJumpIfFalse, fits);

      self.hex_length(data, view);
      self.int(2);
      self.asm.op(BinaryOp, MUL);
      self.hex_length(data, view);
      self.int(1);
      self.asm.op(BinaryOp, SUB);
      self.global("$abs", true);
      self.load(group);
      self.asm.op(Call, 1);
      self.asm.op(BinaryOp, FLOOR_DIV);
      self.asm.op(BinaryOp, ADD);
      self.at_most(MAX_BYTES);
      self.asm.mark(fits);
    }
    self.callable(|f| {
      f.load(data);
      f.attr("hex");
    });
    for &arg in &args[1..] {
      self.load(arg);
    }
    self.asm.op(Call, args.len() as u32 - 1);
  }

  // Only oversized host inputs can reach this check. A legal result
  // may still fit if the input contains whitespace between pairs.
  pub(in crate::python) fn link_hex_checks(&mut self, caller: &Self) -> Result<()> {
    for (name, text) in [(TEXT_CHECK, true), (BINARY_CHECK, false)] {
      if caller.names.contains_key(name) && !self.names.contains_key(name) {
        let mut f = Self::new(self.asm.version, name, 1, 1, false);
        f.hex_length(0, false);
        for byte in b" \t\n\x0b\x0c\r" {
          f.callable(|f| {
            f.load(0);
            f.attr("count");
          });
          if text {
            f.text(&char::from(*byte).to_string());
          } else {
            f.literal(Literal::Bytes(vec![*byte]));
          }
          f.asm.op(Call, 1);
          f.asm.op(BinaryOp, SUB);
        }
        f.at_most(2 * MAX_BYTES);
        f.literal(Literal::None);
        f.asm.op(ReturnValue, 0);
        self.define(name, f.finish()?);
      }
    }
    Ok(())
  }
}
