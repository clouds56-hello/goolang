# Writing macros

Write `#name(value)` or `value.#name()` where you want an expression. Put `#[name]` or
`#[name(...)]` above a function to wrap its body. In both cases the
compiler expands a Goo template before checking the resulting program.
The generated code runs on Wasm, CPython and native targets.

To get started with existing macros, import
`use std::logging::{trace, debug};`. Try `#[trace]` on a function
and `#debug(value)` inside it. See [logging](standard_library.md#logging)
for the output and the [training example](../examples/trace_training.goo).

## A first example

Save this program as `steps.goo` and run `goo run steps.goo`.

```rust
macro trace($f: FunctionDecl, $label) {
  println($label, $f.name);
  $f.body
}

macro observe($input) {
  let value = $input;
  println("observed", value);
  value
}

macro choose($ready, $yes, $no) {
  if $ready { $yes } else { $no }
}

#[trace(label: "step")]
fn score(x: i32) -> i32 {
  (x > 0).#choose((x + 1).#observe() * 2, 0)
}

fn main() {
  println(score(4));
  println(score(0));
}
```

```text
step score
observed 5
10
step score
0
```

`score(0)` still logs its entry. The false branch of `choose` skips
`(x + 1).#observe()` entirely. Ordinary functions evaluate their arguments
before the call. A template gives you control over where evaluation
happens.

## Expression arguments

`value.#name(args)` supplies `value` as the first expression of
`#name(value, args)`. Macro names follow the same lexical scope in
both forms. Try `items.len().#std::logging::debug()` to inspect the
length without importing `debug`. Parenthesize a whole calculation
before the dot. In `a + b.#debug()` only `b` reaches the macro.

`$input` stands for one parsed expression. Writing `$input: Expr` in
the parameter list makes that explicit. An expression keeps its
grouping, so `macro square($x) { $x * $x }` expands `#square(2 + 3)`
to the equivalent of `(2 + 3) * (2 + 3)`.

That version of `square` would call `next()` twice in `#square(next())`.
To evaluate once, bind `let n = $x;` and use `n * n`. The binding is
private to this expansion. If you pass `n + 1`, the `n` in your argument
still refers to your own variable.

You can write `#choose(ready, no: 0, yes: next())`. Give each parameter
one argument. Positional arguments come first. Macro arguments have
no defaults and cannot use `...`. A template with just a tail expression
keeps that expression's literal context, including in constant initializers.

## Type arguments and dollar signs

In a template, `$$` emits the dollar of a [type ascription](language.md#check-or-convert-a-value).
Write `macro count($x) { $x$$int }` to check a captured expression as
an integer. At the call site, `#count(5)` and `5$int` mean the same
thing. No escape is needed in an ordinary argument.

Declare a type parameter with `macro checked<$T>($x) { $x$$$T }`.
Read the last three dollars as `$$` for the operation followed by
`$T` for the type. Use `#checked::<[str]>(names)`. A type argument
keeps the caller's scope, even when passed through another template.
A conversion macro can write `$x.as::<$T>()`. Declaration macros take
the same type arguments, as in `#[checked_return::<int>]`.

## Declaration macros

A leading `$f: FunctionDecl` parameter receives the annotated function.
Use `$f.name` for its written name as a string, and `$f.body` once for
its current body as a block. The remaining parameters are expressions.
The same syntax works on a receiver method.

```rust
macro trace($item: FunctionDecl) {
  println("call", $item.name);
  $item.body
}

struct Batch { items: [i32] }

impl Batch {
  #[trace]
  #[protocol(enter)]
  fn open(self) -> [i32] { self.items }

  #[trace]
  #[protocol(exit)]
  fn close(self) {}
}

fn main() {
  let batch = Batch { items: [2, 3] };
  with items = batch { println(items.sum()); }
}
```

```text
call open
5
call close
```

The method retains its receiver, type parameters, defaults, result
type and visibility. A [protocol attribute](language.md#protocol-methods)
assigns the method a compiler-defined role. The `trace` macro adds code
to the method. These attributes work in either order.

For two user-defined attributes, the top one wraps the lower one.
Two traces that print before `$f.body` log their messages top to bottom.
An explicit `return` or a failing `!` in `$f.body` exits the function.
For cleanup on early exits, put `$f.body` inside a [`with` block](language.md#context-managers)
and handle cleanup in `exit`.

Declaration macros can wrap functions, including tests and kernels.
The expanded code must follow the [kernel rules](kernels.md) if the
function has `#[kernel]`. A trace that prints cannot run inside a kernel.

The built-in attributes [`#[python(defaults)]`](python.md#offer-defaults-to-python-callers)
and [`#[python(method)]`](python.md#move-one-method-from-a-python-class)
control a function's Python entry point. A declaration macro on the
same function wraps its body. If an existing macro call uses one of
these exact spellings, qualify the macro or import it under an alias.

## Imports and diagnostics

Write `use logging::trace;` for a declaration in `logging.goo`, or
use `#[logging::trace]` directly. Explicit calls also accept paths
such as `#logging::observe(x)`. [Block imports](language.md#imports-inside-a-block),
aliases and re-exports follow the usual scope rules. Write `pub macro`
to make a macro available to other packages.

A macro can use a private helper in its own module. The helper keeps
its original meaning when the caller defines a local of the same name.
Arguments retain the caller's imports and source positions. An unknown
`$` variable is diagnosed in the template even when the macro is unused.
Type errors are checked after expansion. If the error comes from a
template, the compiler shows the offending line and lists the macro
calls that led to it, from the innermost invocation back to your code.
An error in an argument or the annotated body points to where you
wrote it.

The compiler limits a package to 4,096 macro applications, 32 active
templates at once and 64 levels of expanded expressions. It also bounds
the total syntax copied during expansion. Bind large repeated arguments
once. See [RFC 0152](../rfcs/0152-compile-time-macros.md) for the complete
rules and another executable example.
