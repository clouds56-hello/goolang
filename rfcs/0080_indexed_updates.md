# RFC 0080 · Indexed updates on mutable locals

**Status** Implemented
**Opened** 2026-12-17
**Related work** [Dictionaries and sets](0010_keyed_collections.md), [Ranges and buffers](0011_ranges_and_buffers.md), [Contextual byte literals](0014_contextual_byte_literals.md), [List operations](0048_list_operators.md)

## Problem

A program counting votes can update a dictionary with `counts = counts.insert(name, counts[name] + 1);`. The key appears twice. A computed key might even have side effects. Updating a single entry of a list currently requires rebuilding it by hand. Byte arrays already have indexed replacement, but incrementing one byte also repeats the index.

## Guide

```rust
fn main() {
  let mut board = [0, 0];
  let before = () => board;
  board[0] += 3;
  board[1] = board[0] * 2;
  println(before(), board);

  let mut scores = {"A": 1};
  scores["B"] = board[1];
  scores["A"] += board[0];
  println(scores);

  let mut data: bytearray = b"goo";
  let original = memoryview(data);
  data[0] ^= 32;
  println(original.decode(), data.decode());
}
```

```text
[0, 0] [3, 6]
{"A": 4, "B": 6}
goo Goo
```

`scores["B"] = board[1];` adds a key. A compound statement such as `scores["A"] += 3;` needs an existing value. To start a missing count at zero, write `scores[name] = scores.get(name).unwrap_or(0) + 1;`. Bind a computed name first if it should run only once.

The original list remains available through the closure. The byte-array update flips one ASCII case bit. The earlier view still reads the lowercase spelling.

Without `mut`, `let scores = [1, 2]; scores[0] += 3;` fails during checking. A plain `b"goo"` defaults to `bytes`, so give an editable literal the `bytearray` type as in the example.

## Rules

- An indexed assignment statement has the form `name[index] op value;`. The target must name a mutable local. Accept `=`, `+=`, `-=`, `*=`, `/=`, `%=`, `&=`, `|=` and `^=`. [RFC 0081](0081_shift_power_assignments.md) adds `<<=`, `>>=` and `**=`. A function parameter, capture, field, call result or nested index cannot be the target. [RFC 0084](0084_slice_assignment.md) defines plain assignment to a slice separately.
- For `[T]` the index is `i32` and the new element has type `T`. The index must be at least zero and less than the current length. List length never changes. A `bytearray` uses the same index rule and requires an `i32` element in `0..=255`.
- For `dict<K, V>` the key has type `K`. A plain assignment inserts or replaces a `V`, with the order and key checks of `insert`. New keys go last. Replacing an existing key preserves its position and original spelling. A NaN key is invalid.
- Evaluate the current collection, then the index or key, each once. A plain assignment evaluates the right side with the element type as its expected type, then performs the checked replacement. This preserves the evaluation order of byte-array writes. A compound assignment first reads the indexed value using ordinary indexing rules. A bad index or a missing key therefore fails before the right side runs.
- A compound statement applies the corresponding binary operator to that value and the right operand. Use the same contextual typing and result checks as the corresponding local compound assignment. The result must fit the element type. For instance, `let mut a = [2]; a[0] += 1n;` would produce `int` for an `i32` slot and is rejected.
- Rebind the selected local to the updated collection only after the replacement succeeds. Changes made to that local while computing the index or right operand do not alter the captured source. An early exit skips the pending write. Still check unreachable operands for type errors. A failed check or write cannot change an earlier snapshot.
- Keep all existing immutable views and captures. Copying the outer collection can share members with the original. Collection values retain their established host layouts. Updating a local initialized from a host argument leaves the host's object unchanged.

## Alternatives and costs

Changing the original container in place would also change earlier snapshots. Explicit sharing rules or a borrow checker would conflict with the existing managed value model. A one-level update has a clear type and one binding to replace. Nested writes introduce choices about rebuilding each level and fall outside this RFC.

A list or byte-array write copies the outer storage. Dictionary replacement has the cost of `insert`. Repeated single-element writes on a large collection can be expensive. A comprehension can build all elements in one traversal when each output depends only on the input.

## Compatibility

Byte-array replacement keeps its established evaluation order, bounds and value semantics. An index or operand that always exits now makes the statement diverge, so the checker can report any following unreachable statement. The added forms were previously rejected. Goolang source retains package-wide names and declaration-order independence. Rust code matching `StmtKind::AssignIndex` must also account for its optional binary operator.

## Verification

Check generic lists and dictionaries, contextual literals, union and closure elements, stable key order, invalid keys, byte limits and indexed arithmetic. Test operand order on success, missing keys, bad indices and early exits. Keep snapshots and views alive across collection and invoke functions from both native host interfaces. Compare shuffled packages, bytecode versions, fresh builds and a complete example.

## Decision and evidence

Use the same [assignment checker](../src/check/assignment.rs) for local and indexed updates. Dictionary writes share the [insertion path](../src/check/collections.rs). Wasm copies the selected [outer list or buffer](../runtime/src/evaluate/sequence.rs). The CPython emitter makes a fresh native container and updates the chosen slot directly.

The [executable cases](../tests/conformance/indexed_updates.rs) check typed literals, snapshots, failed lookups, loop exits and the order of effects. The [host fixture](../tests/fixtures/indexed_updates.goo) keeps 128 closures through 120,000 updates and verifies that inputs stay intact. An independent model matched 129,879 mixed update steps across 4,096 cases on each of five hosts. The [vote tally](../examples/tally.goo) uses both a list and a dictionary.
