# RFC 0156 · Lazy iteration

**Status** Implemented
**Opened** 2026-12-20
**Related work** [Loop sources](0131-loop-sources.md), [protocol methods](0151-protocol-methods.md), [streaming training](0155-streaming-training.md)

## Problem

A file can yield a batch without knowing how many batches remain. The training
loop currently advances a cursor by hand. Building a list in `iter` would read
past an early stop and make memory depend on the size of the file.

## Guide

One step returns an item and the cursor for the next request. An empty option
ends the loop. Here a range of readings counts down.

```rust
struct Countdown { left: i32 }

impl Countdown {
  #[protocol(next)]
  fn advance(self) -> Option<(i32, Self)> {
    if self.left == 0 { return Option::None; }
    Option::Some((self.left, Self { left: self.left - 1 }))
  }
}

fn main() {
  let source = Countdown { left: 4 };
  for n in source {
    if n == 2 { break; }
    println(n);
  }
  println([n for n in source if n % 2 == 0]);
}
```

```text
4
3
[4, 2]
```

`Option<i32>` alone leaves the loop without a successor. Return a pair with
the same cursor type, including its generic arguments. A reader can keep an
open file in that value. Keep its `with` block around the loop so leaving the
block also closes the file.

## Rules

- `#[protocol(next)]` marks one receiver method on a struct or enum. Its sole
  parameter is `self` and its result is `Option<(Item, Self)>`. The usual
  protocol checks apply to all declarations, including unused ones.
  A method merely named `next` has no implicit effect. Both `cursor.next()`
  and the written method name work. Use the written name for qualified calls.
- Evaluate a `for` source once. Built-in sources keep their existing behavior.
  On a nominal type a receiver `iter` method (including a protocol alias)
  has priority. If there is no such method, an explicit `next` role lets the
  source act as its own cursor, ahead of lexical adapters. Otherwise use the
  existing lexical `iter` lookup. A selected `iter` runs exactly once.
- The result of `iter` may be a built-in iterable or a type declaring
  `#[protocol(next)]`. In the latter case use that cursor directly.
  There is no recursive search through further `iter` methods. Visibility
  is checked at the loop site for both calls. The result of `#[protocol(iter)]`
  is checked after collecting roles across the package.
- Before each iteration request one step. On `None` exit. On `Some` install
  the successor before binding the item, then run the body. A `continue`
  advances, while `break`, return, propagation and errors make no extra call.
  Each clause of a comprehension follows the same rules, including guards,
  pattern binding and captures.
- The loop keeps its cursor in a private local. Reassigning a source binding
  cannot replace the loop's current cursor. The source binding itself remains
  unchanged. Shared effects such as a file position remain visible on reuse.
  No cloning or rewinding of external state is implied.
- `std::iter` provides `unfold` to build an `Iter<S, T>` cursor from a seed
  and a Goo callback. Its `filter`, `map` and `take` methods defer work to
  each request. `take(0)` ends without calling the source, and a negative
  count fails an assertion. `chunk_iter` and `window_iter` yield groups
  lazily with the size and tail rules of `chunks` and `windows`. The
  existing `chunks`, `windows` and `window_blocks` keep returning eager lists
  or pairs. A comprehension still collects its result.

## Alternatives and costs

A generator syntax would require suspended function frames and a resource
cleanup contract. One ordinary call per item uses the existing function,
option, tuple and loop machinery. It can allocate a new state and result on
each request. Keep compact built-in traversals for counted loops and allow
a step to yield a batch to amortize the cost.

## Compatibility

An explicit new role opts a type into the change. Existing `iter` calls,
unrelated `next` names, collection operations and file scopes retain their
meaning. Lower the operation once for Wasm, CPython and native. No new
runtime object, ownership rule, ABI or Python dependency is needed.

## Verification

Check item types, generic substitutions, privacy, order-independent packages,
invalid declarations, callback inference, control flow, cursor reuse, guard
effects and captures. Exercise early exits on unbounded sources. Compare
whole-file and streamed training before and after adopting this protocol.

## Open questions

Future work can introduce fallible consumers and asynchronous sources. An
iterator today can choose a `Result` as its item and let the loop body decide
how to handle the error.

## Decision and evidence

Adopt explicit cursor steps. An ordinary method named `next` can retain
its own contract. The [loop checks](../tests/conformance/lazy_iteration.rs)
and [package tests](../tests/cli/protocols.rs) exercise the shared lowering,
lookup, visibility, order and diagnostic rules. A comparison of 412 existing
Wasm and CPython example artifacts found no byte changes.

The [token budget example](../examples/token_budget.goo) limits a batch by
its padded size. The [training loop](../workloads/byte_lm/src/main.goo)
uses `unfold` and `take` to consume the remaining updates. The
[streaming test](../tests/streaming.py) matched CPU checkpoint tensors
on both hosts and verified the read count on an early stop.
