# RFC 0099 · Type context from later call arguments

**Status** Implemented
**Opened** 2026-12-17
**Related work** [Related literals](0029-related-literals.md), [Named arguments](0043-named-arguments.md), [Defaults](0044-default-parameters.md), [Callback context](0046-callback-context.md), [Result context](0049-result-context.md), [Uniform calls](0083-uniform-calls.md)

## Problem

In `fn invoke<T, U>(f: (T) => U, x: T) -> U` the value of `x` can tell us what the lambda takes. Before this change `invoke(x: 41, f: n => n + 1)` worked, but `invoke(n => n + 1, 41)` needed a parameter annotation. Reordering arguments can change effects. A receiver such as `[]` in `[].merge([65])` cannot even move to a later position in a dot call.

## Guide

```rust
fn main() {
  let code = choose(Option::None, 65);
  let items = [].merge([code, 66]);
  let answer = invoke(n => n + 1, 41);
  println(code, items, answer);
}

fn choose<T>(value: Option<T>, other: T) -> T { value.unwrap_or(other) }
fn merge<T>(left: [T], right: [T]) -> [T] { left + right }
fn invoke<T, U>(f: (T) => U, x: T) -> U { f(x) }
```

The program prints

```text
65 [65, 66] 42
```

The value `65` supplies the payload type for `Option::None`. The list on the right gives the empty receiver an element type. The argument `41` gives `n` the type `i32`.

`merge([], [])` still needs an element type. Write `let rows: [int] = merge([], []);` or `merge::<int>([], [])`. When a later call has several overloads, give the earlier argument a type or store the later result in a local first if moving it preserves the order of effects.

## Rules

- Use the ordinary lexical and receiver lookup rules. Only a single declared signature remaining after matching type argument counts, arity and labels can supply context. Keep the priority of receiver methods in either spelling and respect qualified paths. Do not pick an overload by guessing a type for a missing input.
- Keep explicit type arguments, known receiver arguments, result context and the existing rule for reordered named arguments. Use the formal parameter corresponding to each supplied expression. An omitted default supplies no evidence.
- When an argument lacks a type, preview the supplied expressions that share the missing type parameter. Match their shapes against their declared parameter types. Use complete, valid types to fill missing positions. The same rule applies to a receiver with a known nominal type and missing arguments, such as `Bin::Missing.extract(65)` on a generic enum `Bin<T>`.
- Preserve concrete information from earlier inputs, including inside a tuple or constructor. For example, `pair(([], 1n), (["a"], 2))` can establish `([str], int)` for `fn pair<T>(a: T, b: T) -> (T, T)`. The call `pair(1, 2n)` still fails because `1` already gave `T` the type `i32`. The same principle applies to a byte literal with the default type `bytes`.
- Reordered labels keep their existing priority. When an earlier declared argument has only partial information, preserve the widths of the first written argument if they already work. For example, `pair(b: (["s"], 1n), a: ([], 2))` still uses `int`. In `pair(b: (["s"], 2), a: ([], 1n))` the explicit `1n` can give the literal `2` its width. The same rule applies to `bytearray` and a byte literal. A variable of type `i32` or `bytes` never changes type.
- A repeated parameter in a tuple can receive evidence from a different field of the same argument. For `fn first<T>(both: (T, T)) -> T`, `first(([], [4]))` returns an empty list of `i32`. Only a complete component can supply an expected type to its expression.
- A lambda can receive parameter types from the other inputs. An annotated lambda can supply them. Do not infer a parameter from uses in its body. A missing result type may be supplied independently. Check all annotations, bodies, return paths and final argument types normally.
- The read-only preview has 65,536 steps across the call. The existing pass for reordered named arguments has its own equal allowance. It may follow block locals but cannot create a capture, leak a binding or assume a later guard has succeeded. A diverging branch supplies no type. When evidence is inconclusive or exceeds the limit, use ordinary type checking and its diagnostics.
- Lower every supplied argument exactly once in written order, then omitted defaults in declaration order. Preserve snapshots, short circuiting, early exits and the behavior of `?`. Wasm and CPython receive the same fully typed calls as with explicit specialization.

## Alternatives and costs

Requiring an annotation everywhere keeps the checker simpler. It also makes the order of generic parameters in a library interface matter for ergonomics. Trying each overload with each plausible argument type permits more expressions but makes inference depend on speculative checking, including captures and control flow. A bounded preview of one signature keeps those effects in the ordinary checker. Large or opaque expressions can still require annotations.

## Compatibility

[RFC 0102](0102-shared-parameter-types.md) answers the question about identical parameter types below. It lets several declarations supply the same fixed type for a written argument. Inference from other supplied arguments still requires a single declaration.

This extends calls that lacked sufficient evidence. It adds no syntax, runtime dispatch, package visibility or binary format. Existing explicit annotations, overloads and stored values keep their meanings.

## Verification

Compare implicit calls to explicit type arguments and qualified methods, including nested generic constructors, callbacks, aliases, imports, named arguments and defaults. Reject mismatched widths, competing signatures, cycles with no concrete information and inaccessible functions. Exercise the preview limit and deep nesting. Compare observable effects and generated programs on Wasm and all supported Python versions.

## Open questions

Should a future design let more than one candidate contribute identical parameter types? This proposal keeps the single-signature rule.

## Decision and evidence

Keep the existing lookup, use one applicable signature and leave every effect in the ordinary checker. During review, incomplete information from a reversed label could override an established literal width. A nested lambda could also lose the type of its return value. Preserving concrete fields and independently typed callbacks fixed both regressions.

The [checker tests](../tests/check.rs) cover missing evidence, explicit conflicts, overloads and the work limit. The [execution cases](../tests/conformance/argument_context.rs) cover the guide, guards, capture order, defaults, repeated fields and nested callbacks. The [package tests](../tests/packages.rs) check method visibility and import boundaries. [Reordered files and explicit types](../tests/order.rs) produce the same application and test artifacts. The [host example](../tests/fixtures/argument_context.goo) keeps closures alive through collection on [Wasm](../tests/wasm.rs) and [CPython](../tests/python.rs). See also the [packing example](../examples/packing/src/main.goo).
