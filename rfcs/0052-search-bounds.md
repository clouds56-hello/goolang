# RFC 0052 · Search bounds and replacement counts

**Status** Implemented
**Opened** 2026-12-17
**Related work** [Text and binary sequences](0021-text-methods.md), [limits on scalar expansion](0012-scalar-expansion.md), [iterable search](0042-iterable-search.md), [splitting](0051-splitting.md)

## Problem

A parser that has read the first field often needs to resume searching at a known position. Slicing out the remainder copies data and forces the caller to translate the result back to the original input. Replacing the first separator has a similar problem when later separators are data.

## Guide

```rust
fn main() {
  let row = "茶=pear;茶=plum";
  let cut = row.index(";");
  println(row.find("茶", 1), row.rfind("=", None, cut));
  println(row.count("=", cut), row.startswith("茶=", cut + 1));
  println(row.endswith("pear", 0, cut), row.rindex("茶", -6));
  println(row.replace("=", ": ", 1));
  println("🍐茶".replace("", ".", 2));
  let buf: bytearray = b"id=\xff;id=\0";
  println(buf.find(b"id=", 1), buf.replace(b"id=", b"", 1).hex());
}
```

```text
7 1
1 true
true 7
茶: pear;茶=plum
.🍐.茶
5 ff3b69643d00
```

Choose `find` when a missing match is an expected result. Use `index` when the match is required. For example, `"key".find("=")` yields `-1` and `"key".index("=")` fails at runtime. A binary search needs a binary pattern. The checker rejects `b"raw".find("r", 0)`.

## Rules

Use the ordinary method, direct and pipe forms. Evaluate the receiver and each supplied argument exactly once in source order. A visible function keeps precedence over any of these built-ins. The pattern types follow RFC 0021. A text receiver takes text. Binary receivers and patterns can independently be `bytes`, `bytearray` or `memoryview`. Count Unicode scalars in text and octets in binary data.

| Call | Meaning |
| --- | --- |
| `s.find(p, start, end)`, `s.rfind(p, start, end)` | First or last matching position, or `-1` |
| `s.index(p, start, end)`, `s.rindex(p, start, end)` | First or last matching position, failing on a miss |
| `s.count(p, start, end)` | Number of non-overlapping occurrences from the left |
| `s.startswith(p, start, end)`, `s.endswith(p, start, end)` | Whether the selected interval begins or ends with `p` |
| `s.replace(old, new, n)` | Replace up to `n` non-overlapping matches from the left |

### Search bounds

Both bounds are optional. A supplied bound is an `i32` or `None`. Omission or `None` means zero for the start and the input length for the exclusive end. A negative bound counts back from the end and stops at zero. Clamp the end to the input length. A start beyond the length or after the adjusted end gives no matches, including for an empty pattern. These rules are local to search methods. Subscripts and slice expressions keep their own bounds checks.

All matches must fit entirely inside the selected interval. Positions and counts have type `i32`. Positions refer to the original input. For example `"é.x.x".find("x", 3)` is `4`. The two affix methods return `bool`. An empty pattern matches each boundary in a valid interval including both ends. In `"ab"` the interval from 2 to 2 has one matching boundary, while starting at 3 finds none.

### Replacement

The optional `i32` count limits the number of changes. Zero keeps the original contents. Omission or any negative count permits all matches. Never rescan inserted text. An empty pattern inserts at successive boundaries, so `"ab".replace("", "-", 2)` yields `"-a-b"`. Apply the existing 16 MiB output limit to the replacements actually selected. An unrestricted operation that would fail can succeed with a smaller count.

Sequence results keep the receiver's type, except that views return `bytes`. A byte array result is independent of the input even if no changes were requested.

## Alternatives and costs

Using ordinary slices would require an adjustment for the absolute position, would enforce strict slice bounds and would copy parts of an input. Keeping a signed start until after checking the upper endpoint distinguishes empty intervals from out-of-range starts. These methods follow [Python's search conventions](https://docs.python.org/3.14/library/stdtypes.html#str.find), [binary counting](https://docs.python.org/3.14/library/stdtypes.html#bytes.count) and [replacement counts](https://docs.python.org/3.14/library/stdtypes.html#str.replace). They use Goolang's positional built-in calls and fixed-width positions.

## Compatibility

Existing calls retain their meaning. `index` and `rindex` remain available for user declarations. The Wasm evaluator needs a fourth data operand. This is an internal change with no effect on host signatures or memory layouts. Native CPython calls take the same arguments after the shared type and growth checks.

## Verification

Compare all methods and target formats against a native reference, including overlaps, multibyte strings, empty patterns, omitted bounds, `None`, reversed bounds, extreme limits, zero bytes and missing required matches. Check side effects, host snapshots, exact growth limits and shuffled packages. Include programs whose only use of the managed evaluator is a four-operand call.

## Decision and evidence

Keep positions relative to the original receiver. On Wasm a short call supplies a default end or count once in the [internal wrapper](../src/wasm/runtime.rs). A fourth operand uses a second wrapper only in modules that need it. The [search implementation](../runtime/src/evaluate/text.rs) handles out-of-range starts before empty matches. On CPython the bytecode calls the native method. The [shared growth check](../src/check/text.rs) can skip counting matches when the replacement limit alone proves the result fits.

The [execution tests](../tests/conformance/bounds.rs) check the guide, side effects, all valid intervals in short strings, exact size limits and required search failures. The [Wasm tests](../tests/wasm.rs) link a module using only the new call form and check host edits. The [CPython tests](../tests/python.rs) compare native results and exceptions over pairs of bounds. The [package order tests](../tests/order.rs) cover both forms of the evaluator.
