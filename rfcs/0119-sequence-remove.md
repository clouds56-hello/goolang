# RFC 0119 · Removing a list item or byte

**Status** Implemented
**Opened** 2026-12-18
**Related work** [Keyed collections](0010-keyed-collections.md), [Uniform calls](0083-uniform-calls.md), [Value searches](0085-value-search.md), [Byte arguments](0098-checked-octets.md), [Sequence insertion](0116-sequence-insert.md), [Keyed updates](0118-keyed-updates.md)

## Problem

A shuttle can visit the same stop twice. Cancelling the first visit should leave the second in place. A filter removes both. Looking up a position and splicing the list takes several steps and requires a separate check when a stop is absent.

## Guide

```rust
fn main() {
  let stops = ["Bay", "Pier", "Bay"];
  let next = stops.remove("Bay");
  println(stops, next);
  println(remove(next, "Hall"));

  let packet: bytearray = b"goo";
  let saved = packet.memoryview();
  let shorter = packet.remove(111);
  println(shorter.decode(), saved.tobytes().decode());
}
```

```text
["Bay", "Pier", "Bay"] ["Pier", "Bay"]
["Pier", "Bay"]
go goo
```

The first call skips the first visit to Bay. The second call finds no visit to Hall and keeps both remaining stops. Neither call changes the original route. The packet loses one `o`, whose byte value is 111. The view still reads the original three bytes.

A byte array takes an integer for one byte. The call `packet.remove(b"o")` is a type error. Write `packet.remove(111)` or `packet.remove(ord("o"))`. A bare `b"goo".remove(111)` starts a byte array in this context. For an existing `bytes` binding use `bytearray(data).remove(111)`.

## Rules

- Use `xs.remove(item)` or `remove(xs, item)`. Apply ordinary lexical lookup, including receiver methods, callable fields and local names, before the prelude. The prelude takes two arguments. Its dictionary and set cases retain [their current rules](0118-keyed-updates.md).
- For a list, return a fresh list of the same type with the first equal element omitted. Keep all others in order. Compare with the same `==` operation as `index`, including nested data, union tags and mixed numeric types. If equality is unavailable, reject the call even on an empty input. Stop comparing after the first match. A miss returns a shallow copy with the same contents.
- For a `bytearray`, the probe is an `i32` or `int` in 0 through 255. Check the value even on an empty buffer. Return a fresh byte array. A literal can take byte-array context, while saved `bytes` and `memoryview` inputs require an explicit conversion.
- A list result type can supply context to the receiver. A probe can supply a missing element type, as in `[].remove(2n)`. Values with a known type keep it. A probe compared with a list element can have a different numeric type. A direct traversal that produces a list, such as `range(4).reversed()`, uses its logical order. Use `list(xs)` first for a tuple, range or other iterable that has no sequence removal operation of its own.
- Evaluate the receiver and then the probe once each. An exit skips later work. Rebind a mutable local explicitly to retain the new value. A saved view or closure keeps the earlier contents. Nested objects in a retained element stay shared.
- Apply the [insertion limits](0116-sequence-insert.md) to the result. Allow up to 4,194,304 elements or 16,777,216 bytes. For an input larger by one, a hit fits and a miss fails. Larger inputs fail after both arguments run. These checks apply equally to stored inputs and direct traversals.

## Alternatives and costs

Failing on a miss can catch a stale request. Goolang already allows missing keys and members for `remove`. Retaining the same rule makes an empty list useful and lets a caller compare the two lengths to detect a miss. Use `index` when absence itself should fail. Removing by position would give integer lists two meanings for the same call. Slice assignment already removes a known interval.

An in-place edit could save a copy for an unshared input. A fresh outer collection preserves captures and views. The operation takes linear time and space in the input length. Direct rows can build the result in one pass.

## Compatibility

The prelude name already exists. This adds valid receivers and may move a diagnostic to the probe. It changes no public syntax, IR variant or host layout. CPython receives a new native list or byte array. Wasm traces the words in a new list and copies bytes into independent storage.

## Verification

Run the guide and pantry example on both targets. Check duplicates, misses, saved inputs, binary views, equality with nested data, numeric widths, traversal order, callbacks and early returns. Vary the caller, imports, file order and declaration order. Compare existing valid programs and inspect maximum-size results and errors on all hosts. Verify a clean build and reproduce the application and test artifacts.

## Open questions

Removing and returning a value at a particular position would require a result type and a decision about missing positions. It can be designed separately.

## Decision and evidence

An initial prototype checked the length of a direct traversal but allowed a saved list with the same contents to exceed the result limit. Using the result length for both paths keeps saving an intermediate list from changing the outcome. The revised prototype passed the exact boundary for a hit and a miss on each host.

Adopt the first equal item and keep the contents on a miss, consistent with dictionary and set updates. The [implementation](../src/check/calls/removal.rs) uses the established list and binary searches for stored sequences. For a direct traversal it emits one loop and one list, skipping one item and ending the comparisons once it finds a match.

The [guide and execution tests](../tests/conformance/sequence_remove.rs) cover nested equality, snapshots, mixed numeric types, evaluation order, direct traversal and limits. The [pantry](../examples/pantry.goo) records requests that could not be filled. The [host fixture](../tests/fixtures/sequence_remove.goo) passed 32,000 generated cases per host. In 35,840 calls the prototype preserved all 724 prior successful programs and accepted 2,452 more. Across 2,304 package variations the compiler produced identical application and test binaries and 11,520 expected errors with matching spans.
