# RFC 0176 · Installable Python modules

**Status** Implemented
**Opened** 2026-12-20
**Related work** [Package compilation](0001-package-compilation.md), [Python imports](0141-python-imports.md), [native extensions](0144-python-extensions.md)

## Problem

A developer moving one component out of Python should be able to
build once, install the result in a clean environment and run the
existing project tests. Copying a file into the checkout depends on
the import path and can hide stale artifacts. A Python installer needs
a distribution name, version, dependencies and compatible interpreter
and platform tags.

## Guide

Use the [numbers package](../examples/numbers/Goo.toml) from the
repository. Call the installed module `goo_numbers` to leave Python's
standard `numbers` import available. These commands target CPython
3.14. Choose the matching minor version for an older interpreter.

```sh
goo wheel examples/numbers --name goo_numbers --out-dir target/wheels
python3 -m venv target/wheel_env
target/wheel_env/bin/python -m pip install --no-index target/wheels/goo_numbers-0.1.0-cp314-none-any.whl
target/wheel_env/bin/python -I -c 'import goo_numbers, numbers; print(goo_numbers.describe(97))'
```

The last command prints `97 is prime`. For a locally compiled extension
on little-endian Linux with CPython development headers and Clang,
build with `-t extension`. A standard x86-64 CPython 3.14 build yields
`goo_numbers-0.1.0-cp314-cp314-linux_x86_64.whl`. Both wheels expose
the same imports. Use separate environments or explicitly reinstall
when comparing implementations of the same distribution version.

```sh
goo wheel examples/numbers --name goo_numbers -t extension --out-dir target/wheels
goo wheel workloads/byte_lm --requires torch --out-dir target/wheels
```

`--name ../module` is invalid. Use a single importable name. Installing
a wheel for a different Python minor version must fail. Rebuild it
with `--python-version 3.13` for CPython 3.13.

## Rules

- `goo wheel [package]` checks the same package graph as `goo build`.
  Require a `Goo.toml` version. For this first format accept one or
  more dot-separated decimal release components with no leading zeros
  except for `0` itself, a subset of
  [Python versions](https://packaging.python.org/en/latest/specifications/version-specifiers/).
  Keep ordinary builds independent of this restriction.
- `--name` selects the Python distribution and import name. Default to
  the Goo package name. Require an ASCII letter first, a letter or
  digit last, and permit ASCII letters, digits, hyphens and underscores
  inside. Replace hyphens with underscores for the import. Reject hard
  Python keywords. Preserve the chosen case for the import. Normalize
  the archive name and metadata directory using the
  [wheel naming rules](https://packaging.python.org/en/latest/specifications/binary-distribution-format/).
- `--requires` is repeatable. Each argument names a Python distribution,
  with an optional `>=` minimum or `==` pin in the supported release
  syntax. Check names using the
  [Python distribution rules](https://packaging.python.org/en/latest/specifications/name-normalization/).
  Reject duplicate normalized names. Use deterministic ordering in
  [core metadata](https://packaging.python.org/en/latest/specifications/core-metadata/).
  Users choose the distributions required by their complete package.
  Import paths alone do not identify them. Bundle local Goo dependencies
  into the compiled module as usual. Never install or download packages
  while building a wheel.
- Default to `-t python`. Use a single top-level sourceless `.pyc` and a
  `cp3XY-none-any` tag for the selected CPython minor version. Record
  `Requires-Python: ==3.XY.*` too. A wheel normally contains no bytecode.
  This target emits version-specific bytecode directly and can be built
  without a Python installation. Do not emit Python wrapper source.
- [RFC 0315](0315-function-targets.md) extends `-t python` for modules
  with native or Wasm functions. A wheel with Wasm and no native code
  keeps the `none-any` tag and declares the matching `goo-wasm-host`
  distribution. With native code, include the private libraries beside
  the bytecode, use local extension platform and ABI tags and mark the
  build `1mixed`. Include every file in `RECORD`.
- With `-t extension`, use the native extension compiler. Match the
  selected CPython minor to the native development configuration.
  Support ordinary release ABIs on little-endian Linux x86-64 and
  AArch64. Use matching CPython and ABI tags and a matching Linux
  [platform tag](https://packaging.python.org/en/latest/specifications/platform-compatibility-tags/).
  The wheel is for a compatible local system. No manylinux portability
  claim is made. Reject incompatible configurations. `--cuda` applies
  only to extensions and adds a `1cuda` build tag so it has its own path.
- Each ZIP archive has one public import module and a `.dist-info`
  directory with `METADATA`, `WHEEL` and `RECORD`. Store sizes and
  URL-safe unpadded SHA-256 digests of the other entries. Keep the
  record's own hash and size empty. Use deterministic entry order,
  permissions, compression and timestamps. The output goes to the
  package's `build` directory or `--out-dir`. Stage and replace a
  successful wheel using the same rules as other Goo artifacts.

## Alternatives and costs

Publishing a generated Python project would require a separate build
backend and introduce source wrappers. The existing binary outputs
already implement the Python boundary. A small Rust archive writer
using established ZIP and digest libraries adds dependencies to the
compiler. The wheel can be used directly by ordinary installers.
One build covers a single CPython minor. A native wheel also requires
a compatible platform, C library and other external runtime libraries.

## Compatibility

Keep `goo build`, existing manifests, Wasm and native executable targets
unchanged. A wheel has a single import name and no console entry point.
Installed code can still require optional Python packages and system
libraries. Bytecode packages containing scalar kernels retain their
existing scalar behavior. Use a native extension for tensor kernels.

## Verification

Run the guide. Compare archives built in different directories and
profiles and inspect entries, imports, metadata, digests and sizes
with an independent Python test. Cover names, aliases, invalid
metadata, duplicate requirements, version mismatches, unsupported
targets and preservation of old outputs on failure. Install both
types with an ordinary offline installer, check them in isolated
environments without access to the source tree, and run unchanged
client tests, including a real PyTorch step. Check missing Python
dependencies and incompatible wheel rejection.

## Open questions

Future work may add project metadata in the manifest, more version
specifiers, type stubs and platform auditing. Publishing to a package
index is separate from building a local wheel.

## Decision and evidence

Adopt a local, single-module wheel. Existing Python clients can install
a Goo component without carrying a build backend or compiler into the
client environment. The [writer](../src/wheel.rs) reuses the ordinary
emitters and verifies the native release against the selected headers.
See the [installation guide](../docs/python.md#install-a-compiled-module).

[CLI tests](../tests/cli/wheels.rs) and an [independent archive
reader](../tests/wheel_contents.py) check metadata, RECORD digests,
timestamps, imports, error handling and reproducibility. Debug and
release builds agreed on all 21 wheels for three packages and CPython
3.12 through 3.14, including CUDA kernel extensions. The CUDA check
verified embedded PTX and CPU imports on Linux x86-64. GPU execution
and AArch64 builds still need their respective hosts.

The [offline installer tests](../tests/wheel_install.py) ran the same
Python client against both targets on each minor release after deleting
the source package. Pip rejected incompatible wheels and missing
dependencies. The training environments inherited an existing CPU
PyTorch installation. Both installed targets matched the reference
client with and without Goo kernels. The [installed
trainer](../workloads/byte_lm/README.md#run-from-a-python-environment)
also reproduced all 17 checkpoint tensors after a restart.
