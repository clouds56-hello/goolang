# RFC 0152 · Compile-time expression and declaration macros

**Status** Implemented
**Opened** 2026-12-19
**Related work** [File modules](0082-file-modules.md), [Block imports](0086-block-imports.md), [Protocol methods](0151-protocol-methods.md)

## Problem

A library wants to instrument a function, check a condition lazily or
inspect an intermediate value. An ordinary call evaluates its arguments
before entering the function. A runtime wrapper also has to reproduce
the wrapped signature, including type parameters and defaults. A macro
can express the operation once in Goo and expand it before type checking.

## Guide

```rust
#[trace]
#[scale(by: 3)]
fn predict(x: i32) -> i32 {
  #debug(x + 1)
}

fn main() {
  println(predict(6));
}

macro debug($expr) {
  let value = $expr;
  println("value", value);
  value
}

macro trace($fn: FunctionDecl) {
  println("call", $fn.name);
  $fn.body
}

macro scale($fn: FunctionDecl, $by) {
  $fn.body * $by
}
```

```text
call predict
value 7
21
```

`#trace(predict)` asks for an expression macro. Write `#[trace]` above
the function so the compiler supplies the declaration. For a definition
in `logging.goo`, use `use logging::trace;` or `#[logging::trace]`.
Expose it to a dependent package with `pub macro`.

## Rules

### Defining and applying macros

- A file may declare `macro name($arg, ...) { ... }`. The keyword is
  contextual at a declaration. An ordinary parameter captures one
  expression. `$arg: Expr` is the explicit spelling. A first parameter
  of type `FunctionDecl` makes this a declaration macro. The kinds
  describe syntax and introduce no runtime types. Dollar names are
  local to their template. Reject unknown, duplicate or misplaced
  parameters, and uses of `$` outside a macro.
- Invoke an expression macro with `#name(args)`. Keep `@` in patterns.
  Accept explicit positional arguments followed by named arguments,
  using `name: expr`. All parameters must be provided exactly once.
  A syntactic capture can represent a literal, a block, a closure or
  any other expression. There is no token pasting or tuple spread.
- Expand `value.#name(args)` as `#name(value, args)`. Insert the
  receiver syntax as the first positional argument before binding.
  The template can skip, repeat or protect its evaluation. Keep lexical
  lookup, qualified names and explicit type arguments in both forms.
  A method with the same name cannot intercept a macro. The dot binds
  like a field access, including in `1.#debug()`.
- Apply `#[name]` or `#[name(args)]` to a function, including a method,
  test or kernel. The first argument is the annotated declaration.
  `$fn.name` expands to the written function name as a `str` and
  `$fn.body` to its current body as a block expression. Require one
  occurrence of `$fn.body` in the template. Preserve the original
  signature, visibility, impl, defaults, test, protocol and kernel
  metadata. Compiler-defined `test`, `kernel` and `protocol` keep
  their own attribute syntax.
- Apply the closest attribute first so the topmost macro wraps the
  result. For instance, two prefix traces print in source order.
  Code in a template executes only where it expands. A `return` or
  `!` in the original body still exits the function. Use `with`
  around `$fn.body` for cleanup across early exits.

### Expansion, scope and checking

- Collect declarations and imports throughout the package before
  expansion. Macros use the same declaration namespace, paths,
  visibility, aliases, re-exports and block imports as ordinary items.
  A file in the same package cannot supply an unqualified macro
  without an import. Macro calls in templates resolve at the definition.
- Expand parsed syntax. A template with only a tail expression produces
  that expression directly. This preserves literal context, grouping
  and constant initializers. Statements introduce a block. Each
  occurrence of `$arg` inserts the argument as a complete expression.
  Omitting an argument from the result skips its runtime effects.
  Repeating it may repeat its effects. Use a `let` as in `debug` above
  to evaluate once. Check arity and expand nested invocations before
  substituting arguments.
- Give every expansion a fresh scope for local names. Names written
  in a template use its own local bindings and definition-site imports.
  Arguments and the original function body retain their own bindings
  and source locations. In particular, a template's `value` cannot
  capture a `value` in an argument, and a local named `println` in
  the caller cannot intercept the template's print.
- Check template syntax and captures at definition time. Check ordinary
  Goo types, control flow and kernel restrictions on expanded syntax.
  Diagnose missing or private macros, mismatched applications, invalid
  arguments, recursive expansion and excessive nesting or growth.
  Macros cannot execute host code during compilation.
- Limit expansion to 32 active templates, 4,096 applications per package
  and 64 levels in the resulting expression. Charge a package budget
  of 4,194,304 units for template and argument copies, counting source
  bytes and 16 units per expression. A bound value can be reused without
  copying its initializer at each use.
- Erase definitions and applications before lowering. The same expanded
  program runs on WebAssembly, CPython and native targets. No exported
  macro symbol or runtime registration is needed.

## Alternatives and costs

Runtime decorators can inspect a callable dynamically. They would
require a shared runtime function representation and would complicate
native kernels. Templates keep calls statically checkable, at the cost
of larger expanded programs and diagnostics spanning two source files.
Keeping declaration attributes inside `#[...]` leaves explicit
invocations recognizable even at the start of a statement.

## Compatibility

Expression macros now use `#name(...)`. Replace the old `@` prefix on
expression macros. Keep `@` between a binding and its pattern.
Existing `#[test]`, `#[kernel]`, `#[protocol(...)]` and pattern bindings
continue to work. A function named `macro` is still legal. No ordinary
call implicitly invokes a macro. Existing binary interfaces stay intact.

## Verification

Run the guide on all three targets. Exercise side effects, lexical
hygiene, imports and definition order, generic methods, control flow,
callbacks, constant expressions, tests and kernels. Reject private
and unknown names, invalid captures, wrong argument kinds and counts,
cycles and excessive expansion before code generation.

## Open questions

Generating additional declarations, matching token sequences and
executing an arbitrary compile-time program would each require a
larger design. This proposal covers expression and function-body
templates.

## Decision and evidence

The revised design groups both kinds of macro under `#`. The token
after it distinguishes an expression name from an attribute bracket.
The design discussion selected `#name(...)` for explicit invocations,
`$name` for macro variables and `#[name]` for declarations. A single
template system makes the implicit declaration argument the visible
distinction between the two forms.

The [parser](../src/parser/macros.rs) validates captures and passes
the receiver syntax through the same argument list as a prefix call.
This lets authors compose expression macros in a chain while retaining
control over evaluation. The
[expander](../src/macros.rs) runs after package binding and marks local
names with their expansion context. Keeping the expression and loop
nodes compact lets deep inputs retain the ordinary source nesting
limit. Fixed-width keys preserve the order of closure captures when
source files move.

The [conformance suite](../tests/conformance/macros.rs) runs this
guide and [the macro examples](../docs/macros.md) on the portable
targets. [Package tests](../tests/cli/macros.rs) cover lexical scope,
re-exports, private helpers, tests and implicit receiver calls across
expansions. [Compiler tests](../tests/macros.rs) check invalid templates
and expansion limits. The [order test](../tests/order.rs) compares the
application and test artifacts after reversing the source files.
