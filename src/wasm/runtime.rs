//! Small routines linked on demand. All pointers address 32-bit words in
//! linear memory. Strings store a byte length followed by their UTF-8 bytes.

use super::{BYTE, WORD, exceptions};
use goo_runtime::ExceptionKind;
use wasm_encoder::{BlockType::Empty, Function, InstructionSink, ValType::I32};

pub(super) const MAX_PAGES: u64 = 32767;
const LIMIT: i32 = (MAX_PAGES * 65536) as i32;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Helper {
  Write,
  Host(super::Host),
  Eval,
  Eval4,
  Bytes,
  ToStr,
  Equal,
  Concat,
  ConcatView,
  ListConcat,
  ListRepeat,
  Width,
  Scalar,
  StrLength,
  JoinScalars,
  StrIndex,
  StrOffset,
  PrevCursor,
  SeekCursor,
  List,
  Index,
  Push,
  GrowList,
  ListWithPrefix,
  ArrayWithPrefix,
  PushByte,
  PushBuffer { view: bool },
}

impl Helper {
  pub(super) fn evaluator(operands: usize) -> Self {
    match operands {
      1..=3 => Self::Eval,
      4 => Self::Eval4,
      _ => unreachable!("invalid evaluator operand count"),
    }
  }

  pub(super) fn push_buffer(source: goo_runtime::TextSource) -> Self {
    Self::PushBuffer {
      view: source == goo_runtime::TextSource::View,
    }
  }

  pub fn arity(self) -> usize {
    match self {
      Self::Eval => 4,
      Self::Eval4 => 5,
      Self::Host(super::Host::ReadFile | super::Host::WriteFile) => 3,
      Self::SeekCursor | Self::JoinScalars => 3,
      Self::Equal
      | Self::Concat
      | Self::ConcatView
      | Self::ListConcat
      | Self::ListRepeat
      | Self::StrIndex
      | Self::StrOffset
      | Self::PrevCursor
      | Self::Index
      | Self::Push
      | Self::ListWithPrefix
      | Self::ArrayWithPrefix
      | Self::PushByte
      | Self::PushBuffer { .. }
      | Self::GrowList => 2,
      _ => 1,
    }
  }

  pub fn returns(self) -> bool {
    !matches!(
      self,
      Self::Write | Self::Push | Self::PushByte | Self::PushBuffer { .. }
    )
  }

  pub fn body(self, layout: &super::Layout) -> Function {
    let ids = &layout.helpers;
    let alloc = layout.runtime["gc_atomic"];
    let locals = match self {
      Self::Host(super::Host::WriteFile) => 0,
      Self::Host(_) => 4,
      Self::Eval | Self::Eval4 => 1,
      Self::Equal | Self::Scalar | Self::StrOffset | Self::GrowList => 2,
      Self::ListWithPrefix | Self::ArrayWithPrefix => 2,
      Self::JoinScalars => 5,
      Self::PushByte => 1,
      Self::List | Self::SeekCursor => 1,
      Self::PushBuffer { .. }
      | Self::Write
      | Self::Concat
      | Self::ConcatView
      | Self::ListConcat
      | Self::StrLength => 3,
      Self::ToStr | Self::Bytes | Self::ListRepeat => 4,
      Self::Width | Self::PrevCursor | Self::StrIndex | Self::Index | Self::Push => 0,
    };
    let ty = if matches!(self, Self::Eval | Self::Eval4) {
      wasm_encoder::ValType::I64
    } else {
      I32
    };
    let mut body = Function::new([(locals, ty)]);
    let out = &mut body.instructions();
    match self {
      Self::Eval | Self::Eval4 => {
        let result = self.arity() as u32;
        for i in 0..result {
          out.local_get(i);
        }
        if self == Self::Eval {
          // A missing search end or replacement count covers the
          // entire input. Pad once here for the common short calls.
          out.i32_const(i32::MAX);
        }
        // The upper word distinguishes success (including a zero result)
        // from a failed conversion, undefined arithmetic or invalid UTF-8.
        out
          .call(layout.runtime["gc_eval"])
          .local_tee(result)
          .i64_const(32)
          .i64_shr_u()
          .i64_eqz()
          .if_(Empty);
        if layout.exceptions {
          out.local_get(result).i32_wrap_i64().throw(0);
        } else {
          out.unreachable();
        }
        out.end().local_get(result).i32_wrap_i64();
      }
      Self::Write => write(out),
      Self::Host(super::Host::WriteFile) => {
        out
          .local_get(0)
          .local_get(1)
          .local_get(2)
          .call(layout.host_calls[&super::Host::WriteFile]);
      }
      Self::Host(kind) => input(out, layout, kind),
      Self::Bytes => bytes(out, alloc, layout.exceptions),
      Self::ToStr => to_str(out, alloc),
      Self::Equal => equal(out),
      Self::Concat | Self::ConcatView => concat(out, alloc, self),
      Self::ListConcat => concat(out, ids[&Self::List], self),
      Self::ListRepeat => repeat_list(out, ids[&Self::List]),
      Self::Width => width(out),
      Self::StrLength => str_length(out, ids[&Self::Width]),
      Self::JoinScalars => join_scalars(out, ids[&Self::Width], alloc),
      Self::Scalar => scalar(out, ids[&Self::Width], alloc),
      Self::StrIndex => str_index(
        out,
        ids[&Self::StrOffset],
        ids[&Self::Scalar],
        layout.exceptions,
      ),
      Self::StrOffset => str_offset(out, ids[&Self::Width], layout.exceptions),
      Self::PrevCursor => prev_cursor(out),
      Self::SeekCursor => seek_cursor(out, ids[&Self::Width], ids[&Self::PrevCursor]),
      Self::List => list(out, layout.runtime["gc_object"]),
      Self::Index => index(out, layout.exceptions),
      Self::Push => push(out),
      Self::ListWithPrefix => copy_prefix(out, ids[&Self::List], true),
      Self::ArrayWithPrefix => copy_prefix(out, alloc, false),
      Self::PushByte => push_byte(out, layout.exceptions),
      Self::PushBuffer { view } => push_buffer(out, view),
      Self::GrowList => grow_list(out, ids[&Self::List], ids[&Self::Push]),
    }
    out.end();
    body
  }
}

// Keep instruction groups aligned with the control structure of each routine.

#[rustfmt::skip]
fn input(w: &mut InstructionSink<'_>, layout: &super::Layout, kind: super::Host) {
  let call = layout.host_calls[&kind];
  let runtime = &layout.runtime;
  let file = kind == super::Host::ReadFile;
  let len = Helper::Host(kind).arity() as u32;
  let (frame, bytes, result) = (len + 1, len + 2, len + 3);
  let payload = wasm_encoder::MemArg { offset: 4, ..WORD };
  let args = |w: &mut InstructionSink<'_>| {
    for reg in 0..len { w.local_get(reg); }
  };
  let file_error = |w: &mut InstructionSink<'_>| {
    // A negative read status is -errno. Reject i32::MIN before negation.
    w.local_get(len).i32_const(i32::MIN).i32_eq().if_(Empty).unreachable().end();
    w.i32_const(8).call(runtime["gc_object"]).local_tee(result).i32_const(1).i32_store(WORD);
    w.local_get(result).i32_const(0).local_get(len).i32_sub().i32_store(payload);
    w.local_get(result).return_();
  };
  args(w);
  w.i32_const(0).i32_const(0).call(call).local_tee(len);
  if file {
    w.i32_const(0).i32_lt_s().if_(Empty);
    file_error(w);
    w.end();
    // The unsigned comparison permits the read-all sentinel (-1).
    w.local_get(len).local_get(2).i32_gt_u().if_(Empty).unreachable().end();
  } else {
    w.i32_const(-1).i32_eq().if_(Empty);
    w.i32_const(8).call(runtime["gc_object"]).local_tee(result).i32_const(1).i32_store(WORD);
    w.local_get(result).i32_const(0).i32_store(payload);
    w.local_get(result).return_().end();
  }
  let max = if file { goo_runtime::MAX_SCALAR_BYTES as i32 } else { LIMIT - 4 };
  w.local_get(len).i32_const(max).i32_gt_u().if_(Empty).unreachable().end();
  // Root the buffer across host callbacks as well as the result allocation.
  w.i32_const(1).call(runtime["gc_enter"]).local_tee(frame);
  w.local_get(len).i32_const(4).i32_add().call(runtime["gc_atomic"]).local_tee(bytes).i32_store(WORD);
  w.local_get(bytes).local_get(len).i32_store(WORD);
  w.local_get(len).if_(Empty);
    args(w);
    w.local_get(bytes).i32_const(4).i32_add().local_get(len).call(call);
    if file {
      w.local_tee(result).i32_const(0).i32_lt_s().if_(Empty);
      w.call(runtime["gc_leave"]).local_get(result).local_set(len);
      file_error(w);
      w.end().local_get(result);
    }
    w.local_get(len).i32_ne().if_(Empty).unreachable().end();
  w.end();
  w.i32_const(8).call(runtime["gc_object"]).local_tee(result).i32_const(0).i32_store(WORD);
  w.local_get(result).local_get(bytes).i32_store(payload);
  w.call(runtime["gc_leave"]).local_get(result);
}

#[rustfmt::skip]
fn write(w: &mut InstructionSink<'_>) {
  // 0 string, 1 cursor, 2 remaining, 3 written. Addresses 0..12 hold
  // one WASI iovec and the count returned by fd_write (function 0).
  w.local_get(0).i32_const(4).i32_add().local_set(1);
  w.local_get(0).i32_load(WORD).local_set(2);
  w.block(Empty).loop_(Empty)
    .local_get(2).i32_eqz().br_if(1)
    .i32_const(0).local_get(1).i32_store(WORD)
    .i32_const(4).local_get(2).i32_store(WORD)
    .i32_const(1).i32_const(0).i32_const(1).i32_const(8).call(0)
    .if_(Empty).unreachable().end()
    .i32_const(8).i32_load(WORD).local_tee(3).i32_eqz()
    .local_get(3).local_get(2).i32_gt_u().i32_or()
    .if_(Empty).unreachable().end()
    .local_get(1).local_get(3).i32_add().local_set(1)
    .local_get(2).local_get(3).i32_sub().local_set(2)
    .br(0)
  .end().end();
}

#[rustfmt::skip]
fn to_str(w: &mut InstructionSink<'_>, alloc: u32) {
  // 0 signed input, 1 magnitude, 2 cursor, 3 length, 4 result.
  // Build backwards in scratch space 16..32. Unsigned division also
  // handles the magnitude of i32::MIN without an overflow trap.
  w.local_get(0).local_set(1);
  w.local_get(0).i32_const(0).i32_lt_s().if_(Empty)
    .i32_const(0).local_get(0).i32_sub().local_set(1)
  .end();
  w.i32_const(32).local_set(2);
  w.loop_(Empty)
    .local_get(2).i32_const(1).i32_sub().local_tee(2)
    .local_get(1).i32_const(10).i32_rem_u().i32_const(48).i32_add().i32_store8(BYTE)
    .local_get(1).i32_const(10).i32_div_u().local_tee(1).br_if(0)
  .end();
  w.local_get(0).i32_const(0).i32_lt_s().if_(Empty)
    .local_get(2).i32_const(1).i32_sub().local_tee(2).i32_const(45).i32_store8(BYTE)
  .end();
  w.i32_const(32).local_get(2).i32_sub().local_tee(3)
    .i32_const(4).i32_add().call(alloc).local_tee(4)
    .local_get(3).i32_store(WORD);
  w.local_get(4).i32_const(4).i32_add().local_get(2).local_get(3).memory_copy(0, 0);
  w.local_get(4);
}

#[rustfmt::skip]
fn equal(w: &mut InstructionSink<'_>) {
  // 0 lhs, 1 rhs, 2 byte length, 3 offset.
  w.local_get(0).local_get(1).i32_eq().if_(Empty).i32_const(1).return_().end();
  w.local_get(0).i32_load(WORD).local_tee(2).local_get(1).i32_load(WORD).i32_ne()
    .if_(Empty).i32_const(0).return_().end();
  let data = wasm_encoder::MemArg { offset: 4, ..BYTE };
  w.block(Empty).loop_(Empty)
    .local_get(3).local_get(2).i32_ge_u().br_if(1)
    .local_get(0).local_get(3).i32_add().i32_load8_u(data)
    .local_get(1).local_get(3).i32_add().i32_load8_u(data)
    .i32_ne().if_(Empty).i32_const(0).return_().end()
    .local_get(3).i32_const(1).i32_add().local_set(3).br(0)
  .end().end();
  w.i32_const(1);
}

// With the view in local 1 and its length in 3, validate its
// absolute interval and point local 1 at owner + offset. The callers
// add four bytes for the owner's header. Local 4 is scratch space.
#[rustfmt::skip]
fn view_source(w: &mut InstructionSink<'_>) {
  w.local_get(1).i32_load(wasm_encoder::MemArg { offset: 4, ..WORD }).local_set(4);
  w.local_get(1).i32_load(wasm_encoder::MemArg { offset: 8, ..WORD }).local_tee(1)
    .local_get(4).i32_load(WORD).i32_gt_u()
    .local_get(3).local_get(4).i32_load(WORD).local_get(1).i32_sub().i32_gt_u().i32_or()
    .if_(Empty).unreachable().end();
  w.local_get(4).local_get(1).i32_add().local_set(1);
}

#[rustfmt::skip]
fn concat(w: &mut InstructionSink<'_>, alloc: u32, kind: Helper) {
  let list = kind == Helper::ListConcat;
  // 0 lhs, 1 rhs, 2 lhs length, 3 rhs length, 4 result.
  w.local_get(0).i32_load(WORD).local_set(2);
  w.local_get(1).i32_load(WORD).local_set(3);
  if kind == Helper::ConcatView {
    view_source(w);
  }
  // The list allocator takes an element count and returns a traced
  // object. Strings and buffers use byte sizes including their header.
  w.local_get(2).local_get(3).i32_add();
  if !list {
    w.i32_const(4).i32_add();
  }
  w.call(alloc).local_tee(4).local_get(2).local_get(3).i32_add().i32_store(WORD);
  if list {
    w.local_get(2).i32_const(2).i32_shl().local_set(2);
    w.local_get(3).i32_const(2).i32_shl().local_set(3);
  }
  w.local_get(4).i32_const(4).i32_add()
    .local_get(0).i32_const(4).i32_add().local_get(2).memory_copy(0, 0);
  w.local_get(4).i32_const(4).i32_add().local_get(2).i32_add()
    .local_get(1).i32_const(4).i32_add().local_get(3).memory_copy(0, 0);
  w.local_get(4);
}

#[rustfmt::skip]
fn repeat_list(w: &mut InstructionSink<'_>, list: u32) {
  // 0 input, 1 checked count, 2 filled, 3 total, 4 result, 5 chunk.
  w.local_get(0).i32_load(WORD).local_tee(2).local_get(1).i32_mul().local_tee(3)
    .call(list).local_tee(4).local_get(3).i32_store(WORD);
  w.local_get(3).if_(Empty);
  // Copy one pattern, then double the initialized prefix until only
  // a partial copy remains. From here on all sizes are byte counts.
  w.local_get(3).i32_const(2).i32_shl().local_set(3);
  w.local_get(4).i32_const(4).i32_add()
    .local_get(0).i32_const(4).i32_add()
    .local_get(2).i32_const(2).i32_shl().local_tee(2).memory_copy(0, 0);
  w.block(Empty).loop_(Empty)
    .local_get(3).local_get(2).i32_sub().local_tee(5).i32_eqz().br_if(1)
    .local_get(4).i32_const(4).i32_add().local_get(2).i32_add()
    .local_get(4).i32_const(4).i32_add()
    .local_get(2).local_get(5).local_get(2).local_get(5).i32_lt_u().select()
    .local_tee(5).memory_copy(0, 0)
    .local_get(2).local_get(5).i32_add().local_set(2)
    .br(0)
    .end().end();
  w.end().local_get(4);
}

#[rustfmt::skip]
fn width(w: &mut InstructionSink<'_>) {
  // Byte width of the scalar at the supplied address in valid UTF-8.
  w.local_get(0).i32_load8_u(BYTE).local_set(0);
  w.i32_const(1);
  for lead in [0xc0, 0xe0, 0xf0] {
    w.local_get(0).i32_const(lead).i32_ge_u().i32_add();
  }
}

#[rustfmt::skip]
fn str_length(w: &mut InstructionSink<'_>, width: u32) {
  // 0 string, 1 cursor, 2 end, 3 count.
  w.local_get(0).i32_const(4).i32_add().local_tee(1)
    .local_get(0).i32_load(WORD).i32_add().local_set(2);
  w.block(Empty).loop_(Empty)
    .local_get(1).local_get(2).i32_ge_u().br_if(1)
    .local_get(1).local_get(1).call(width).i32_add().local_set(1)
    .local_get(3).i32_const(1).i32_add().local_set(3)
    .br(0)
  .end().end();
  w.local_get(3);
}

#[rustfmt::skip]
fn join_scalars(w: &mut InstructionSink<'_>, width: u32, alloc: u32) {
  // 0 separator, 1 text, 2 measured byte size, 3 input cursor,
  // 4 input end, 5 scalar width, 6 result, 7 output cursor.
  w.local_get(2).i32_const(4).i32_add().call(alloc)
    .local_tee(6).local_get(2).i32_store(WORD);
  w.local_get(6).i32_const(4).i32_add().local_set(7);
  w.local_get(1).i32_const(4).i32_add().local_tee(3)
    .local_get(1).i32_load(WORD).i32_add().local_set(4);
  // The ordinary identity cases have already returned the input.
  w.block(Empty).loop_(Empty)
    .local_get(3).call(width).local_tee(5)
      .local_get(4).local_get(3).i32_sub().i32_gt_u().if_(Empty).unreachable().end()
    .local_get(7).local_get(3).local_get(5).memory_copy(0, 0)
    .local_get(3).local_get(5).i32_add().local_tee(3).local_get(4).i32_eq().br_if(1)
    .local_get(7).local_get(5).i32_add().local_tee(7)
      .local_get(0).i32_const(4).i32_add().local_get(0).i32_load(WORD).memory_copy(0, 0)
    .local_get(7).local_get(0).i32_load(WORD).i32_add().local_set(7)
    .br(0)
  .end().end();
  w.local_get(6);
}

#[rustfmt::skip]
fn str_offset(w: &mut InstructionSink<'_>, width: u32, enabled: bool) {
  // 0 string, 1 remaining scalar count, 2 byte offset, 3 byte length.
  // The boundary after the last scalar is a valid starting cursor.
  w.local_get(1).i32_const(0).i32_lt_s().if_(Empty);
  exceptions::fail(w, enabled, ExceptionKind::IndexError);
  w.end();
  w.local_get(0).i32_load(WORD).local_set(3);
  w.block(Empty).loop_(Empty)
    .local_get(1).i32_eqz().br_if(1)
    .local_get(2).local_get(3).i32_ge_u().if_(Empty);
  exceptions::fail(w, enabled, ExceptionKind::IndexError);
  w.end().local_get(1).i32_const(1).i32_sub().local_set(1)
    .local_get(2)
    .local_get(0).i32_const(4).i32_add().local_get(2).i32_add().call(width)
    .i32_add().local_set(2)
    .br(0)
  .end().end();
  w.local_get(2);
}

#[rustfmt::skip]
fn seek_cursor(w: &mut InstructionSink<'_>, width: u32, previous: u32) {
  // Same locals as str_offset, with 2 initialized to the last byte
  // offset. Only negative distances need a different scan.
  w.local_get(1).i32_const(0).i32_lt_s().if_(Empty)
    .loop_(Empty)
      .local_get(0).local_get(2).call(previous).local_set(2)
      .local_get(1).i32_const(1).i32_add().local_tee(1).br_if(0)
    .end()
    .local_get(2).return_()
  .end();
  str_offset(w, width, false);
}

#[rustfmt::skip]
fn str_index(w: &mut InstructionSink<'_>, offset: u32, scalar: u32, enabled: bool) {
  w.local_get(0).local_get(1).call(offset).local_tee(1)
    .local_get(0).i32_load(WORD).i32_ge_u().if_(Empty);
  exceptions::fail(w, enabled, ExceptionKind::IndexError);
  w.end();
  w.local_get(0).i32_const(4).i32_add().local_get(1).i32_add().call(scalar);
}

#[rustfmt::skip]
fn prev_cursor(w: &mut InstructionSink<'_>) {
  // Move back past UTF-8 continuation bytes to the previous lead byte.
  w.loop_(Empty)
    .local_get(1).i32_eqz().if_(Empty).unreachable().end()
    .local_get(1).i32_const(1).i32_sub().local_set(1)
    .local_get(0).i32_const(4).i32_add().local_get(1).i32_add().i32_load8_u(BYTE)
    .i32_const(0xc0).i32_and().i32_const(0x80).i32_eq().br_if(0)
  .end();
  w.local_get(1);
}

#[rustfmt::skip]
fn scalar(w: &mut InstructionSink<'_>, width: u32, alloc: u32) {
  // 0 cursor, 1 byte width, 2 result.
  w.local_get(0).call(width).local_set(1);
  w.i32_const(8).call(alloc).local_tee(2).local_get(1).i32_store(WORD);
  w.local_get(2).i32_const(4).i32_add().local_get(0).local_get(1).memory_copy(0, 0);
  w.local_get(2);
}

#[rustfmt::skip]
fn list(w: &mut InstructionSink<'_>, alloc: u32) {
  // Capacity is a count of elements. One extra word stores the length.
  w.local_get(0).i32_const(LIMIT / 4 - 1).i32_gt_u().if_(Empty).unreachable().end();
  w.local_get(0).i32_const(1).i32_add().i32_const(2).i32_shl()
    .call(alloc).local_tee(1).i32_const(0).i32_store(WORD);
  w.local_get(1);
}

#[rustfmt::skip]
fn index(w: &mut InstructionSink<'_>, enabled: bool) {
  // An unsigned comparison rejects negative indices too.
  w.local_get(1).local_get(0).i32_load(WORD).i32_ge_u().if_(Empty);
  exceptions::fail(w, enabled, ExceptionKind::IndexError);
  w.end();
  w.local_get(0).local_get(1).i32_const(2).i32_shl().i32_add()
    .i32_load(wasm_encoder::MemArg { offset: 4, ..WORD });
}

#[rustfmt::skip]
fn push(w: &mut InstructionSink<'_>) {
  // Internal only. Lowering reserves capacity before building each list.
  w.local_get(0).local_get(0).i32_load(WORD).i32_const(1).i32_add().i32_store(WORD);
  w.local_get(0).local_get(0).i32_load(WORD).i32_const(2).i32_shl().i32_add()
    .local_get(1).i32_store(WORD);
}

#[rustfmt::skip]
fn copy_prefix(w: &mut InstructionSink<'_>, alloc: u32, list: bool) {
  // 0 prefix, 1 extra slots, 2 original length, 3 result.
  // Input lengths fit i32. The list allocator takes an element count.
  // An atomic buffer needs its four-byte header in the allocation size.
  w.local_get(0).i32_load(WORD).local_tee(2).local_get(1).i32_add();
  if !list {
    w.i32_const(4).i32_add();
  }
  w.call(alloc).local_tee(3).local_get(0).local_get(2);
  if list {
    w.i32_const(2).i32_shl();
  }
  // Include the length word. Pushes will fill the remaining space.
  w.i32_const(4).i32_add().memory_copy(0, 0);
  w.local_get(3);
}

#[rustfmt::skip]
fn push_byte(w: &mut InstructionSink<'_>, enabled: bool) {
  // Only emitted for a fresh array with room for the entire traversal.
  w.local_get(1).i32_const(255).i32_gt_u().if_(Empty);
  exceptions::fail(w, enabled, ExceptionKind::ValueError);
  w.end();
  w.local_get(0).local_get(0).i32_load(WORD).local_tee(2).i32_add()
    .local_get(1).i32_store8(wasm_encoder::MemArg { offset: 4, ..BYTE });
  w.local_get(0).local_get(2).i32_const(1).i32_add().i32_store(WORD);
}

#[rustfmt::skip]
fn push_buffer(w: &mut InstructionSink<'_>, view: bool) {
  // The caller reserved the whole result before emitting these copies.
  w.local_get(0).i32_load(WORD).local_set(2);
  w.local_get(1).i32_load(WORD).local_set(3);
  if view {
    view_source(w);
  }
  w.local_get(0).i32_const(4).i32_add().local_get(2).i32_add()
    .local_get(1).i32_const(4).i32_add().local_get(3).memory_copy(0, 0);
  w.local_get(0).local_get(2).local_get(3).i32_add().i32_store(WORD);
}

#[rustfmt::skip]
fn grow_list(w: &mut InstructionSink<'_>, list: u32, push: u32) {
  // Only for private lists built from zero capacity. Capacities are
  // 0, 1, 3, 7, ... so n & (n + 1) == 0 identifies a full allocation.
  // The caller keeps both the original list and its new item rooted.
  w.local_get(0).i32_load(WORD).local_tee(2)
    .local_get(2).i32_const(1).i32_add().i32_and().i32_eqz().if_(Empty)
      .local_get(2).i32_const(2).i32_mul().i32_const(1).i32_add()
      .call(list).local_tee(3)
      .local_get(0)
      .local_get(2).i32_const(1).i32_add().i32_const(2).i32_shl()
      .memory_copy(0, 0)
      .local_get(3).local_set(0)
    .end();
  w.local_get(0).local_get(1).call(push).local_get(0);
}

#[rustfmt::skip]
fn bytes(w: &mut InstructionSink<'_>, alloc: u32, enabled: bool) {
  // 0 list, 1 length, 2 byte string, 3 cursor, 4 octet
  w.local_get(0).i32_load(WORD).local_tee(1).i32_const(4).i32_add()
    .call(alloc).local_tee(2).local_get(1).i32_store(WORD);
  w.block(Empty).loop_(Empty)
    .local_get(3).local_get(1).i32_ge_u().br_if(1)
    .local_get(0).local_get(3).i32_const(2).i32_shl().i32_add()
    .i32_load(wasm_encoder::MemArg { offset: 4, ..WORD })
    .local_tee(4).i32_const(255).i32_gt_u().if_(Empty);
  exceptions::fail(w, enabled, ExceptionKind::ValueError);
  w.end().local_get(2).local_get(3).i32_add().local_get(4)
    .i32_store8(wasm_encoder::MemArg { offset: 4, ..BYTE })
    .local_get(3).i32_const(1).i32_add().local_set(3).br(0)
  .end().end();
  w.local_get(2);
}
