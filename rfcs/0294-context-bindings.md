# RFC 0294 · Bind the entry result before a context manager

**Status** Proposed
**Opened** 2026-12-22
**Related work** [Python contexts](0148-python-contexts.md), [Goo managers](0150-core-context-managers.md), [Protocol methods](0151-protocol-methods.md), [Multiple managers](0224-multiple-context-managers.md)

## Problem

When opening a stream, Goo should show the name that will be available
in the block before the call that produces it. A scope such as
`with torch::no_grad() { ... }` needs no local name. Both cases should
work together in one header.

## Guide

Use `with name = manager { ... }` to keep the result of entering a
manager. Use `with manager { ... }` to discard that result. Both forms
run the same cleanup.

Save this as `steps.goo` and run `goo run steps.goo`. The first step
returns the next number on entry. The second step uses that number
without introducing another name.

```rust
struct Step { id: i32 }

fn step(id: i32) -> Step { Step { id } }

fn enter(s: Step) -> i32 {
  println("enter", s.id);
  s.id + 1
}

fn exit(s: Step) { println("exit", s.id); }

fn main() {
  with next = step(1), step(next) {
    println("body", next);
  }
}
```

```text
enter 1
enter 2
body 2
exit 2
exit 1
```

The same syntax works with a Python manager. Save this as `stream.goo`
and run `goo run stream.goo -t python`.

```rust
use python::io::StringIO;

fn main() {
  with stream = StringIO() {
    stream.write("Goo");
    println(str(stream.getvalue()));
  }
}
```

```text
Goo
```

Using `stream` after the block is an error. To inspect the manager
after cleanup, save it with `let source = StringIO();` before the
block and write `with stream = source { ... }`.

## Rules

- Each item in a `with` header starts with an optional identifier
  followed by a single `=`. The manager expression follows. Only this
  prefix introduces a binding. Comparisons such as `==` and named
  call arguments keep their usual meanings.
- Evaluate a manager once in the preceding scope. After successful
  entry, bind the result of `enter` or `__enter__` to a new immutable
  local. A matching outer name remains visible in the initializer and
  is shadowed for the rest of the header and the block. Leaving the
  block restores the outer name. The prefix never assigns to it.
- Omit the prefix or write `_ =` to discard the result. Parenthesize
  record literals as before. A grouped first manager before a comma
  uses a prefix, for example `with _ = (a), b { ... }`. This preserves
  calls to a function named `with`, including `{with(a), b}`.
- Enter items from left to right and close successfully entered
  managers in reverse order. Each item has the scope and nesting cost
  of a separate block. Protocol lookup, transfer handling, Python
  exception suppression and the available targets are unchanged.
- Reject a trailing `as name` on any manager and show how to put the
  name first. The `as` in `use ... as ...` and `.as::<T>()` is unchanged.

## Alternatives and costs

Python puts the binding after the expression. Keeping both spellings
would avoid migrating existing source but leave two ways to express
the same binding. Requiring `let` in the header would repeat a keyword
for each named manager. A single `=` matches other Goo initializers
while keeping the unbound form short.

## Compatibility

This changes Goo source. Rewrite `with StringIO() as stream { ... }`
as `with stream = StringIO() { ... }`. Apply that change independently
to each named item, keeping the original order. Unbound items and
Python source need no edits. The checked program, runtime protocols
and emitted file formats stay the same.

## Verification

Run both guide programs and compare grouped and nested headers.
Exercise shadowing, discard, macros, early exits and Python exceptions
on the applicable targets. Check diagnostics for misplaced bindings,
missing managers, mutation and names used outside their scope. Keep
ordinary `with` calls and assignments working.

## Open questions

Patterns and mutable entry bindings remain separate language choices.

## Decision and evidence

The maintainer requested the binding-first spelling and the existing
unbound form. Implementation and verification are pending.
