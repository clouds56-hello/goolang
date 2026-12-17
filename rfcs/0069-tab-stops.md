# RFC 0069 · Tab stops in text and binary data

**Status** Implemented
**Opened** 2026-12-17
**Related work** [Python primitives](0009-python-primitives.md), [scalar limits](0012-scalar-expansion.md), [field padding](0068-padding.md)

## Problem

Replacing every tab with a fixed string of spaces misaligns columns. A tab after a three-character field takes one space to reach column four. A tab at column four takes four spaces to reach the next stop. A record containing a carriage return or a newline can restart its alignment midway through the input.

## Guide

```rust
const HEADER: str = "ID\tQty\tItem".expandtabs(4);

fn main() {
  println(HEADER);
  println("1\t12\tTea" |> expandtabs(4));
  println(expandtabs("a\tb", 0));
  println("π\tX".expandtabs().len());
  println(b"\xff\tX".expandtabs(4).hex());
}
```

```text
ID  Qty Item
1   12  Tea
ab
9
ff20202058
```

## Rules

- Add `expandtabs()` and `expandtabs(size)`. The default size is eight. Accept a signed `i32`. Evaluate the receiver and optional size once in order. Direct calls and pipe calls use the ordinary built-in resolution rules.
- Begin at column zero. For a positive size `s`, a tab at column `c` becomes `s - (c % s)` ASCII spaces. Two consecutive tabs each advance to a new stop. For zero or negative sizes remove the tabs.
- Copy carriage return and newline and reset the column to zero on either. Copy every other input unit and count it as one column, including combining marks, wide characters and other line separators. A unit is a Unicode scalar for `str` and a byte for a binary sequence.
- Return `str` for text, `bytes` for bytes and views, and an independent `bytearray` for a byte array. Only process bytes in the visible slice of a view. A size of `2147483647` is valid for an input without tabs.
- Accept direct and receiver calls in `str` and `bytes` constants. Check types even in a skipped branch. Reject `"x".expandtabs(1.5)` during checking. In a live constant, reject expansion beyond 16 MiB at compile time. In an ordinary call, fail before allocating an excessive result. Count encoded UTF-8 bytes for text.

## Design and alternatives

Follow the [text](https://docs.python.org/3.14/builtins/stdtypes.html#str.expandtabs) and [binary](https://docs.python.org/3.14/builtins/stdtypes.html#bytes.expandtabs) methods in Python. Terminal cell widths depend on the display. These methods use the existing scalar and byte counts, like [field padding](0068-padding.md).

The maximum expansion per tab can prove that a result fits. A larger estimate is inconclusive. For example, a tab after three characters at size four adds no bytes to the original length. To find the exact size, count the units since the previous tab or the most recent carriage return or newline. Each such boundary starts at a multiple of the tab size. This permits a linear scan and avoids overflow from accumulating a very large column number.

## Compatibility

No new keywords or operators. Local callables, user functions, fields and methods keep their precedence. The compiler and Wasm can share the expansion routine. CPython can use the native method after checking its result size.

## Decision and evidence

Share the [column calculation](../runtime/src/scalar/tabs.rs) between constant evaluation and Wasm. Emit [a size check](../src/python/emit/tabs.rs) for the native Python method. The [language tests](../tests/conformance/expandtabs.rs) exercise exact sizes and the [host functions](../tests/fixtures/expandtabs.goo) accept text, bytes, arrays and views. See the [caret example](../examples/caret.goo) for a use of two prefix lengths to position a marker.

## Verification

Compare the guide and randomized text and binary inputs with Python on every host. Cover negative and zero sizes, consecutive tabs, all byte values, nonzero slice offsets, Unicode, lines of different lengths, declarations across files, short-circuiting, evaluation order and garbage collection. Exercise exact and excessive results and cases where the maximum expansion estimate overstates the final length.
