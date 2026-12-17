# RFC 0043 · Named function arguments

**Status** Implemented
**Opened** 2026-12-17
**Related work** [Package compilation](0001_package_compilation.md), [functions and dispatch](0002_language_core.md), [unions](0007_union_dispatch.md), [explicit type arguments](0019_explicit_type_arguments.md), [local imports](0020_local_dependencies.md)

## Problem

A call such as `window(records, 25, 5)` gives little indication of which number is the starting offset and which is the count. Swapping two same-typed arguments is easy and can still pass the checker. Names already present in the declaration can clarify the call.

## Guide

```rust
fn main() {
  println(format(7, fill: "0", width: 3));
  println(42.format(width: 4, fill: "."));
  println(9.format(fill: "-", width: 3));
  println(convert(f: n => n * 2, value: 6));
  println(format(width: mark("w", 3), value: mark("v", 5), fill: "0"));
}

fn format(value: i32, width: i32, fill: str) -> str {
  let digits = str(value);
  fill * max(0, width - digits.len()) + digits
}

fn convert<T, U>(value: T, f: (T) => U) -> U { f(value) }

fn mark(label: str, n: i32) -> i32 {
  print(label);
  n
}
```

This prints

```text
007
..42
--9
12
wv005
```

The final line starts with `wv` because the width expression appears first. The call still passes `5` as the value and `3` as the width.

`format(7, width: 3, "0")` fails. Give the last argument its name, or put every argument in parameter order and omit all labels. A dot call already supplies the first argument, so `7.format(value: 9, width: 3, fill: "0")` supplies `value` twice.

## Rules

- A call may end with one or more `name: expression` arguments separated by commas. A trailing comma is allowed. All positional arguments precede the named ones. A label is an identifier and never reads a local variable. A path such as `Option::Some(3)` remains an ordinary expression.
- Only a call resolved to a declared function supports labels. This includes an imported alias, a method resolved to a function and an explicitly specialized function call. Lookup and shadowing rules are unchanged. Built-ins, function values, callable fields and enum constructors have positional signatures. Record literals keep their field syntax.
- A receiver supplies parameter zero. Positional values fill the remaining prefix. Each label selects a remaining parameter by its exact source name. A discarded `_` parameter is positional. Every parameter must receive exactly one value. Reject repeated assignments, missing inputs, unknown labels and positional arguments following a label. Diagnose the offending label or value where available.
- Resolve the whole package before matching calls. Parameter names never distinguish otherwise duplicate declarations. For an overload set, first consider arity, explicit type arguments and the ability to bind the provided labels. If this leaves a single candidate, check each argument with the context of its declared parameter. In a generic call the checker can inspect a later expression that supplies an earlier parameter. This allows `convert(f: n => n * 2, value: 6)` even though the text places the lambda first.
- The [type preview](0029_related_literals.md) shares a bounded amount of work across the arguments of a call. It only uses complete types and cannot introduce bindings or narrow a variable. [RFC 0049](0049_result_context.md) allows the preview to follow local bindings in a later argument's block. [RFC 0099](0099_argument_context.md) lets a later declared parameter fill a missing type too. If its type remains unclear, annotate the lambda or supply explicit type arguments. A value that never returns provides no evidence for a type parameter.
- When more than one candidate remains, no single candidate supplies contextual types. Check argument types once, then compare viable signatures with their parameters aligned to the written arguments. Use the existing most-specific rule. A tie stays ambiguous. File or declaration order cannot choose the winner.
- Evaluate the receiver first, then each written argument once from left to right. Effects, snapshots, captures, early returns and `?` follow that order. Only after those evaluations does the call pass values in the declaration's parameter order.
- Named calls use the ordinary positional calling convention on both targets, including for tail recursion. Public exports retain their existing arity and parameter order. No label information is required at runtime.

## Alternatives and costs

Using `name = value` would resemble assignment. A colon follows the field syntax already used in Goolang. Including argument names in function types would make signatures depend on local binding names and require rules for assigning functions with different parameter spellings. Keeping labels on direct calls makes them a source-level property of declarations.

## Compatibility

[RFC 0102](0102_shared_parameter_types.md) extends the multiple-candidate rule. Several declarations can supply the same fixed parameter type after aligning each label to its slot. They still compete using the actual argument types.

Existing positional calls keep their meaning and binary layout. Renaming a parameter can affect callers that spell its name, so names in a public function are part of its source interface. Changing the local alias used to import a function leaves its parameter names alone. [RFC 0044](0044_default_parameters.md) extends these rules to allow omitted arguments on declarations with defaults.

## Verification

Run the guide on both targets. Exercise generic functions and explicit type arguments, argument order with side effects, earlier returns and faults, lambda inference, context for unions and byte literals, imported aliases, overloaded signatures with different parameter orders, recursion and calls with many arguments. Check diagnostics for every binding error and unsupported target. Compare artifacts and host parameter order before and after adding redundant labels, including shuffled and relocated packages.

## Decision and evidence

Keep labels on direct calls. A first prototype checked arguments in declaration order and then moved the emitted code. That let a guard affect an expression written before the guard. The checker now reads type evidence without emitting code and checks each argument in source order. A returning guard can narrow a later argument only.

The [execution tests](../tests/conformance/named.rs) run the guide, trace argument evaluation and exercise propagation, captures, overloads and 500,000 rotating tail calls. The [diagnostic tests](../tests/check.rs) check source spans and bounded inference. The [package tests](../tests/order.rs) compare all eight application and test artifacts with and without redundant labels. [Python](../tests/python.rs) and [Wasm](../tests/wasm.rs) call public functions positionally and inspect 20,000 retained rows. The [history example](../examples/history.goo) uses named page sizes and offsets.
