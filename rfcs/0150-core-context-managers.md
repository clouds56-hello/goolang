# RFC 0150 · Context managers written in Goo

**Status** Implemented
**Opened** 2026-12-19
**Related work** [Receiver methods](0057-receiver-methods.md), [Uniform calls](0083-uniform-calls.md), [Python contexts](0148-python-contexts.md)

## Problem

A training loop can use `with torch::no_grad()` to bracket a probe.
A Goo library should be able to bracket a stage of the same loop, even
when compiled to WebAssembly with no Python imports. Manually pairing
calls in the caller makes it easy to miss a return, a loop transfer or
an error propagated by `!`.

## Guide

Save this as `stages.goo`. Run `goo run stages.goo` for CPython,
`goo run stages.goo -t wasm` for WebAssembly or `goo run stages.goo -t native`.

```rust
struct Stage { name: str }

impl Stage {
  fn enter(self) -> str {
    println("begin", self.name);
    self.name
  }

  fn exit(self) {
    println("end", self.name);
  }
}

fn train(stage: Stage) -> i32 {
  with name = stage {
    println("running", name);
    return 42;
  }
}

fn main() {
  println(train(Stage { name: "update" }));
}
```

```text
begin update
running update
end update
42
```

`name` is a `str`. The original `Stage` receives both calls. Omit
`name =` to discard the entry result. Use parentheses around a record
literal, as in `with (Stage { name: "probe" }) { measure(); }`.

An exit method such as `fn exit(self) -> bool { true }` is rejected.
Use `exit(self) -> ()` for cleanup. To handle errors, use
`exit(self, status: Result<(), E>) -> Result<(), F>` or a status of
type `Outcome<E>` as described in
[RFC 0301](0301-context-outcomes.md).

## Rules

- Write `with name = manager { ... }` or `with manager { ... }`.
  Only an identifier followed by a single `=` at the start of the
  item introduces a binding. Comparisons and named call arguments
  keep their usual meaning. A manager can start with an identifier,
  a macro invocation, a macro variable or parentheses. Parse `with(x)`
  as a call unless the closing parenthesis is followed by the block.
- Evaluate the manager expression once and keep its value through the
  block. For a Goo value resolve `enter` and `exit` at the header.
  Use the lookup order of a dot call.
  A method wins, followed by a lexical callback or function,
  then a callable field. A sibling file alone supplies no free function.
  Ordinary visibility, overloads, generics and defaults apply.
- Invoke `enter` first. Its result may have any type. The optional
  binding is immutable. It shadows an outer name only after entry, so
  the manager expression can still read the outer value. `_ =` discards
  the result. The statement discards a successful final value and
  propagates a final `Result` error. A successful entry schedules
  one exit for the outcomes the manager handles. Reassigning
  the source variable cannot redirect cleanup.
- Call `exit` when execution leaves the block, with the lexical bindings
  of the header. Evaluate its defaults at exit. A cleanup-only exit
  returns `()`. An exit taking a status returns `Result<(), F>`.
  Run exits innermost first on fallthrough, `return`, `!`, `break` and
  `continue`, including labeled transfers. Evaluate a return or break
  value before cleanup. A transfer inside a block that stays within
  that block leaves the manager active.
- A cleanup-only exit preserves the transfer. A status hook can
  suppress an error or replace a transfer with a new error. A body
  that always returns successfully also makes the statement return,
  unless the hook can catch a runtime exception.
  A failed entry skips its own
  exit. A returned `Option` or `Result` is an ordinary entry value.
  To propagate a factory error before entry, write `with x = open()!`.
- A manager of type `PyObject` keeps [the Python protocol](0148-python-contexts.md)
  including exception suppression and possible fallthrough. Goo and
  Python managers can nest. An escaping exception runs intervening
  cleanup-only exits and reaches the first matching status hook or
  outer handler. A new exception from
  cleanup propagates in turn. Process termination and hard traps such
  as WebAssembly `unreachable` carry no portable unwinding guarantee.
- In a package that imports Python, keep the previous `PyObject` hint
  when a generic manager has an unconstrained result. An independently
  typed receiver determines its own protocol. The hint cannot choose
  between overloads.
- Support ordinary Goo code on WebAssembly, CPython and native targets.
  No host import, destructor, ownership rule or change to garbage
  collection is needed. Numerical kernels still exclude context blocks.

## Alternatives and costs

Scoped callbacks would require separate rules for returning or breaking
out of the caller. A nominal interface would require a declaration for
every adapter. Reusing ordinary lookup lets a package adapt an existing
type with two local functions. The compiler must keep the manager live
until cleanup and distinguish loop transfers that cross a scope.

## Compatibility

The protocol introduces no reserved names. Calls to functions named
`with`, `enter` and `exit` still work. RFC 0148 remains the specification
for a Python manager. Using only Goo managers keeps the program portable.

## Verification

Run the guide on all targets. Check saved receivers, binding types and
captures, lexical imports, private and generic methods, defaults and
callbacks. Check cleanup order on every structured transfer, including
propagation from an operand. Exercise nested Python managers, failing
entry and exit, exception chaining and suppression. Reject missing
hooks, invalid signatures, incompatible error types and escaping bindings.

## Open questions

Patterns in bindings and asynchronous entry and exit would each need
additional rules. [RFC 0224](0224-multiple-context-managers.md) covers
multiple managers in one header.

## Decision and evidence

On 2026-12-22 we put the optional name before the manager to match
the order of other initializers. The [parser](../src/parser.rs)
recognizes the prefix independently for each item. The conformance
tests cover comparisons, shadowing and discarded results. Across
eight programs and packages the change preserved all 33 compared
artifacts for CPython 3.12 through 3.14, Wasm, native Linux and
compiled extensions.

Keep one statement and select the protocol from the manager's type.
This lets a library supply a typed resource or a pair of lexical
adapters without requiring a Python host. On 2026-12-22
[RFC 0301](0301-context-outcomes.md) added the second exit signature.
The checker tracks possible suppression when a failure crosses it.

The [checker](../src/check/contexts.rs) reuses the [call resolver](../src/check/calls/protocol.rs).
The [conformance tests](../tests/conformance/contexts.rs) run the
guide and verify cleanup across loop transfers, propagation, recursion,
closures and collection. The [CLI tests](../tests/cli/contexts.rs)
cover lexical imports, visibility, inference and rejected programs.
The [host tests](../tests/contexts.py) compare nested managers with
Python on CPython 3.12 through 3.14. The [extension tests](../tests/extensions.rs)
also exercise chained failures in a library with no Python imports.

Run `goo run examples/training_report.goo` to see two scopes close
on a missing value while the outer report continues. The same
[example](../examples/training_report.goo) runs on Wasm, CPython
and native targets.
