# RFC 0149 · Python names that coincide with Goo keywords

**Status** Implemented
**Opened** 2026-12-19
**Related work** [Named arguments](0043-named-arguments.md), [File modules](0082-file-modules.md), [Python imports](0141-python-imports.md)

## Problem

The mixed-precision training loop needs `inputs.device.type` to choose
the PyTorch autocast device. The parser rejects `type` at that position.
Using `getattr` works for a read, but users also encounter `match` on
regular expressions, the `enum` module and keyword arguments such as
`type:`. All of these names come from the Python API.

## Guide

Save this as `words.goo` and run `goo run words.goo -t python` or
`goo run words.goo -t native`. Both commands use the Python standard
library.

```rust
use python::re;
use python::re::match as match_start;
use python::types::SimpleNamespace;

fn main() {
  let token = SimpleNamespace(type: "word", match: "goo");
  let pattern = re::compile("[a-z]+");
  println(str(token.type));
  println(str(pattern.match(token.match).group()));
  println(str(re::match("g", token.match).group()));
  println(str(match_start("go", token.match).group()));
}
```

```text
word
goo
g
go
```

`use python::re::match;` would bind a keyword as a local name. Use
`as match_start`, as in the example. A module can need the same
treatment, for example `use python::enum as kinds;`.

## Rules

- In a selector after `.` and a named call argument before `:`, accept
  a word even when it is a Goo keyword. Keep tuple indexes and the
  existing identifier character rules. These positions introduce no
  local bindings. Ordinary Goo field, method and parameter lookup must
  still find a declaration.
- A Python import can use such words in the external path, including
  grouped imports. Require an ordinary Goo alias when the imported
  name would otherwise bind a keyword. A local module or dependency
  named `python` retains the ordinary Goo import rules.
- An imported Python value can select a member with `::` using the same
  vocabulary as a dot selector. Use normal file and block scope, even
  for an import written later. Keep Goo type and variant paths,
  declarations, variable references and aliases unchanged.
- Preserve the exact spelling for Python lookup, keyword passing and
  duplicate label checks. Evaluate each receiver and argument once in
  the existing order. Missing members still raise Python errors.
- Apply the rules to CPython bytecode, native applications and
  extensions. Checking requires no Python installation. Python imports
  still exclude WebAssembly.

## Alternatives and costs

`getattr` requires a dynamic call and a string literal. It remains useful
for names computed at runtime. Escaped identifiers would add a second
spelling for signatures, bindings and references throughout Goo.
Restricting the grammar change to lookup names keeps existing reserved
words. Qualified lookup needs the parser to distinguish imported Python
values from ordinary file aliases.

## Compatibility

Existing declarations, local names and successful calls keep their
meaning. Some invalid Goo lookups can now reach a more specific
diagnostic about the missing field or argument. The host ABI and
intermediate representation stay unchanged.

## Verification

Run the guide on all three supported CPython versions and native hosts.
Check grouped imports and aliases, file and block isolation, explicit
keywords on a Python function, descriptor effects, exceptions and
duplicate labels. Reject keyword bindings and misspelled Goo members.
Check ordinary modules named `python` and existing enum paths. Verify
the mixed-precision workload on CPU and CUDA.

## Open questions

Names with punctuation or spaces still need a dynamic lookup.
Escaping identifiers in Goo declarations would be a separate decision.

## Decision and evidence

The [parser](../src/parser.rs) distinguishes names used in a lookup
from local identifiers. [Import collection](../src/parser/imports.rs)
tracks Python bindings in each file and block. This needs no changes to
the bytecode or native calling conventions.

The [host checks](../tests/cli/python_names.rs) passed on CPython 3.12,
3.13 and 3.14, including native executables and extensions. The
[training workload](../workloads/byte_lm/src/model.goo) now passes
`inputs.device.type` directly to autocast. After 64 mixed-precision
updates on CPU and CUDA, both hosts matched all 17 checkpoint tensors
from the prior `getattr` implementation on each device.
