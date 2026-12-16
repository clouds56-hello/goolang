# RFC 0053 · Octet searches and affix tuples

**Status** Implemented
**Opened** 2026-12-17
**Related work** [Binary sequences](0011-ranges-and-buffers.md), [text methods](0021-text-methods.md), [scalar conversion](0031-scalar-conversion.md), [search bounds](0052-search-bounds.md)

## Problem

Indexing a packet yields an `i32`. Looking for that byte again currently requires constructing a one-byte buffer. Code that recognizes several file types also repeats the same receiver and bounds for each suffix.

## Guide

```rust
fn main() {
  let packet: bytearray = b"G\0\xff\0";
  let tag = packet[2];
  println(packet.find(tag), packet.count(0n), packet.rindex(0));
  println(packet.index(0, 2), memoryview(packet).rfind(255, 0, -1));
  let headers = (b"X", memoryview(b"G\0"));
  println(packet.startswith(headers), packet.endswith((b"\xff", b"\0")));
  let name = "🍐.goo";
  println(name.endswith((".goo", ".txt")), name.startswith((".", "g"), 1));
  println(name.startswith(()), name.startswith(("",)));
}
```

```text
2 2 3
3 2
true true
true true
false true
```

Use `data.find(255)` to locate a byte. A prefix needs a sequence, so write `data.startswith(b"\xff")`. The checker rejects `data.startswith(255)`. For text, `"tea".find("a")` uses a string pattern. To start from a code point, call `chr` explicitly.

## Rules

### Individual bytes

On `bytes`, `bytearray` and `memoryview`, the first argument to `find`, `rfind`, `index`, `rindex` or `count` may also be an `i32` or `int`. Interpret it as exactly one octet. An integer outside `0..=255` causes a runtime failure even for an empty receiver or an invalid interval. Never truncate the number. This is the same range as binary membership. The type `bool` remains distinct. Text searches still take `str`.

Keep the absolute positions, misses, optional `i32` or `None` bounds, and non-overlapping counts from [RFC 0052](0052-search-bounds.md). For example `b"\0\xff".find(0)` yields `0` and `b"\0\xff".find(0, 1)` yields `-1`. An octet of zero is different from an empty pattern.

### Prefix and suffix alternatives

`startswith` and `endswith` accept one sequence or a tuple of candidates. On text every field must be `str`. On binary data each field can independently be `bytes`, `bytearray` or `memoryview`. Check all fields statically. Reject an invalid field even if an earlier alternative always matches. Lists, nested tuples and integer alternatives are invalid.

The result is `true` if any candidate matches the selected prefix or suffix. The empty tuple `()` is Goolang's unit value and supplies no alternatives. Its result is always `false`. The singleton `("",)` supplies one empty string, which matches any valid text interval. The same rule applies to `(b"",)` on binary data.

### Evaluation

Evaluate the receiver, the pattern expression and then each supplied bound once in source order. Evaluate every field of a tuple expression before testing a candidate. An empty tuple still evaluates its receiver and bounds. An early exit in an argument takes effect before the method checks the octet or starts matching. Use the same rules for method, direct and piped calls. A visible user declaration continues to take precedence.

## Alternatives and costs

`bytes([n])` is explicit and costs a temporary collection. Numeric patterns let a caller use the result of indexing directly. Separate boolean checks permit different bounds per alternative. A tuple makes the common interval explicit and allows one evaluation of the receiver. Tuples have fixed arity and require checking every member. Dynamic collections of patterns can still use `any` with a predicate.

These forms follow Python's [binary searches](https://docs.python.org/3.14/library/stdtypes.html#bytes.find), [counting](https://docs.python.org/3.14/library/stdtypes.html#bytes.count) and [prefix](https://docs.python.org/3.14/library/stdtypes.html#str.startswith) and [suffix](https://docs.python.org/3.14/library/stdtypes.html#bytes.endswith) methods. Goolang keeps its static distinction between booleans and integers and extends the binary operations to views.

## Compatibility

Previously valid calls keep their meaning. There are no changes to declaration order, exported signatures, object layout or collector responsibilities. The compiler can carry the pattern type and tuple arity with a search instruction. Wasm can read the selected octet or visit tuple fields within one computed interval. CPython can use native integers and tuples directly.

## Verification

Execute the guide. Compare integer and one-byte sequence searches for every octet on all binary receiver types. Cover empty and invalid intervals, failing required searches, integer overflow, signed bounds, early exits and argument effects. Compare affix tuples with individual checks over mixed-width Unicode and arbitrary binary data. Check diagnostics for invalid fields and unchanged methods. Test host-supplied integers, tuples and sliced views, a reordered package and both targets on every supported runtime.

## Decision and evidence

Accept the octet forms used by binary membership. A range check runs after argument evaluation and before interval selection. Keep prefix and suffix candidates as a tuple so the compiler can validate every field and the runtime can share one pair of bounds. The [checker](../src/check/text.rs) supplies the [pattern code](../runtime/src/scalar.rs) used by [Wasm](../runtime/src/evaluate/text/search.rs). CPython calls the ordinary method with an integer, sequence or tuple. For the empty tuple the checker emits `false` after evaluating the arguments on both targets.

The [conformance suite](../tests/conformance/search_patterns.rs) covers each octet, tuple evaluation, argument exits, out-of-range integers and user declarations. [Checker tests](../tests/check.rs) exercise invalid fields. The [Wasm](../tests/wasm.rs) and [CPython](../tests/python.rs) tests use the same [host functions](../tests/fixtures/search_patterns.goo). The [packet example](../examples/sequences.goo) checks two possible headers and searches for the delimiter by its byte value.
