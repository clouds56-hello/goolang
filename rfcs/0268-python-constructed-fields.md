# RFC 0268 · Infer Python fields initialized with a class call

**Status** Implemented
**Opened** 2026-12-21
**Related work** [Source discovery](0259-python-type-sources.md), [Attribute reads](0261-python-attribute-reads.md), [Field signatures](0265-python-attribute-signatures.md), [Named views](0266-named-python-views.md)

## Problem

The [original PyTorch model](../examples/causal_epoch/host.py)
assigns `self.embedding = nn.Embedding(256, 32)` in `__init__`.
Even with both modules available in `type_paths`, a Goo caller gets
`PyObject` for `model.embedding.weight`. The constructor already
names the layer class. Use it when the source gives a clear answer.

## Guide

Save this sample as `layers.py`.

```python
class Model:
  def __init__(self):
    self.projection = Scale(3)


class Scale:
  factor: int

  def __init__(self, factor):
    self.factor = factor

  def __call__(self, value: int) -> int:
    return self.factor * value
```

Put `main.goo` in the same directory. Run
`PYTHONPATH=. goo run main.goo` so Python can import `layers`.

```rust
use python::layers::Model;

fn main() {
  let model = Model();
  let project = model.projection;
  println(project(4) + model.projection.factor);
}
```

```text
15
```

Goo infers `Scale` for the saved layer and uses its `__call__`
signature. Passing `false` to `project` fails during checking.
Pass an integer as above. If the layer can change to an unrelated
class, use a [view](0266-named-python-views.md) with the intended
interface or a dynamic receiver.

## Rules

- In a Python implementation file, look for a direct assignment
  `receiver.field = Class(...)` in an ordinary undecorated
  `__init__`. Use the first positional parameter as the receiver.
  Require one target and one write to the attribute in this
  constructor. Ignore candidates inside branches, loops and nested
  scopes. An explicit annotation in the class or constructor,
  a declared method or a property takes precedence.
- Resolve a simple or dotted callee in the declaring module using
  the existing module and class reader. Support imports, aliases,
  re-exports and classes defined later. Require an actual class
  definition. Calling a function, indexing a registry and calling
  a value returned by another expression do not establish a class.
  For a child defined in a submodule of the receiver's public
  module, prefer the public name when both paths resolve to the
  same class. Preserve existing explicit annotation paths.
- Rule out shadowing by parameters and local bindings. Discard
  inference on receiver reassignment, competing writes or deletion.
  Remain conservative for complex control flow, nested definitions,
  dynamic mutation and unsupported binding forms. No general Python
  data flow analysis is required. Keep `.pyi` preference and
  per-package type paths. Never import modules during checking.
- Use the result like a class-typed attribute for inherited lookup,
  method calls, callable fields, chained reads and overloads.
  Inherit an inferred field only when Python's method resolution
  order selects the initializer that assigned it. An overriding
  initializer can skip the base, even when that base appears next.
  Named views and file-local signatures keep priority. Access the
  live Python object once on every read. Check the instance against
  the discovered class when read. A saved reference remains the
  object that was read. Keep Python in charge of writes and hooks.
- Use the same checks on bytecode and native Python hosts. Wasm
  continues to reject Python imports. No runtime source files or
  new wheel metadata are required.

## Alternatives and costs

An explicit signature covers a model even when no sources are
available. Requiring one for every direct child repeats the existing
Python architecture. Following arbitrary factories, conditionals or
aliases of the receiver would require substantially more analysis.
Even a syntactic class call can return another object through
`__new__` or a metaclass. Runtime checking protects the declared
type in those cases.

## Compatibility

A newly known layer can change overload selection, expose a call
error at compile time or reject an incompatible replacement at
runtime. A model that deliberately swaps architectures can use an
explicit layer view with a common base class. Set `type_paths = []`
to disable source discovery for a package.

## Verification

Run the guide and exercise aliases, inherited fields, scope, local
shadowing, explicit declarations, unsupported constructors and
stale results. Check without an interpreter. Use the original
Python byte predictor and installed PyTorch sources to check layer
types, weight identity, hook effects, replacements and gradients.

## Open questions

Inferring arbitrary factory results, computing an entire method's
return type from its body and inferring fields from Goo writes
remain separate design questions.

## Decision and evidence

Implemented after local discussion and Codex self-review. The
[Rust reader](../src/resolve/pyi/reader/constructed.rs) collects
potential writes across the initializer. The [resolver](../src/resolve/pyi/sources.rs)
confirms the class and the active initializer before exposing a
type. Review added two cases. An overriding initializer can skip
the base assignment. A transformer can import a layer from an
internal module while exposing the same class in `torch.nn`.

[Tests](../tests/cli/python_constructors.rs) cover the guide,
ambiguous writes, inheritance, source priority and checking without
an interpreter. The [PyTorch comparison](../tests/fixtures/constructed_layers.py)
checks the unmodified Python predictor, original parameters, hook
effects, exact gradients and replacement on bytecode and native
extensions. It also reads `TransformerEncoderLayer.self_attn.out_proj.weight`
and `linear1.weight` and confirms that both receive gradients.
