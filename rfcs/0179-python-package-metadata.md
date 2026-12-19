# RFC 0179 · Python wheel metadata in Goo packages

**Status** Implemented
**Opened** 2026-12-20
**Related work** [Local dependencies](0020-local-dependencies.md), [installable Python modules](0176-python-wheels.md)

## Problem

A project can already build a wheel with `goo wheel --requires torch`.
Every caller has to remember the flag, including callers packaging an
application that uses a local Goo library with its own Python imports.
The library author knows which distribution supplies an import. The
wheel builder may only see the Goo dependency.

## Guide

Keep the Python-facing name and runtime requirements in `Goo.toml`.
For example, put this manifest next to `src/lib.goo`.

```toml
[package]
name = "scores"
version = "0.1.0"

[python]
name = "goo_scores"
requires = ["torch>=2.6"]
```

```rust
use python::{PyObject, torch};

pub fn positive(values: PyObject) -> PyObject {
  torch::relu(values)
}
```

Use an environment with the matching CPython 3.14 interpreter and
PyTorch installed.

```sh
goo wheel
python3 -m pip install --no-index build/goo_scores-0.1.0-cp314-none-any.whl
python3 -I -c 'import goo_scores, torch; print(goo_scores.positive(torch.tensor([-1, 2])).tolist())'
```

This prints `[0, 2]`. The wheel records `torch>=2.6`. If the package
becomes a local dependency of another Goo package, that package's
wheel includes the same requirement. It keeps its own import name.

A build with `--requires 'torch==2.5'` conflicts with the minimum in
the manifest. Use a compatible version or remove the pin. The compiler
reports both requirements and where they came from.

## Rules

- Add an optional top-level `[python]` table. `name` is an optional
  string and `requires` is an optional array of strings. Reject unknown
  keys and wrong field types when loading the manifest. Check the
  Python naming and version rules only when building a wheel.
- Use `--name` when present, then the root's `[python] name`, then
  `[package] name`. Apply the import and distribution rules from
  [RFC 0176](0176-python-wheels.md) to the selected name. Continue
  to read the version from the root's `[package]` table.
- Collect requirements from the root and every distinct local package
  in the loaded graph, including transitive packages. Process a shared
  package once. Its wheel name and version have no bearing on the root
  wheel. Add any `--requires` arguments. A local Goo package is already
  compiled into the root module. It creates no implicit Python dependency.
- Use the existing requirement syntax in every source. A distribution
  can appear once per manifest and once on the command line. Compare
  identities with [Python name normalization](https://packaging.python.org/en/latest/specifications/name-normalization/).
  Reject duplicates within one source, including differently spelled
  names with the same identity.
- Across sources, keep the strongest compatible requirement. A bare
  name adds no restriction. Keep the largest minimum. An exact pin
  must satisfy all minima and equal all other pins. Compare numeric
  [release components](https://packaging.python.org/en/latest/specifications/version-specifiers/)
  as integers and treat missing trailing components as zero. Thus
  `2.10` exceeds `2.9` and `2.10.0` equals `2.10`. Do not limit a
  component to a machine integer.
- Emit a single [Requires-Dist](https://packaging.python.org/en/latest/specifications/core-metadata/#requires-dist-multiple-use)
  field per normalized distribution, sorted as before. Keep the exact
  spelling of the selected requirement. For equal constraints choose
  the lexicographically smallest full requirement in ASCII order.
  Diagnostics identify the manifest path or command line and the
  conflicting strings. A failed merge leaves existing wheels intact.

## Alternatives and costs

A root-only list keeps merging simple. It requires each application
author to track changes to the dependencies of every local library.
Collecting the entire graph can include dependencies for optional
code. Authors should reserve the list for required distributions.
Add optional requirements with `--requires` for a particular build.
The numeric subset makes conflicts easy to explain while limiting
the version ranges authors can express.

## Compatibility

Old manifests and wheel commands keep their defaults. The CLI can add
or tighten requirements. It cannot weaken a minimum from a dependency.
The table affects wheel packaging only. Keep module visibility and
name lookup, ordinary bytecode builds, Wasm, native code, PTX and
standalone extensions unchanged. Do not infer packages from imports,
contact a package index or install anything while building.

## Verification

Exercise the guide, both wheel targets, names and overrides, invalid
fields, cross-compilation without an interpreter and old CLI errors.
Use a diamond with shared dependencies and compare archives across
paths and declaration orders. Check minimum and pin conflicts, very
large components, repeated aliases and preservation of old outputs.
Install local wheels with and without a required dependency. Run the
installed training client and check its resulting state.

## Open questions

Optional dependency groups, platform markers, separate distribution
and import names and other version operators can be designed later.

## Decision and evidence

Implemented after checking offline installation of both module targets.
A project can now [keep wheel settings in its manifest](../docs/python.md#keep-wheel-settings-in-gootoml)
and get the same archive as an equivalent command-line build.
The [merger](../src/wheel/requirements.rs) compares version components
as decimal strings, with no fixed integer bound. Review also found that
Serde could interpret an array as positional fields. The [loader](../src/package.rs)
now requires a table.

[Package tests](../tests/cli/wheel_requirements.rs) cover shared
dependencies, version conflicts, order-independent bytes, invalid
tables and unchanged ordinary outputs. [Installer tests](../tests/wheel_install.py)
used local wheels on Linux x86-64 with CPython 3.12, 3.13 and 3.14.
The installed trainer resumed against CPU PyTorch on 3.14 and
produced the same 17 weight tensors as a continuous run.
