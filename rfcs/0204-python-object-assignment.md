# RFC 0204 · Assign Python attributes and items

**Status** Implemented
**Opened** 2026-12-20
**Related work** [Indexed updates](0080-indexed-updates.md), [Python objects](0141-python-imports.md), [native Python](0143-native-python.md), [Python member names](0149-python-member-names.md)

## Problem

A Python project commonly updates a model flag, a dictionary field or
an optimizer's learning rate. Goo can read the same object with `.`
and `[]`, but a write requires a separate import and a call to
`builtins.setattr` or `operator.setitem`. The language needs to
distinguish a change to a live Python object from rebinding a local
Goo value.

## Guide

Run this package on CPython bytecode or a hosted Linux native target.

```rust
use python::builtins as py;
use python::types::SimpleNamespace;

fn main() {
  let group = py::dict(lr: 0.003);
  let optimizer = SimpleNamespace(param_groups: py::list([group]));
  let alias = optimizer;
  optimizer.active = true;
  optimizer.param_groups[0]["lr"] = 0.001;
  alias.type = "adamw";
  println(bool(alias.active), str(optimizer.type), float(group["lr"]));
}
```

```text
true adamw 0.001
```

The bindings stay fixed. Both names refer to the same Python object.
For a Goo collection, `let xs = [1]; xs[0] = 2;` still fails. Use
`let mut xs = [1];` for a local that can be rebound.

## Rules

- Add statements `receiver.name = value;` and `receiver[key] = value;`
  when the receiver has static type `PyObject`, including an alias
  for that type. The receiver may be a parameter, capture, imported
  object, call, attribute access, indexed lookup or other expression
  yielding a Python handle. Attribute names follow the existing member
  word rules, including Goo keywords. Numeric tuple selectors cannot
  name writable attributes.
- As with Goo's indexed updates, evaluate the receiver, then the key
  if present, then the right side, once each in that order. A later
  expression can rebind a local without changing the saved receiver
  or key. A failed or exiting operand prevents the write. Python
  assignment statements normally evaluate the right side first.
  Bind an effectful right side to a local first when porting code
  that relies on that order.
- Keys and assigned values follow ordinary Python argument rules,
  including explicit conversion of opaque results, target-specific
  handling of Goo containers, and identity for Python objects. No
  implicit read of the final attribute or item. Call the Python
  attribute or item setter exactly once. Preserve exceptions and
  context unwinding. Retain receivers, keys and values through calls
  to Python and garbage collection.
- A Python write does not require `mut`. The Goo binding and its
  type do not change. Rebinding a name still requires a mutable
  local. Preserve ordinary [Goo indexed updates](0080-indexed-updates.md)
  and [slice assignment](0084-slice-assignment.md). A nested Goo
  list or struct remains a value. A Python handle obtained from a
  Goo collection can still refer to a mutable Python object.
- Only plain `=` is added. Reject compound writes to Python items
  and attributes, direct Goo slice syntax on Python objects and
  assignment to qualified import paths. An explicit Python slice
  object is a valid key. There is no assignment expression or new
  rule for deletion or unpacking.
- Follow lexical scope, macro hygiene, callback capture and ordinary
  control-flow checks. Python imports keep their existing target
  restrictions. No host access is added to portable targets.

## Alternatives and costs

Explicit setter calls still work for dynamic attribute names. A
special mutable Python reference type would duplicate the identity
and aliasing already available through calls. Supporting compound
operations also needs rules for Python in-place methods, fallback
and side effects. Those questions remain separate.

## Compatibility

Previously valid Goo collection updates keep their behavior.
Previously rejected Python writes become available on bytecode,
hosted native Linux and extensions. No public C ABI change.
The Python object can reject the assignment at execution time.

## Verification

Exercise computed and nested receivers, aliases, closures, macros,
setters that reject a write, descriptors without a getter, mutable
rebindings in later operands, tuple keys, contexts and exceptions.
Check all three supported CPython versions, native hosting, extensions,
wheel installation and unchanged negative diagnostics for Goo values.
Use the statements in the trainer and verify its real optimizer
updates, restart, generation and evaluation.

## Open questions

Augmented assignment, deletion and native Goo record updates would
each need their own semantics.

## Decision and evidence

Implemented direct Python writes with the existing assignment order.
The [source checker](../src/check/assignment.rs) preserves the original
receiver and key even when later operands rebind their names.
[Host tests](../tests/fixtures/python_writes.py) passed on CPython
3.12, 3.13 and 3.14 as bytecode and Linux extensions. They exercise
write-only descriptors, error identity, context cleanup, retained
callbacks and reentry. [Compiler tests](../tests/cli/python_writes.rs)
also cover large attribute tables and rejection of invalid targets.

The [trainer](../workloads/byte_lm/src/main.goo) now updates the learning
rate through an optimizer parameter group. Training, validation,
checkpoint and installed-client comparisons passed with CPU PyTorch.
No Python runtime is added to portable packages.
