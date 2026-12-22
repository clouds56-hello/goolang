# RFC 0151 · Protocol methods

**Status** Implemented
**Opened** 2026-12-19
**Related work** [Receiver methods](0057-receiver-methods.md), [Uniform calls](0083-uniform-calls.md), [Loop sources](0131-loop-sources.md), [Context managers](0150-core-context-managers.md)

## Problem

A reader may already have `open`, `close` and `lines` methods. Using
the reader with `with` and `for` currently requires wrappers or imports
with particular names. Libraries also need a way to say which operation
a method implements and have the compiler check that declaration.

## Guide

```rust
struct Batch { samples: [i32] }

impl Batch {
  #[protocol(enter)]
  fn open(self) -> Self { self }

  #[protocol(exit)]
  fn close(self) { println("closed"); }

  #[protocol(len)]
  fn size(self) -> i32 { self.samples.len() }

  #[protocol(iter)]
  fn rows(self) -> [i32] { self.samples }

  #[protocol(str)]
  fn label(self) -> str { "batch" }
}

fn main() {
  let data = Batch { samples: [7, 9] };
  with batch = data {
    println(str(batch), len(batch));
    for n in batch { println(n); }
    println(batch.size(), batch.len());
  }
}
```

```text
batch 2
7
9
2 2
closed
```

`#[protocol(exit)] fn close(self) -> bool { true }` fails even if
nobody opens a batch. Omit the result type and return unit. To expose
a separate success flag, provide an ordinary method that returns it.

## Rules

- Write `#[protocol(role)]` on one receiver method in an `impl` for a
  local struct or enum. The attribute is compiler defined. An attribute
  takes one identifier. Each method can declare one role. Check duplicate
  roles across all blocks for the same type, independently of source order.
- Keep the written method name. Also accept the protocol name for receiver
  lookup, including uniform calls, bound methods and implicit calls.
  `Batch::size(data)` uses the written name. No extra package or qualified
  name is introduced. An explicitly annotated `fn len(self)` is fine, but
  a separate receiver method named `len` would make this role ambiguous.
- The receiver suffices for a call, except when `exit` also requires
  a `Result<(), E>` status. Permit defaulted parameters and `using`
  callbacks. Use ordinary generic `impl` parameters. Disallow
  additional method type parameters and `multi` on a protocol declaration
  so a role identifies one signature on a concrete receiver.
- Check these results at the declaration. `enter` returns any type.
  `exit(self)` returns `()`. An exit with a status must return
  `Result<(), F>` under [RFC 0301](0301-context-outcomes.md).
  `iter` returns a directly iterable type as in
  RFC 0131. `len` returns `i32`. `str` returns `str` and controls explicit
  conversion, leaving structural display in the hands of the caller.
  Reject unknown roles.
- Keep receiver visibility and precedence. Calls through the protocol
  name obey exactly the same access checks as calls by the written name.
  Free adapters follow ordinary lexical lookup. A sibling file cannot
  silently supply a free adapter. Built-in iteration and Python context
  handling are unchanged.
- Apply normal default evaluation, cleanup and call order. Resolve the
  mapping statically before generating WebAssembly, CPython or native
  code. It adds no runtime table or exported wrapper.

## Alternatives and costs

Special punctuation in the name would reserve symbols needed for macros.
Fixed names already work, but force an extra function when the operation
has a natural domain name. An explicit role costs an additional lookup
at compile time and requires an ambiguity check.

## Compatibility

Previously valid programs keep their names and behavior. Unannotated
`enter`, `exit` and `iter`, ordinary methods and lexical functions continue
to work. A library can opt in one method at a time.

## Verification

Run the guide on all three targets. Exercise an imported generic type,
declaration order, ordinary and implicit calls, private methods, defaults,
callbacks, cleanup and name collisions. Reject malformed attributes,
unsupported targets, duplicate roles and invalid signatures at declaration.

## Open questions

Operator roles need separate rules for operands and result inference.
User-defined attributes and explicit macro invocations need expansion
and scope rules.

## Decision and evidence

The design discussion selected `#[protocol(enter)]` with an ordinary
method name. The [macro rules](0152-compile-time-macros.md) use `#`
for invocations and `$` for captures. Keeping the existing call
resolver lets library authors opt in without changing callers.

The [resolver](../src/resolve/protocols.rs) checks declarations and
records the receiver aliases. The [conformance suite](../tests/conformance/protocols.rs)
runs this guide and exercises generic receivers, bound methods, lexical
precedence and callbacks in defaults. The [CLI suite](../tests/cli/protocols.rs)
checks diagnostics, dependencies and private methods.
