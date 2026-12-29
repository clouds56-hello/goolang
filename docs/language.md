# Writing Goolang

Each program in this guide runs independently. Save one as `scratch.goo` and use `goo run scratch.goo` for CPython or `goo run scratch.goo -t wasm` for WebAssembly. The [CLI tests](../tests/cli.rs) execute the same snippets on both targets.

A public function marked `#[kernel]` can also run elementwise on native buffers and GPU tensors. Use `#[kernel(grad)]` for [first-order differentiation](kernels.md#differentiate-a-kernel) or `#[kernel(sum)]` to [sum contributions over the last dimension](kernels.md#sum-over-the-last-dimension). Combine both options with `#[kernel(sum, grad)]`. The [kernel guide](kernels.md) explains the checked arithmetic subset, storage formats and tensor interface.

## Packages and names

Use [`with value = manager { ... }`](#context-managers) with a Goo
context manager on every target. Packages that [import Python](python.md)
can also use [Python managers](python.md#use-a-python-context-manager).
Names such as `tensor.device.type` and `pattern.match(text)` can use a
[Python member spelling](python.md#python-names-that-are-goo-keywords)
that Goo reserves in declarations.

`goo new demo` creates the following structure.

```text
demo/
  Goo.toml
  src/
    main.goo
```

The manifest identifies the package. The version is optional. The name starts with an ASCII letter or underscore, followed by letters, digits, underscores or hyphens.

```toml
[package]
name = "demo"
version = "0.1.0"
```

All regular UTF-8 `.goo` files under `src/` form a single compilation unit. Discovery descends into subdirectories, skips symbolic links and stops at nested package roots. Each file needs complete declarations. A loose source file outside a package's source tree forms its own package.

Prefer `snake_case` for `.goo` filenames, modules, functions, parameters, variables and fields. For example, `src/sales_tax.goo` might define `tax_rate` and `total_due`. Use `PascalCase` for types and enum variants, as in `PaymentStatus::Paid`. These are style conventions. The compiler preserves the spelling of each name.

Each file has **its own module scope**. Its path under `src/` determines the module name. A function `even` in `src/math/parity.goo` is `math::parity::even`. To call it as `even(n)` from another file, add `use math::parity::even;` in the file that makes the call. A top-level import applies throughout that file. To use a name only within one function or branch, [import it inside a block](#imports-inside-a-block). See [the parity package](../examples/parity/src/main.goo) and [RFC 0082](../rfcs/0082-file-modules.md).

- Use a path from the source root, including in nested files. Import several names with `use model::{Point, Label as Tag};`. Two files can use different aliases or define unrelated helpers with the same name.
- A path also works for a type, a constructor, a constant or a callback. For example, `model::Point::new(3)` calls an associated function and `values.map(math::square)` passes a function value.
- A visible type or imported name takes priority over a file of the same name in a member path. For example, if a local type `Record` and `src/Record.goo` coexist, `Record::new()` calls the type’s constructor. Write `package::Record::helper()` for the file’s function. This works at any depth. If `model.goo` declares `Cell` and `model/Cell.goo` also exists, `model::Cell::value()` selects the associated function. Use `package::model::Cell::value()` to call the file’s function.
- A plain `use math::square;` stays local. To offer `reports::square` to other files, write [`pub use math::square;`](#public-re-exports) in `reports.goo`. The original `square` function must be public.

The compiler collects all declarations across the package, resolves aliases and constants by dependency and checks every body against the complete set of signatures. Functions can be mutually recursive across files. A cycle of constants or plain aliases is an error. Here is the [two-file parity example](../rfcs/0001-package-compilation.md) written in a single file.

```rust
fn main() {
  println(even(limit));
}

const limit: Count = base + 1;
fn odd(n: Count) -> bool { n != 0 && even(n - 1) }
fn even(n: Count) -> bool { n == 0 || odd(n - 1) }
type Count = i32;
const base: i32 = 41;
```

A program starts at `fn main()`. It takes no arguments. The launcher discards its result. A library can omit it. A private declaration is accessible by path or import within its package. Use `pub fn` and `pub const` to expose functions and scalar values to a host. Types are erased at runtime. [Public overloads](#public-overloads) are available to Goolang callers. Give each host signature its own `pub fn` wrapper.

Use [`std::env`](standard_library.md) to read arguments and settings.
The library declares each host operation as a regular function with a
fixed signature and a binding in place of its body. For example,
`fn variable_bytes(name: str) -> Option<bytes> = host::environment;`
requests one value as bytes. The compiler checks the name and signature
even for an unused declaration. Only reachable operations require
[host support](targets.md). These bindings have no attributes, generic
parameters, default arguments, overloads or receivers.

For an [imported Python callable](python.md#declare-a-typed-python-function),
write `use python::math;` and `fn root(x: float) -> float = math::sqrt;`.
These declarations can have defaults and overloads. To pass a Goo function
back to Python, use [`PyObject::callback`](python.md#pass-a-goo-callback-to-python).

### File aliases

Use `use mod math::parity;` to write `parity::even(4)`. Give the file a different name with `use mod math::parity as p;` and call `p::even(4)`. The qualifier selects declarations in one source file. To call `even(4)` or `4.even()`, bring that function into scope separately with `use math::parity::even;`.

In the [festival schedule](../examples/festival/src/main.goo), both stage files define `NAME` and `lineup()`. These imports keep the names together.

```text
use mod stages::river;
use mod stages::garden as patio;
```

Now `river::lineup()` and `patio::lineup()` return the two schedules. Run `goo run examples/festival` to see them side by side. A file alias also works in a block and follows the same scope rules as other imports.

- For a dependency file, write `use mod shop::model as stock;`. You can refer to public declarations as `stock::Row` or `stock::Row::new(1)`. Ordinary imports inside the file stay private.
- A file alias hides a local file of the same name. Use `package::stock::name` for a declaration in the local `src/stock.goo`. To select a file in a subdirectory, give that file its own import.
- Start each `use` path at the source root or a direct dependency. For example, after importing `stages::garden as patio` with `use mod`, use `use stages::garden::lineup;` to import the function itself. See [RFC 0089](../rfcs/0089-module-aliases.md).

### Imports inside a block

A `use` inside a block applies to the whole block, even to expressions above the import. The name is also available in nested blocks. A nested import can give that name a different meaning until the closing brace. A local binding or parameter still wins over an import, and a receiver method has [first priority](#uniform-calls).

Try `goo run examples/panel`. Each judge gives one mark. The panel drops one low and one high mark when there are at least three judges. The [card’s `totals` method](../examples/panel/src/main.goo) imports `use judges::trimmed_sum as sum;` only for that calculation.

| Call | Selected operation | Rae’s result |
| --- | --- | --- |
| `sum(self)` in `totals` | The card’s own method | `42` |
| `self.marks.sum()` in `totals` | The [imported scoring rule](../examples/panel/src/judges.goo) | `25` |
| `self.marks.sum()` in the card’s `sum` method | The built-in list sum | `42` |

You can also import types, constants and overload groups. Write `use stock::{Item, cost as price};` to import two declarations together. Two imports in the same block need distinct local names. Importing inside a function body leaves its parameter types and default expressions alone. A default can contain its own block and imports. A callback keeps the meaning of names where it was written. See [RFC 0086](../rfcs/0086-block-imports.md).

### Local dependencies

Add a table like this to `Goo.toml`. Relative paths start at the manifest's directory. Each path must point to a directory with its own `Goo.toml` and `src/`.

```toml
[dependencies]
orders = { path = "packages/orders" }
billing = { path = "packages/billing" }
```

Write `use orders::sample_order as sample;` and `use billing::{Amount, Line, PACKING, subtotal};` in each file that needs those names. An import can come before or after its use. Use `as` to avoid a collision with another import, a local declaration or a built-in type.

- A dependency import can name a particular module with `use orders::model::Line;`. If the name `Line` identifies different public declarations, include the module path. When a dependency and a local module share a name, `use billing::total;` looks in the dependency. Write `use package::billing::total;` for the local module.
- After a dependency key, use the path inside that dependency’s `src/`. For example, `use orders::package::model::Line;` refers to `src/package/model.goo` in `orders`. If you name a dependency `package`, a matching explicit local path takes priority. A different key avoids that conflict.
- The dependency key identifies the package in `use`. Its manifest may give the package a different name. Only direct dependencies are in scope. A library can forward selected public names from its dependencies with `pub use`.
- `pub` exposes functions, constants, structs, enums, aliases and [named Python views](python.md#give-a-python-object-a-named-view) for import. A function keeps access to the private declarations of its own package. Ordinary local bindings may shadow imported names.
- Paths that reach the same directory share a single package and the same nominal types. Separate directories have separate types even if their display names agree. Cyclic dependencies are errors.
- The compiler checks the complete graph and links the code that the root needs. Only the root provides the entry point, host exports and selected tests. Each built artifact runs independently of the source tree.
- When building a Python wheel, declare external distributions in [the `[python]` table](python.md#keep-wheel-settings-in-gootoml). Wheel requirements from local packages do not affect which names are in scope.

The [invoice example](../examples/invoice/packages/billing/src/totals.goo) defines `subtotal` in the billing package. The dependency key `billing` belongs in the import. Choose a spelling at the call site.

| To write | Add this import in the calling file or block |
| --- | --- |
| `subtotal(lines)` or `lines.subtotal()` | `use billing::totals::subtotal;` |
| `totals::subtotal(lines)` | `use mod billing::totals;` |
| `prices::subtotal(lines)` | `use mod billing::totals as prices;` |

If you write `billing::totals::subtotal(lines)` in the client, the diagnostic suggests a file import and a shorter qualified call. This keeps the free function selected even if the receiver has a method with that name. A missing bare or dot call can receive a declaration import hint when there is one matching declaration.

Try `goo run examples/invoice` to see two packages exchange shared data. Run `goo test examples/invoice` for the app or `goo test examples/invoice/packages/billing` for one library. The [local dependency guide](../rfcs/0020-local-dependencies.md) gives a smaller two-package program.

### Public re-exports

A file can offer public declarations from several modules under one path. In the [trail planner](../examples/trail/src/main.goo), the [guide module](../examples/trail/packages/hikes/src/guide.goo) brings a route type and two functions together.

```text
pub use maps::paths::Track as Route;
pub use timing::{elapsed as duration, arrival};
```

The application depends on `hikes`. It can use the type and functions without a direct dependency on `maps`.

```text
use hikes::guide::{Route, duration};
use mod hikes::guide;
```

Run `goo run examples/trail`. The walk has legs of 22, 35 and 28 minutes.

| Call | Meaning | Minutes |
| --- | --- | --- |
| `duration(walk)` or `walk.duration()` | The [route method](../examples/trail/packages/tracks/src/paths.goo) adds walking time | 85 |
| `guide::duration(walk)` | The [forwarded function](../examples/trail/packages/hikes/src/timing.goo) includes the default break | 95 |
| `guide::duration(walk, rest: 25)` | The caller sets the break | 110 |

To call `walk.arrival(departure)`, also import `use hikes::guide::arrival;` in that file or block. The qualified spelling `guide::arrival(walk, departure)` works with just the file alias.

- Use `pub use` at file scope. Choose individual public names, optionally in a group. A normal `use` stays local, and a file alias cannot be re-exported.
- A re-export gives a declaration another public path. The type keeps its identity, methods and defining package. Only that package can add an `impl` or access private methods.
- Other files may forward the name again. Each chain must reach a declaration. Several paths to that same declaration count once for a short import such as `use hikes::Route;`.
- A re-export adds no host symbol. For a new host entry point, write a public function in the root package. See [RFC 0103](../rfcs/0103-named-reexports.md).

## Source and values

Use two spaces per indentation level. Identifiers are case sensitive and may contain Unicode identifier characters. `_` discards a binding. Line comments begin with `//` and `/* ... */` comments nest.

| Type | Example | Meaning |
| --- | --- | --- |
| `i32` | `-42`, `1_000`, `0xff`, `0o17`, `0b101` | Signed 32-bit integer |
| `int` | `42n`, `1n << 100` | Arbitrary-precision signed integer |
| `float` | `3.14`, `1e-6` | Binary64 real number |
| `complex` | `3.0 + 4j` | Pair of binary64 components |
| `bool` | `true`, `false`, `True`, `False` | Boolean |
| `None`, `NoneType`, `()` | `None`, `()` | Singleton missing value and default procedure result |
| `range` | `range(7, 0, -2)` | Compact progression of `i32` values |
| `bytearray` | `bytearray([65, 66])` | Byte buffer supporting index and slice assignment |
| `memoryview` | `memoryview(b"goo")[1..]` | View sharing storage with a byte buffer |
| `bytes` | `b"goo\x00"`, `bytes([0, 255])` | Immutable sequence of octets |
| `str` | `"海🌙"` | Unicode string |
| `dict<K, V>` | `{"red": 3, "blue": 5}` | Dictionary preserving key insertion order. [Share a dictionary with Python](python.md#share-a-goo-dictionary-with-python) |
| `List<T>`, `Dict<K, V>`, `Set<T>` | `rows$List<(str, float)>` | [Live containers imported from `python`](python.md#read-live-python-containers) with checked reads |
| `set<T>` | `{2, 3, 5}` | Distinct elements in ascending iteration order |
| `frozenset<T>` | `frozenset([2, 3, 5])` | Set with a native Python `frozenset` interface |
| `[T]` or `list<T>` | `[2, 3, 5]` | Immutable list of one element type |
| `(A, B)` | `("age", 4)` | Tuple with positional fields |
| `(A) => B` | `(n: i32) => n + 1` | Function value |
| <code>A &#124; B</code> | <code>let id: i32 &#124; str = 3;</code> | One of several alternatives |

See [Python primitives](primitives.md) for conversions, literal inference and mixed arithmetic. Values are garbage collected. Passing an argument and capturing a variable in a closure both preserve the original value.

Strings allow `\xHH`, `\"`, `\\`, `\n`, `\r`, `\t`, `\0` and Unicode scalar escapes such as `\u{1F319}`. Indexing and `len` count Unicode scalars. A displayed grapheme may contain several scalars. Indices start at zero. An out-of-bounds index raises `IndexError`. Use [`#try(items[i], IndexError)`](#capturing-a-runtime-exception) to handle the error locally. Use `get` when a missing element is expected.

```rust
fn main() {
  let name = "海\u{1F319}";
  let pair = (name[0], name[1]);
  println(name.len(), pair.0, pair.1);
  assert(ord(pair.1) == 0x1f319 && chr(0x1f319) == pair.1);
  assert(pair.0.isalpha() && name.isprintable() && !name.isascii());
  assert("Straße".casefold() == "STRASSE".casefold());
  assert("a" + "b" == "ab");
}
```

[Character tests](primitives.md#character-tests) check the whole sequence. For example, `"茶2".isalnum()` and `b"GOO".isalpha()` are true. A text test reads Unicode scalars. A binary test checks the individual bytes against ASCII rules. For a caseless text comparison, use `casefold()` on both sides. See [case methods](primitives.md#changing-case) for the distinction between a display spelling and a lookup key.

### Check or convert a value

Attach `$Type` to give an expression a type. For example, `[]$[int]`
makes an empty list of integers and `items$[str][0].upper()` checks
the list before indexing. Known types must agree. `"42"$int` is a
type error. A [dynamic Python result](python.md#check-a-single-result)
gets a runtime check. Use `value.as::<int>()` for conversion. This
has the same behavior as `int(value)`. Other destinations are `i32`,
`float`, `complex`, `bool`, `str`, `bytes` and aliases of these types.

Keep the dollar and the type on the same line as the expression,
without spaces. Break a long chain before a dot. Write `v$(int | None)`
for a union and `row$dict<str, int>` for a generic type. The ordinary
operators still work in `x$int % 5n` and `x$int < limit`. In macro
templates [escape the dollar](macros.md#type-arguments-and-dollar-signs).

### String interpolation

Prefix a double-quoted string with `f` to put expressions inside braces.

```rust
fn main() {
  let item = "tea";
  let cents = 125;
  println(f"{item!r} × 3 = {cents * 3} cents");
  println(f"{{tags}} {["green", item]}");
}
```

The first line prints `"tea" × 3 = 375 cents`. The second prints `{tags} ["green", "tea"]`. Use `{{` and `}}` for literal braces. Inside a field use ordinary expressions, including quotes, method calls, blocks and `!`. Put a space after the opening delimiter when a field starts with a block or dictionary, as in `f"{ { let n = 2; n * n } }"`.

A plain field or a field with `!s` displays its value like `str`. Add `!r` for a representation with quotes around strings. Use `!a` to [escape non-ASCII characters](primitives.md#ascii-representations) in that representation. For example, when `name` is `"café"`, `f"{name!a}"` produces `"caf\xe9"` including the quotes. Field conversions keep their meaning even when a local name shadows a built-in function.

Fields run once in order. An early exit skips the remaining fields. A scalar constant can interpolate other constants, including ones declared later. Each result can contain up to 16 MiB of UTF-8 text. [RFC 0022](../rfcs/0022-interpolation.md) describes how fields are evaluated.

### Expression labels

Put `=` after a field expression to show its spelling and value together. For `let fares = [3, 5, 7];`, `f"{fares.sum()=}"` gives `fares.sum()=15`. The call runs once. The [turnstile example](../examples/turnstile.goo) uses this form to trace passenger counts at each stop.

A labelled value uses `!r` by default. Add a conversion or a format to choose how to display it. With `let name = "café";` the fields below print the following text.

| Interpolation | Printed result |
| --- | --- |
| `f"{name=}"` | `name="café"` |
| `f"{name = !s}"` | `name = café` |
| `f"{name=!a}"` | `name="caf\xe9"` |
| `f"{name=:}"` | `name=café` |
| `f"{name.len() = :04d}"` | `name.len() = 0004` |

Width and precision apply to the value alone. The label keeps the exact source spelling, including whitespace, comments and string literals. Keep sensitive text out of fields you log. A single `=` ends the expression. To display a comparison, use `f"{fares.len() == 3=}"`. See [RFC 0109](../rfcs/0109-interpolation-labels.md).

### Field formats

Put a colon after a field expression to choose a presentation and a minimum width.

```rust
fn main() {
  let id = 42;
  let name = "Cedar";
  println(f"{id:04d} |{name:.<8}| {id:#06x}");
  println(f"{1234567n:,d} {-12:+06d} {0x8336:c}");
  println(f"|{"海🌙A":^6.2s}| {[2, 4]!s:>8}");
}
```

The first line prints `0042 |Cedar...| 0x002a`. A field grows to fit a longer value. Text precision limits the number of Unicode scalars before padding. For example, `^6.2s` keeps `海🌙` and adds two spaces on each side. Width counts scalars, so a terminal may display a different number of columns.

| Format | Meaning |
| --- | --- |
| `<8`, `>8`, `^8` | Align left, right or center in eight positions. An extra space goes on the right when centering. |
| `.<8` | Fill the remaining positions on the right with dots. Any one Unicode scalar can be the fill. |
| `!s:>8`, `!r:>8`, `!a:>8` | Align ordinary display, a quoted representation or its ASCII form. |
| `04d`, `+06d` | Pad decimal integers with zeroes after the sign. Use `+` for an explicit sign or a space for a leading blank on nonnegative values. |
| `b`, `o`, `x`, `X` | Format an integer in binary, octal or hexadecimal. Add `#` for the base prefix. |
| `,d`, `_d`, `_x` | Group decimal digits in threes. An underscore groups binary, octal and hexadecimal digits in fours. |
| `c` | Display the integer as a Unicode scalar, with the same checks as `chr`. |

Text aligns left by default and numbers align right. For sign-aware padding, `=` puts the fill after the sign and any base prefix. Use `!s` before a colon to treat a number as text. Width and precision must be literal decimal digits. See [RFC 0077](../rfcs/0077-field-formats.md) for the text and integer grammar and the [byte dump](../examples/dump.goo) for a working example.

### Decimal places and significant digits

Use `.2f` to show two decimal places, `.2e` for scientific notation or `.3g` for three significant digits. A percentage multiplies by 100 before rounding. These presentations accept `float`, `i32` and `int`. They convert an integer to `float` first, so keep `d` for exact integer digits.

```rust
fn main() {
  let rate = 0.375;
  let change = -0.0001;
  println(f"{rate:.1%} {12500:,.2f} {12500:.2e}");
  println(f"{change:.2f} {change:+z.2f} {12.0:#.4g}");
}
```

```text
37.5% 12,500.00 1.25e+04
-0.00 +0.00 12.00
```

Place `z` after the sign option to treat a rounded zero as positive. The [batch report](../examples/batches.goo) uses this for a tiny shortfall against a target. Use `#` to retain a decimal point and keep significant trailing zeroes with `g`. Uppercase `E`, `F` and `G` capitalize exponent markers and nonfinite values.

With no precision, the explicit presentations use six digits after the point for `f`, `e` and `%`, or six significant digits for `g`. A bare float keeps its usual shortest display. A precision without a presentation, such as `.3`, uses significant digits and reserves at least one fractional digit in fixed point. For example, `f"{100.0:.3}"` produces `1e+02` while `f"{100.0:.3g}"` produces `100`. See [RFC 0078](../rfcs/0078-real-formats.md) for the notation thresholds.

### Complex fields

Use `.2f` to show the real and imaginary parts to two decimal places. Both parts get the same precision. Width counts the complete field, including the sign between the parts and the final `j`.

```rust
fn main() {
  let z = complex(1.25, -0.0001);
  println(f"{2j:>6} | {2j:.2f}");
  println(f"{z:.2f} | {z:+z.2f}");
}
```

```text
    2j | 0.00+2.00j
1.25-0.00j | +1.25+0.00j
```

An explicit `e`, `E`, `f`, `F`, `g` or `G` always prints both components. With no presentation a purely imaginary value such as `2j` keeps its compact spelling. A positive zero real part disappears, while a negative zero real part keeps both components inside parentheses. The `z` option applies to each sign after that layout decision.

Use `!s` before a text format for zero fill, or `abs(z)` to format a magnitude as a percentage. See [RFC 0079](../rfcs/0079-complex-formats.md) and the [signal example](../examples/phasors.goo).

### Reusing a format

Use `format(value, spec)` to produce a single string. A named specification keeps all the door codes on a display the same width.

```rust
const CODE: str = "#06X";

fn main() {
  let doors = [10, 20, 30];
  println(format(doors[0], CODE));
  println(doors.map(n => n.format(CODE)));
  println(format("Queue", ".<8"), 0.625.format(".1%"));
}
```

This prints `0X000A` followed by `["0X000A", "0X0014", "0X001E"]` and `Queue... 62.5%`. The strings use the [field format](#field-formats) that follows the colon in an interpolated field. For example, `n.format(CODE)` here has the same result as `f"{n:#06X}"`.

- The specification must be a string literal or a `str` constant. Import a shared constant with `use style::CODE;` or write `format(id, style::CODE)`. A constant can build the specification, as in `const CODE: str = "#" + "06X";`. A local variable or function parameter cannot supply a specification.
- Use `format(x)` or `format(x, "")` for the usual display. Pass `format` directly to `map` for this one-argument form. Pass a lambda to use a specific format, as above.
- For a nonempty specification, use text, an integer, a real number or a complex number. Convert other values to text first, as in `format(str([1, 2]), ">12")`. Use `format(repr(name), ">12")` to include the quotation marks around a string.
- A string input is ordinary data. For example, `format("{}", ".>4")` gives `"..{}"`. Use [interpolation](#string-interpolation) to insert expressions inside a larger string.

The [timetable example](../examples/timetable.goo) uses one format for hours and minutes. See [RFC 0115](../rfcs/0115-format-calls.md).

## Ranges, slices and buffers

Use `range(stop)`, `range(start, stop)` or `range(start, stop, step)` to pass a progression to a function or save it in a variable. The start defaults to zero and the step defaults to one. The stop is exclusive. For example, `range(7, 0, -2)` yields `7, 5, 3, 1`. All bounds and the length must fit `i32`. A zero step fails. Access `.start`, `.stop` and `.step` directly. Length, indexing and membership take constant time. Use `list(r)` to collect the elements.

### Bounded ranges

Use `start..stop` to exclude the stop or `start..=last` to include the last value. Both forms give a compact `range` with step one. If the start is above the last value, the range is empty.

```rust
fn main() {
  let hours = 9..17;
  println(12 in hours, 17 in hours);
  println((1..=7).sum());
  println(list((10..20)[2..5]));
}
```

This prints `true false`, then `28`, then `[12, 13, 14]`. The range inside parentheses supplies the values. The slice in brackets selects positions within that range. Use parentheses to call a method on a whole range, as in `(1..=7).sum()`. In `1..7.sum()` the call belongs to `7`.

An ordinary range expression needs two `i32` bounds. They run once, left to right. In `n in low + 1..high * 2` the arithmetic supplies the endpoints. Put parentheses around bitwise bounds, as in `(mask & 7)..10`.

A stored range exposes an exclusive `.stop`. Both the stop and the length must fit `i32`. Evaluating `n..=2147483647` fails before the exclusive stop could wrap. A direct loop such as `for i in n..=2147483647` still works because it checks the final element without constructing a range. A parenthesized value such as `for i in (n..=last)` has the usual stored range limits.

The [race bib example](../examples/bibs.goo) stores an interval for each starting group. See [RFC 0113](../rfcs/0113-range-expressions.md).

### Tuples as sequences

Use a tuple when the number of items is part of the type. If all the fields have the same type, you can read them in order with a loop, a comprehension or a [collection operation](#collection-operations).

```rust
fn main() {
  let times = (43, 39, 41);
  let best = times.min().unwrap_or(0);
  println(times.sum(), times.index(best));
  println(times[1..], times.get(3, 0));
  println([n * 2 for n in times]);

  let event = ("final", times);
  println(event.len(), event.0, event.1[0]);
}
```

This prints `123 1`, then `[39, 41] 0`, `[86, 78, 82]` and `2 final 43`. All three times are `i32` values, so the search can compare them and the comprehension can double them. A slice such as `times[1..]` produces a list. Its length can depend on runtime bounds.

- Every tuple has a length. The name and times in `event` have different types. Use `event.0` or unpack the tuple with `let (name, times) = event;`. Even `event[0]` would require a single element type.
- For a position chosen at runtime, `times[i]` requires `0 <= i < times.len()`. Use `times.get(i)` for an `Option<i32>` or `times.get(i, 0)` for a fallback. Use `list(times)` to work with a list that you can extend or update.
- A generic `(T, T)` can supply two items of type `T`. Fields may share a type through aliases or an explicit union. The checker can use the type of `[1]` to complete `([], [1]).map(len)`. It never creates a union just to make a tuple iterable.
- Write `(x,)` for one item. Empty parentheses `()` mean `None`. A callback receives the whole row, so `[(2, 3), (4, 5)].map(sum)` gives `[5, 9]`.

The [judging example](../examples/judges.goo) checks all five marks before dropping the highest and lowest. See [RFC 0114](../rfcs/0114-tuple-sequences.md).

### Tuple truth

Every tuple has at least one field, so `bool(pair)` is always `true`. This includes `(false,)`, `(0, 0)` and `("", None)`. The expressions `pair.any()` and `pair.all()` test the fields themselves. As with other sequence operations, the fields must have a common type.

```rust
fn main() {
  let pair = (0, 0);
  let rows = [pair];
  println(bool(pair), pair.any(), pair.all());
  println(rows.any(), rows.all(), rows.map(bool));
  println(rows.any(((x, y)) => x > 0 || y > 0));
  println(range(1).pairwise().any(), range(3).pairwise().bool());
}
```

The first line prints `true false false`. Both zeroes are false when tested individually. The second prints `true true [true]` because the list contains one nonempty tuple. The predicate on the third line looks for a positive coordinate and returns `false`.

The last line prints `false true`. One reading produces no pairs and three readings produce two. With a row type such as `(str, i32)`, `rows.any()` asks whether there is a row and `rows.all()` is always true, even when there are no rows. Use an explicit predicate to test a field.

An `if` condition still needs a `bool`. Empty parentheses `()` mean `None`, so `bool(())` is `false`. See the [checkpoint example](../examples/checkpoints.goo) and [RFC 0127](../rfcs/0127-tuple-truth.md).

### Concatenating tuples

Use `+` to put the fields of two tuples into a new tuple. The field types can differ.

```rust
fn main() {
  let sample = (20, 24);
  let tagged = ("north",) + sample;
  println(tagged.0, tagged.1, tagged.2);
  println((sample + (22,)).sum(), sample);
}
```

This prints `north 20 24` and `66 (20, 24)`. The first result has type `(str, i32, i32)`. The second join keeps all three numbers as `i32`, so it supports `sum`. The original `sample` still has two fields.

- Add one field with `sample + (22,)`. Keep a pair together as one field with `("north",) + (sample,)`. Empty parentheses mean unit. To add a unit field, use `sample + ((),)`.
- A result type can guide the two sides when the split is clear. For example, `let row: (int, [str]) = (7,) + ([],);` gives the empty list a type. A series of fresh literals also accepts context as a single literal, as in `let ids: [int] = list((1,) + (2,));`. Stored fields keep their types.
- Use a new variable for a wider result. Even a mutable variable has a fixed type, so `sample += (22,);` would change its width. For a collection that grows as the program runs, use a list.

The [swatch example](../examples/swatches.goo) adds a fourth channel to each RGB color. See [RFC 0117](../rfcs/0117-tuple-concatenation.md).

### Repeating a tuple

Use `*` to repeat the fields of a tuple. The count can go on either side.

```rust
const ROUNDS: i32 = 3;

fn main() {
  let beat = ("tap", 2);
  let rhythm = beat * ROUNDS;
  println(rhythm, rhythm.5);
  println(2 * (beat,));
}
```

This prints `("tap", 2, "tap", 2, "tap", 2) 2` and `(("tap", 2), ("tap", 2))`. The first expression repeats the two fields. The second repeats a single field that holds the whole pair. Both evaluate the source once.

- The count fixes the width of the result. Use a positive integer literal or an `i32` or `int` constant in scope. To compute a count, write `const ROUNDS: int = 1n + 2;`. A count of one keeps the original tuple. For a wider tuple, use a new binding.
- Every copy keeps the same field types. The annotation in `let rows: ([int], [int]) = ([],) * 2;` supplies the missing element type. With a fresh literal a selection can supply it too, as in `let row: [int] = (([],) * 2).1;`.
- For a runtime count or an empty result, repeat a list. Use `[beat] * n` for a list of pairs. For a flat list when the fields have one type, use `list((1, 2)) * n`. The [type size limits](#implementation-limits) apply to the entire tuple.

The [rhythm example](../examples/rhythm.goo) combines a repeated beat and a two-step fill. See [RFC 0120](../rfcs/0120-tuple-repetition.md).

### Slices and byte buffers

Use `xs[start..end]` for a half-open slice of a list, tuple, range, string, byte string, byte array or view. Omitted bounds default to zero and the sequence length, so `xs[..]` spans the whole sequence. Bounds must satisfy `0 <= start <= end <= xs.len()`. String positions count Unicode scalars. A tuple with one common field type gives a list. Other slices keep the type of their input.

A range slice stays compact. In `range(8, 0, -3)[1..]`, the first item is `5` and the step stays `-3`. A boundary within a range uses the value at that position. At the end it uses the original exclusive stop, here `0`. Slicing an already empty range preserves its fields.

`let mut data: bytearray = b"goo";` creates an editable array. With no expected type a byte literal yields `bytes`, including in `let mut data = b"goo";`. A known `bytearray` parameter accepts a literal in both `edit(b"goo")` and `b"goo".edit()`. When both types could apply, the literal defaults to `bytes`. See [RFC 0014](../rfcs/0014-contextual-byte-literals.md).

The expected type also reaches a literal through [binary transformations and slices](primitives.md#transforming-an-editable-literal). For example, `let mut tag: bytearray = b"  go  ".strip().upper();` makes an editable `GO`. For a split use `let parts: [bytearray] = b"a,b".split(b",");`. An annotation on a direct projection works too, as in `let key: bytearray = b"id=7".partition(b"=").0;`. The [uniform call rules](#uniform-calls) still apply. An imported function named `partition` uses its own signature.

When [building a buffer from parts](primitives.md#building-a-buffer-from-parts), the left operand of `+` sets the result type. Both `bytes` and `bytearray` accept a view on the right, including in `data += view;`. A `bytearray` annotation also works with `b"go" + b"o"` and `3 * b"-"`. A named byte string keeps its type.

`bytearray(data)` copies a buffer or constructs one from [an iterable of integers](primitives.md#integer-inputs-for-bytes). `bytearray(n)` creates `n` zero bytes. Use `data.with_byte(i, x)` and `data.append(x)` to create updated arrays. Both calls give a byte literal the array type, so `b"goo".append(100)` builds [an editable buffer](primitives.md#adding-one-byte) containing `good`. For a `let mut` byte array, `data[i] = x;` rebinds `data` to the updated value. The index is an `i32`. The byte supplied by `append`, `with_byte` or simple assignment can be an `i32` or `int` in `0..=255`. A [compound update](#indexed-updates) such as `data[i] ^= mask;` reads and replaces one byte. [Slice assignment](#slice-assignment) can replace several bytes and change the length. Other bindings and closures keep the original.

`memoryview(data)` shares storage with the buffer. A view keeps its backing buffer alive, even when sliced or returned from a function. `.readonly` describes the backing buffer. All view operations in Goolang are read-only. Use `.tobytes()` for a snapshot, `.decode()` for UTF-8 and `.hex()` for [hexadecimal text](primitives.md#hexadecimal-bytes). Try the [packet example](../examples/sequences.goo) and see [RFC 0011](../rfcs/0011-ranges-and-buffers.md) for the rules.

### Inclusive slices

Use `xs[first..=last]` when you know the position of the last item to include. Omit the first position to start at zero. Both positions must be `i32` values, and `0 <= first <= last < xs.len()` must hold. A slice with `..=` always selects at least one item.

| Expression | Result |
| --- | --- |
| `[4, 5, 6][1..=2]` | `[5, 6]` |
| `"A月🌙Z"[..=2]` | `"A月🌙"` |
| `b"abc"[1..=1]` | `b"b"` |
| `b"abc"[1..1]` | `b""` |
| `range(10, 0, -3)[1..=3]` | `range(7, 0, -3)` |

An inclusive slice needs a last index. Use `xs[first..]` to keep the tail or `xs[..]` for the whole sequence, including an empty one. The index `xs.len()` is past the end, so `xs[..=xs.len()]` fails. Use [`take` and `drop`](#pages-and-endpoints) for a page that can be shorter than requested.

The [repair example](../examples/repair.goo) uses [slice assignment](#slice-assignment) to replace a run of bad readings. [RFC 0110](../rfcs/0110-inclusive-slices.md) describes how the bounds work for compact ranges, direct traversals and buffer views.

### Selecting from a literal

A result annotation can fill in the types inside a list, dictionary or tuple literal. The [badge printer](../examples/badges.goo) uses the entrance to choose an editable template.

```rust
fn main() {
  let entrance = "north";
  let mut badge: bytearray = {"north": b"N-000", "south": b"S-000"}[entrance];
  badge[2..] = b"042";
  let queue: [int] = [[]][0];
  println(badge.decode(), queue.append(42).sum());
}
```

This prints `N-042 42`. The dictionary values use `bytearray` and the lookup key uses `str`. The inner empty list gets its element type from `queue`. A list or dictionary uses the same value type for every index, even when you write a constant index. A tuple field such as `(n, callback).1` supplies context only to `callback`. A [tuple subscript](#tuples-as-sequences) can supply the result type to every field, as in `let part: bytearray = (b"A", b"B")[i];`.

You can chain selections, including on [comprehensions](#comprehensions). In `items.map([render][0])`, `map` supplies the callback input type. The [usual scope rules](#uniform-calls) still apply. If you already saved `let templates = [b"N-000"];`, the elements are `bytes`. Use `bytearray(templates[0])` to copy one into an editable array. See [RFC 0106](../rfcs/0106-literal-selection.md).

### Early exits in literals

A block that always exits supplies no item type. In `[read(1), { return [7]; }, read(3)]` the first call runs, the function returns `[7]` and the third item is skipped. The compiler still checks all three items. An annotation or another entry can give the list its element type. A dictionary applies this rule independently to keys and values.

An index can supply the result type after an initial exit. For example, in `let x: int = [{ return 7; }, 2][0];` the literal `2` still has type `int`. An exit in the final position cannot hide a mismatch between the other entries and the declared type. See [RFC 0130](../rfcs/0130-literal-exits.md).

## Dictionaries and sets

```rust
fn main() {
  let base: dict<str, int> = {"red": 2, "blue": 1};
  let updated = base.insert("red", 4).insert("green", 3);
  println(base["red"], updated.values().sum());
  let colors = set(updated);
  for name in colors - {"red",} {
    println(name);
  }
}
```

This prints `2 8` followed by `blue` and `green`. See [the counting example](../examples/collections.goo) and [RFC 0010](../rfcs/0010-keyed-collections.md).

- Use `d[key]` for a required key. A missing key raises `KeyError`. Use `d.get(key)` for an `Option<V>` or `d[key].#try(KeyError)` to keep the error. `key in d` and `d.contains(key)` both test membership. A dictionary iterates over its keys. `keys()`, `values()` and `items()` return lists in insertion order. Each item is a pair.
- `d.insert(k, v)` returns an updated dictionary. For a mutable local, `d[k] = v;` [rebinds it](#indexed-updates) to that result. Replacing an existing key preserves its position. `d.remove(k)` omits the key if present. `dict(pairs)` builds a dictionary from an iterable of pairs. In a literal or a merge with `a | b`, the last value for each key wins.
- `set(xs)`, `frozenset(xs)` and `list(xs)` collect iterable elements. For a singleton use `{value,}`. The spelling `{value}` is a block. When no other expression gives an empty collection its type, add an annotation, for example `let seen: set<str> = set();` or `let scores: dict<str, int> = {};`. Without a dictionary context `{}` still yields unit.
- Sets support `add` and `remove`, union `|`, intersection `&`, difference `-` and symmetric difference `^`. All return a new value. Use `<=` for subset, `<` for proper subset, and the reversed comparisons for supersets. Iteration is in ascending order on both targets.
- A dictionary key or set member can be `i32`, `int`, `float`, `bool`, `str`, `bytes` or `None`. A generic key carries an [inferred type requirement](#inferred-type-requirements) until the caller supplies its type. NaN fails at runtime. Dictionary values can be generic. Membership also works on lists, tuples with a common field type, ranges, text and binary data.

### Starting with an empty collection

An insertion can tell the compiler both types in an empty dictionary. For example, `dict().insert("Blue", 7)` creates a `dict<str, i32>`. The equivalent free call is `insert(dict(), "Blue", 7)`. You can also start with `{}.insert("Blue", 7)`. A stored `()` stays unit.

```rust
fn main() {
  let rounds = {"Blue": []}.insert("Red", [7, 3]);
  let crews = set().add("Red").add("Blue");
  for crew in crews {
    println(crew, rounds[crew].sum());
  }
}
```

This prints `Blue 0` and `Red 10`. The scores for Red supply the element type for Blue's empty list. The first call to `add` gives the set its string type. Each call returns a new collection, so an earlier round keeps its scores.

A result annotation can fill gaps too. Use `let scores: dict<str, [int]> = dict().insert("Blue", []);` when all the lists are empty. A removal like `dict().remove("Blue")` still needs a value type. Write `dict::<str, int>().remove("Blue")` or annotate the result. For a set, a single member suffices even for removal, as in `frozenset().remove(7)`.

See the [standings example](../examples/standings.goo) and [RFC 0118](../rfcs/0118-keyed-updates.md).

### Testing set relationships

Use `issubset` to check that every required item is present. Use `issuperset` to check that a set can cover a request. Use `isdisjoint` to check that two inputs have no elements in common.

```rust
fn main() {
  let hours = {10, 11};
  let gear = frozenset(["mic", "piano"]);
  let booked = {11: "band", 15: "choir"};
  println(hours.issubset(range(9, 18)));
  println(issuperset(gear, ["mic", "mic"]));
  println(hours.isdisjoint(booked));
}
```

The three results are `true`, `true` and `false`. Both hours are within opening hours. Repeating `"mic"` makes no difference. The dictionary supplies its keys, so 11 is a conflict.

- The receiver is a `set<T>` or `frozenset<T>`. The other input can be any iterable with the same element type. For example, `{"a", "b"}.issubset("aba")` checks characters, and `{65,}.issubset(b"ABC")` checks byte values.
- Either operand can supply the missing element type. Both `set().issubset([1])` and `{1,}.issuperset([])` are true. With two empty inputs, write a type explicitly, as in `set::<str>().isdisjoint([])`.
- Both arguments run once in source order. When checking a list, `isdisjoint` stops at the first match and `issuperset` stops at the first missing item. A NaN fails if checked. `issubset` checks all keys as if building a set from the input.

Try `goo run examples/rehearsal.goo` to see the [studio booking example](../examples/rehearsal.goo). See [RFC 0092](../rfcs/0092-set-relations.md) for the full rules.

### Combining sets and dictionaries

A collection can give its key and value types to the other side of an operator. This is useful when a new entry starts with an empty list, or a set stores integers wider than `i32`.

```rust
fn main() {
  let mut shows: dict<str, [str]> = {};
  shows |= {"Loft": ["Kai"], "Hall": []};
  let schedule = {} | shows | {"Hall": ["Jo"]};
  println(shows["Hall"], schedule["Hall"]);

  let mut ids: set<int> = {1, 4};
  ids |= {2, 6};
  ids -= frozenset([4, 6]);
  println(ids, set() | ids, ids <= {1, 2, 3});
}
```

The first line prints `[] ["Jo"]`. Merging dictionaries keeps the first position of each key and takes its last value. `schedule` has a new name for the Hall slot while `shows` still has the empty list. The second line prints `{1, 2} {1, 2} true`.

- Use `|` to merge dictionaries. Keys and values can take context from different operands. For example, `{1n: []} | {2: [3n]}` has type `dict<int, [int]>`.
- Sets can have different kinds if their members have the same type. The left side determines the result kind. With `ids` above, `frozenset() | ids` produces a `frozenset<int>` and `ids | frozenset()` produces a `set<int>`. Equality and subset checks also accept an empty set when the other side supplies its member type.
- A destination supplies context to a compound update. For example, `groups[0] ^= {2,};` works on a mutable list of sets of `int`. An update evaluates the index once, then reads the old entry before running the right side.
- Annotations still matter when both sides are empty. Write `let ids: set<int> = set() | set();` or give one constructor explicit type arguments. A stored `set<i32>` needs an explicit conversion such as `{int(x) for x in small}` to combine with `ids`.

Run `goo run examples/pickup.goo` to follow a [dispatch change](../examples/pickup.goo) and find the orders still waiting for a van. See [RFC 0093](../rfcs/0093-keyed-operators.md) for the inference rules.

### Building a dictionary from keys

Use `dict::fromkeys(["B", "A", "B"], 0)` to start a count for each distinct key. The result is `{"B": 0, "A": 0}`. Repeating a key keeps its first position. Omit the second argument to store `None` for every key. For example, `dict::fromkeys("aba").get("a")` returns `None` even though `"a"` is a key.

- The key source runs first. The initializer runs once, even for an empty source. To run an expression separately for every input, use a [comprehension](#comprehensions).
- Text supplies one key per Unicode scalar. Binary data supplies `i32` keys. A dictionary supplies keys in insertion order and a set supplies its members in ascending order.
- Use the result type to fill in missing information, as in `let trays: dict<str, [str]> = dict::fromkeys(rooms, []);`. You can also specify the owner as `dict::<str, [str]>::fromkeys(rooms, [])` or use an alias like `type Trays = dict<str, [str]>;` and `Trays::fromkeys(rooms, [])`.
- Each entry initially holds the same value. Updating `trays["A"]` leaves the other trays alone. Try `goo run examples/mailroom.goo` to see how the [mailroom](../examples/mailroom.goo) handles return mail and repeated stops. See [RFC 0090](../rfcs/0090-dict-fromkeys.md) for the call rules.

### Dictionary projections

For a `dict<K, V>`, `keys()` gives you a `[K]`, `values()` a `[V]` and `items()` a `[(K, V)]`. All three keep insertion order. You can also write `keys(d)`, `values(d)` and `items(d)`.

```rust
fn main() {
  let mut rain = {"Mon": 3, "Tue": 0, "Wed": 7};
  let before = rain.values();
  rain["Wed"] = 9;
  println(before, rain.values().sum(), rain.keys()[2]);

  let rows: [(str, i32)] = dict().items();
  let trays: [[str]] = dict::fromkeys("ab", []).values();
  println(rows, trays);
}
```

The first line prints `[3, 0, 7] 12 Wed`. The saved list keeps Wednesday's old reading. The second line prints `[] [[], []]`. The type of `rows` supplies both dictionary types. For `trays`, the string supplies the key type and `[[str]]` tells the compiler what each empty list holds.

A result type fills in missing information. It cannot change the type of a stored entry. In `let names: [str] = dict().keys();` the value type is still unknown. Use `dict::<str, i32>().keys()` or give the dictionary an initializer, as in `dict::fromkeys([], 0).keys()`.

To look for an entry, write `("Mon", 3) in rain.items()` or `rain.items().contains(("Mon", 3))`. Each evaluates its operands from left to right. As with `count`, a known search value can supply missing types. Both `("Mon", 3) in dict().items()` and `[].contains(4)` give `false`.

See [RFC 0091](../rfcs/0091-dictionary-projections.md) and the [rainfall report](../examples/rainfall.goo). Run `goo run examples/rainfall.goo` to see how a correction changes the wettest day.

### Dictionary lookup types

A lookup can supply missing types to a dictionary as you build it. The key and the result play different roles.

```rust
fn main() {
  let seats: [int] = dict::fromkeys(["A", "B"], [])["A"];
  let other: Option<[int]> = get(dict::fromkeys([], []), "C");
  let mut sign: bytearray = {"A": b"open"}.get("B", b"full");
  sign[0] = 70;
  println(seats.append(12), other, sign.decode());
}
```

This prints `[12] None Full`. The type of `seats` tells the compiler what goes in the empty list. In the second line, `"C"` supplies the key type and `Option<[int]>` supplies the value type `[int]`. On the last lookup both byte literals become editable arrays.

- Use `d[key]` or `d.get(key, fallback)` when the expected type is the value type. For `d.get(key)`, the expected type is `Option<V>`. When `V` includes `None`, a missing key and a stored `None` both give `None`. Use `key in d` to tell them apart. A fallback in `d.get(key, fallback)` applies only to a missing key.
- An earlier binding keeps its type. Given `let names = {"A": b"open"};`, the expression `names["A"]` still gives you `bytes`. To edit a copy, use `bytearray(names["A"])`.
- A lookup can select a callback. In the [temperature example](../examples/temperatures.goo), `samples.map` gives the callback its `float` parameter. The dictionary supplies a formatter for each supported scale, with Celsius as the fallback. Only [visible names](#uniform-calls) can supply a function.

See [RFC 0107](../rfcs/0107-dictionary-lookups.md) for the type rules.

### Lookup with a fallback

```rust
fn main() {
  let votes = {"Mina": 0, "Li": 3};
  println(votes.get("Mina", -1), get(votes, "Ari", -1));
  println(votes.get("Ari"), votes.len());

  let stops = ["Pier", "Bay"];
  println(stops.get(0, "End"), stops.get(2, "End"));
}
```

The first line prints `0 -1`. The second prints `None 2` because the lookup leaves the dictionary unchanged. The last line prints `Pier End`.

| When you want to… | Write | On a miss |
| --- | --- | --- |
| Require an entry | `votes[name]` | Fails |
| Read a nullable count | `votes.get(name)` | Returns `None` |
| Use a value of the same type | `votes.get(name, 0)` | Returns `0` |
| Run a function only on a miss | `votes.get(name).unwrap_or_else(() => estimate())` | Calls `estimate()` |

An explicit fallback always runs, even on a hit. `votes.get(name, estimate())` calls `estimate()` once after evaluating `name`. A present zero, `false`, empty value or `None` counts as a hit.

The same rule applies to positions in lists, [tuples with a common field type](#tuples-as-sequences), ranges, text, binary data and traversals. A negative position or one past the end selects the fallback. A dictionary still accepts a negative key. When the input has no elements, the key and fallback can supply missing types, as in `dict().get("Ari", 0)`. See [RFC 0088](../rfcs/0088-get-default.md).

### Numbering and pairing items

Use `for (i, item) in items.enumerate() { println(i, item); }` for zero-based positions. Supply a starting `i32` with `items.enumerate(1)`. The index uses ordinary wrapping `i32` arithmetic. A string supplies one Unicode scalar per item.

Use `zip(names, scores)` or `names.zip(scores)` to read corresponding items. Each row has one field per input. The shortest input determines the number of rows. A dictionary supplies keys in insertion order and a set supplies its members in ascending order. Each argument runs once, even after an empty input.

A saved result such as `let pairs = names.zip(scores);` is an ordinary list of tuples. A loop or comprehension that directly consumes `enumerate` or `zip` generates only the rows it visits. The [playlist example](../examples/playlist.goo) combines them with `titles.zip(seconds).enumerate(1)` to keep the original track numbers while filtering. See [RFC 0030](../rfcs/0030-enumerate-zip.md) for single-input tuples, empty lists and nested calls.

Use `items.reversed()` to read the last item first. In `reversed(zip("abcd", [7, 8]))` the first row is `("b", 8)`, the last complete pair. In `zip(reversed("abcd"), [7, 8])` it is `("d", 7)`. Use `xs.enumerate().reversed()` to keep the original positions. A saved reversal is a list. Direct loops and comprehensions can work backward without building it. See [RFC 0035](../rfcs/0035-reversed.md).

You can query these traversals directly. `zip(names, scores).len()` returns the shorter length. `names.enumerate().reversed().get(0)` gives the original position and name of the last item, or `Option::None`. Indexing with `[0]` fails on an empty result. Direct calls to `map`, `filter`, `fold`, `reduce`, `scan`, `any`, `all` and `sum` can visit rows without first saving them all. Each `map` and `filter` still finishes its own callbacks before passing its list to the next call. See [RFC 0036](../rfcs/0036-direct-queries.md).

### Collecting tuple columns

Use `rows.unzip()` or `unzip(rows)` to collect a list for each field. Each column keeps the order of the rows. This works even when the fields have different types.

```rust
fn main() {
  let results = [("Ada", 7), ("Lin", 9)];
  let (names, points) = results.unzip();
  println(names, points.sum());
  println(zip(names, points));
  let empty: ([str], [int]) = unzip([]);
  println(empty);
}
```

Here `names` is a `[str]` and `points` is an `[i32]`. To combine a stored tuple of columns, write `zip(...columns)`. A `zip` ends at its shortest input. Unzipping it recovers only the items that made it into complete rows.

Use `scores.items().unzip()` for a dictionary of players and scores. Iterating the dictionary on its own gives you only the keys. The [scoreboard](../examples/scoreboard.goo) calculates a gap for each player in registration order.

The row type determines the number of columns. A singleton row produces a singleton tuple of lists. A list of lists has no fixed column count. If the input is an empty literal, annotate the result as in the last two lines. A single call can collect up to 4,194,304 entries across all columns. See [RFC 0128](../rfcs/0128-unzip.md).

### Flattening one level

Use `groups.flatten()` or `flatten(groups)` to collect the items from each group in order. This is a shorter way to write `[x for group in groups for x in group]`. Empty groups contribute no items.

```rust
fn main() {
  let groups = [[4, 7], [], [2], [8, 3]];
  println(groups.flatten(), flatten(groups).sum());
  println([[[1], [2]], [[3]]].flatten());
}
```

The first line prints `[4, 7, 2, 8, 3] 24`. The second prints `[[1], [2], [3]]` because one call removes one level. Use a result type to fill in missing information, as in `let ids: [int] = ([1], [], [2]).flatten();`.

For `let rows = [(1, 2), (3, 4)];` the expression `rows.flatten()` gives `[1, 2, 3, 4]`. Calling `rows.unzip().flatten()` reads down each column and gives `[1, 3, 2, 4]`. When a pair contains different field types, use `unzip` to keep the columns separate.

The [parcel manifest](../examples/parcels.goo) uses `deliveries.flatten().unzip()` to combine batches of parcels and then separate their labels and weights. A single `flatten` can collect up to 4,194,304 items. See [RFC 0129](../rfcs/0129-flatten.md).

### Adjacent pairs

Use `xs.pairwise()` to compare each reading with the next one. For example, a series of heights gives a sequence of climbs and descents.

```rust
fn change(before: i32, after: i32) -> i32 { after - before }

fn main() {
  let heights = [4, 9, 7, 11];
  println(heights.pairwise());
  println(pairwise(heights).map(pair => change(...pair)));
  println([4].pairwise());
}
```

The differences are `[5, -2, 4]`. Each interior reading belongs to two pairs. Zero or one reading gives an empty list. The source expression runs once, and `change(...pair)` passes both readings as [separate arguments](#tuple-arguments).

Order matters. For `[1, 2, 3]`, `xs.reversed().pairwise()` starts with `(3, 2)`. With `xs.pairwise().reversed()`, the first pair is `(2, 3)`. Use `xs.step_by(2).pairwise()` to compare alternate readings or `xs.pairwise().step_by(2)` for disjoint pairs.

An iteration such as `for (a, b) in heights.pairwise()` can read the two positions directly. Saving the result gives a list of pairs. See the [elevation example](../examples/elevation.goo), the [walking route](../examples/coordinates.goo) and [RFC 0126](../rfcs/0126-pairwise.md).

### Pages and endpoints

Use `xs.first()` and `xs.last()` to get a nullable item. An empty sequence and a first item of `None` both give `None` from `first()`. Check the length if the distinction matters.

Use `xs.drop(10).take(5)` for up to five items after the first ten. Both methods accept a nonnegative `i32` count and return a list. A count larger than the input length stops at the end. Negative counts fail. For text each item is a Unicode scalar. For a buffer each item is an `i32` octet. A dictionary supplies keys in insertion order.

```rust
fn main() {
  let edits = ["Draft", "Sketch", "Review", "Publish"];
  let page = edits.enumerate(1).reversed().drop(1).take(2);
  println(page);
  println(page.first(), page.last());
  println(range(2147483647).reversed()[..3]);
  println(range(8, 0, -3)[1..].sum());
}
```

Enumerating before taking a page keeps the original numbering. Enumerating a page assigns new positions. A direct consumer can skip discarded rows of `zip`, `enumerate`, `reversed`, `take` and `drop`, including when an exact slice selects the rows. Saving a result still produces an ordinary list. See [the history example](../examples/history.goo) and [RFC 0039](../rfcs/0039-sequence-windows.md).

### Taking and dropping a leading run

Use `take_while` for the initial run of items that pass a test. Use `drop_while` for the rest, including the first item that fails. Both stop testing at that first failure. For example, a label can have digits after its first letter.

```rust
fn main() {
  let label = "123B7";
  let digits = label.take_while(isdigit);
  let suffix = drop_while(label, isdigit);
  println("".join(digits), "".join(suffix));
  println("".join(label.filter(isdigit)));
  println((0..2147483647).drop_while(n => n < 4).take(3));
}
```

```text
123 B7
1237
[4, 5, 6]
```

The first test stops on `B`, so the final `7` stays with the suffix. A filter tests every character. Like `take` and `drop`, these operations return lists, so join the characters to get strings again.

Each call evaluates its predicate expression once and checks the entire leading run before a later operation starts. To call the predicate only once per tested character when you need both parts, keep `digits` and use `label.drop(digits.len())`. If every item passes, `drop_while` gives an empty list. An empty input gives an empty result in either case.

The last line skips four numbers and collects only three. A direct consumer can use the bounds of the selected window. See the [instrument readings example](../examples/preamble.goo) and [RFC 0124](../rfcs/0124-predicate-windows.md).

### Sampling every kth item

Use `items.step_by(k)` or `step_by(items, k)` to keep positions `0, k, 2*k, …`. Supply a positive `i32`. Zero and negative steps fail even on empty inputs.

```rust
fn main() {
  let names = ["A", "B", "C", "D", "E", "F"];
  println(names.enumerate(1).step_by(2));
  println(names.drop(1).step_by(2));
  println("A海B月".step_by(2));
}
```

The first call keeps A, C and E with their original numbers 1, 3 and 5. Dropping one item first selects B, D and F. For text the step counts Unicode scalars. For binary data it counts octets.

To sample from the other end, use `names.reversed().step_by(2)`. That starts with F. Reversing the samples with `names.step_by(2).reversed()` starts with E. Saving either result produces a list. A direct query such as `range(2147483647).step_by(2).last()` can go straight to the selected item. See [the tide forecast](../examples/tides.goo) and [RFC 0076](../rfcs/0076-step-by.md).

### Comprehensions

Use a comprehension to build a list, set or dictionary from selected input values.

```rust
fn main() {
  let readings = [("west", 2), ("east", 0), ("west", 4)];
  let active = {name: n for (name, n) in readings if n > 0};
  let keys = {name for (name, _) in readings};
  let counts = [n for key in keys if let Option::Some(n) = active.get(key)];
  println(active, counts);
  println([i * j for i in 1..=2 for j in 1..=3]);
}
```

This prints `{"west": 4} [4]` followed by `[1, 2, 3, 2, 4, 6]`. The dictionary keeps the last value for each key. Iterating over a dictionary visits its keys. Use `for (key, value) in data.items()` for pairs.

Read the `for` and `if` clauses from left to right as nested loops and guards. The output expression runs once for each combination that passes all guards. A failed guard skips any later inputs and the output. Names introduced by `for` or `if let` are local to the remaining clauses and the output. Closures capture each iteration's values.

An expected type applies to the output expression. For example, `let blocks: [bytearray] = [b"ok" for _ in 0..3];` produces three arrays. A set comprehension with an expected `frozenset<T>` type creates a frozen set. Results are eager. See the [roster example](../examples/roster.goo) and [RFC 0023](../rfcs/0023-comprehensions.md).

## Macros and attributes

Write `macro square($x) { $x * $x }` to define an expression macro.
Use `(x + 1).#square()` as a chained spelling of `#square(x + 1)`.
`#square(2 + 3)` evaluates to `25`. Each `$x` inserts the entire
argument. Bind a local in the template to evaluate it once.

Use `#[name]` or `#[name(args)]` above a function to apply a declaration
macro. Its first parameter receives the function. A
[protocol attribute](#protocol-methods) can appear on the same method.
The [macro guide](macros.md) covers names, evaluation, imports and
stacking attributes.

## Functions, blocks and local mutation

For portable functions, declare parameter types and write `-> T` for a result. An ordinary function or method can also [accept Python values](python.md#start-without-annotations) by leaving a simple parameter unannotated. In `fn repeat(value, count: int) { value * count }`, `value` and the result are Python objects. A method's `self` alone never selects this behavior. Overloads, kernels, protocol methods, bindings and destructuring parameters require types.

A block yields its final expression. A trailing semicolon discards that expression. An empty block yields `None`, also written `()`. A local comes into scope after its initializer. Later bindings may shadow it. `let mut` allows reassignment of the local itself. A field or function parameter cannot be reassigned. A [single indexed update](#indexed-updates) rebinds its local.

```rust
fn main() {
  let n = 8;
  let n = n + 1;
  let mut sum = 0;
  for i in 1..=n {
    if i % 2 == 0 { continue; }
    sum += i;
  }
  println(sum, sign(sum));
}

fn sign(n: i32) -> str {
  if n == 0 { return "zero"; }
  if n < 0 { "negative" } else { "positive" }
}
```

Use `let (name, mut count) = pair;` to unpack a tuple. Only `count` can be reassigned. The right side runs once before any of the new names enter scope. Write `(x,)` for a one-element tuple, `()` for unit and `_` to ignore a value. In a loop, `for (key, value) in counts.items() { println(key, value); }` introduces fresh bindings on each iteration.

On a Python host, a tuple binding can [unpack a Python iterable](python.md#unpack-python-iterables). For example, `for (inputs, labels) in loader` requires exactly two items in each batch and binds both as `PyObject`. Use `for (inputs, ..features, labels) in loader` to collect any extra fields between them as a Python list held by a `PyObject`. A width error raises a Python exception.

Struct patterns name fields in any order. In `let Row { key: label, data: (first, _), .. } = row;`, `key` becomes `label` and the tuple in `data` supplies `first`. Use `Row { key, .. }` to keep the original name. List every field or end with `..`. An annotation such as `let (a, b): (int, int) = (1, 2);` applies to the whole value. Bindings in an ordinary `let` or a `for` loop must always succeed. Add [`else`](#conditional-bindings) to a `let` binding when the pattern can fail. See the [destructuring guide](../rfcs/0015-destructuring.md) for a complete program.

Conditions take `bool`. `if` expressions need compatible branch types. Without an `else` the body must yield unit or leave control flow. Use `while condition { ... }` or `for item in sequence { ... }` with a list, string, byte sequence, view, dictionary, set or `range`. A `range` value follows its step in either direction. The inline forms `for i in a..b` and `for i in a..=b` ascend by one without constructing a [range value](#bounded-ranges). `a..b` excludes the end and `a..=b` includes it. Bounds are evaluated once. `break` and `continue` affect the innermost loop. `return` exits the enclosing function or lambda.

Constants require a type and a scalar initializer. They can use literals, other constants and scalar operators. Pure scalar conversions, numeric built-ins and methods such as `encode()` are available. User-defined calls, records and lists are outside the constant expression grammar.

### Context managers

Use `with name = manager { ... }` to bind the result of `enter`.
Use `with manager { ... }` when you only need the scope. Both forms
call `exit` even if the block returns early.

A Goo manager provides `enter(self)` and `exit`.
Use `exit(self) -> ()` for unconditional cleanup. Give `exit` a
[status parameter](#handling-a-failure-in-exit) of type `Result<(), E>`
or `Outcome<E>` when it needs to handle failures.
Use [protocol attributes](#protocol-methods) to give the methods
domain names such as `open` and `close`.

```rust
struct Stage { name: str }

impl Stage {
  fn enter(self) -> str {
    println("begin", self.name);
    self.name
  }

  fn exit(self) { println("end", self.name); }
}

fn run(stage: Stage) -> i32 {
  with name = stage {
    return name.len();
  }
}

fn main() {
  println(run(Stage { name: "train" }));
}
```

This prints `begin train`, `end train` and `5` on separate lines.
`name` is an immutable `str` local to the block. If an outer `name`
exists, the manager expression can read it. The new binding shadows
it only after entry. Both calls use the same `Stage`, even if the
variable that supplied it changes. Parenthesize a record literal,
as in `with (Stage { name: "train" }) { ... }`. See
[RFC 0150](../rfcs/0150-core-context-managers.md) for the binding rules.

The compiler resolves both hooks at the `with`
header using [uniform calls](#uniform-calls). Methods have priority.
An in-scope function or callback can supply either operation. Import
free functions from a sibling module with `use stages::{enter, exit};`.
The entry result can be any type.

After successful entry, cleanup runs once when the block ends or when
`return`, `!`, `break` or `continue` leaves it. The return or break
value is evaluated first. Nested scopes close from the inside out.

When several managers cover the same body, separate them with commas.

```rust
struct Tag { name: str, depth: i32 }

fn tag(name: str, depth: i32) -> Tag { Tag { name, depth } }

fn enter(t: Tag) -> i32 {
  println(("  " * t.depth) + f"<{t.name}>");
  t.depth + 1
}

fn exit(t: Tag) { println(("  " * t.depth) + f"</{t.name}>"); }

fn main() {
  with child = tag("step", 0), line = tag("loss", child) {
    println(("  " * line) + "0.25");
  }
}
```

Each manager is evaluated and entered once, from left to right.
Each binding is available to later managers and the body.
The header above behaves exactly like two nested `with` blocks.
If preparing or entering a manager fails, only earlier successful
entries need cleanup. A final comma requires another manager.
Each item counts toward the same nesting limit as a separate block.

A grouped first expression before a comma needs an explicit
binding. Write `with _ = (Stage { name: "train" }), next { ... }`
to discard its result. This keeps `{with(a), b}` available for a
set containing a call to a function named `with`.

The [training report](../examples/training_report.goo) uses `loss!`
inside one header's two scopes. A missing loss closes both tags and
returns `Option::None`. The enclosing report stays open for the next
step. See [RFC 0224](../rfcs/0224-multiple-context-managers.md).

Hard traps and process termination have no portable cleanup guarantee.
See [RFC 0150](../rfcs/0150-core-context-managers.md).

#### Handling a failure in exit

A Goo `with` block can end in an ordinary value or a `Result`.
The statement discards a successful value. A final `Result::Err(e)`
reports `e` to the nearest exit that accepts a status. Use
[`!`](#propagating-a-failure) to report a failure earlier in the block.
To keep a result for later, bind it with `let`. A semicolon discards
the entire result, including any error.

```rust
struct Batch {}

impl Batch {
  fn enter(self) {}

  fn exit(self, status: Result<(), i32>) -> Result<(), str> {
    match status {
      Result::Ok(_) => { print("commit "); },
      Result::Err(0) => { print("skip "); },
      Result::Err(n) => Result::Err(f"invalid size {n}"),
    }
  }
}

fn step(size: Result<i32, i32>) {
  with (Batch {}) { size }
  "next"
}

fn main() {
  println(step(Result::Ok(8)));
  println(step(Result::Err(0)));
  println(step(Result::Err(-1)));
}
```

The first two calls print `commit Result::Ok("next")` and
`skip Result::Ok("next")`. Both exits succeed, so execution continues
after `with`. The last call prints `Result::Err("invalid size -1")`.
The manager translates the integer into a string. Goo infers
`Result<str, str>` for `step`.

| How the body ends | Status passed to `exit` | If `exit` returns `Ok(())` |
| --- | --- | --- |
| Normal completion | `Ok(())` | Continue after `with` |
| Successful `return`, `break` or `continue` | `Ok(())` | Finish the pending transfer |
| Propagation, an explicit error return or a failed final result | `Err(e)` | Continue after `with` |

An exit can return `Err(f)` in all three cases. The new error replaces
any pending transfer and goes to the next enclosing handler or the
function's `Result`. Return `status` unchanged to forward a failure
when `E` and `F` match. An exit that takes only `self` always lets
the pending transfer continue.

#### Handling a runtime exception in exit

If `E` includes `LookupError`, the hook receives `Err(e)` for a
missing dictionary key or an invalid index. A division error skips
that hook and continues to the next handler. A hook that accepts
`Result<(), str>` never sees a successful status for a body that
raised an exception.

Use `Outcome<E>` to tell a checked failure from an exception, even
when they carry the same type. For example, a transaction can commit
only after success and translate both kinds of failure to a message.

```rust
struct Batch {}

impl Batch {
  fn enter(self) {}
  fn exit(self, status: Outcome<str>) -> Result<(), str> {
    match status {
      Outcome::Success => { println("commit"); },
      Outcome::Failure(reason) => Result::Err(reason),
      Outcome::Exception(e) => Result::Err("failed with " + e.name),
    }
  }
}

fn step(n: i32) -> Result<(), str> {
  with (Batch {}) {
    if n < 0 { return Result::Err("negative"); }
    println(12 / n);
  }
}

fn main() {
  println(step(3));
  println(step(-1));
  println(step(0));
}
```

`step(0)` returns the error `"failed with ZeroDivisionError"`.
Returning `Ok(())` from the hook would resume after `with`.
Use `exit(self)` for cleanup that must also run during an interrupt.

See [RFC 0301](../rfcs/0301-context-outcomes.md) for nesting and
[Python contexts](python.md#use-a-python-context-manager) for host exceptions.

### Exhaustive bindings

A pattern can bind a value directly if it covers every case of the input type. Use `|` when several cases supply the same information. Both payment methods below carry an amount, but the card also carries a name.

```rust
enum Payment { Cash(i32), Card(str, i32) }

fn main() {
  let sales = [Payment::Cash(6), Payment::Card("Ada", 9)];
  let mut total = 0;
  for Payment::Cash(n) | Payment::Card(_, n) in sales {
    total += n;
  }
  println(total);
}
```

This prints `15`. Each iteration binds `n` from the first matching alternative. Each alternative must bind the same names with the same types and mutability. The rule also applies to `let`, comprehensions, function parameters and lambdas. For an enum with just one variant, such as `enum Id { Code(str) }`, you can write `let Id::Code(name) = id;`.

Coverage depends on the type. Even after `let sale = Payment::Cash(6);`, the type of `sale` is `Payment`. Use `if let Payment::Cash(n) = sale { println(n); }` to handle cash alone. Adding a new payment method requires updating any binding that would miss it.

In `let Payment::Cash(n) | Payment::Card(_, n): Payment = sale;` the annotation covers the whole pattern. The same holds for parameters. In a [conditional binding](#conditional-bindings), a type test after `|` applies to the last alternative. Use parentheses to test the group. See the [binary search example](../examples/locate.goo) and [RFC 0138](../rfcs/0138-exhaustive-bindings.md).

### User-defined loop sources

A type can decide what `for` should visit. Give it an `iter(self)` method that returns a list, range or other built-in iterable.

```rust
struct Shift { start: i32, end: i32 }

impl Shift {
  fn iter(self) -> range { self.start..self.end }
}

fn main() {
  let day = Shift { start: 8, end: 12 };
  let mut total = 0;
  for hour in day { total += hour; }
  println(total);
  println([hour for hour in day if hour % 2 == 0]);
}
```

This prints `38` and `[8, 10]`. Each loop evaluates its source once and calls `day.iter()` once. A range can stay compact even when the loop exits early. For an example with nested loops, see the [delivery schedule](../examples/shifts.goo).

For a struct, enum or type parameter, the compiler uses the source's static type and the same rules as a [dot call](#uniform-calls). A method has priority. A function such as `fn iter(s: Shift) -> range { s.start..s.end }` can also supply the traversal when it is in scope. Import a helper from another module with `use hours::iter;`. A callback parameter named `iter` can supply the traversal in a generic function.

Built-in iterables keep their ordinary behavior. The implicit call applies only to `for` statements and comprehensions, and its result must be directly iterable. To use a collection operation on the result, write the call explicitly, as in `day.iter().sum()`. See [RFC 0131](../rfcs/0131-loop-sources.md).

### Lazy iteration

A cursor can supply one item at a time, even when the number of items is
unknown. Mark a method `#[protocol(next)]` and give it only `self`. Return
`Option::Some((item, successor))` to yield an item, or `Option::None` to
finish. The successor must have exactly the same type as the cursor.
The [token budget example](../examples/token_budget.goo) yields as many
sequences as will fit in the next padded batch.

Each `for` loop or comprehension evaluates the source once. A receiver
`iter` method runs first when present. Otherwise a cursor can supply
items directly, ahead of a lexical `iter` function. If `iter` returns a
cursor the loop uses its `next` role directly. The loop updates its
private cursor before running the body. A `continue` asks for another
item. A `break` or early return makes no further request.

Reusing a value starts from its original state. Shared resources such
as a file may already have advanced. Use [`with`](#context-managers)
around the loop to close a reader even on early exit. See
[RFC 0156](../rfcs/0156-lazy-iteration.md) for a countdown and
[`std::iter`](standard_library.md#lazy-cursors) for cursors built from callbacks.
To turn each item into zero or more outputs on demand, use the
[`flat_map` method](standard_library.md#expand-a-stream-of-groups) of `Iter`.

On Python hosts, a [`PyObject` source](python.md#iterate-over-python-objects)
or the result of a Goo `iter` adapter can supply a Python iterator.
The loop binds a dynamic item as a `PyObject`. A [typed iterator](python.md#keep-python-iterator-items-typed)
supplies the item type to the loop and to comprehension clauses.
Iterating a generator again continues from its current position.

### Tuple rest patterns

Use `..` to skip adjacent fields. Write `..name` to bind those fields as a tuple.

```rust
fn main() {
  let order = ("Ada", 3, 5, 2, true);
  let (name, ..counts, paid) = order;
  println(name, counts, counts.sum(), paid);
  let (first, .., last) = counts;
  println(first, last);
}
```

This prints `Ada (3, 5, 2) 10 true` and `3 2`. The fields before and after `..counts` leave exactly three numbers in the middle. They all have type `i32`, so `counts.sum()` works. A rest can also hold a mixture of types.

- Choose at most one rest. Place it first, last or between fields. The compiler checks that the tuple has enough fields. A pattern without a rest must account for every field.
- Keep the comma for a one-field result. In `let (x, ..tail) = (1, "tea");`, `tail` is `("tea",)`. Read the string with `tail.0`. With no remaining fields the rest is unit. The pattern `(..all)` binds the whole tuple.
- Use `..mut tail` when a local binding needs reassignment. Its type and width stay fixed. Function and lambda parameters are immutable. Put a type annotation after the complete tuple pattern.
- In a conditional pattern the prefix and suffix can test values. For example, `(..0, ..tail)` matches a tuple whose first field is a negative integer. The first `..` starts an [integer range](#integer-range-patterns).
- A [list rest](#list-patterns) yields a list and can depend on runtime length. A rest on a Goo tuple has a fixed type, so a pattern such as `(first, .., last)` works in an ordinary `let` or loop when there are at least two fields.

See the [stopover example](../examples/stopovers.goo) and [RFC 0121](../rfcs/0121-tuple-rest-patterns.md).

### Indexed updates

A `let mut` local can hold a list, dictionary or byte array. Assign to one position to replace the local with an updated collection. A previous binding, view or closure still sees the original value.

```rust
fn main() {
  let mut totals = [0, 2];
  let previous = totals;
  totals[0] += 3;

  let mut counts = {"tea": 1};
  counts["pear"] = totals[0];
  counts["tea"] += totals[1];
  println(previous, totals, counts);
}
```

```text
[0, 2] [3, 2] {"tea": 3, "pear": 3}
```

- List and byte-array indices start at zero and must be less than the current length. A byte must stay within `0..=255`. For example, `let mut data: bytearray = b"goo"; data[0] ^= 32;` produces `Goo` when decoded.
- A dictionary write with `=` replaces an existing value or appends a new key. A compound update such as `counts[key] += 1;` requires an existing key. Use `counts[key] = counts.get(key, 0) + 1;` to count a first occurrence. See the [vote tally](../examples/tally.goo).
- The original collection and index run once, before the right side. A compound update reads the current element before evaluating the operand. A plain assignment checks the write after evaluating the replacement. An early exit skips the pending write.

For Goo collections the target must be a mutable local with one index or slice. To change an element of a nested list, bind the inner list with `let mut`, update it and assign it back to the outer list. Each write copies the outer collection. When replacing many elements independently, a [comprehension](#comprehensions) can build the result in a single pass. [RFC 0080](../rfcs/0080-indexed-updates.md) gives the detailed rules.

A [Python object](python.md#assign-python-attributes-and-items) is
a handle to a live object. `obj[key] = value;` and `obj.name = value;`
invoke its Python setters. These writes are visible through aliases
and do not rebind `obj`. Use [Python slices](python.md#slice-python-objects)
such as `x[.., 0]` to read or replace a tensor column. Python handles
missing and negative bounds. The strict positional rules below apply
to Goo sequences.

### Slice assignment

Use `name[start..end] = replacement;` to edit a contiguous region of a mutable list or byte array. The start is inclusive and the end is exclusive. The replacement can have a different length.

```rust
fn main() {
  let mut data: bytearray = b"goo";
  let before = data.memoryview();
  data[1..] = b"old";
  data[4..4] = b"!";
  println(before.decode(), data.decode());

  let mut stops = ["north", "south"];
  stops[1..1] = ["east", "west"];
  stops[..1] = [];
  println(stops);
}
```

```text
goo gold!
["east", "west", "south"]
```

- Use `xs[i..=j] = items;` to include position `j` in the edit. For example, `data[1..=2] = b"old";` changes an editable `b"goo"` to `b"gold"`. Equal [inclusive bounds](#inclusive-slices) replace one item.
- Use `xs[i..i]` to insert, `xs[i..j] = [];` to delete from a list, and `xs[..]` to replace the whole collection. To delete bytes, use `b""` as the replacement.
- Replace part of a list of `T` with a list of `T`. A byte array accepts `bytes`, `bytearray` or the visible bytes of a `memoryview`. Use `text.encode()` for UTF-8 or `bytearray(values)` for integer elements.
- Goolang saves the original collection, evaluates the supplied bounds and then the replacement, each once. The replacement can overlap the slice. A return, break or other early exit skips the write.
- The [same strict bounds](#ranges-slices-and-buffers) apply to reads and writes. After evaluating the replacement, Goolang checks the interval against the original length and the [size limit](targets.md#resource-behavior) against the new length. A byte array can grow to 16 MiB.

Each edit replaces the local with a fresh collection. Earlier bindings, views and closures keep the previous value. See the [revision history example](../examples/revisions.goo) and [RFC 0084](../rfcs/0084-slice-assignment.md).

### Loop expressions

Use `loop` when the value you need becomes available during an iteration. A `break` with a value finishes the loop and gives that value to the surrounding expression.

```rust
fn main() {
  let mut n = 1;
  let (square, root) = loop {
    let square = n * n;
    if square >= 50 { break (square, n); }
    n += 1;
  };
  println(square, root);
}
```

This prints `64 8`. Reaching the end of the body or executing `continue;` starts the next iteration. Each iteration gets fresh local bindings. The outer `n` keeps its updates.

All exits from one loop must agree on a result type. A plain `break;` yields `()`. An annotation can supply the type, as in `let mut data: bytearray = loop { break b"goo"; };`. Only `loop` accepts a break value. Use a plain `break;` with `for` and `while`. Code after a loop is unreachable if no `break` targets that loop.

See [binary search](../examples/locate.goo) for a loop that yields an enum and [RFC 0064](../rfcs/0064-loop-expressions.md) for the full rules.

### Loop labels

Give an outer loop a name when an inner loop needs to leave it or begin its next iteration. Here a single negative number skips the rest of its row.

```rust
fn main() {
  let rows = [[1, 2], [3, -1, 9], [4, 5]];
  let mut total = 0;
  'rows: for row in rows {
    for n in row {
      if n < 0 { continue 'rows; }
    }
    total += row.sum();
  }
  println(total);
}
```

This prints `12`. Write `break 'rows;` to stop processing all rows. For an outer loop expression such as `'search: loop { ... }`, use `break 'search answer;` to finish it with a value. A plain `break;` or `continue;` still affects the innermost loop.

A label belongs to the enclosing function or lambda. It can share a name with a variable. If two loops have the same label, the inner one takes precedence in its body. See [finding adjacent seats](../examples/seats.goo) and [RFC 0065](../rfcs/0065-loop-labels.md).

### Tuple arguments

Put `...` before a tuple to pass each field as a positional argument. A function taking four coordinates can accept two stored points this way.

```rust
fn blocks(x0: i32, y0: i32, x1: i32, y1: i32, scale: int = 1) -> int {
  (abs(x1 - x0) + abs(y1 - y0)) * scale
}

fn main() {
  let start = (1, 2);
  let finish = (4, 6);
  println(blocks(...start, ...finish));
  println(blocks(...start, 4, 6, scale: 2));
}
```

The calls print `7` and `14`. Each point supplies its two coordinates in field order. You can mix ordinary arguments and spreads, then add [named arguments](#named-arguments). A plain `start` still passes the pair as a single argument.

A spread evaluates its source once at its written position. If the first field is a receiver, `f(...args)` follows the same [lookup rules](#uniform-calls) as `f(args.0, args.1)` for a pair. A singleton such as `(7,)` supplies one argument. Nested tuples remain single fields. Use a tuple with a known shape. A list can have any length, and `()` is unit.

An inline tuple passes its fields directly. For a parameter of type `bytearray`, `edit(...(b"go",))` receives the same hint as `edit(b"go")`. With `let args = (b"go",);` the stored field is already `bytes`. Use `let args: (bytearray,) = (b"go",);` to choose the editable type when creating the tuple.

For a dynamic Python call, [`*values` and `**options`](python.md#forward-a-python-call) can supply arguments from a runtime iterable or mapping. A statically resolved Goo call still needs a tuple of known width for `...`.

The [walking route](../examples/coordinates.goo) uses a pair of points for each leg. See [RFC 0125](../rfcs/0125-tuple-arguments.md) for evaluation order and the combined type limit for computed spreads.

### Parameter patterns

A function can unpack a value where it declares the parameter. Annotate the whole pattern. Each pattern takes one argument, even when it introduces several names.

```rust
type Point = (i32, i32);

fn offset(p @ (x, y): Point, by: i32 = x + y) -> Point {
  assert(p == (x, y));
  (x + by, y + by)
}

fn main() {
  println(offset(p: (1, 2)));
  println(offset(by: 2, p: (3, 4)));
  println((3, 5).offset(by: 1));
}
```

This prints `(4, 5)`, `(5, 6)` and `(4, 6)`. The caller can use `p:` because `p` names the whole point. The two coordinates are available in later defaults and in the body. Writing `(x, y): Point` alone makes the parameter positional. Passing `...point` would supply two arguments.

You can also unpack a struct, use a [tuple rest](#tuple-rest-patterns), bind a list with `[..items]` or discard several inputs with `_`. Each name must be unique and immutable. Use an [exhaustive pattern](#exhaustive-bindings) that matches every value of the declared type. Put a test such as `Option::Some(value)` in a `match` or `let ... else` inside the body. In a method, keep the receiver as `self`. See the [label sheets example](../examples/sheets.goo) and [RFC 0132](../rfcs/0132-parameter-patterns.md).

### Named arguments

Give an argument its parameter name and a colon. Put any positional arguments first. In a dot call, the receiver already fills the first position.

```rust
fn main() {
  let edits = ["Draft", "Sketch", "Review", "Publish"];
  println(page(edits, count: 2, skip: 1));
  println(edits.page(skip: 3));
  println(edits.page(count: 1));
}

fn page<T>(items: [T], skip: i32 = 0, count: i32 = items.len()) -> [T] {
  items.drop(skip).take(count)
}
```

Expressions run once each, from left to right. In the first call `count` runs before `skip`. Inside `page` the names always refer to the corresponding values. Supply each required parameter exactly once. A parameter spelled `_` can only take a positional argument.

Use labels on declared functions, including imports and overloads. An alias changes the function's local name and preserves its parameter names. On public functions, renaming a parameter can break callers using that label. Function values, built-ins and enum constructors take positional arguments. See [RFC 0043](../rfcs/0043-named-arguments.md) for callback inference and overload selection.

### Default parameters

Write `= expression` after a parameter's type to make it optional. Place all required parameters first. In the example above, `page(edits, count: 1)` starts at zero and `page(edits, skip: 3)` takes every remaining item. The [history example](../examples/history.goo) also keeps the original edit numbers.

The caller evaluates the arguments it supplies, then fills any gaps from left to right. Each missing value is computed anew. A default can read earlier parameters and names in the file that declared the function. The caller's local names are outside that scope. A `return` or `!` in a default finishes just that initializer, using the parameter type as its result type.

A direct Goo call can omit arguments. After `let f = page::<str>;`, call `f(edits, 0, 2)` with all three values. Host calls supply every parameter unless a Python export selects [per-call defaults](python.md#offer-defaults-to-python-callers). Generic arguments can come from supplied values, the expected result or explicit type arguments. An omitted default supplies no type information. When overloads have equally specific input types, the one needing fewer defaults wins. See [RFC 0044](../rfcs/0044-default-parameters.md).

### Contextual callbacks

Use `using` when a generic function needs a named operation. For example, a sign needs a label for its next stop. Every caller can choose how to make that label.

```rust
struct Stop { line: str, number: i32 }

impl Stop {
  fn label(self) -> str { f"{self.line} {self.number}" }
}

fn sign<T>(place: T, using label: (T) => str) -> str {
  f"Next stop {place.label()}"
}

fn main() {
  let here = Stop { line: "Red", number: 7 };
  println(here.sign());
  println(sign(here, label: s => s.line));
  let label = (n: i32) => f"Gate {n}";
  println(sign(3));
}
```

The first call finds `Stop::label`. The second supplies a shorter label explicitly. The third uses the local `label` function. Within `sign`, `place.label()` is a uniform call to the parameter. It would work as `label(place)` too.

To omit a callback at a direct call, Goo needs its input types. After selecting the called function, Goo first looks for a receiver method on the callback's first input type. It then looks for a local value, a function in scope or a prelude function. Imports belong to the caller. A sibling file's free function needs an import such as `use signs::label;`. A private method or a name with the wrong type causes an error. Supply `label: ...` to make an explicit choice.

Keep `using` parameters and ordinary defaults after all required inputs. A later default can call an earlier callback. A function value such as `let f = sign::<Stop>;` requires both inputs, as in `f(here, Stop::label)`. See the [workshop program](../examples/workshop.goo) for forwarding a callback across two generic calls and [RFC 0134](../rfcs/0134-contextual-callbacks.md) for overloads and evaluation order.

### Results from callbacks

A callback can tell Goo the result of a generic operation. Here the local `parse` accepts text and returns its length. The caller can immediately use `count` as an integer. Passing an explicit lambda makes the same operation return text instead.

```rust
fn convert<T, U>(value: T, using parse: (T) => U) -> U {
  value.parse()
}

fn main() {
  let parse = (s: str) => s.len();
  let count = convert("Goo");
  println(count + 1);
  println(convert("Goo", parse: text => text.upper()));
}
```

The input type must be known first so that a method on the receiver gets priority. A zero-argument callback such as `using make: () => T` can supply `T` directly. A method returning `[T]` can supply the element type of a generic loop. The [sensor example](../examples/readings.goo) uses the loop's item type to find a second callback.

A type annotation or a written argument can still constrain the result. If several overloads of the enclosing call accept the same argument layout, supply the callback explicitly or choose the type arguments with `::<...>`. Use a qualified name such as `metrics::score(get(3))` to call a particular free function when the inferred receiver has a `score` method. See [RFC 0135](../rfcs/0135-callback-result-inference.md).

### Lambda inputs from callbacks

A callback's result can also tell Goo what a lambda receives. In this example `parse` turns text into a count, so Goo checks `n => n * 2` with `n` of type `i32`.

```rust
fn convert<T, U, R>(value: T, render: (U) => R, using parse: (T) => U) -> R {
  render(parse(value))
}

fn parse(text: str) -> i32 { text.len() }

fn main() {
  println(convert("tea", n => n * 2));
  println(convert(render: n => [n], value: "pear"));
}
```

This prints `6` and `[4]`. A [later argument](#types-from-later-arguments) can supply the source type. The expressions still run once in written order. The [readings example](../examples/readings.goo) uses `scan().readings(reading: s => s.reading() >= 18)`. The source's `iter` method tells Goo that `s` is a `Sample`.

A missing parser needs an import or an explicit argument such as `parse: words::parse`. If the callbacks depend on each other and no input type is known, supply an annotation or explicit type arguments. See [RFC 0136](../rfcs/0136-contextual-lambda-inputs.md).

### Operators

From highest to lowest precedence, operators group as follows. Binary operators associate to the left except for `**`, which associates to the right. Range delimiters cannot be chained.

| Operation | Operators |
| --- | --- |
| Calls, field access, indexing, propagation | `f(x)`, `x.name`, `x[0]`, `x!` |
| Exponentiation | `**` |
| Prefix operations | `-`, `!`, `~` |
| Multiplication and division | `*`, `/`, `%` |
| Addition and subtraction | `+`, `-` |
| Shifts | `<<`, `>>` |
| [Bounded ranges](#bounded-ranges) | `..`, `..=` |
| Ordering and membership | `<`, `<=`, `>`, `>=`, `in`, `not in` |
| Equality, type and identity tests | `==`, `!=`, `is`, `is not` |
| Bitwise operations, in descending order | `&`, `^`, <code>&#124;</code> |
| Short-circuit logic, in descending order | `&&`, <code>&#124;&#124;</code> |

With two `i32` operands, arithmetic wraps to signed 32 bits. Division truncates toward zero. Remainder follows the dividend's sign. Division or remainder by zero raises `ZeroDivisionError`. The quotient `-2147483648 / -1` raises `OverflowError`, and the corresponding remainder is zero. Both exceptions match the [`ArithmeticError` filter](#capturing-a-runtime-exception). Shifts take the low five bits of the count. Right shift preserves the sign. `~` complements integer bits and `!` negates a boolean. The `int` type uses arbitrary precision, true division, remainder with the divisor's sign and nonnegative shifts. `floor_div(a, b)` rounds down. Use [`divmod(a, b)`](primitives.md#quotient-and-remainder) for the floor quotient and its remainder. `**` always produces an `int`. Use [`pow(a, b, m)`](primitives.md#modular-powers) for a modular power or inverse. Equality compares scalar values, including mixed numeric types. Use `+` to concatenate strings, binary sequences, lists or [tuples](#concatenating-tuples) and `*` to repeat them. For [tuple repetition](#repeating-a-tuple), use a positive integer literal or constant.

Use `key not in values` for `!(key in values)`. Both evaluate
the key before the collection. The word `not` still works as a
name. Write `(if flag { a } else { b }) not in values` with
parentheses around the conditional. An unparenthesized block,
`if`, `match` or `loop` ending in `}` can end a statement before
a binding named `not`. [Python membership](python.md#test-membership-in-a-python-object)
also returns a Goo `bool`.

On Python hosts a `PyObject` operand can select [Python arithmetic](python.md#arithmetic-with-python-values).
Arithmetic and [rich comparisons](python.md#compare-python-values)
on a Python object return a `PyObject`. Use an explicit conversion
for a Goo scalar. A tensor comparison can return a mask that is
useful as an index.

Operands and arguments evaluate left to right. The second operand of `&&` or `||` runs only when needed. Reassignment is a statement. It supports `=`, `+=`, `-=`, `*=`, `/=`, `%=`, `**=`, `<<=`, `>>=`, `&=`, `|=` and `^=` on mutable locals and [indexed destinations](#indexed-updates).

To unpack a two-byte header, take the top bit as a flag and combine the other 15 bits into an identifier.

```rust
fn main() {
  let mut packet: bytearray = b"\x92\x34";
  let mut id = packet[0] & 127;
  id <<= 8;
  id |= packet[1];
  packet[0] >>= 7;

  let mut capacity = 2n;
  capacity **= 15;
  println(id, packet[0], capacity);
}
```

This prints `4660 1 32768`. The identifier fits an `i32`, so each shift uses an `i32` count. The number of possible identifiers starts at `2n` because `**=` needs an `int` destination. The [variable-length integer example](../examples/varints.goo) uses [shift assignments](../rfcs/0081-shift-power-assignments.md) to process seven bits at a time.

### Comparing structured values

```rust
struct Point { x: i32, y: i32 }

fn main() {
  let path = [Point { x: n, y: n + 1 } for n in 0..2];
  let first = Point { y: 1, x: 0 };
  println(first in path, path.get(0) == Option::Some(first));
  println(path == [], path.get(2) == Option::None);
}
```

This prints `true true` and `false true`. Compare lists, tuples, records, enums and unions with `==` and `!=`. Lists compare lengths and then elements in order. Records compare fields in declaration order. Enums and unions check the tag before the active payload. The first mismatch ends the comparison. A dictionary compares keys and values regardless of insertion order.

Use the same aggregate type on both sides. A typed operand can supply context for a literal, constructor or generic call on either side, including `[]`, `{}` and `Option::None`. A union can also be compared with a member or a narrower union. Different tags compare unequal, so the `i32` and `int` alternatives of the same union stay distinct.

By default every component must support equality. Numbers retain their usual rules, including NaN comparing unequal to itself even inside a list. Function values and fields of an unknown generic type need an explicit comparison function. A struct or enum can provide [`#[protocol(eq)]`](#protocol-methods) to compare selected fields, including when the value appears inside a collection. [RFC 0024](../rfcs/0024-value-equality.md) covers type inference, aliases and recursion.

## Named data and matching

Structs and enums have nominal identities. A `type` declaration gives a transparent alias. A struct literal may use shorthand when a local has the field name. Its expressions run in the order written. Fields are stored in declaration order. A single-element tuple uses a trailing comma, for example `(42,)`.

```rust
struct Point { x: i32, y: i32 }
enum Shape { Dot(Point), Square(i32) }

fn area(shape: Shape) -> i32 {
  match shape {
    Shape::Dot(Point { .. }) => 0,
    Shape::Square(0) => 0,
    Shape::Square(side) if side > 0 => side * side,
    Shape::Square(_) => 0,
  }
}

fn main() {
  let x = 2;
  let point = Point { y: 3, x };
  let shifted = Point { x: point.x + 4, ..point };
  assert(shifted.x == 6 && shifted.y == 3 && point.x == 2);
  println(point.y, area(Shape::Dot(point)), area(Shape::Square(4)));
}
```

Use `..point` at the end of a constructor to fill in any fields you left out. The written fields run first, then the base runs once. Both records stay available. In `Player { scores: [], ..player }`, the base also tells the compiler the type of the empty list. Use the same struct and type arguments on both sides. A base can be an expression such as `..load_player(id)!`. See the [leaderboard example](../examples/leaderboard.goo) and [RFC 0047](../rfcs/0047-record-updates.md).

`match` evaluates the subject once and tests arms in order. A pattern can be a literal, a binding, `_`, an enum variant with payload bindings, or a typed union binding. Tuples, structs and lists can be unpacked directly or inside selected cases, as in `Option::Some((name, _)) => name`. A guard runs after binding the pattern. Parenthesize a struct literal immediately before a condition's opening brace.

Patterns can test individual fields. In `Option::Some((true, n))` the compiler checks for `Some`, tests the first tuple element and binds `n` to the second. A [complete example](../rfcs/0016-nested-matches.md) combines nested variants with struct patterns. In a union, `true: bool` selects a boolean member and tests its value. Use parentheses around the typed pattern to make a field selection clear, as in `Row { data: (n: int), .. }`.

Use `|` between alternatives in a match arm or conditional binding. For example, `Event::Reading(n) | Event::Estimate(n)` extracts the same `n` from either event. Each alternative must bind the same names with the same types and mutability. A group may also occur inside a field, as in `Option::Some(1 | 2)`. Parenthesize a typed pattern before a bar, as in `(0: int) | None`, because types can contain `|` too.

The first successful alternative supplies the bindings. If the guard fails, execution moves to the next arm. It never retries the other alternatives in that arm. The [alternatives guide](../rfcs/0027-pattern-alternatives.md) shows a guard shared across variants with different field orders.

Only unguarded arms count toward exhaustive coverage. For a pair of booleans, `(true, _)` and `(_, false)` leave `(false, true)` unhandled. The checker shows a missing pattern and rejects an arm if earlier cases already cover all its inputs. For strings and other open sets of values, include a binding or `_` to cover the remaining inputs. Integer ranges can cover the entire domain.

### Transparent enums

Use `#[transparent]` when each payload type identifies a single variant. A function expecting that enum accepts the payload directly. The enum keeps its own name, methods and patterns.

```rust
#[transparent]
enum User { Guest, Name(str), Id(int) }

fn label(user: User) -> str {
  match user {
    User::Guest => "guest",
    User::Name(name) => name,
    User::Id(n) => "#" + str(n),
  }
}

fn main() {
  println(label(None), label("Lin"), label(7));
}
```

This prints `guest Lin #7`. Writing `User::Id(7)` constructs the same value as passing `7` to `label`. Use a pattern to read the payload. A value of type `User` keeps that type even if another enum has the same variants.

An empty variant represents `None`. For multiple fields, use one tuple payload such as `Point((i32, i32))`. Alternatives must stay disjoint after expanding aliases and unions. For example, `Name(str)` and `Title(str)` need an ordinary tagged enum. A type parameter alone can overlap any other alternative. `Many([T])` and `End` are disjoint for every `T`.

One variant uses the payload directly. Several variants share the discriminator of the corresponding union. [RFC 0300](../rfcs/0300-transparent-enums.md) describes the layout and [Python conversions](python.md#handle-optional-and-union-values).

### Bindings in match guards

After a pattern matches, use `if let` to test a second value and give the arm access to it. As with [condition chains](#condition-chains), `&&` runs each step only if the earlier steps succeeded.

```rust
fn main() {
  let labels = {1: "tea", 3: "coffee"};
  for order in [[1, 2], [2, 1], [3, 0], [4]] {
    let line = match order {
      [code, qty] if qty > 0 && let Option::Some(name) = labels.get(code) => f"{qty} {name}",
      [_, 0] => "empty order",
      [_, _] => "unknown item",
      _ => "expected code and quantity",
    };
    println(line);
  }
}
```

```text
2 tea
unknown item
empty order
expected code and quantity
```

Here `labels.get(code)` runs only for a pair with a positive quantity. Only the first arm can use `name`. A missing label moves to the next arm, which tests the original order. Names from the guard also work in subsequent tests of that guard. The [bookings example](../examples/bookings.goo) passes the result of a first lookup to a second lookup. See [RFC 0071](../rfcs/0071-match-guard-bindings.md) for coverage and scope.

### Whole-value bindings

Write `name @ pattern` to keep the value you're taking apart. The expression on the right of `=` runs once. In a match arm, both the whole value and its parts are available to the guard and body.

```rust
fn main() {
  let point @ (x, y) = (3, 4);
  println(point, x * x + y * y);
  for row in [[6], [1, 2], []] {
    match row {
      pair @ [a, b] => println(pair, a + b),
      single @ [n @ (5 | 6)] => println(single, n),
      _ => println("other"),
    }
  }
}
```

```text
(3, 4) 25
[6] 6
[1, 2] 3
other
```

The parentheses in `n @ (5 | 6)` matter. Without them, the second alternative would be missing `n`. On a union, `n @ 5: i32` gives `n` the type `i32`. To keep the original union as well, use `original @ (n: i32)`.

Use `let mut point @ (x, mut y) = (3, 4);` to make `point` and `y` independently assignable. Updating `y` leaves `point` unchanged. Loops and comprehensions accept whole-value bindings too. [Function parameters](#parameter-patterns) and [lambda parameters](#collections-and-functions-as-values) keep every name immutable. A pattern that might fail needs a match, a conditional binding or a `let` with `else`.

The [route example](../examples/legs.goo) compares distances using four coordinates and keeps the entire winning leg. See [RFC 0072](../rfcs/0072-at-bindings.md) for the binding rules.

### Integer range patterns

Match a range of `i32` or `int` values with `..` or `..=`. The lower bound is included. Use `..` to exclude the upper bound and `..=` to include it. Either end can be open.

```rust
fn classify(n: i32) -> str {
  match n {
    ..0 => "negative",
    value @ 0..10 => f"digit {value}",
    10..=99 => "two digits",
    100.. => "larger",
  }
}

fn main() {
  for n in [-4, 7, 99, 100] { println(classify(n)); }
}
```

```text
negative
digit 7
two digits
larger
```

These four arms cover all integers. If the last arm began at `101`, the checker would report `100` as missing. Earlier arms take priority where ranges overlap. A guarded arm can fail, so its interval still needs coverage.

Use integer literals for the bounds. For example, `if let octet @ 0..=255 = n` keeps the matched number. For a limit calculated at run time, use a guard. A list pattern beginning with `..` reserves it for the rest. Write `[(..8)]` to match a single element below eight.

The [grades example](../examples/grades.goo) uses ranges inside a union to distinguish absent, invalid and valid scores. See [RFC 0073](../rfcs/0073-integer-range-patterns.md) for the full rules.

### Associated functions

An `impl` block groups functions under a struct or enum. Put the block anywhere in the defining package. The type, its functions and their callers can live in separate files. Write `Self` for the current type, including its type arguments.

```rust
fn main() {
  let point = Point::new(3, 4);
  let line = Segment::between(point, Point::origin());
  println(line.start.x, line.end.y);
  let zeros = Segment::<i32>::between;
  println(zeros(0, 0).start);
}

impl Point {
  fn new(x: i32, y: i32) -> Self { Self { x, y } }
  fn origin() -> Self { Self::new(0, 0) }
}

impl<T> Segment<T> {
  fn between(start: T, end: T) -> Self { Self { start, end } }
}

struct Point { x: i32, y: i32 }
struct Segment<T> { start: T, end: T }
```

Here `between` infers `Point` from the two arguments. To save the function itself, supply the type arguments. A function with its own generic parameters takes a second group, as in `Boxed::<str>::convert::<i32>(7, n => str(n))`. Ordinary calls can infer either group from arguments or the result type. An enum function and a variant cannot share a name.

Use `pub fn` inside an `impl` for other packages. A caller imports the type and can call the function through a renamed import or an alias. The [invoice package](../examples/invoice/packages/model/src/constructors.goo) uses `Line::new` this way. Export a package function to expose a host interface. See [RFC 0056](../rfcs/0056-associated-functions.md) for overloads, private helpers and defaults.

### Receiver methods

Use `self` as the first parameter of a method inside an `impl`. The compiler supplies its type. Here `self` is a particular reading and `Self` is the type `Reading`.

```rust
struct Reading { sensor: str, value: i32 }

impl Reading {
  fn offset(self, by: i32 = 1) -> Self {
    Self { value: self.value + by, ..self }
  }

  #[protocol(str)]
  fn label(self) -> str { f"{self.sensor} {self.value}" }
}

fn main() {
  let first = Reading { sensor: "room", value: 18 };
  let adjusted = first.offset(by: 2);
  println(first.label(), str(adjusted));
  println(first.offset().label());
}
```

Both readings remain available. A method receives a value just like any other function. The receiver expression runs once, then the written arguments run from left to right, then any defaults run in parameter order. A default can refer to `self`.

`first.offset(by: 2)`, `offset(first, by: 2)` and `Reading::offset(first, by: 2)` all pass the same arguments. To pass a method to `map`, write `readings.map(Reading::label)`. Use `value.map::<str>(f)` to supply a generic method’s own type arguments. The receiver supplies the type parameters of the `impl`. See the [invoice line](../examples/invoice/packages/model/src/line.goo) for a public method and [RFC 0057](../rfcs/0057-receiver-methods.md) for a method on an enum.

To implement a method of an existing Python class, mark a package-level
function with [`#[python(method)]`](python.md#move-one-method-from-a-python-class).
There, bare `self` is a dynamic Python object. The class supplies that
argument on instance calls. Goo callers use the usual function rules.

### Structural interfaces

Use a concrete type when its identity matters. Two structs with the
same fields remain different types. Use an `interface` when a caller
can supply any value with the required methods.

```rust
interface Source<T> {
  fn read(self) -> T;
}

fn load<T>(source: Source<T>) -> T { source.read() }

struct Reading { value: i32 }
impl Reading {
  fn read(self) -> i32 { self.value }
}

struct Title { text: str }
impl Title {
  fn read(self) -> str { self.text }
}

fn main() {
  let sample = Reading { value: 17 };
  let title: Source<str> = Title { text: "room" };
  println(load(title), load(sample) + 1, sample.value);
}
```

The checker infers `i32` from `Reading.read`. Inside `load`, only the
operations promised by `Source<T>` are available on `source`. In
`main`, `sample` still has its `value` field.

- Each requirement names a method with `self` first, typed positional
  inputs and a result. Omit `-> ()` for unit. Use a semicolon in place
  of the body. Match every required signature, including unused ones.
  No registration or inheritance declaration is needed.
- At a typed argument, binding or return, the compiler checks visible
  receiver methods. Parameter names may differ. A field containing a
  function or a free function with the same name cannot supply a
  method. Use [`using`](#contextual-callbacks) for a caller-selected
  function.
- Save `title.read` as a callback, keep different sources in a
  `[Source<str>]`, or pass an interface to a smaller one. An
  interface value retains the original receiver and its selected
  operations. A pre-existing list of concrete values keeps its
  element type. Give a new list literal an interface element type
  to adapt each element.
- Functions with interface signatures are available to Goo callers.
  Expose a host wrapper for [Python objects](python.md#call-a-model-through-an-interface)
  or a [concrete host type](targets.md). Use an annotated local to
  select an interface before calling an overloaded function.

See [RFC 0291](../rfcs/0291-structural-interfaces.md) for signature
checks and the cost of an indirect call.

### Interface bounds

Write `S: Source<T>` on a function or method to keep the original type
of a source throughout an algorithm. Here `S` is `Sensor` and `T` is
`i32`. The caller can read `sensor.name` after the call.

```rust
interface Source<T> {
  fn read(self) -> T;
}

fn sample<S: Source<T>, T>(source: S) -> (S, T) {
  (source, source.read())
}

struct Sensor { name: str, value: i32 }
impl Sensor {
  fn read(self) -> i32 { self.value }
}

fn main() {
  let (sensor, value) = sample(Sensor { name: "room", value: 21 });
  println(sensor.name, value);
}
```

Choose `source: Source<i32>` when you only need the operations or
want to store different sources together. Choose `S: Source<i32>`
and `source: S` when the same type occurs elsewhere, such as in a
second input, a result or `[S]`. Reading `source.name` inside `sample`
fails because the bound only promises `read`.

Each function type parameter can have one interface bound. Declare
several operations in the interface when needed. A concrete method
signature can determine other type arguments, even for a callback
such as `sensors.map(sample)`. A dynamic Python object remains dynamic
when returned as `S`. Give the operation a concrete result type if
the checker has no information about it.

Bounded functions can be public Goo APIs. Use a host wrapper as for
[other interface parameters](targets.md). [RFC 0292](../rfcs/0292-interface-bounds.md)
covers type inference, saved methods and defaults.

### Interface protocols

To require an operation such as indexing, put its protocol on the
interface method. A collection can satisfy a small interface even
when it has many other operations.

```rust
use std::collections::Sequence;

interface Lookup<K, V> {
  #[protocol(getitem)]
  fn read(self, key: K) -> V;
}

fn score(values: Lookup<str, i32>) -> i32 { values["red"] }
fn first<S: Sequence<T>, T>(items: S) -> (S, T) { (items, items[0]) }

fn main() {
  let (items, head) = first(["red", "blue"]);
  println(head, items[1], score({"red": 3}));
}
```

`Lookup` exposes `values.read(key)`, `values.getitem(key)` and
`values[key]`. These all perform one required read. A method named
`getitem` alone does not enable brackets. A Goo struct or enum
supplies its visible `#[protocol(getitem)]` method, whatever its
written name. Built-in dictionaries keep their exact key types.

[`Sequence<T>`](standard_library.md#reading-a-sequence) adds
`#[protocol(len)] fn len(self) -> i32;` and uses `i32` positions.
An interface may also request `int` for the length or position.
Built-in Goo sequences check the range of each wide position.
User-defined receiver signatures must match exactly.

The expected item type guides a fresh literal, including an empty
list such as `let xs: Sequence<int> = [];`. Passing an existing
`[i32]` to a `Sequence<int>` parameter is a type error.

The same [Python dataset example](python.md#share-a-dataset-algorithm-with-goo)
reads live tensors and Goo integers. [RFC 0293](../rfcs/0293-interface-protocols.md)
describes the two roles, inference and limitations.

### Protocol methods

The `#[protocol(str)]` attribute above makes `str(adjusted)` and
`adjusted.str()` call `adjusted.label()`. Use the written name for a
qualified call such as `Reading::label(adjusted)`.

| Attribute | Use | Required result |
| --- | --- | --- |
| `#[protocol(enter)]` | Enter a [`with` block](#context-managers) | The value bound to `name` in `with name = manager` |
| `#[protocol(exit)]` | Leave the block | `()` for cleanup, `Result<(), F>` for an exit accepting `Result<(), E>` |
| `#[protocol(iter)]` | Supply a loop or comprehension | A built-in iterable, a cursor or a Python object |
| `#[protocol(len)]` | `len(x)` or `x.len()` | `i32` |
| `#[protocol(str)]` | `str(x)` or `x.str()` | `str` |
| `#[protocol(int)]`, `i32`, `float` | Explicit numeric conversions such as `float(x)` | The named number type |
| `#[protocol(next)]` | Advance a [lazy cursor](#lazy-iteration) | `Option<(Item, Self)>` |
| `#[protocol(add)]` | `x + y` and `x += y` | The sum, assignable to `x` for `+=` |
| `#[protocol(sub)]`, `mul`, `div` | Subtraction, multiplication and division | The operation's result |
| `#[protocol(lt)]`, `le`, `gt`, `ge` | Explicit ordering comparisons | The comparison result, which can be a deferred expression |
| `#[protocol(getitem)]` | `x[key]` | The selected value |
| `#[protocol(setitem)]` | `x[key] = value` | `()` |
| `#[property]` | Read a zero-argument method as `x.name` | The computed value |
| `#[protocol(eq)]` | `x == y` and `x != y` | `bool` |

Choose one receiver method per role. The method may use the type
parameters of the `impl`. For `enter`, `iter`, `len` and `str`, parameters
after `self` need defaults or `using`. An `exit` can also take one
required status parameter. The `next` role takes only `self`.
The compiler checks the signature even when a program never
calls the method. Regular method visibility and [call priority](#uniform-calls)
apply. A method named `enter`, `exit` or `iter` already works without an
attribute. A lexical function with that name can still adapt a type that
has no such method. See the [batch example in RFC 0151](../rfcs/0151-protocol-methods.md).

For binary operators and `getitem`, take exactly one required parameter after
`self`. The compiler evaluates the receiver first and checks the second
expression against the parameter type. For example, `#[protocol(getitem)]`
on `fn coordinate(self, axis: str) -> i32` enables `point["x"]`.
A `setitem` method accepts `self`, the key and the value. It can
write to a [native object](../rfcs/0311-native-objects.md). Ordinary
lists retain their [indexed update rules](#indexed-updates). A protocol
method receives `x[row, col]` as a single tuple key. A property can
have only the `self` parameter. Reading it runs the method each time.

Equality takes a second `Self`. It also runs in [structured comparisons](#comparing-structured-values)
and searches. Compare the relevant fields inside the method, since
`self == other` would call it recursively. Operator syntax always needs
an explicit attribute to select a method. The [point example in RFC 0154](../rfcs/0154-operator-protocols.md)
combines addition, indexing and equality.

### Saving a method

A method can hold on to its receiver. In this example `decorate` saves the first `Tag` and can be passed directly to `map`.

```rust
struct Tag { prefix: str }

impl Tag {
  fn name(self, id: i32) -> str { f"{self.prefix}-{id}" }
}

fn main() {
  let mut tag = Tag { prefix: "A" };
  let decorate = tag.name;
  tag = Tag { prefix: "B" };
  println([1, 2].map(decorate));
  println(tag.name(3));
}
```

`decorate` has type `(i32) => str`. The unbound function `Tag::name` also takes a `Tag` as its first argument. A stored function takes all remaining arguments in order, including any with defaults. For a generic method, supply the arguments directly with `let repeat = scale.repeat::<str>;` or let the [callback type](#named-callbacks) supply them. The [stamp example](../examples/stamps.goo) uses two callbacks to label binary data. See [RFC 0058](../rfcs/0058-bound-methods.md) for field names and evaluation order.

### List patterns

Use brackets to describe the required length and contents. An empty pattern `[]` accepts only an empty list. A pattern such as `[x]` requires exactly one element. One `..` can stand for any number of elements, including zero.

```rust
fn describe(xs: [i32]) -> str {
  match xs {
    [] => "empty",
    [x] => f"only {x}",
    [a, ..middle, b] => f"{a} to {b} with {middle.len()} between",
  }
}

fn main() {
  for xs in [[], [8], [2, 3], [4, 5, 6, 7]] {
    println(describe(xs));
  }
}
```

The checker verifies that every length is covered and the program checks the length before reading any elements. A pattern can test nested values such as `[Option::Some(first), ..]`. For a list of booleans, `[true, ..]` and `[.., false]` together cover all singletons. They still miss `[]` and `[false, true]`.

Use `..rest` to capture a list, `..mut rest` to allow local reassignment, or `..` to skip it without copying. A partial capture copies the selected elements. Repeatedly binding a shorter tail can be expensive, so use a `for` loop for a single pass. The [routes example](../examples/routes.goo) captures the folders between a prefix and a file name.

When the input is a direct `zip`, `enumerate` or `reversed` call, the pattern can skip the unused rows. For example, `if let [(i, item), ..] = xs.enumerate().reversed() { println(i, item); }` reads the last item and its original index. A named rest still gives you a list.

Only an all-rest pattern like `[..items]` works in an ordinary `let` or loop binding. Use a [conditional binding](#conditional-bindings) when the length or contents might differ. Convert other iterables with `list(input)` before using a list pattern. [RFC 0038](../rfcs/0038-list-patterns.md) gives the full rules.

### Conditional bindings

Use `if let Option::Some(n) = counts.get(key) { n } else { 0n }` for a lookup with a fallback. The input runs once. Only the successful branch can use `n`. The alternative can begin with another `if let`. Branch values follow the usual `if` rules.

Use `while let Option::Some(item) = items.get(i) { i += 1; println(item); }` to repeat a successful pattern. The condition runs again after each iteration and after `continue`. A failed test or `break` ends the loop. Every iteration has fresh bindings. A conditional pattern must be able to fail, so use `let` for unconditional unpacking.

Use `let Option::Some(item) = items.get(i) else { return; };` to keep `item` in scope for the rest of the block. The `else` block sees the old bindings and must exit on every path. Inside a loop it can also use `break` or `continue`. Keep the semicolon after the closing brace.

In `let n: int = value else { continue; };` the colon tests a union member, just as it does in `if let`. Without `else` it supplies the expected type of the initializer. The [readings example](../examples/patterns.goo) skips missing measurements this way. The [early exit guide](../rfcs/0026-let-else.md) shows nested tuple patterns and a fallback return.

### Condition chains

Use `&&` to check each step of a lookup in order. Each `let` can use names from earlier matches. The first failed pattern or false test selects the same alternative.

```rust
fn main() {
  let shelves = {"tea": [3, 5], "cup": [1], "cake": [0, 8]};
  for name in ["tea", "cup", "cake", "pear"] {
    if let Option::Some(row) = shelves.get(name)
      && let [stock, price] = row
      && stock > 0 {
      println(name, stock * price);
    } else {
      println(name, "unavailable");
    }
  }
}
```

```text
tea 15
cup unavailable
cake unavailable
pear unavailable
```

Here `cup` has a short row, `cake` has no stock and `pear` has no row. Each takes the same `else`. The names `row`, `stock` and `price` are local to later tests and the successful block. A later pattern can shadow a name. An immutable union checked with `is` also keeps its narrower type through the rest of a successful chain. A failure can come from any step, so the alternative keeps the original types.

In `while`, failure ends the loop. Each iteration starts again at the first test with fresh bindings. The [departures example](../examples/departures.goo) stops at the end of a time window. In [comprehensions](#comprehensions), failure skips a row, as in `[a for row in rows if let [a, b] = row && a < b]`.

Use parentheses around a disjunction within a chain. Write `if let [x] = row && (x == 1 || x == 3)` so both comparisons have an `x`. For compatibility, `if let false = a && b` still matches the result of `a && b`. To require that `a` is false and `b` is true, write `if !a && b`. See [RFC 0070](../rfcs/0070-condition-chains.md).

## Unions and overloads

A union stores a tag and one value. If exactly one member fits a literal or constructor, that member supplies its context. For example, `let pages: [bytearray] | None = [b"goo"];` gives each byte literal an editable buffer type. When more than one member fits, use a typed value or explicit arguments such as `list::<int>()`. The [union context guide](../rfcs/0028-union-context.md) covers nested literals, aliases, callbacks and empty braces.

Nested unions flatten and repeated member types collapse. The compiler injects individual members and can widen a union to a superset. Use an immutable binding in `if x is T` to obtain a narrower type in each branch. The false branch excludes `T`. If one branch always exits, the other branch's type holds for the rest of that block. A typed match arm such as `amount: i32 => amount` also extracts the payload.

Use `if x is not T` to exclude `T` from the successful branch.
For example, `if count is not None { count + 1 } else { 0 }`
works when `count` has type `i32 | None`. The opposite branch
holds the named member. Tests of mutable locals produce booleans
without changing their types. With a `PyObject` on the left the
same operators check [Python identity](python.md#check-python-identity).
Wrap a computed Python reference in parentheses, as in
`tensor is (model.weight)`. A parenthesized type keeps its
meaning in a union test.

A Boolean expression can use a narrower type immediately. In
`a && b`, the right side can assume `a` passed. In `a || b`,
it can assume `a` failed. Negating a group swaps its two outcomes.

```rust
fn label(name: str | None) -> str {
  if name is None || name.len() == 0 { return "anonymous"; }
  name.upper()
}

fn present(name: str | None) -> bool {
  name is not None && name.len() > 0
}

fn main() {
  println(label(None), label(""), label("Ada"));
  println(present(None), present(""), present("Ada"));
}
```

Both parts of the first guard must fail before `name.upper()` runs.
With `if a && b`, success keeps both refinements and failure keeps
the original types. With `if a || b`, failure keeps both refinements
and success keeps the original types. A saved Boolean cannot narrow
another value. A variable declared with `let mut` also keeps its
type, even after a successful test. Write a separate immutable
binding to guard a snapshot.

A narrower argument can select a more specific overload. Annotate
a fresh local with the original union to keep that choice. Repeated
member tests such as `x is str || x is i32` still check member tags
within the expression. In a plain `while` or match guard the right
operand can use these refinements, while the loop or arm body
keeps its original types. A chain with a [conditional binding](../rfcs/0070-condition-chains.md)
makes the successful refinements available in the body too. See
[RFC 0232](../rfcs/0232-short-circuit-narrowing.md).

If two files each declare a struct named `Seat`, the union `bank::Seat | zoo::Seat` has two members even if the fields match. Importing one declaration under a second name still refers to the same type. An unused name in a sibling file leaves the [host tags](targets.md#union-tags) of an existing union intact.

```rust
type Credit = i32 | str;

fn apply(credit: Credit) -> i32 {
  redeem(credit)
}

multi fn redeem(n: i32) -> i32 { n }
multi fn redeem(s: str) -> i32 { if s == "SAVE" { 10 } else { 0 } }

fn main() {
  println(apply(7), apply("SAVE"));
}
```

Every overload of a name must use `multi fn`. Here `redeem(credit)` calls
the integer implementation for `7` and the string implementation for
`"SAVE"`. Each argument runs once. The compiler checks that every possible
combination of union members has a unique most specific implementation.
When several implementations are possible, the active tags select the
call and its defaults. Different result types form a union. A
[Python object](python.md#dispatch-on-python-objects) can also select
an overload by its runtime class, even after widening to `PyObject`.

Declaration order and the expected result never break a tie. See
[RFC 0007](../rfcs/0007-union-dispatch.md) for specificity and
[RFC 0307](../rfcs/0307-multiple-dispatch.md) for dispatch on values.

### Public overloads

Write `pub multi fn` on **every candidate** to make an overload group available in another package. A free group belongs to one file. A method group belongs to a type, even when its declarations appear in separate `impl` blocks.

The [radio example](../examples/radio/src/main.goo) depends on a package named `wire`. Its [`Channel` type](../examples/radio/packages/wire/src/packets.goo) has two `frame` methods. One accepts text, the other accepts bytes. These calls come from the application's `messages` function, which returns an `Option`.

```text
let text = channel.frame(b"GO", "海")?;
let sample = frame(channel, b"GO", b"\x00\xff")?;
```

Both methods require a `bytearray` prefix. The literal `b"GO"` takes that type directly. The text method encodes its message as UTF-8 and passes the bytes to the second method. The frame stores its payload size in one byte, so either method returns `Option::None` for a payload longer than 255 bytes.

The [API module](../examples/radio/packages/wire/src/api.goo) offers the [`hex_lines` functions](../examples/radio/packages/wire/src/display.goo) as `dump`. The application imports `use wire::api::{Channel, dump};`. Both `packets[0].dump()` and `dump(packets)` use that group. One formats a packet and one formats a list.

- A single `use` or `pub use` selects the whole group. Give groups from different files distinct names or keep their module qualifiers. They never merge into a new group.
- A receiver method still wins in [both call forms](#uniform-calls). A private method or a method with the wrong arguments reports an error. Use a module path to select a free function explicitly.
- A public overload group creates no host entry, even with one candidate. To offer a particular signature to Wasm or Python, write an ordinary `pub fn` wrapper. See [RFC 0104](../rfcs/0104-public-overloads.md) for a second example with two meanings of `sum`.

### Shared parameter types

If all the overloads that accept the argument count and labels agree on one parameter's type, it can help type a literal or callback in that position.

```rust
multi fn total(price: int, extras: [int]) -> int {
  price + extras.sum()
}

multi fn total(prices: [int], extras: [int]) -> int {
  prices.sum() + extras.sum()
}

fn main() {
  let lunch = [5n, 7];
  println(total(12n, []), lunch.total([3]));
}
```

Both overloads take `[int]` for `extras`. That gives `[]` an element type and lets `3` use `int`. The program prints `12 15`. The first arguments have different types, so the first price uses `12n` to specify `int`.

The same rule works for a callback when the overloads agree on its whole signature. With named arguments, the compiler compares the type for the written label in each declaration. A type argument can come from a known receiver or an explicit `::<...>`. A parameter left open in even one declaration supplies no shared type.

If the overloads take `[int]` and `[str]` instead, use `list::<int>()` to disambiguate an empty list. An already typed argument keeps its own arithmetic widths. Stored values retain their types too. Try the [canteen package](../examples/canteen/src/main.goo) and see [RFC 0102](../rfcs/0102-shared-parameter-types.md).

## Uniform calls

Write `sum(items)` or `items.sum()`. A dot passes its left side as the first argument, so both forms use the same receiver and arguments. For example, `values.map(f).sum()` computes `sum(map(values, f))`.

```rust
struct Cart { prices: [i32] }

impl Cart {
  fn sum(self) -> i32 { self.prices.sum() }
}

fn sum_with_fee(cart: Cart) -> i32 { cart.sum() + 2 }

fn main() {
  let cart = Cart { prices: [2, 3, 5] };
  let discount = (n: i32) => n - 1;
  println(sum(cart), cart.sum());
  println(cart.sum_with_fee().discount(), discount(sum_with_fee(cart)));
}
```

1. A [receiver method](#receiver-methods) on the first positional argument takes priority in both forms. The example uses `Cart::sum` for the cart and the built-in `sum` for the list of prices.
2. Otherwise the compiler looks for a local binding, then the nearest [block import](#imports-inside-a-block), then a function declared or imported at file scope. If `sum_with_fee` lives in `metrics.goo`, write `metrics::sum_with_fee(cart)` or add `use metrics::sum_with_fee;` in the calling block or file to enable a bare or dot call. Importing a type alone leaves its module’s free functions out of scope. A local `let sum = 0;` shadows the built-in in both spellings. Use a different name such as `total` for the accumulator.
3. A dot call can also invoke a function stored in a field. Built-ins from the prelude come last. A plain expression such as `row.map` reads a field if one exists. Otherwise it can [save a receiver method](#saving-a-method). Importing a free function leaves the meaning of `row.map` unchanged.

An argument error on a selected method stays an error even if a free function could accept the arguments. To choose the function yourself, use an explicit selector.

| Prefix call | Chained call | How the compiler selects the operation |
| --- | --- | --- |
| `sum(cart)` | `cart.sum()` | Try the receiver first |
| `::sum(cart)` | `cart.::sum()` | Start with the nearest lexical binding, then fall back to the prelude |
| `metrics::sum(cart)` | `cart.metrics::sum()` | Use the function from `metrics.goo` or a module imported as `metrics` |
| `std::iter::sum(prices)` | `prices.std::iter::sum()` | Use the standard operation even when a local function is named `sum` |

The [prelude](standard_library.md#built-in-names-by-module) makes
`sum` available without an import. A full path still includes the
module name. The compiler rejects `std::sum`.

An explicit selector skips receiver methods, callable fields and Python attribute lookup on the first argument. It requires parentheses and supports type arguments, as in `cart.::score::<int>()`. A non-callable binding still shadows an outer function. To select a method by its type, use `Cart::sum(cart)`.

Both spellings give literals the same context. If the visible function `edit` takes `[bytearray]`, then `edit([b"tea" for _ in range(2)])` and `[b"tea" for _ in range(2)].edit()` each pass a list of editable buffers. Adding `edit(self)` to an unrelated record leaves that choice alone. A method on the value you actually pass still takes priority, even when a callback or an index produced the value.

Each expression runs once in written order. For a mutable callback, `value.f()` reads `f` after evaluating `value` and `f(value)` reads it first. See [RFC 0083](../rfcs/0083-uniform-calls.md) for more examples and migration guidance.

## Collections and functions as values

```rust
fn main() {
  let step = add(3);
  let mut beat = ["tap", "rest"];
  let intro = beat;
  beat *= 2;
  beat += ["end"];
  assert(beat == 2 * intro + ["end"]);
  assert(intro.len() == 2);
  let values = [1, 2, 3, 4]
    .filter(n => n % 2 == 0)
    .map(step);
  let total = values.fold(0, (acc, n) => acc + n);
  let gaps = values.map({
    let largest = values.max().unwrap_or(0);
    n => largest - n
  });
  assert(gaps == [2, 0]);
  let pairs = values.enumerate(1).map(((i, n)) => i * n);
  assert(pairs == [5, 14]);
  println(total, values.all(x => x > 0));
  assert(values.all() && !any(b"\0\0"));
  assert(values.sum(0n) == 12n);
  assert(values.max() == Option::Some(7));
  assert(min(4, 2, 6) == 2);
  assert(values.sorted(true) == [7, 5]);
  assert(values.enumerate().reversed() == [(1, 7), (0, 5)]);
  assert(values.enumerate().reversed().get(0) == Option::Some((1, 7)));
}

fn add(n: i32) -> (i32) => i32 { x => x + n }
```

Use `a + b` to combine lists of the same element type. Either list can give an empty literal its type, as in `[] + [2, 3]`. With different element types, give the literals a common type such as `let items: [i32 | str] = [1] + ["two"];`.

Use `items.append(value)` or `append(items, value)` to return a new list with one extra item. The item can give an empty list its type. For example, `[].append(2).append(3).sum()` returns `5`. A result annotation can type both arguments, as in `let counts: [int] = [1].append(2);` or `let rows: [[str]] = [].append([]);`. Existing lists keep their element type. See [RFC 0096](../rfcs/0096-append-context.md) for the inference rules.

A list and an `i32` or `int` count can appear on either side of `*`. Zero or negative counts give an empty list. In `[next()] * 3` the call to `next()` runs once and all three slots contain that value. Use `[next() for _ in range(3)]` for three calls. The [playlist example](../examples/playlist.goo) combines both operators. See [RFC 0048](../rfcs/0048-list-operators.md) for the [size limit](targets.md#resource-behavior) and the rules for shared elements.

A lambda captures the values it uses at creation. Captures are immutable. Annotate parameters when context does not determine them, as in `let inc = (x: i32) => x + 1;`. Use a tail expression for an inferred result. A lambda using postfix `!` infers a [`Result`](#propagating-a-failure) when its caller supplies no result type. Other lambdas with an explicit `return` need a declared or contextual result.

A lambda can unpack a tuple or record in its parameter list. In `((i, n)) => i * n` the inner parentheses unpack a single pair. In `(acc, n) => acc + n` the comma separates two arguments. For a standalone function, annotate the whole tuple as in `let area = ((w, h): (i32, i32)) => w * h;`.

Use `_` to discard a field or argument. The [leaderboard](../examples/leaderboard.goo) uses `rows.sorted_by(((_, score)) => score, true)`. A parameter must match every input of its type. Use `match` or `let ... else` in the body for a test such as `Option::Some(value)`. Parameter names must be unique and are immutable. See [RFC 0050](../rfcs/0050-lambda-patterns.md) for nested records and folds.

In `values.map({ ... })`, the block computes `largest` once. The list gives `n` its type even though the lambda comes after a local declaration. The same rule applies to the result of each `if` branch and `match` arm. Only the selected branch creates a callback. A generic call can also supply some parameter types and leave others for you to annotate. See [RFC 0046](../rfcs/0046-callback-context.md) for an example with `(n, text: str) => n + text.len()`.

### Declaring a lambda result

Write `(inputs) -> Type { ... }` to give a lambda its own result type. In this example the list determines that `n` has type `i32`. The annotation tells the compiler what each early return and the last expression must produce.

```rust
fn main() {
  let values = [-2, 0, 4].map((n) -> i32 {
    if n < 0 { return 0; }
    2 * n
  });
  println(values);
}
```

The output is `[0, 0, 8]`. Each `return` ends one callback. The other elements still run. A callback returning `Option` or `Result` can also use `!` to leave early. See the [greenhouse readings](../examples/greenhouse.goo) and [RFC 0133](../rfcs/0133-lambda-results.md).

Use parentheses around the inputs, including `()` for no arguments. A standalone declaration can give both types, as in `let double = (n: int) -> int { n * 2 };`. For a function-valued result, write `let add = (x: i32) -> (i32) => i32 { y => x + y };`. The block begins after the complete result type. The shorter `x => expression` form still works when inference or a caller supplies the result.

### Named callbacks

You can pass an overloaded or generic function by name when the caller knows the input types. An annotation can supply the entire signature.

```rust
struct Row { code: str, seats: i32 }

impl Row {
  fn label(self) -> str { f"Row {self.code}" }
}

multi fn label(row: Row) -> str { f"{row.code} ({row.seats})" }
multi fn label(door: i32) -> str { f"Door {door}" }

fn main() {
  let row = Row { code: "C", seats: 2 };
  let sign: (Row) => str = label;
  println(label(row), row.label());
  println(sign(row), [row].map(label)[0]);
  println(" / ".join([1, 2].map(label)));
}
```

The first line prints `Row C Row C`. Both direct calls choose the receiver method. In `let sign: (Row) => str = label;` the value `label` names the free functions in scope. The annotation selects the one that takes a `Row`. Passing `label` to `map` makes the same choice for rows and selects the other overload for door numbers.

- Write `rows.map(Row::label)` to select the unbound method. Write `let title = row.label;` to save a method with its receiver. The [seat labels example](../examples/seat_labels/src/main.goo) also passes a bound overload to `map`.
- For `fn identity<T>(x: T) -> T`, use `items.map(identity)` or `let f: (int) => int = identity;`. You can always supply the type directly with `identity::<int>`.
- With `let f: (Row | i32) => str = label;`, each invocation selects the implementation for the active member. The same rule applies to a list of union values passed to `map`. A saved bound method evaluates its receiver once.
- Without context, `let sign = label;` is ambiguous. The callback needs a known input signature and a result compatible with every possible selection. A stored function includes every parameter, even one with a default. Use a lambda to adapt the call, for example `rows.map(row => row.label())`. See [RFC 0105](../rfcs/0105-named-callbacks.md) for details.

An unconstrained `T` carries no runtime type tag. In a generic function
`fn show<T>(x: T) -> str { label(x) }`, the group in scope must accept
`T` itself. A generic fallback would handle every call. To choose at
the caller, write `fn show<T>(x: T, using label: (T) => str) -> str { label(x) }`.
The caller can supply a specific implementation, a group that dispatches
on a union or Python object, or an explicit callback.

### Prelude callbacks

Pass a built-in by name when the caller knows its inputs. For example, `lines.map(len)` passes one string to `len` each time.

```rust
fn main() {
  let lines = ["12 7", "6 9 11"];
  let parse: (str) => int = int;
  let rows = lines.map(split).map(fields => fields.map(parse));
  let totals = rows.map(sum);
  println(totals, totals.fold(0n, max));
  println(lines.map(len));
}
```

The first line of output is `[19, 26] 26`. Each `sum` takes a list of integers, while `max` takes the running maximum and the next total. The second line is `[4, 6]`, the lengths of the original strings. The [transcript example](../examples/transcript.goo) uses `filter(bool)` to skip empty strings.

A bare name follows lexical scope. A local or imported `sum` shadows the prelude function. To pass a receiver method, write `carts.map(Cart::sum)` or `carts.map(cart => cart.sum())`. Direct calls still prefer [receiver methods](#uniform-calls).

Use a function type when saving the operation. For instance, `let parse: (str, i32) => int = int;` selects the two-argument form with a base. `let parse = int;` leaves the inputs unknown. To adapt a result, use a lambda such as `(word: str) => int(word.len())`. See [RFC 0111](../rfcs/0111-prelude-callbacks.md).

### Qualified callbacks

Pass a type-qualified function or a collection constructor when the caller knows the argument types.

```rust
type Packet = bytes;

fn main() {
  let data = ["00 11", "01 04"].map(Packet::fromhex);
  let unpack: (bytes) => int = int::from_bytes;
  println(data.map(unpack));
  println(data.map(list::<i32>));
}
```

This prints `[17, 260]` followed by `[[0, 17], [1, 4]]`. Each `Packet::fromhex` call reads one string. The alias `Packet` names the same decoder as `bytes`. The next two calls to `map` read the buffers as unsigned integers and as lists of byte values.

- `int::from_bytes` takes one to three arguments. The annotation above selects the one-buffer form. To choose an order and signedness, write `let read: (bytes, str, bool) => int = int::from_bytes;`.
- `list::<i32>` specifies the element type. Use `let empty: () => [i32] = list::<i32>;` for a constructor with no input. You can also pass `set::<T>`, `frozenset::<T>` and `dict::<K, V>` with the usual key restrictions.
- Other qualified callbacks include `float::fromhex`, `bytearray::fromhex`, the `maketrans` functions on strings and binary buffers, and [`dict::fromkeys`](#building-a-dictionary-from-keys). A name such as `fromhex` by itself still needs a declaration in scope.

See the [serial number example](../examples/serials.goo) and [RFC 0112](../rfcs/0112-qualified-callbacks.md).

### Collection operations

| Call | Behavior |
| --- | --- |
| `len(xs)`, `get(xs, i)`, `xs.get(i, other)` | Length and safe lookup with an [optional fallback](#lookup-with-a-fallback), including on composed traversals |
| `first(xs)`, `last(xs)` | An optional endpoint in iteration order |
| `take(xs, n)`, `drop(xs, n)` | Keep or skip up to `n` leading items |
| `take_while(xs, pred)`, `drop_while(xs, pred)` | [Keep or skip the leading run](#taking-and-dropping-a-leading-run) that passes a test |
| `xs.count(x)`, `xs.index(x)` | [Count equal items or require the first matching position](#counting-and-locating-equal-items) in a list, [tuple](#tuples-as-sequences), range or traversal, with optional bounds |
| `s.find(p, start, end)`, `s.index(p)` | [Search text or bytes](primitives.md#search-within-part-of-the-input) with optional bounds. Binary searches also accept an integer octet. `find` returns `-1` on a miss and `index` fails |
| `s.startswith(p)`, `s.endswith(p)` | Test a prefix or suffix with optional bounds. Pass a [tuple of sequences](../rfcs/0053-search-patterns.md) to test several alternatives |
| `s.replace(p, value, n)`, `s.strip()` | Replace the first `n` matches or trim whitespace. Omitting `n` replaces every match |
| `s.translate(table)` | [Replace or delete characters or bytes](primitives.md#translation-tables) once per input element. Binary data accepts an optional deletion list |
| `s.split(sep, n)`, `s.rsplit(sep, n)` | Make up to `n` cuts from the left or right for a nonnegative limit |
| `s.partition(sep)`, `s.rpartition(sep)` | Destructure the first or last match as `(before, marker, after)`. The marker is empty on a miss |
| `s.splitlines()` | Read lines. `splitlines(true)` preserves each line ending |
| `sep.join(parts)`, `join(sep, parts)` | [Join an iterable](primitives.md#joining-an-iterable) of strings or binary chunks. A string supplies Unicode scalars and a dictionary supplies keys |
| `map(xs, f)` | A list containing each result |
| `filter(xs, keep)` | A list containing the elements for which `keep` is true |
| `find_first(xs, keep)` | The first matching item as an option |
| `position(xs, keep)` | The zero-based position of the first matching item as an option |
| `find_map(xs, f)` | First `Some` returned by `f`, or a missing option |
| `filter_map(xs, f)` | A list of all the present values returned by `f`, in order |
| `fold(xs, initial, step)` | Left fold with `step(accumulator, element)` |
| `reduce(xs, combine)` | [Start with the first item](#reducing-from-the-first-item) and combine left to right, returning an option |
| `scan(xs, initial, step)` | [Keep the initial value and every step result](#keeping-running-totals) in a list |
| `try_map(xs, convert)` | Collect successful conversions or return the first missing value or error |
| `try_collect(xs)` | Turn a sequence of options or results into a single option or result containing a list |
| `try_fold(xs, initial, step)` | Stop a left fold when a step returns `None` or `Err` |
| `any(xs)`, `all(xs)` | Test each item's `bool` value. Stop once the answer is known |
| `any(xs, pred)`, `all(xs, pred)` | Test each item with a predicate, stopping at the first decisive result |
| `sum(xs)`, `sum(xs, start)` | Add the numeric items in input order using an optional starting value |
| `min(xs)`, `max(xs)` | First smallest or largest element, wrapped in `Option` |
| `min_by(xs, key)`, `max_by(xs, key)` | Select the first element with the smallest or largest key |
| `min(a, b, ...)`, `max(a, b, ...)` | Select one of two or more same-typed values directly |
| `reversed(xs)` | A list in reverse iteration order |
| `flatten(groups)` | [Collect one level of nested iterables](#flattening-one-level) in order |
| `unzip(rows)` | [Collect each tuple field](#collecting-tuple-columns) into its own list |
| `pairwise(xs)` | [Adjacent pairs](#adjacent-pairs) in traversal order |
| `sorted(xs)`, `sorted(xs, true)` | A new list in ascending or descending order |
| `sorted_by(xs, key)`, `sorted_by(xs, key, true)` | A new list ordered by the key function, with ties in input order |
| `extend(xs, more)` | [Add each item of an iterable](#extending-a-sequence) to a new list or byte array containing the original prefix |
| `insert(xs, i, x)` | [Place one item](#inserting-an-item) before a position in a new list or byte array |
| `remove(xs, x)` | [Omit the first equal item](#removing-one-item) from a list or byte array, or omit a key or member from a dictionary or set |
| `append(xs, x)` | Return a list or [byte array](primitives.md#adding-one-byte) with one extra element |
| `format(x)`, `format(x, spec)` | Display a value with an optional [checked format](#reusing-a-format) |
| `str(x)` | Display a scalar, collection, tuple, record, enum value or unit |
| `repr(x)` | Display the nested form of a value, including quotes around strings |
| `ascii(x)` | Escape non-ASCII characters in the [representation](primitives.md#ascii-representations) of a value |
| `print(...)`, `println(...)` | Write space-separated values as UTF-8. The second form adds a newline |
| `assert(condition)` | Fail immediately if the condition is false |

Use `players.max_by(p => p.score)` to keep the player with the highest score. Empty inputs produce `Option::None`. A key function runs once per item, in order. Equal scores keep the first player. `let lowest: Option<int> = min([]);` supplies the element type for an empty list.

Use `errors.any()` on a byte sequence to test for a nonzero octet. With an empty input, `any` returns `false` and `all` returns `true`. A sequence of records requires a predicate. A [tuple row](#tuple-truth) always converts to `true`. Write `scores.enumerate().any(p => p.1 > 90)` to check for a high score.

`sum` starts at zero of the element type unless you supply a value. To accumulate fixed-width counts as an arbitrary precision `int`, write `counts.sum(0n)`. The numeric promotion rules of `+` determine the result type even for an empty input. A bare `sum([])` returns `0` of type `i32`. Integer sums can use a range directly, even when reversed. For example, `range(2147483647).sum(0n)` returns `2305843005992468481` without building a list or visiting every number. See [RFC 0037](../rfcs/0037-typed-reductions.md) and the [traffic example](../examples/traffic.goo).

Order keys can be numbers other than complex values, booleans, strings, binary sequences or `None`. Compare strings by Unicode scalar and buffers by octet. `false` comes before `true`. NaN fails and both signs of floating-point zero tie. With two or more explicit arguments, `max(8, 5, 10)` produces `10` directly. Scalar calls work in constants. See [RFC 0033](../rfcs/0033-extrema.md).

For a descending leaderboard use `players.sorted_by(p => p.score, true)`. The first player among equal scores stays first, and the original list stays unchanged. All arguments run before any key function calls. Each item supplies one key, even in a singleton list. A string supplies characters, so `"cab".sorted()` produces `["a", "b", "c"]`. See [RFC 0034](../rfcs/0034-stable-sorting.md) and the [leaderboard example](../examples/leaderboard.goo).

`map`, `filter`, `fold`, `reduce`, `scan`, `any` and `all` also take strings, passing each scalar to the callback as a one-scalar string. For bytes, these callbacks receive an `i32` octet. List elements share one type. Use an annotation for empty lists, for example `let ids: [i32] = [];`.

Strings inside collections use double quotes. `println(["red", "blue"])` prints `["red", "blue"]`. Dictionaries preserve insertion order and sets print in ascending order. A range shows its bounds. A memory view shows the bytes in its window. A union supports display when all of its alternatives do. See [RFC 0013](../rfcs/0013-collection-display.md) for the collection rules.

### Reducing from the first item

Use `xs.reduce(combine)` to start with the first item and combine each later item with the running result. For instance, intersecting sets of available days starts with one person's reply. An empty set of shared days means that people replied and have no day in common. An empty list of replies gives `Option::None`.

```rust
fn main() {
  let groups = [{"Mon", "Wed"}, {"Tue", "Wed"}];
  println(groups.reduce((a, b) => a & b));
  let nobody: [set<str>] = [];
  println(nobody.reduce((a, b) => a & b));
  println(reduce([20, 4, 3], (a, b) => a - b));
  println(["Goo", "月"].fold(0, (n, word) => n + word.len()));
}
```

```text
{"Wed",}
None
13
4
```

The subtraction runs left to right, so the answer is `(20 - 4) - 3`. An input containing only `20` gives `Option::Some(20)`. The input and callback expressions each run once, even when there are fewer than two items and the callback itself never runs.

For items of type `T` the callback has type `(T, T) => T` and the result is `Option<T>`. Either a typed step or a result annotation can supply a missing item type, as in `let biggest: Option<int> = [].reduce(max);`. Use `fold` when the running result needs its own type or an explicit starting value. In the last line, the words are strings and the running count is an `i32`.

See the [meeting times example](../examples/meeting_times.goo) and [RFC 0122](../rfcs/0122-reduce.md).

### Keeping running totals

Use `xs.scan(initial, step)` when you need every running value. The list starts with `initial`. Each later entry is the result of calling `step` on the preceding entry and the next item. Entry `i` gives the result after exactly `i` items.

```rust
fn main() {
  let words = ["Goo", "☕", "ready"];
  let lengths = words.scan(0, (total, word) => total + word.len());
  println(lengths);
  println(zip(words, lengths.drop(1)));
  let empty: [str] = [];
  println(scan(empty, 0, (total, word) => total + word.len()));
}
```

```text
[0, 3, 4, 9]
[("Goo", 3), ("☕", 4), ("ready", 9)]
[0]
```

Here the input items are strings and the running total is an `i32`. Dropping the initial zero pairs each word with the total after that word. An empty input gives a one-element list. To supply a missing type, annotate the input or the step, as in `[].scan(0, (n, word: str) => n + word.len())`.

A scan computes the entire list, including when you use only its first entry. Use `fold` to compute just the final value, or `reduce` to start with the first item. Keeping every version of a growing list or string can take quadratic space. See the [balances example](../examples/balances.goo) and [RFC 0123](../rfcs/0123-scan.md).

### Extending a sequence

Use `xs.append(item)` for one element and `xs.extend(more)` for every element in an iterable. Each call returns a fresh value. Assign it back to keep the change.

```rust
fn main() {
  let notes = ["C"].extend("DE").append("F");
  let keys = extend([], range(65, 69));
  let mut title = b"Keys ".extend(keys);
  let preview = title.memoryview();
  title = title.extend(b"?!".memoryview()[1..]);
  println(notes);
  println(preview.decode(), title.decode());
}
```

```text
["C", "D", "E", "F"]
Keys ABCD Keys ABCD!
```

A list takes elements of its own type. Text contributes one Unicode scalar per item, a dictionary contributes keys in insertion order and a set contributes sorted elements. The receiver or the iterable can supply missing type information. For two empty inputs, write `let ids: [int] = [].extend([]);`.

A byte array accepts bytes, other arrays, views and iterables of `i32` or `int` values in `0..=255`. Use `title.extend(text.encode())` for UTF-8. For a stored byte string, use `bytearray(raw).extend(more)` if you want an editable result.

The [graymap example](../examples/graymap.goo) adds two rows of pixels to an image header. A single extension can produce up to 4,194,304 list elements or 16,777,216 bytes. See [RFC 0097](../rfcs/0097-extend.md) for evaluation order and size checks.

### Inserting an item

Use `xs.insert(i, x)` to place one item before position `i`. Both `insert(xs, i, x)` and the dot call return a new sequence. The original stays available.

```rust
fn main() {
  let cards = ["Ace", "King"];
  println(cards.insert(-1, "Queen"), cards);
  println(insert(cards, -20, "Jack"), cards.insert(20, "Ten"));
  println(insert(b"go", 2, 111n).decode());
}
```

```text
["Ace", "Queen", "King"] ["Ace", "King"]
["Jack", "Ace", "King"] ["Ace", "King", "Ten"]
goo
```

The position is an `i32`. Negative positions count from the end. A position before the start puts the item first. A position past the end adds it at the end. These rules apply to insertion. A read like `cards[-1]` still fails. Use `cards.last()` to read the last item safely.

The item can supply a missing element type, as in `[].insert(0, 7n)`. A [byte literal](primitives.md#adding-one-byte) supplies a new byte array. The byte can be an `i32` or `int` from 0 through 255. When inserting into a [dictionary](#dictionaries-and-sets), the second argument is a key.

For a direct traversal like `range(5).reversed().insert(1, 9)`, the compiler can put the new item in place as it builds the list. Insertion has the same size limits as `extend`. Use [slice assignment](#slice-assignment) for several items together. See the [print queue](../examples/priority_queue.goo) and [RFC 0116](../rfcs/0116-sequence-insert.md).

### Removing one item

Use `xs.remove(x)` or `remove(xs, x)` to omit the first item equal to `x`. Each call returns a new sequence. If no item matches, it has the same contents as the input.

```rust
fn main() {
  let stock = ["tea", "juice", "tea"];
  let left = stock.remove("tea");
  println(stock, left);
  println(left.remove("water"));
  println(b"egg".remove(103).decode());
}
```

```text
["tea", "juice", "tea"] ["juice", "tea"]
["juice", "tea"]
eg
```

The first cup of tea is gone. The last cup keeps its place after the juice. In `b"egg"`, 103 is the byte for `g`. [Byte arrays](primitives.md#adding-one-byte) accept one `i32` or `int` between 0 and 255. An existing `bytes` binding needs a conversion such as `bytearray(raw).remove(103)`.

- Lists compare values by the same rules as `index`. A missing item leaves the length unchanged. To remove every equal item, use `xs.filter(v => v != x)`.
- For a known position `i` in a mutable list, use `xs[i..=i] = [];`. The argument in `xs.remove(0)` is a value to find.
- A [dictionary or set](#dictionaries-and-sets) removes a key or member. For a traversal like `range(8).reversed().remove(5)`, the result is a list in traversal order.
- The result has the same [size limits](targets.md#resource-behavior) as insertion. An input one item over the limit fits only when a match is found.

See the [pantry example](../examples/pantry.goo) and [RFC 0119](../rfcs/0119-sequence-remove.md).

### Counting and locating equal items

Use `count` to count visits to a stop and `index` to find where the bus returns. Both give an `i32` result.

```rust
fn main() {
  let line = ["Pier", "Market", "Museum", "Market", "Pier"];
  let first = line.index("Market");
  let next = index(line, "Market", first + 1);
  println(count(line, "Market"), first, next);
  println(line.count("Pier", -2), range(10, 40, 5).index(25));
}
```

This prints `2 1 3` and `1 3`. A search from position 2 finds the second market visit at position 3. A negative bound counts from the end. Both calls accept an optional start and an exclusive end. Use `i32` positions or `None` for either default. Bounds outside the list are clipped. A reversed or empty interval has no matches.

An unsuccessful `count` returns zero. An unsuccessful `index` fails at runtime. For an optional result use `line.position(stop => stop == "Hill")`. Comparisons follow [value equality](#comparing-structured-values), including for a whole tuple or record. The value can supply a missing type in `[].count(3)`. Use `(4, 7, 4).count(4)` to count two occurrences in a tuple. On [text and binary data](primitives.md#search-within-part-of-the-input) the same names search for patterns. For example, `"aaaa".count("aa")` gives 2 and `["aaaa"].count("aa")` gives 0.

Search a traversal directly to avoid saving its rows. In `range(10).reversed().step_by(2).index(5)`, the selected numbers are `9, 7, 5, 3, 1` and the answer is 2. A range can find a match without scanning its members, even after sampling or reversing. See the [bus stop example](../examples/stops.goo) and [RFC 0085](../rfcs/0085-value-search.md).

### Finding items

Use `find_first` when you want the item, `position` for its index and `find_map` when the search itself computes a value to keep. Each stops as soon as it finds a match. A search that reaches the end returns `Option::None`. A position counts from zero in the current order, even after a reversal or slice.

```rust
fn main() {
  let people = ["Ada", "Bo", "Cy"];
  let votes = {"Bo": 0, "Cy": 5};
  println(people.find_first(name => name in votes));
  println(people.position(name => name in votes));
  println(people.find_map(name => votes.get(name)));
  println(people.filter_map(name => votes.get(name)));
}
```

Bo is the first person with a recorded vote count, at position `1`. A vote count of `0` is a present value. `filter_map` visits every person, keeping `[0, 5]`. It preserves `false` and `""`. It skips `None`, including `Some(None)`. For a callback returning a `Result`, use `.ok()` if you want to discard errors.

On text, `"a海".find("海")` searches for a substring and gives `1`. The predicate call `"a海".find_first(ch => ch != "a")` gives `Option::Some("海")`. The [settings example](../examples/settings.goo) shows searching a list of configuration sources. See [RFC 0042](../rfcs/0042-iterable-search.md).

A typed callback parameter can give an input literal its element type, as in `[].position((x: int) => x > 0n)`. It can also reach through `zip` or `reversed`. An expected output can type a lambda result, as in `let blocks: [bytearray] = [1].map(n => b"goo");`. Existing values keep their types.

### Stopping on a missing value or error

Use `try_map` when every item must succeed. It accepts a callback returning `Option<T>` or `Result<T, E>`. The first `Option::None` or `Result::Err(error)` ends the traversal. On success the result contains the list of converted items.

```rust
fn main() {
  let prices = {"tea": 3, "cake": 5};
  let order = ["tea", "cake", "tea"];
  println(order.try_map(name => prices.get(name)));
  println(["tea", "mint"].try_map(name => prices.get(name)));
  let total: Option<i32> = order.try_fold(0, (sum, name) => {
    Option::Some(sum + prices.get(name)!)
  });
  println(total);
  println([Option::Some(0), Option::Some(2)].try_collect());
}
```

With `try_fold`, the first parameter is the running total and the second is the current item. Its success type must match the starting value. The annotation on `total` gives `!` the return type of the callback. An empty fold succeeds with its starting value.

Use `try_collect` on options or results you already have. A preceding `map` runs to completion before `try_collect` starts. To stop the converter itself, use `try_map`. To drop missing items and keep going, use `filter_map`. The [decimal parser](../examples/decimal/src/main.goo) checks each digit and returns the first parsing error in a batch. [RFC 0045](../rfcs/0045-fallible-iteration.md) includes an execution trace.

### Displaying records and variants

```rust
struct Ticket { title: str, count: i32 }

fn main() {
  let t = Ticket { count: 3, title: "梨" };
  let results: [Option<Ticket>] = [Option::Some(t), Option::None];
  println(t);
  println(f"first = {results[0]}");
  println(results[1]);
}
```

The ticket prints as `Ticket { title: "梨", count: 3 }`. Fields appear in declaration order. The next two lines are `first = Ticket { title: "梨", count: 3 }` and `None`.

The display uses the declared name even when the program uses a type alias or renames an import. Type arguments and package paths are omitted. Nested strings use quotes and escapes. Display includes all fields of a record and the active payload of a variant. Every possible field must support display. Select specific fields or provide a formatter when a value contains a function or an unconstrained type parameter. See [RFC 0025](../rfcs/0025-data-display.md).

## Generics and recoverable failure

Write type parameters on a function, interface, struct, enum or type alias. A function parameter can have an [interface bound](#interface-bounds). Type positions require all arguments without [defaults](#default-type-parameters). Calls and constructors can infer them from the expected result and the supplied values. A constructor can also get missing type arguments from other entries in a list or dictionary, branches of an `if` or `match`, or fields that share a type parameter in the same constructor.

For example, `let rows = [Option::None, Option::Some(7)];` infers `[Option<i32>]`. In `let changes = [Result::Ok(42), Result::Err("missing")];` the two entries together supply `[Result<i32, str>]`. An empty first page in `[[], [1, 2]]` gets its element type from the next page. All entries still run once in source order. See the [related literals guide](../rfcs/0029-related-literals.md).

The compiler looks for local evidence such as literals, known names, constructors and calls with a known result. A `None` on either side of a known payload makes the shared type nullable. The compiler never searches overloads for a combination that fits. When the information is missing or ambiguous, give the value context, for example `let missing: Option<i32> = Option::None;`.

```rust
struct Pair<T> { left: T, right: T }

fn first_two<T>(xs: [T]) -> Option<Pair<T>> {
  let left = xs.get(0)!;
  let right = xs.get(1)!;
  Option::Some(Pair { left, right })
}

fn main() {
  let empty: Option<Pair<int>> = first_two([]);
  assert(empty == Option::None);
  for xs in [[1], [2, 3]] {
    match first_two(xs) {
      Option::Some(pair) => println(pair.left + pair.right),
      Option::None => println("too short"),
    }
  }
}
```

Here `first_two([])` uses the declared result `Option<Pair<int>>` to infer `T = int`. A wrapper can pass that context to a literal too. With `fn keep<T>(x: T) -> T { x }`, the binding `let mut data: bytearray = keep(b"goo");` lets you change `data[0]`. Without that annotation the literal is `bytes`. See [RFC 0049](../rfcs/0049-result-context.md) and [the history example](../examples/history.goo).

Result context applies when only one declaration fits the argument count and labels. Competing overloads are selected by their arguments. A union supplies context only when a single member matches the result shape. For example, a function returning `[T]` can use `[int] | str`. With `[int] | [str]` it needs evidence from the arguments or an explicit choice.

### Inferred type requirements

A function that takes `dict<K, V>` can read an entry without a
separate bound on `K`. The same rule applies when a dictionary only
appears inside a helper.

```rust
fn read<K, V>(d: dict<K, V>, key: K) -> V { d[key] }

pub fn unique<K>(items: [K]) -> [K] {
  let mut seen: dict<_, bool> = {};
  for item in items { seen[item] = true; }
  seen.keys()
}

fn count<T>(items: [T]) -> i32 {
  unique(items).len()
}

fn main() {
  println(read({"a": [7]}, "a"), unique([4, 2, 4]), count(["a", "a"]));
}
```

```text
[7] [4, 2] 1
```

In `unique`, the assignment `seen[item] = true` tells Goo that the
missing key type is `K`. The resulting `dict<K, bool>` requires `K`
to be a valid key. That requirement follows the call to `unique`,
so it also applies to `T` in `count`.

The list in `read` is a value. Using one as a key would fail.
For example, `count([[1], [2]])` fails at the call because `unique`
uses its items as keys. This matters when changing a public function.
Replacing a list scan with a dictionary can restrict existing callers.

Use `goo ir` to inspect the effective signatures under `type_requirements`.
Here the compiler infers `fn count<T>(items: [T]) -> i32 where dict<T, bool>`.
To keep that requirement even after changing the body, write it explicitly.

```rust
fn count<T>(items: [T]) -> i32 where dict<T, bool> {
  dict::fromkeys(items, true).len()
}

fn main() {
  println(count(["lime", "pear", "lime"]));
}
```

Several requirements can follow `where`, separated by commas. Each
names a type that must be valid. For example, `where dict<K, bool>, set<T>`
checks both `K` and `T`. A [structural interface bound](#interface-bounds)
grants methods. A type requirement grants no extra operations on `K`.

The same checks apply through aliases, struct fields, enum payloads,
default arguments and function values. A generic function with these
requirements can be public in Goo. For a host export, expose a wrapper
with concrete key types. See the [generic tally example](../examples/collections.goo)
and [RFC 0294](../rfcs/0294-type-requirements.md).

### Types from later arguments

One argument can supply a missing type in another. The same rule works for a receiver, a positional argument or an argument with a label.

```rust
fn main() {
  let names = [].merge(["Ada", "Lin"]);
  let size = compute(name => name.len(), names[1]);
  let count = choose(Option::None, size + 1);
  println(names, size, count);
}

fn merge<T>(left: [T], right: [T]) -> [T] { left + right }
fn compute<T, U>(f: (T) => U, item: T) -> U { f(item) }
fn choose<T>(value: Option<T>, other: T) -> T { value.unwrap_or(other) }
```

The list on the right supplies `str` for `[]`. The value `names[1]` gives `name` the type `str`, so `size` is an `i32`. The final call can then infer `Option<i32>` for its first argument.

Only one declared signature can provide this context. [Receiver priority and lexical scope](#uniform-calls) still select the function. A method can supply a type to a field in its receiver, as in `Carton { tare: 60, items: [] }.load(parts)` in the [packing example](../examples/packing/src/main.goo). Arguments run once in written order, before any omitted defaults.

A type already determined by a literal or a stored value keeps its meaning. For `fn pair<T>(a: T, b: T) -> (T, T)`, `pair(1, 2n)` still fails because the first argument established `i32`. Write `pair(1n, 2n)` to use `int`. If both lists in `merge([], [])` are empty, write `let names: [str] = merge([], []);` or `merge::<str>([], [])`. See [RFC 0099](../rfcs/0099-argument-context.md).

### Nullable values

`T?`, `T | None` and `Option<T>` name the same type. Write the value directly or use `Some(value)`. `None` and `()` are the same singleton, including the result of a procedure. Its type can be written `None`, `NoneType` or `()`. Adding another `?` leaves the type unchanged.

```rust
struct Profile { name: str }

fn label(profile: Profile?) -> str? {
  profile?.name?.upper()
}

fn main() {
  let guest: Option<Profile> = Profile { name: "Mina" };
  let unknown: Profile | None = None;
  println(label(guest), label(unknown));
  println(None.is_none(), Some(0).is_some(), Some(None).is_none());
}
```

This prints `MINA None` and `true true true`. The `?.` operator evaluates the receiver once. On `None` it skips the member access and its arguments, yields `None` and continues. Each `?.` covers one access. Use `if profile is not None` to narrow an immutable binding for several ordinary accesses.

In a pattern, `Some(p)` binds a present value. `None` matches absence. The qualified forms `Option::Some(p)` and `Option::None` work in expressions and patterns. A stored `None`, `Some(None)` and `[None].first()` all give `None`. Use a separate tagged enum if the application needs another state. See [RFC 0298](../rfcs/0298-nullable-values.md).

### Capturing a runtime exception

Division, indexing and parsing give you the value directly on success.
Use `#try(expr)` or `expr.#try()` where you want to recover from a
runtime exception. The result has type `Result<T, Exception>`.

```rust
fn main() {
  let settings = {"count": "many"};
  for key in ["count", "port"] {
    match int(settings[key]).#try(ValueError | KeyError) {
      Result::Ok(n) => println(n),
      Result::Err(e: ValueError) => println(key, "must be a number"),
      Result::Err(_: KeyError) => println(key, "is missing"),
    }
  }
}
```

This prints `count must be a number` and `port is missing`.
`#try(int(settings[key]), ValueError)` handles only conversion failures
and lets a missing key escape. The whole operand runs once, including
the lookup. A `return`, `break`, `continue` or `!` inside it keeps its
surrounding target.

Read `e.name` for the class and `e.message` for its description. Both
fields are available on a union of exception types. For instance,
`int(settings[key]).#try(KeyError | ValueError).map_err(e => e.name)`
keeps the success value and reports the name of either failure.

A filter includes subclasses. Use `e is LookupError` to test for
`IndexError` or `KeyError`. The prelude provides these classes, also
available under `std::core`.

| Class | Direct subclasses available by name |
| --- | --- |
| `Exception` | `ArithmeticError`, `LookupError`, `ValueError`, `TypeError`, `AssertionError`, `AttributeError`, `NameError`, `RuntimeError`, `OSError`, `ImportError`, `EOFError`, `StopIteration` |
| `ArithmeticError` | `ZeroDivisionError`, `OverflowError`, `FloatingPointError` |
| `LookupError` | `IndexError`, `KeyError` |
| `ValueError` | `UnicodeError` |
| `UnicodeError` | `UnicodeDecodeError`, `UnicodeEncodeError` |
| `RuntimeError` | `NotImplementedError` |
| `OSError` | `FileNotFoundError`, `PermissionError` |
| `ImportError` | `ModuleNotFoundError` |

On Python hosts, `Exception` also matches user-defined subclasses.
The original object retains its message, cause and traceback. Exceptions
outside this hierarchy, including `KeyboardInterrupt` and `SystemExit`,
pass through the capture. Standalone native and Wasm programs keep a
class code and use a short message for each class. Hard traps and
process termination cannot be recovered with `#try`.

If `read(path)` already returns a `Result`, `#try(read(path))` preserves
both layers. A returned error becomes `Ok(Err(e))`. A raised exception
becomes `Err(e)`. Call `.flatten()` to merge the two error paths, or
write `#try(read(path)!)!` to propagate both. See
[RFC 0304](../rfcs/0304-runtime-exceptions.md).

### Propagating a failure

Postfix `!` evaluates its operand once. It yields a present value or the payload of `Result::Ok`. A failure leaves the current path immediately. A [Goo exit that accepts a status](#handling-a-failure-in-exit) gets the first chance to handle it. Otherwise the innermost function or lambda determines what the caller sees.

| Operand | Return type | On failure |
| --- | --- | --- |
| `T?` | `U?` | Return `None` |
| `T?` | `Result<U, E>` | Return `Result::Err` carrying a `NoneError` if `E` admits it |
| `Result<T, F>` | `Result<U, E>` | Return the error if `F` fits `E` |

`NoneError.message` names the expression that was missing. For example, `users.get(id)!` produces `"users.get(id) is None"`. Read it with `saved.err()?.message`. Forwarding the result with `!` preserves that message. Long or multiline expressions fall back to `"value is None"`.

The message can include literals from the source. Choose your own error with `value.ok_or("missing")!`. Use `result.map_err(describe)!` to transform an existing error or `result.ok()!` to deliberately discard its details in a nullable function. A procedure declared `-> ()` has no distinct success and failure outcomes.

`Result<T, E>` has two tagged variants, even for `Result<str, str>`. At a `return` or a function's final expression, a `T` becomes `Result::Ok(value)`. An existing compatible result passes through. Write `Result::Err(error)` for an error. In other positions, such as `let saved: Result<i32, str> = Result::Ok(1);`, construct the variant explicitly.

```rust
type Checked<T> = Result<T, str>;

fn checked(n: i32) -> Checked<i32> {
  if n < 0 { return Result::Err("negative"); }
  n
}

fn label(n: i32) -> Checked<str> {
  let value = checked(n)!;
  "value " + str(value)
}

fn main() {
  for n in [7, -1] {
    println(label(n).unwrap_or_else(error => error));
  }
}
```

The calls print `value 7` and `negative`. Storing or printing an error lets the next statement run. Propagation runs cleanup from the inside out until an exit handles the error or the function returns it. A [Python caller](python.md#return-a-checked-error-to-python) receives the success value or an exception automatically.

When the result type is omitted and the body uses postfix `!`, Goo infers `Result`. For example, `fn read(x: int?) { x! + 1n }` returns `Result<int, NoneError>`. Different failures contribute to a union of error types. A nested lambda makes its own choice. Give recursive calls a result annotation to break an inference cycle. See [RFC 0299](../rfcs/0299-failure-propagation.md).

#### Saving a result

Calling a function evaluates it immediately. You choose when to
propagate its failure. In the [saved result example](../site/examples/saved_result.goo),
`read` can return `Result::Err("missing draft")`.

```rust
fn read(path: str) -> Result<str, str> {
  if path == "notes" { "Goo" } else { Result::Err("missing " + path) }
}

fn delayed(path: str) {
  let saved = read(path);
  println("finished reading");
  let content = saved!;
  content.len()
}

fn main() {
  println(delayed("notes"));
  println(delayed("draft"));
}
```

The message prints once on either outcome. A missing file skips
`content.len()`. Writing `read(path)!` on the first line would also
skip the message on failure. An unexpected Python exception during
`read` leaves the call immediately unless a handler catches it.

`saved.map(f)` applies `f` only to a success. Use `map_err` to
change the error or `match` to inspect it. You can pass the entire
`Result` to a function or put it in a collection. The Python backend
can keep its fields separate until then. See
[RFC 0302](../rfcs/0302-python-result-propagation.md).

### Defaults and conversions

`xs.first().unwrap_or(0)` supplies a default for a missing item. The expression passed to `unwrap_or` always runs. Use `xs.first().unwrap_or_else(() => compute_default())` to make that call only when the item is missing. On a result, the callback receives the error, as in `label(n)` above.

| Question | Expression |
| --- | --- |
| Did the lookup find anything? | `item.is_some()` or `item.is_none()` |
| Did a computation succeed? | `result.is_ok()` or `result.is_err()` |
| How do I report a missing key? | `let id = ids.get(key).ok_or("missing id")!;` |
| How do I compute a message only when needed? | `ids.get(key).ok_or_else(() => f"unknown {key}")` |
| How do I keep just the successes or errors? | `result.ok()` or `result.err()`, each returning an option |

`None.is_none()` is `true`. The test checks presence. Values such as `false`, `0` and `""` survive an `unwrap_or` call. See [RFC 0040](../rfcs/0040-option-result-defaults.md) for a complete example.

### Mapping and chaining

Use `nested.flatten()` to turn `Result<Result<T, E>, F>` into
`Result<T, E | F>`. An outer error and a returned inner error both
become a single `Err`. Equal error types collapse. Each call removes
one level, so keep the nested value if you need to tell which operation
failed. The same `std::iter::flatten` also [collects nested iterables](#flattening-one-level).

Use `map` to transform a successful value. It preserves an absent item or an error. On a result, `map_err` transforms just the error. If the next operation can itself fail, use `and_then` to return that next option or result directly.

```rust
fn first_score(rows: [[i32]], index: i32) -> Option<i32> {
  rows.get(index).and_then(row => row.first()).filter(n => n >= 0)
}

fn main() {
  let rows = [[8], [], [-1]];
  for i in 0..rows.len() {
    let score = first_score(rows, i);
    println(score.map(n => n * 10).unwrap_or(0));
  }
}
```

This prints `80`, `0` and `0`. The second row is empty. The third has a score that fails the predicate. Using `map(row => row.first())` also gives `i32?` because nested nullable types collapse. Check whether the outer row exists before the second lookup if that information is important.

Use `item.or_else(() => reserve.first())` to try another lookup only if the first is missing. On a result, `or_else` passes the error to the callback. It can change the error type and keeps the same success type. Conversely, `and_then` can change the success type and keeps the same error type. The [decimal package](../examples/decimal/src/main.goo) converts a number to text on success and calls `describe` on failure. [RFC 0041](../rfcs/0041-outcome-chains.md) gives the callback signatures.

### Generic aliases

A generic alias abbreviates an existing type. `type Pair<T> = (T, T);` repeats one parameter, and `type ByName<V> = dict<str, V>;` fixes the key type. Each parameter must occur in the expansion. Aliases can refer to later declarations or other files in the package. Their names can construct and match the underlying struct or enum. See the [alias guide](../rfcs/0018-generic-aliases.md) and the [decimal package](../examples/decimal).

An alias can defer the choice of a concrete union member or key. For example, `type Maybe<T> = T | None;` makes `Maybe<int>` equivalent to `int | None`. Generic functions and data can use `Maybe<T>`, `Option<T>` or `T?` interchangeably. Unions with several present alternatives require concrete member types. A key can remain generic. For example, `type Counts<K> = dict<K, int>;` carries its [key requirement](#inferred-type-requirements) to a function that accepts `Counts<K>`.

Generic bodies are checked once and type parameters erase to one value slot on both targets. Operators need known operand types. A parameter such as `T` alone provides no arithmetic operations. Earlier arguments can determine a lambda's inputs while its result is inferred from its body or the enclosing call's result type.

Use `::<...>` in expressions when the context leaves a parameter unknown or you want to choose the type explicitly. Write arguments in declaration order. A type name can omit trailing arguments with defaults. Use `_` for a position you want Goo to infer. For example, `Option::<int>::None` and `dict::<str, int>()` work without annotations. A struct constructor such as `Pair::<int> { left: 1, right: 2 }` supplies context to its fields. Types in declarations keep ordinary angle brackets.

`identity::<int>(3)` and `3.identity::<int>()` make the same typed call. `let f = identity::<int>;` stores a function value. All these uses share the existing body. See the [explicit argument guide](../rfcs/0019-explicit-type-arguments.md) and the [closure example](../examples/closures.goo).

### Default type parameters

A struct, enum or type alias can supply defaults for its last type parameters. An entry can use the same type for its key and value by default.

```rust
struct Entry<K, V = K> { key: K, value: V }

fn main() {
  let start: Entry<str> = Entry { key: "gate", value: "north" };
  let next = Entry::<_> { key: 2, value: 3 };
  let count: Entry<str, i32> = Entry { key: "free", value: 12 };
  println(start.value, next.value, count.value);
}
```

This prints `north 3 12`. In `Entry<str>`, the omitted `V` takes the value of `K`. In `Entry::<_>`, Goo infers `K` from the key and uses that type for both fields. Write `Entry::<_, _>` to infer each field independently.

Give every parameter after the first default a default of its own. Each one can refer to earlier parameters and to types in the declaring file's scope. For `struct Row<K, V = K, S = [V]> { key: K, value: V, history: S }`, writing `Row<str, i32>` makes `history` a list of integers. When all parameters have defaults, the type name alone is enough in an annotation.

A constructor with no explicit type arguments still uses the expected result and the supplied values. For `type Reply<T, E = str> = Result<T, E>;`, the two entries in `[Reply::Ok(3), Reply::Err(false)]` agree on `Reply<i32, bool>`. For a lone success, write `Reply::<_>::Ok(3)` to select the usual text error. See the [ticket example](../examples/tickets.goo) and [RFC 0139](../rfcs/0139-type-parameter-defaults.md).

### Type argument placeholders

Use `_` when you know one type and the compiler can infer the others. For a successful ticket sale, the seat number supplies the success type. For a failed sale, the message supplies the error type.

```rust
fn main() {
  let sold = Result::<_, str>::Ok(12);
  let full = Result::<i32, _>::Err("sold out");
  println(sold.unwrap_or(0), full.unwrap_or(0));
}
```

Each `_` counts as one argument. A supplied value, a result annotation or a callback signature can fill it. In `let full = Result::<_, str>::Err("sold out");` nothing tells Goo the success type. Write `i32` in that position or annotate `full` as `Result<i32, str>`.

Use `_` for a whole type argument on an expression, including a function, a method, a record or an alias. A generic parameter already named `_` keeps its usual meaning. See the [ticket example](../examples/tickets.goo) and [RFC 0137](../rfcs/0137-type-argument-placeholders.md).

A local `dict` annotation can also leave either or both columns open.
In `let d: dict<_, bool> = {"lime": true};` the key is `str`. For an
empty dictionary, `let mut d: dict<_, bool> = {};` and
`let mut d = dict::<_, bool>();` can use the first direct operation
that supplies a type in the same block, including inside a loop.
`d[key]` and `key in d` identify the key. `d[key] = value` identifies
both columns. The built-in `contains`, `get`, `insert` and `remove` supply their
corresponding arguments too. A later disagreement is an error.
If you only call `d.len()`, write the missing type yourself.
Signatures and nested annotations still require complete types.
See [inferred type requirements](#inferred-type-requirements) for a
generic example.

## Package tests

Mark a private, nongeneric function with `#[test]`. A test has no parameters and returns unit. It can reach a helper in another file by an explicit path or an import in the test or its file. This example lives in a library.

```rust
#[test]
fn doubles_negative_values() {
  assert(double(-4) == -8);
}

pub fn double(n: i32) -> i32 { n * 2 }
```

Run `goo test` for CPython or `goo test -t wasm` for WebAssembly. Use `goo test --filter negative` to select names by substring. `goo test --list` only checks and lists. An unmatched filter fails. Each selected test runs in its own process for each target. With `goo test -t both`, both runs must succeed and produce identical output. Tests never start `main` implicitly. Checking a package also checks test bodies.

## Implementation limits

When looking ahead for the types of related data literals, the checker has a budget of 65,536 steps per group. If it cannot find a complete type within that budget, it checks in source order. An annotation supplies the type directly.

The prototype diagnoses very deep syntax and expression trees at 64 levels. Expanded types have a depth limit of 128 and a size limit of 16,384 type nodes. The compiler checks up to four million steps of pattern coverage per match. For patterns with alternatives, it allows up to 4,096 combinations and 65,536 total tests and branch locations across those combinations per pattern. Splitting a complex match by field reduces the number of combinations. The compiler limits computed scalar data to 16 MiB per value and 64 MiB total per package. These limits concern the expanded values. A long chain of simple aliases works independently of declaration order. See [runtime limits](targets.md) for memory and recursion behavior.
