# RFC 0150 · Context managers written in Goo

**Status** Proposed
**Opened** 2026-12-19
**Related work** [Receiver methods](0057-receiver-methods.md), [Uniform calls](0083-uniform-calls.md), [Python contexts](0148-python-contexts.md)

## Problem

A training loop can use `with torch::no_grad()` to bracket a probe.
A Goo library should be able to bracket a stage of the same loop, even
when compiled to WebAssembly with no Python imports. Manually pairing
calls in the caller makes it easy to miss a return, a loop transfer or
an error propagated by `?`.

## Guide

Save this as `stages.goo`. Run `goo run stages.goo` for WebAssembly,
`goo run stages.goo -t python` or `goo run stages.goo -t native`.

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
  with stage as name {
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
`as name` to discard the entry result. Use parentheses around a record
literal, as in `with (Stage { name: "probe" }) { measure(); }`.

An exit method such as `fn exit(self) -> bool { true }` is rejected.
Give it the result type `()` by omitting the return annotation. Use
`Result` and `?` in the caller for recoverable errors.

## Rules

- Keep `with manager { ... }` and `with manager as name { ... }` as
  statements. The manager starts with an identifier or a parenthesized
  expression. Parse `with(x)` as an ordinary call unless the closing
  parenthesis is followed by the binding or block of a `with` statement.
- Evaluate the manager expression once and keep its value through the
  block. For a Goo value check `manager.enter()` and `manager.exit()`
  at the header. Use the lookup order of a dot call with no written
  arguments. A method wins, followed by a lexical callback or function,
  then a callable field. A sibling file alone supplies no free function.
  Ordinary visibility, overloads, generics and defaults apply.
- Invoke `enter` first. Its result may have any type. The optional
  binding is immutable, local to the block and can shadow an outer
  name. `as _` discards the value. The block has unit type like a loop
  body. A successful entry always schedules one exit on the saved
  manager. Reassigning the source variable cannot redirect cleanup.
- Call `exit` when execution leaves the block, with the lexical bindings
  of the header. Evaluate its defaults at exit. Its result must be `()`.
  Run exits innermost first on fallthrough, `return`, `?`, `break` and
  `continue`, including labeled transfers. Evaluate a return or break
  value before cleanup. A transfer inside a block that stays within
  that block leaves the manager active.
- A Goo exit cannot suppress a transfer. A body that always returns
  also makes the whole statement return. A failed entry skips its own
  exit. A returned `Option` or `Result` is an ordinary entry value.
  To propagate a factory error before entry, write `with open()? as x`.
- A manager of type `PyObject` keeps [the Python protocol](0148-python-contexts.md)
  including exception suppression and possible fallthrough. Goo and
  Python managers can nest. An escaping Python exception runs intervening
  Goo exits before reaching an outer handler. A new exception from
  cleanup propagates in turn. Process termination and hard traps such
  as WebAssembly `unreachable` carry no portable unwinding guarantee.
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
hooks, invalid signatures, invalid block results and escaping bindings.

## Open questions

Patterns in `as`, multiple managers in one header and asynchronous
entry and exit would each need additional rules.

## Decision and evidence

Proposed in response to the request to make `with` a core language
feature. The guide makes the manager's result type and cleanup order
observable without depending on an installed library.
