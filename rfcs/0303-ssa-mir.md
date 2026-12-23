# RFC 0303 · Typed SSA control flow

**Status** Implemented
**Opened** 2026-12-22
**Related work** [Package compilation](0001-package-compilation.md), [typed HIR](0296-typed-hir.md), [context outcomes](0301-context-outcomes.md), [CPython propagation](0302-python-result-propagation.md)

## Problem

A source expression has a type, but an emitted local can hold several
unrelated values over its lifetime. Consider a call that produces a
`Result`, a print, then `!`. An optimizer needs to know which call the
guard inspects, which side effects precede it and where its failure goes.
A loop raises the same question each time it rebinds a variable.

We want a common representation where we can answer these questions
before choosing a target or reusing slots. Goo still has ordinary mutable
bindings and garbage-collected objects.

## Guide

Save this program as `choice.goo`.

```rust
fn choose(flag: bool, a: i32, b: i32) -> i32 {
  let x = if flag { a } else { b };
  x + 1
}

fn main() {
  println(choose(true, 4, 9), choose(false, 4, 9));
}
```

`goo run choice.goo` prints the following.

```text
5 10
```

`goo mir choice.goo` shows the mid-level intermediate representation
(MIR). In static single assignment (SSA) form each value has one
definition. Find the definition of `%4` in `choose`.

```text
fn choose(%1: bool, %2: i32, %3: i32) -> i32 {
  bb0(%0: env):
    branch %1, bb1, bb2
  bb1:
    goto bb3(%2)
  bb2:
    goto bb3(%3)
  bb3(%4: i32):
    %5: i32 = const 1
    %6: i32 = add %4, %5
    return %6
}
```

The two incoming edges supply `%2` and `%3` respectively. One runs on
each call. The block parameter `%4` names the chosen value and has type
`i32` along either edge. The same mechanism passes the changing state
of a loop back to its header. In the [loop example](../site/examples/ssa.goo),
change the limit from 9 to 8 to sum the even numbers instead of the odd ones.

Using `goto bb3(%1)` here would supply a `bool`. The verifier rejects
the edge. At source level, changing the first arm to `{ flag }` gives a
type error before MIR construction. Use two `i32` arms to keep the
addition well typed.

In the playground select a value or block to find its definition. Compare
HIR for source decisions, MIR for control flow, IR for local slots and
Bytecode for CPython instructions. `goo mir --json` and the MIR download
give the whole graph, including generated helpers.

## Rules

1. Check every declaration in the package. Link the entry point, exports
  and their reachable helpers in deterministic order. Construct MIR for
  every retained function, including test roots. HIR recording is optional.
  Normal compilation always uses MIR.
2. A function's values and blocks have independent dense indices. Entry is
  block zero. Its first input is the closure environment, followed by the
  parameters in signature order. A definition is an input, a block
  parameter or the result of an operation. A use must be dominated by its
  definition. Inside a block a definition must precede its use.
3. Each block ends in one terminator. A branch supplies one argument per
  destination parameter with the same type, evaluated in the predecessor.
  All arguments arrive together. Backedges obey the same rule. Only live
  locals need merge parameters. Constant and field indices, function
  indices and SSA operands are distinct.
4. Checked Goo types are retained where available. Exported functions
  keep their nominal Goo signatures even when the Python interface
  expands a transparent enum to a union. A projected payload can have
  a distinct SSA type and still share storage with the original value
  when neither is reassigned. `env` describes the
  hidden environment. `word` is internal storage with an erased layout.
  A guarded projection or pending transfer can be inactive on some
  paths. The `inactive` marker can only feed an edge and emits no load.
  An assignment creates a new value. Mutations through a handle still
  affect the referenced object, and reads and effects stay ordered.
5. `branch_result` distinguishes `Ok` from `Err`. It can use a previously
  evaluated discriminator. Only the corresponding arm can project or
  forward a known payload. `propagate_err` forwards the error even when
  caller and callee have different success types. A pair, list or nullable
  union with a similar layout supplies no evidence of a `Result`.
6. A protected operation with a potential runtime exception uses `invoke`.
  The normal successor receives its result as a separate input, shown in
  square brackets. The unwind successor sees the earlier definitions.
  A returned `Err` takes the normal edge. Outside protected code, an
  uncaught exception leaves the function. `catch F` selects the handler
  for a matching [exception class or union](0304-runtime-exceptions.md)
  and relays other failures. `catch_python` labels the same operation
  for a binding that receives an untyped Python object.
7. Successful Python entry activates the manager and supplies any binding.
  Return, break, continue, fallthrough and unwind route through each
  crossed cleanup. A Goo cleanup resumes the pending transfer after its
  exit code. A Python exit may suppress an exception or raise another.
  The existing [status hook](0301-context-outcomes.md) can translate a
  Goo error or allow execution to continue.
8. Verify the graph before and after optimization. Lower the verified
  operations and transfers into structured code for existing emitters.
  A private layout records nesting by block ID. Versions of a checked
  local share a virtual home. Edge arguments can coalesce into that home,
  with explicit moves for forwarded inputs. Check that a move can run
  on its edge and cannot overwrite any argument still to be read.
  Tail-call rewriting and physical slot reuse follow this step.

## Alternatives and costs

LLVM-style phi instructions and block parameters express the same join.
Putting the arguments on edges keeps them next to the branch that chooses
them. Loop inputs also read like function parameters. Adding a predecessor
requires supplying all its arguments.

An inspection-only graph would cost less on ordinary builds. It could
diverge from the executable code, especially around guards and cleanup.
The shared pass costs graph construction, dominance analysis and
verification per linked function. Ordinary builds release each graph
after lowering. The inspection API retains the graphs on request.

Keeping the structured layout lets the current Wasm, CPython and native
emitters use their existing control constructs. A pass that changes the
shape of the graph must also preserve or rebuild that layout.

## Compatibility

Goo source syntax and public calling conventions stay the same. The
Rust library adds `Package::check_with_mir()`, returning the backend
program, HIR and MIR from one check. An HIR `linked_function` names
the same function in both later views. Backend-only tail workers can
extend the IR table. Rust clients matching IR operations exhaustively
must handle `ResultTag` and `MakeResult`. The compiler now keeps private
type information on `ir::Function` during checking. Rust callers obtain
functions from a checked package. Listings and JSON are compiler
inspection formats. Value numbers and physical local numbers can change.

## Verification

- Run `cargo test --test cli -- mir::` for text and JSON, malformed
  graphs, liveness, protected inputs, helper selection and errors.
- Run `GOO_TEST_NATIVE=1 cargo test --test conformance -- mir::` for
  mutable snapshots, closure calls, loops and nested exits on CPython,
  Wasm and a supported native host.
- Compare [saved results](../site/examples/saved_result.goo) in MIR
  and bytecode. The write in `delayed` must run once before the guard.
  In `direct` an unchanged failure can leave without a local catch.
- Run the [playground checks](../site/README.md) to compare both exports
  against the CLI and check navigation across views.

## Open questions

The first passes preserve structured control flow. Future work can
move further target-independent optimizations here and evaluate direct
graph emission for individual targets.

## Decision and evidence

The design discussion chose typed SSA with block arguments. The
[builder](../src/mir/build.rs) constructs the graph. The
[SSA pass](../src/mir/ssa.rs) places parameters at iterated dominance
frontiers where the incoming value is live. [Result recovery](../src/mir/results.rs)
uses nominal types and reaching definitions. The [verifier](../src/mir/verify.rs)
checks both the original and optimized graph. The [inspection tests](../tests/cli/mir.rs),
[execution tests](../tests/conformance/mir.rs) and
[browser tests](../site/tests/browser.ts) cover this contract.
