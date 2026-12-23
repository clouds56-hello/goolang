# RFC 0302 · Result propagation on CPython

**Status** Implemented
**Opened** 2026-12-22
**Related work** [Python errors](0187-python-result-errors.md), [callbacks](0196-python-batch-callbacks.md), [failure propagation](0299-failure-propagation.md), [context outcomes](0301-context-outcomes.md)

## Problem

A Python caller expects a successful value or an exception. A Goo caller
may propagate the same failure, inspect it, or save it for later. Constructing
a tagged pair at every return makes even `read(path)!` allocate a pair
and immediately take it apart. Raising every error straight through a
caller would skip effects between a binding and its use.

## Guide

A small reader recognizes one name. Compare the three callers in the
[playground example](../site/examples/saved_result.goo).

```rust
fn read(path: str) -> Result<str, str> {
  if path == "notes" { "Goo" } else { Result::Err("missing " + path) }
}

fn direct(path: str) {
  read(path)!.len()
}

fn mapped(path: str) -> Result<i32, str> {
  let saved = read(path);
  saved.map(text => text.len())
}

fn delayed(path: str) {
  let saved = read(path);
  println("finished reading");
  let content = saved!;
  content.len()
}

fn main() {
  println(direct("notes"), mapped("notes"));
  println(delayed("notes"));
  println(delayed("draft"));
}
```

```text
Result::Ok(3) Result::Ok(3)
finished reading
Result::Ok(3)
finished reading
Result::Err("missing draft")
```

`read` runs at the binding. The message in `delayed` prints after the
call and before the propagation point. The second call to `delayed`
skips `content.len()`. To skip the message as well, write
`let content = read(path)!;` before printing.

A possible mistake is to assume that `let text: str = read(path);`
extracts a success. It is a type error. Write `read(path)!` in a
compatible function, handle the failure with `match`, or choose a
fallback with `unwrap_or`.

## Rules

- The source type is `Result<T, E>`. It has distinct `Ok` and `Err`
  cases even for identical payload types and for `Err(None)`. Keep
  type inference, error widening and the meaning of `!` from RFC 0299.
- Evaluate the call and every supplied argument exactly once, in source
  order. A binding, a copy, or the unchanged arm of a success map can
  keep a pending failure. The mapper runs on success. An expression
  that supplies the mapper still runs on both outcomes.
- A direct CPython call to a Goo function returning an outer `Result`
  returns the successful payload or raises a private exception carrying
  the error. Straight propagation can use the call itself. Keep the
  private channel distinct from Python exceptions, including a host
  exception with the same type or message as a translated error.
- When work intervenes before propagation, run that work once after
  either checked outcome. A later transfer or exception can supersede
  the saved failure. If the original call raises an unrelated Python
  exception, follow normal Python unwinding immediately. Keep the
  caller's active Python exception visible during the intervening work.
- `match`, predicates, recovery, `map_err` and a discarded result can
  catch the private failure locally. A returned transformed error
  propagates its replacement. Observing the tag or a field does not
  require creating the full pair. Build the tagged value when a use
  requires one, including an argument, capture or collection element.
  Preserve the ordinary value convention at indirect calls where a
  generic consumer cannot know the callee's return representation.
- Run Goo cleanup and status hooks in lexical order. A Python manager
  sees a normal exit for a checked Goo return. A real Python exception
  still follows the Python manager protocol. Never pass the private
  exception to either manager.
- Python exports, bound methods and callbacks apply [RFC 0187](0187-python-result-errors.md)
  to the outer result automatically. A generated stub shows the success
  type. A checked Python binding, `PyObject::attempt`, a matching
  status hook or [`#try`](0304-runtime-exceptions.md) can capture an
  incoming Python exception. Immediate `#try(read(path)!)!` can
  forward a compatible checked failure through the protected region
  without building a temporary pair.
- Wasm, native Goo calls and C interfaces keep the tagged value
  convention. A native Python extension applies the same public
  conversion as a bytecode module.

## Alternatives and costs

Packing every call result makes branching and cleanup simple, at the
cost of allocations on the success path. Moving the call to the first
use would reorder effects. A plain Python `finally` also runs on
unexpected exceptions. A handler limited to the private failure can
share the intervening instructions with the success path and rethrow
the original exception only at `!`.

An exception has a cost on the failure path. Match-heavy code may
benefit from a separate value entry in the future. A compiler can keep
a tagged representation where it cannot prove a safe shortcut.

## Compatibility

Remove the former Python raises attribute. Python clients that unpacked
the outer pair now receive the successful value and handle an exception
on failure. Goo source signatures and stored results remain compatible.
The linked IR lists `result_slots` for locals eligible for separate
storage. A `TakePayload` instruction reads the payload and releases
the local's reference when its last use is proven. This avoids keeping
an entire tuple of tensors alive after destructuring. A later read,
loop back edge or cleanup that needs the value prevents this release.
Bytecode clients should inspect the emitted instructions for the actual
calling convention.

## Verification

Compare bytecode for all three supported CPython versions. Check direct
calls, delayed propagation, maps, matching, ignored failures, repeated
reads, escaping values and a caller already handling a Python exception.
Run the guide on CPython, Wasm and native. Verify that errors crossing
the Python boundary agree on identity, message and ordering.

## Open questions

Additional opportunities include proving propagation across complex
control flow and specializing calls through erased function values.

## Decision and evidence

The [linker](../src/link/results.rs) tracks which locals can hold a
split result. The [bytecode emitter](../src/python/emit/failures.rs)
and [forwarding analysis](../src/python/emit/failures/forwarding.rs)
choose which calls need a handler. The [instruction checks](../tests/cli/python_raises.rs),
[Python client](../tests/fixtures/python_raises.py) and
[portable tests](../tests/conformance/result_returns.rs) cover these
paths and the behavior of a stored error.
