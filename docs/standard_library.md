# The Goo standard library

Use `std::iter::sum(values)` or `values.std::iter::sum()` to call the standard
operation even when your code defines its own `sum`. Each operation
belongs to a module. The compiler provides the built-ins and bundles
the [Goo sources](../std/src). Neither requires a manifest entry or a
library installation.

## Choosing a function

| Prefix | Chain | Selection |
| --- | --- | --- |
| `sum(values)` | `values.sum()` | A receiver method first, then ordinary lookup |
| `::sum(values)` | `values.::sum()` | The nearest lexical binding, with the prelude as fallback |
| `std::iter::sum(values)` | `values.std::iter::sum()` | The standard sum, even with a local `sum` |
| `std::iter::chunks(values, 4)` | `values.std::iter::chunks(4)` | A Goo function from a specific module |

Try the [cart example](../examples/call_selection.goo) to compare the
three totals. Use `goo hir examples/call_selection.goo` to see the
selected method, checkout function and standard operation.

The prelude is the set of names available without an import. Use
`std::` with a built-in type such as `std::collections::dict<str, int>`, a constructor
such as `std::num::int(n)`, or a callback such as `batches.map(std::iter::sum)`.
If you write `use std::iter::sum as total;`, `values.total()` looks for a
method named `total` first. Use `values.::total()` to skip that step.
See [uniform calls](language.md#uniform-calls) for argument order and
callback rules.

## Built-in names by module

The prelude makes short names available in every file. It leaves the
`std` root empty of individual functions. Write `::sum(values)` to use
the name in scope or `std::iter::sum(values)` to select its full path.
The compiler rejects `std::sum(values)`.

| Module | Examples of built-in names |
| --- | --- |
| `std::iter` | `range`, `map`, `filter`, `zip`, `fold`, `reduce`, `sum`, `min`, `max`, `sorted` |
| `std::collections` | `list`, `dict`, `set`, `len`, `get`, `items`, `insert`, `append` |
| `std::num` | `int`, `i32`, `float`, `complex`, `abs`, `round`, `pow`, `divmod` |
| `std::text` | `str`, `format`, `repr`, `upper`, `split`, `join`, `encode`, `decode` |
| `std::buffer` | `bytes`, `bytearray`, `memoryview`, `to_bytes`, `tobytes`, `with_byte` |
| `std::io` | `print`, `println` |
| `std::core` | `assert`, `bool`, `None`, `NoneType`, `NoneError`, `Some`, `Option`, `Result`, `Outcome`, `Exception` and subclasses, `#try`, `is_none`, `is_some`, `unwrap_or` |

Both `None.is_none()` and `std::core::None.is_none()` return `true`.
The [nullable patterns](language.md#nullable-values) `Some(x)` and `None`
also work as `std::core::Some(x)` and `std::core::None`.

Use `#try(int(text), ValueError)` or `int(text).#try(ValueError)` for
[inline recovery](language.md#capturing-a-runtime-exception). The fully
qualified form is `#std::core::try(int(text), std::core::ValueError)`.
If a local alias is named `Outcome`, a manager can still use
[`std::core::Outcome<E>`](language.md#handling-a-runtime-exception-in-exit).

The same module can contain functions written in Goo. For example,
`use std::iter::{sum, chunks};` imports a built-in and a Goo function.
The [module mapping](../src/check/calls/builtins.rs) also determines
the full names shown in HIR.

## Importing a module

Keep a full path in a one-off call or import a name into a file or block.

```rust
use std::iter::{chunks, flat_map};
use mod std::stats as stats;

fn main() {
  let words = ["goo", "lang"];
  let ids = words.flat_map(word => [b for b in word.encode()]);
  println(ids.chunks(4));
  println(stats::mean([1.0, 2.0, 3.0]));
}
```

```text
[[103, 111, 111, 108], [97, 110, 103]]
2.0
```

Both `ids.chunks(4)` and `chunks(ids, 4)` use the imported function.
A receiver method still has priority. A module import gives access to its
members through the alias, as in `stats::mean`. Referencing a module
leaves its other names out of scope. For example, `std::iter::chunks`
does not introduce `chunks` or `std::chunks`. A local file tree or
direct dependency called `std` takes precedence in that package.

## Reading a sequence

Import `std::collections::Sequence` to use the
[two-method interface](../std/src/collections.goo). A `Sequence<T>`
offers `items.len()` and `items[i]`. The latter is also available as
`items.at(i)`. The length and position are `i32`. An indexed read
returns `T` and keeps the receiver's error behavior.

Use it with lists, homogeneous tuples, text, byte sequences, ranges
and [user-defined operations](language.md#interface-protocols).
A dictionary with `i32` keys can supply the same operations. It
may have gaps, so choose keys the caller knows are present.
For [live Python datasets](python.md#share-a-dataset-algorithm-with-goo),
the original object performs each operation. A length outside the
`i32` range raises `OverflowError`. Define an interface with `int`
positions and length to handle larger datasets.

The [last item example](../rfcs/0293-interface-protocols.md#guide)
shows an algorithm shared by a list, a string and a Python object.
Iteration, slices and updates require additional operations.

## Preparing sequences

These [std::iter](../std/src/iter.goo) functions collect lists eagerly.
Use [lazy cursors](#lazy-cursors) to consume groups one at a time.

| Operation | Result |
| --- | --- |
| `flat_map(items, f)` | Call `f` once per item, joining its returned lists in input order |
| `chunks(items, size)` | Consecutive groups, including a possibly shorter final group |
| `windows(items, size)` | All overlapping groups of exactly `size` items, advancing by one |
| `window_blocks(items, width, size)` | A pair of packed blocks and the suffix for the next read |

Group sizes and widths must be positive `i32` values. Empty inputs yield no
groups. The [token batches example](../examples/token_batches.goo) turns
UTF-8 bytes into pairs of input and target sequences.

The `windows` and `window_blocks` functions also accept `bytes`. They
measure lengths in octets and return `bytes` slices. For a `bytearray`
or `memoryview`, pass `bytes(data)` to snapshot the input. The width can
split a UTF-8 character. For example, `b"abcd".windows(3)` returns
`[b"abc", b"bcd"]`. See the [byte window guide](../rfcs/0168-byte-windows.md#guide)
for a complete example with two reads.

When reading in chunks, prepend the previous suffix to each chunk before
calling `window_blocks`. Each returned block stores `size` consecutive
windows in `size + width - 1` items. At end of input, `suffix.windows(width)`
gives the final partial batch. See the [worked example](../rfcs/0155-streaming-training.md#guide)
and [streaming training loop](../workloads/byte_lm/src/stream.goo).

## Lazy cursors

`std::iter::unfold(seed, step)` makes an `Iter<S, T>`. The callback reads
state `S` and returns `Option<(T, S)>`. It runs only when an item is
requested. Use `filter` to keep matching items, `map` to transform them
and `take(n)` to stop after at most `n` items. The count must be a
nonnegative `i32`. A comprehension collects the requested results.

```rust
use std::iter::{unfold, chunk_iter, window_iter};

fn main() {
  let numbers = unfold(0, n => Option::Some((n, n + 1)));
  let squares = numbers.filter(n => n % 2 == 1).map(n => n * n);
  println([x for x in squares.take(4)]);
  println([xs for xs in [1, 2, 3].chunk_iter(2)]);
  println([xs for xs in [1, 2, 3].window_iter(2)]);
}
```

```text
[1, 9, 25, 49]
[[1, 2], [3]]
[[1, 2], [2, 3]]
```

`chunk_iter` and `window_iter` keep the source list and create each group
on demand. They use the same sizes, order and final-group rules as `chunks`
and `windows`. For a source larger than memory, let the callback read a
bounded chunk instead. See the [training workload](../workloads/byte_lm/README.md#stream-a-text-file)
and [language rules](language.md#lazy-iteration).

## Expand a stream of groups

Use `cursor` to visit a list, range, string, `bytes`, `bytearray` or
`memoryview` on demand. A string yields Unicode scalars as strings.
Binary values yield octets as `i32`. The cursor keeps the original
value even if you update the binding later.

```rust
use std::iter::cursor;

fn main() {
  let lines = ["go", "", "海", "next"];
  let stream = lines.cursor().flat_map(line => line.encode());
  println([id for id in stream.take(5)]);
}
```

```text
[103, 111, 230, 181, 183]
```

The first request encodes `"go"`. After the two bytes, `flat_map`
skips the empty string and visits all three bytes of `"海"`. It never
encodes `"next"`. Taking zero items skips all callbacks.

| Expression | When the callback runs |
| --- | --- |
| `xs.flat_map(f)` for a list, with `std::iter::flat_map` in scope | Collect each returned list before calling `f` on the next item |
| `xs.map(f).flatten()` for a list | Build all groups, then [flatten them](language.md#flattening-one-level) |
| `xs.cursor().flat_map(f)` | Request another group only after the previous one ends and the consumer asks for more |

An `Iter` can return groups of different lengths, including further
cursors. The method uses a [contextual callback](language.md#contextual-callbacks)
called `cursor`. Keep `use std::iter::cursor;` in scope for ordinary
sequences. A custom group can implement `cursor(self)` returning an
`Iter` or the caller can supply `cursor: pair => list(pair).cursor()`
for a pair with like fields. Use a type annotation on an empty list if
its element type is ambiguous.

Only the current group is needed. Each group still has its own allocation
cost, and collecting the stream in a comprehension needs room for the
result. A compact range works directly. For a traversal such as
`zip(a, b)`, limit it with `take` before passing it to `cursor` or use
a nested `for` to avoid building the full list.

The [token preview](../examples/token_prefix.goo) reads one document
per line, gives each document a final newline, and returns the first
16 UTF-8 byte IDs of each file. It stops on the first error within the
requested prefix. The reader can buffer later bytes in the same chunk.

```sh
goo run examples/token_prefix.goo -- README.md
```

See [RFC 0177](../rfcs/0177-lazy-flat-map.md) for the callback and
size rules.

## Arguments and settings

Import `std::env::{args, arg, var}` wherever you use them. The [dataset
index example](../examples/shard_paths.goo) uses command-line inputs to
select data files. Its default run uses sample paths.

```sh
GOO_DATASET=/work GOO_INDEX_DIR=/indexes goo run examples/shard_paths.goo -- train/a.txt eval/语料.txt
```

```text
/work/train/a.txt -> /indexes/train/a.idx
/work/eval/语料.txt -> /indexes/eval/语料.idx
```

| Call | Result |
| --- | --- |
| `args()` | All program arguments after `--`, in order, as a fresh `[str]` |
| `arg(i)` | `Option<str>` with the zero-based argument, or `None` for a missing or negative index |
| `var(name)` | `Option<str>` with the current value, or `None` for a missing or invalid name |

Use `var("GOO_DEVICE").unwrap_or("cpu")` to default a missing value.
An empty value is present. Names containing `=` or a NUL and empty
names are invalid. Inputs must be UTF-8. The runner keeps its own
arguments, including the executable path and test selector, out of
`args()`. The [host contract](targets.md#process-inputs) describes
embedding and the two optional Wasm imports.

## Lexical paths

Import `std::path::Path` to build POSIX paths on any target. For example,
`Path::new("corpus").join("train/./a.txt")` prints as `corpus/train/a.txt`
when passed to `str`. See [dataset indexes](../examples/shard_paths.goo)
and the [path rules](../rfcs/0157-lexical-paths.md).

| Operation on `p` | Result |
| --- | --- |
| `str(p)`, `p.text()` | Normalized path spelling, or `.` for the empty relative path |
| `p.is_absolute()`, `p.parts()` | Whether it has a root, or its components including any root |
| `p.join(text)` | A path with the new components appended, or just the new path if absolute |
| `p.parent()`, `p.name()` | Parent path, or final component as a string |
| `p.stem()`, `p.suffix()`, `p.suffixes()` | Name without the last extension, last extension, or all extensions |
| `p.with_name(name)`, `p.with_suffix(ext)` | An optional path with a new name or last extension |
| `p.is_relative_to(base)`, `p.relative_to(base)` | Whether `base` is a component prefix, or the optional path remaining after that prefix |

`Path::new` normalizes extra separators and single dots. It preserves
`..` and exactly two initial slashes. No operation follows symlinks or
consults the filesystem. A lexical prefix alone cannot guarantee that a
file stays inside a directory. A leading dot alone gives no extension.
In `.train.02.txt` the suffixes are `[".02", ".txt"]`. A final dot counts
as an extension. Supply a leading dot to `with_suffix` or use `""` to
remove the last suffix.

## Files

Use [`std::fs`](../std/src/fs.goo) to read and write regular files.
Paths are UTF-8 strings interpreted in the working directory of the
program. Use `str(p)` to pass a `Path`. The host follows symlinks and
uses its own permissions. See the [host interface](targets.md#file-access)
for embedding.

```rust
use std::fs::{read_chunks, IoError};

fn byte_count(path: str) -> Result<int, IoError> {
  let mut total = 0n;
  for chunk in read_chunks(path, 65536) {
    total += int(chunk!.len());
  }
  Result::Ok(total)
}

fn main() {
  println(byte_count("README.md"));
}
```

Each read yields a `Result`. The `!` in this loop returns the first
error to the caller. The [corpus tool](../examples/corpus_stats.goo)
counts lines and training windows across chunk boundaries and reports
errors separately for each shard.

| Operation | Successful value |
| --- | --- |
| `read_bytes(path)`, `read_text(path)` | All bytes, or strict UTF-8 text with original line endings and any BOM |
| `read_at(path, offset, size)` | At most `size` bytes from a zero-based `int` offset, empty at or beyond EOF |
| `read_chunks(path, size)` | A lazy cursor yielding `Result<bytes, IoError>` for each nonempty chunk |
| `read_lines(path)` | A lazy cursor yielding `Result<str, IoError>` for each [line](#streaming-lines) |
| `write_bytes(path, data)`, `write_text(path, text)` | `()` after replacing the file, creating it if needed |
| `append_bytes(path, data)`, `append_text(path, text)` | `()` after writing at the end, creating the file if needed |

The whole-file limit is `MAX_READ` (16 MiB). Larger files require chunks
or byte ranges. Use an `i32` size of 1 through `MAX_READ` for chunks.
`read_at` also accepts size zero and checks the path even for that case.
Offsets may range from zero through `9007199254740991n`. A byte boundary
can split a UTF-8 character. Decode a complete sequence of bytes together.

The chunk cursor opens and closes the path on each step. A short final chunk or
one error ends the traversal. Taking zero items performs no I/O. A retained
cursor can be replayed and will see the current file. Keep the file stable
while scanning it. Text writes encode exactly the supplied string as UTF-8.
Writes do not create parent directories and can leave partial output on
failure. They make no durability or atomic replacement guarantee.

Match `IoError::InvalidPath` for empty or NUL-containing paths, `InvalidRange`
for invalid offsets or sizes, `InvalidUtf8` for malformed text and
`TooLarge` for an oversized whole file or line. Filesystem errors include
`NotFound`, `PermissionDenied`, `IsDirectory`, `NotDirectory`, `Unsupported`
and `Other(code)`. See [RFC 0159](../rfcs/0159-file-io.md) for the contract.

## JSON

Import [`std::json`](../std/src/json.goo) to exchange configuration and
dataset records with other tools. `loads(text)` parses one document and
`dumps(value)` returns compact UTF-8 text. Both return `Result` values.
`load(path)` reads a file and `dump(value, path)` writes one. Encoding
finishes before the file is opened. The [file limits](#files) apply.

```rust
use std::json::{Value, loads, dumps};

fn main() {
  let source = "{\"steps\": 16, \"corpus\": null}";
  let config = loads(source).unwrap_or(Value::Null);
  let steps = config.get("steps").and_then(v => v.as_int());
  println(steps, config.get("corpus"), config.get("missing"));
  println(dumps(config).unwrap_or("invalid"));
}
```

```text
16 Value::Null None
{"steps":16,"corpus":null}
```

The `Value` variants are `Null`, `Bool(bool)`, `Integer(int)`,
`Float(float)`, `String(str)`, `Array([Value])` and
`Object(dict<str, Value>)`. Use `get(key)` on objects and `at(index)` on
arrays. The accessors `as_bool()`, `as_int()`, `as_float()` and `as_str()`
return an option for the matching variant. Objects keep insertion order.
Duplicate keys keep their last value at the original position.

Match `JsonError::InvalidSyntax(i)`, `InvalidEscape(i)`, `InvalidNumber(i)`
or `TrailingData(i)` for zero-based UTF-8 byte offsets. File errors are
wrapped as `JsonError::Io(error)`. Up to 64 nested containers and 4,300
integer digits are supported. `TooDeep` and `TooLarge` report limits.
Decimals and exponents use binary64. `NonFinite` rejects overflow, NaN
and infinity. Unpaired surrogate escapes and trailing commas are errors.
See [RFC 0160](../rfcs/0160-json.md).

To calculate a training budget, save a document such as
`{"steps":1000,"batch_size":32,"context":2048,"replicas":8}` in
`run.json` and run `goo run examples/training_plan.goo -- run.json`.
The [example](../examples/training_plan.goo) checks field types and
counts tokens across full batches, accumulation and replicas.

## Streaming lines

Use `std::fs::read_lines(path)` for strict UTF-8 lines and
`std::json::read_lines(path)` for one JSON document per line.
Both return a [lazy cursor](#lazy-cursors). A module import lets one
file use both names. Each item is a `Result`. Use `!` to stop on the
first error or handle bad records individually.

```rust
use mod std::fs;
use mod std::json;

fn main() {
  for line in fs::read_lines("train.txt").take(2) {
    println(line);
  }
  for row in json::read_lines("train.jsonl").take(2) {
    println(row);
  }
}
```

Both readers strip LF, CR or CRLF. An empty file has no lines. Blank
lines produce empty strings and fail JSON parsing. A final newline adds
no extra record. All other characters, including a BOM and U+2028, are
preserved. Invalid UTF-8 yields `IoError::InvalidUtf8`. The JSON reader
wraps file errors in `JsonError::Io` and reports syntax offsets in UTF-8
bytes from the start of the current line. The next line is still available
after malformed UTF-8 or JSON.

One line can span several 64 KiB reads. A read closes its file before
yielding any lines. Traversal stops after a file error or a line longer
than 16 MiB before its terminator. Keeping an initial cursor allows a
fresh read of the path. Keep the input stable during traversal.

Run `goo run examples/jsonl_stats.goo -- train.jsonl eval.jsonl` to check
that each training record has a string `text` field. The
[example](../examples/jsonl_stats.goo) reports one-based line numbers,
rejected records and the UTF-8 size of the decoded fields. See
[RFC 0161](../rfcs/0161-streaming-lines.md) for a worked example.

## Seeded sampling

Use [`std::random::Random`](../std/src/random.goo) for reproducible
experiments and data selection. Each draw returns a pair containing
the value and the next generator. Save `next.state` and restore it with
`Random::new` to continue. Reusing the same generator repeats a draw.

```rust
use std::random::Random;
use std::iter::unfold;

fn main() {
  let rng = Random::new(42);
  let picks = unfold(rng, state => state.randbelow(100));
  println([i for i in picks.take(5)]);
  let (order, next) = rng.shuffled(["a", "b", "c", "d", "e"]);
  println(order);
  println(next == rng.advance(5));
}
```

```text
[51, 53, 71, 35, 65]
["e", "b", "c", "d", "a"]
true
```

| Operation | Result |
| --- | --- |
| `Random::new(seed)` | Start with the low 64 bits of the `int` seed |
| `rng.advance(n)` | Jump by `n` raw words, backward for a negative `int` |
| `rng.next_u64()` | A nonnegative 64-bit `int` and the next generator |
| `rng.random()` | A `float` in `[0, 1)` and the next generator |
| `rng.randbelow(upper)` | `Some((i, next))` for an `i32` index below `upper` or `None` for a nonpositive bound |
| `rng.choice(items)` | `Some((item, next))` or `None` for an empty list |
| `rng.shuffled(items)` | A new list in shuffled order and the next generator |

Bounded draws may retry, so keep their returned state when resuming.
Shuffling takes one raw word per item and sorts positions by those
words. This uses O(n) extra space and O(n log n) comparisons. The
[sequence](../rfcs/0163-seeded-random.md) is the same on all targets.

Run `goo run examples/split_shards.goo -- a.jsonl b.jsonl c.jsonl` to
generate a JSON split from distinct filenames. The [example](../examples/split_shards.goo)
sorts the names first, then uses seed 42 and reserves one fifth of the
shards for validation, rounded down with a minimum of one. It compares
names literally and never opens the files.

## Statistics

Use `std::iter::sum`, `std::iter::min` and `std::iter::max` for
reductions. For a list of numbers, the single-input `min` and `max`
return an `Option` so they can represent an empty list.

[std::stats](../std/src/stats.goo) takes lists of `float` values and
returns `Option<float>`. The mean and variance of an empty list are both
`Option::None`.

| Operation | Result |
| --- | --- |
| `mean(values)` | Arithmetic mean, using the sum divided by the count |
| `variance(values)` | Population variance using a running mean, dividing by the total count |

## Logging

Write `use std::logging::{trace, debug};` to import the
[two logging macros](../std/src/logging.goo).

- Apply `#[trace]` to a function or method. Each entry prints `call` and
  its written name, including on recursive calls.
- Use `#debug(expr)` inside a calculation. It evaluates the expression
  once, prints `debug` and the value, then returns that value. The
  expression must work as a `let` initializer without a type annotation
  and support `println`. For an empty list, give a local its type first.

In the [gradient update](../examples/trace_training.goo), a nonempty
batch prints `debug 2.0`. An empty batch exits through `!` before the
print. Both paths log `call close` as the context ends. See the
[macro guide](macros.md) to write your own instrumentation.

## Where the code runs

The path names the API. The compiler chooses its implementation for the
input types and target.

| What you write | How it works |
| --- | --- |
| `values.std::iter::chunks(4)` | The [Goo source](../std/src/iter.goo) is checked with the package. The linker keeps reachable code. |
| `values.std::iter::map(f).std::iter::sum()` | The [compiler](../src/check/calls/queries.rs) can consume the mapped items directly, avoiding a temporary list. |
| `#std::logging::debug(x)` | A [Goo macro](../std/src/logging.goo) expands at compile time. Its generated code prints the value at run time. |
| `a + b` for two `i32` values | CPython can use the [PyO3 helper](../python_runtime/src/lib.rs) or the bytecode fallback. Both preserve wrapping addition. |

The [shared Rust runtime](../runtime/src) supplies operations such as
text processing and numeric conversions. A backend may delegate to a
host operation when its behavior agrees with Goo. The same API must
preserve overflow, errors, iteration order, mutation and callback
effects. [RFC 0297](../rfcs/0297-standard-namespace.md) describes
the boundary. Use [Python interop](python.md) to call an installed
Python package directly.

## Testing the library

Run `goo test std` from the repository root to test the sources as an
ordinary package. Rebuild the compiler after changing the bundled library.
Run `cargo test --locked standard` to exercise imports and runtime behavior.
See [RFC 0140](../rfcs/0140-standard-library.md) for the package rules.
