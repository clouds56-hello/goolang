# RFC 0289 · Infer methods assigned on a Python class

**Status** Implemented
**Opened** 2026-12-21
**Related work** [Python type sources](0259-python-type-sources.md), [Inherited calls](0260-python-inherited-methods.md), [Instance methods](0286-python-instance-methods.md), [Python stub output](0288-python-stub-output.md)

## Problem

After a team moves one method to Goo, its Python class assigns
`apply = transforms.apply`. Python binds the instance and mypy can
see the return type. A second Goo module sees `int` from the direct
function call and `PyObject` from the instance call. Repeating the
signature on the class would defeat the purpose of generating the stub.

## Guide

Save this as `transforms.goo`.

```rust
#[python(method)]
#[python(defaults)]
pub fn apply(self, value: int, step: int = 1n) -> int {
  self.adjust(value)$int + step
}
```

Save the following as `models.py` in the same directory.

```python
import transforms


class Counter:
  apply = transforms.apply

  def adjust(self, value):
    return value * 2


class Triple(Counter):
  def adjust(self, value):
    return value * 3
```

A Goo caller in `main.goo` can use the inherited method.

```rust
use python::models::Triple;

fn total(model: Triple) -> int {
  model.apply(4) + model.apply(4, step: 2)
}

fn main() { println(total(Triple())); }
```

```sh
goo build transforms.goo -t python --out-dir .
goo build transforms.goo -t pyi --out-dir stubs
PYTHONPATH=. goo run main.goo -t python
```

This prints `27`. Use `-t extension` for the module and `-t native`
for the caller to run the same example on the native Python host.
`model.apply(4, steps: 2)` fails at compile time. The exported name
is `step`.

## Rules

- Consider a single direct assignment to a name in a Python class.
  Follow a known module function, an explicit import alias or a
  qualified function on an imported module. Resolve the reference
  in the module containing the class. An assigned class, call,
  decorator, unknown descriptor or repeated definition retains
  dynamic behavior. Keep uncertainties local to the affected lookup.
- Require evidence of ordinary instance binding. A plain, undecorated
  function in Python source binds an instance. A stub may describe a
  native callable with different rules. Emit the comment
  `#[python(method)]` directly above each marked function in generated
  stubs. Only a stub with that marker promises instance binding. Match
  it on the line immediately preceding a parsed top-level declaration.
  It has no runtime effect.
- Require one unambiguous signature with a positional receiver. Use
  the function's own module for type names. Remove the first input
  from the call signature and retain the names, positional-only
  parameters, defaults, keyword-only inputs and result of the rest.
  Leave variadic and overloaded assignments dynamic. Keep the existing
  constructor and explicit `#[pyi]` rules.
- Respect ordinary Python method resolution order. An unrecognized
  override still hides an inherited signature. Keep the runtime lookup
  and call on the original object. A changed function is called, and
  an incompatible result fails the usual Python boundary check.
- Check for writes by the constructor, including those in known base
  classes. A literal `setattr` or `super().__setattr__` affects the
  named field. A computed name, unsupported constructor body or
  uncertain class scope can disable this extra inference. A direct
  definition can still supply a signature when a base has no source.
  As with other Python signatures, runtime checks cover behavior
  beyond the visible declarations.
- Use identical checks in bytecode and the native Python host. Reading
  declarations never executes Python. A live call still requires
  CPython. Standalone WebAssembly behavior is unchanged.

## Alternatives and costs

Assuming every name assigned to a class is a method would hide real
mistakes. A native built-in can be a perfectly good class attribute
without binding an instance. Inferring from the first parameter's
spelling would miss `model` and incorrectly accept an unrelated
function with a parameter named `self`.

Writing a local `#[pyi]` interface remains useful for dynamic
descriptors. A marker in generated declarations preserves a decision
already made by the exporting package. Other type checkers see an
ordinary Python signature. A tool that strips comments can remove
the additional information used by Goo.

## Compatibility

Regenerate a stub to include binding evidence. Older stubs and plain
native exports remain available dynamically. New information can
produce a diagnostic on a call that was previously unchecked. The
existing Python class and wheel need no runtime adapter.

## Verification

Run the guide on both targets, including a Python override, reentry
and a wrong result. Check aliases, declaration scope, argument errors,
uncertain assignments, import cycles, constructor shadowing, explicit
interfaces and normal module functions. Check mypy and a Python
PyTorch layer called from Goo.

## Open questions

Class methods, static methods, descriptor factories and arbitrary
assignments after class creation remain separate problems.

## Decision and evidence

The first probe inferred an integer when calling the export directly
but lost that type through a class attribute. The marker preserves
the exporter's binding decision. [Both callers](../tests/cli/python_assigned.rs)
now print `27`. Unmarked native functions keep their ordinary module
signatures. The tests cover reentry, re-exports, import cycles, dynamic
overrides, defaults, keyword arguments, shadowing and explicit interfaces.

Treating every attribute write as a possible override hid `forward` on
a real PyTorch layer. Its base initialized unrelated fields using literal
names. Tracking those names kept `forward` typed without special rules
for PyTorch. The [example](../docs/python.md#call-the-assigned-method-from-goo)
matched the Python output and gradients on CPU for both targets. A
replacement returning a different object raised `TypeError`.

The [stub checks](../tests/cli/python_stubs.rs) include mypy on Python
3.12 through 3.14. The generated stubs for eight local packages also
passed strict checking with the installed PyTorch declarations.
