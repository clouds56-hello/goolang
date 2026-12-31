# Goolang

Goolang (Goo) compiles a whole package to CPython bytecode, WebAssembly
or native machine code. Our [current priority](docs/roadmap.md) is
helping you move one module at a time into Goo while keeping your Python
callers, libraries and tests.

Start with [`fn add(a, b) { a + b }`](docs/python.md#start-without-annotations)
to use Python operators, then add types where you want Goo to check a
contract. For example, the [training loop](workloads/causal_epoch/README.md)
accepts your PyTorch model, data loader and optimizer and checks the
type of the gradient accumulation count. You can
[read Python containers one item at a time](docs/python.md#read-live-python-containers)
or [share a Goo dictionary with Python](docs/python.md#share-a-goo-dictionary-with-python)
when both sides need to see updates.

You can [choose a backend for one function](docs/targets.md#choose-a-backend-for-one-function)
inside a Python module. The [mixed classifier](examples/mixed_pipeline)
combines PyTorch, native tokenization, a TileLang kernel and a Wasm
decision function in one Goo file.

To run a numerical program without Python, try
[model search](docs/native.md#run-array-and-data-frame-programs-without-python).
The [standalone packages](packages/standalone/README.md) support
a subset of NumPy and Polars, with optional modules for Python callers.

## Try it

Open the [Goo playground](https://clouds56-hello.github.io/goolang/playground/)
to run a portable program, inspect [typed SSA](docs/compiler.md#typed-ssa-mir)
or download CPython bytecode. Try a
[PyTorch layer](https://clouds56-hello.github.io/goolang/playground/?example=torch_layers)
or compare [TileLang schedules](https://clouds56-hello.github.io/goolang/playground/?example=rms_norm)
without a GPU. The [website](https://clouds56-hello.github.io/goolang/)
also includes examples, guides and a searchable RFC reader.
You can [build the site locally](site/README.md).

Build from this checkout with a recent stable Rust toolchain supporting
the 2024 edition. The compiler embeds a managed runtime built for
`wasm32-unknown-unknown`.

```sh
rustup target add wasm32-unknown-unknown
cargo build --release --locked
export PATH="$PWD/target/release:$PATH"
```

Compile the [byte-pair tokenizer](packages/bpe/README.md) and start
Python. The default bytecode format is CPython 3.14. For CPython 3.12
or 3.13, add the matching `--python-version` to `goo build`.

```sh
goo build packages/bpe -o target/goo_bpe.pyc
PYTHONPATH=target python3
```

In the Python interpreter, train a tiny vocabulary and use it to
encode and decode the same bytes. No third-party packages are needed.

```python
import goo_bpe

data = b"ababab"
vocab = goo_bpe.train(data, limit=258)
ids = goo_bpe.encode(data, vocab)
assert goo_bpe.decode(ids, vocab) == data
print(ids)
```

This prints `[257, 256]`. To check a Python caller, [generate a type
stub](docs/python.md#generate-type-declarations-for-python-callers)
with `goo build packages/bpe -t pyi -o target/goo_bpe.pyi`. The
[Python guide](docs/python.md) also shows how to call Python from Goo,
use annotations from installed packages and distribute a wheel.

## Write Goo

```rust
fn main() {
  let batch: [Reading] = [3, "snow", 5];
  let bonus = 1;
  let total = batch
    .map(x => points(x) + bonus)
    .sum();
  println(total);
}

fn points(x: Reading) -> i32 {
  if x is i32 { x } else { x.len() }
}

type Reading = i32 | str;
```

This prints `15`. Declarations can appear in any order. To move `points` and `Reading` into `src/scoring.goo`, add `use scoring::{points, Reading};` to `src/main.goo`. Local statements still run in order.

The [cart example](examples/call_selection.goo) shows how to choose a
function in a chain. `cart.sum()` prefers a method, `cart.::sum()` calls
the function in scope and `cart.prices.std::iter::sum()` selects the
[standard operation](docs/standard_library.md#choosing-a-function).

For [nullable values](docs/language.md#nullable-values), `User?`,
`User | None` and `Option<User>` mean the same thing. `None.is_none()`
returns `true`. In the [greeting example](site/examples/nullable.goo),
`user?.name` gives `None` for a missing user and the function continues.
Postfix `!` [returns early](docs/language.md#propagating-a-failure).
The [propagation example](site/examples/propagation.goo) shows how the
return type determines whether a missing value returns `None` or an error.

The design draws on Rust's typed signatures, block expressions, enums,
[associated functions](docs/language.md#associated-functions) and pattern
matching. It adds Scala-style arrow functions and collection operations,
TypeScript-style unions and narrowing, and [uniform calls](docs/language.md#uniform-calls).
Both `sum(items)` and `items.sum()` prefer a receiver method to a free
function. Free functions must be in scope. Rakudo's multiple dispatch
inspired `multi fn`. Write [`pub multi fn`](docs/language.md#public-overloads)
to share an overload group with another package. Known inputs resolve
directly. [Union members](site/examples/dispatch.goo) and
[live Python objects](docs/python.md#dispatch-on-python-objects) can
select an implementation at runtime. The [checkout package](examples/checkout/src/main.goo)
combines overloads, unions and chained calls.

## Run a portable package

The Rust compiler, `goo`, checks a **whole package** and emits CPython
bytecode and WebAssembly directly. The optional native target uses Clang
and LLVM on Linux.

```sh
goo check examples/checkout
goo build examples/checkout
goo run examples/checkout
goo run examples/checkout -t wasm
```

The default target is Python. The build writes `examples/checkout/build/checkout.pyc`.
Use `goo build examples/checkout -t both` to also write `checkout.wasm`.
Both runs print the same receipt.

```text
subtotal 400
with SAVE10 360
with credit 325
```

WebAssembly execution uses Bun or Node.js. Select the Python version when running as well, for example `goo run examples/checkout --python-version 3.13`. The [target guide](docs/targets.md) covers interpreter paths and calling exports.

On Linux with Clang, `goo build examples/checkout -t native` produces a standalone executable at `examples/checkout/build/checkout`. See [native compilation](docs/native.md) for shared libraries, the C interface and a numerical benchmark. Goo can also [call Rust and C++ functions](docs/native.md#call-rust-or-c-from-goo) in static libraries.

## Create a package

```sh
goo new demo
goo run demo
goo new arithmetic --lib
goo test arithmetic
goo build arithmetic
```

Each package has a `Goo.toml` and a `src/` directory. Each source file defines a [module](docs/language.md#packages-and-names). Use `module_a::func()` or add `use module_a::func;` to the file or [block](docs/language.md#imports-inside-a-block) that needs `func()` or `value.func()`. Select a package by its root, manifest, source subdirectory, or any member file. A loose `.goo` file also works on its own. Commands default to the current directory.

[Macros](docs/macros.md) follow the same import rules. Write `#name(expr)`
for an expression or `#[name]` above a function. A method can combine a
declaration macro with a [protocol attribute](docs/language.md#protocol-methods)
such as `#[protocol(enter)]`.

| Command | What it does |
| --- | --- |
| `goo check [path]` | Check the package and local dependencies for the selected target, including private functions and tests |
| `goo build [path]` | Emit CPython bytecode to `build/`. Use `-t both` to include Wasm or [choose another target](docs/targets.md) |
| `goo tile [path]` | Preview a [tile kernel](docs/tilelang.md) for a framework or device. Fix a [tile size](docs/tilelang.md#choose-tile-sizes) with `--const BM=64`. Add `--emit tir` or `--emit source` to use TileLang |
| `goo wheel [path]` | Build a [Python wheel](docs/python.md#install-a-compiled-module) containing bytecode, a mixed module or a local native extension |
| `goo run [path]` | Build temporarily and call `main` on CPython by default |
| `goo test [path]` | Run each `#[test]` in isolation. Use `-t both` to compare CPython and Wasm output |
| `goo hir [path]` | Print the [typed source tree](docs/compiler.md#inspect-typed-expressions), including call targets, conversions and source locations, as JSON |
| `goo mir [path] [--json]` | Inspect [typed SSA control flow](docs/compiler.md#typed-ssa-mir), including block arguments, Result branches and cleanup paths |
| `goo ir [path]` | Print the checked, linked intermediate representation and [inferred type requirements](docs/language.md#inferred-type-requirements) as JSON |
| `goo help build` | Show options including `--out-dir` and `-o` |

## Explore the examples

| Example | Try it | Focus |
| --- | --- | --- |
| [Hello](examples/hello.goo) | `goo run examples/hello.goo` | A single source file |
| [Patterns](examples/patterns.goo) | `goo run examples/patterns.goo` | Read events until a marker and skip missing measurements |
| [Routes](examples/routes.goo) | `goo run examples/routes.goo` | Match path segments and capture the folders between a prefix and file name |
| [Locate](examples/locate.goo) | `goo run examples/locate.goo` | Use a [loop expression](docs/language.md#loop-expressions) to search a sorted list and [bind the index](docs/language.md#exhaustive-bindings) for either outcome |
| [Lap times](examples/laps.goo) | `goo run examples/laps.goo` | [Round elapsed seconds](docs/primitives.md#rounding) before splitting a time into minutes and seconds |
| [Judges](examples/judges.goo) | `goo run examples/judges.goo` | Check five marks and total the middle three with [tuples as sequences](docs/language.md#tuples-as-sequences) |
| [Swatches](examples/swatches.goo) | `goo run examples/swatches.goo` | [Add an alpha channel to an RGB tuple](docs/language.md#concatenating-tuples) and print hexadecimal colors |
| [Rhythm](examples/rhythm.goo) | `goo run examples/rhythm.goo` | [Repeat a tuple](docs/language.md#repeating-a-tuple) of drum hits and add a two-step fill |
| [Stopovers](examples/stopovers.goo) | `goo run examples/stopovers.goo` | [Unpack the middle of a tuple](docs/language.md#tuple-rest-patterns) to print the stops on a ticket |
| [Meeting times](examples/meeting_times.goo) | `goo run examples/meeting_times.goo` | [Reduce sets of replies](docs/language.md#reducing-from-the-first-item) to find times that work for everyone |
| [Balances](examples/balances.goo) | `goo run examples/balances.goo` | [Keep a running balance](docs/language.md#keeping-running-totals) after each transaction |
| [Elevation](examples/elevation.goo) | `goo run examples/elevation.goo` | [Compare consecutive readings](docs/language.md#adjacent-pairs) and add up the climbs |
| [Parcel manifest](examples/parcels.goo) | `goo run examples/parcels.goo` | [Combine deliveries](docs/language.md#flattening-one-level) and total the weight in unloading order |
| [Scoreboard](examples/scoreboard.goo) | `goo run examples/scoreboard.goo` | [Separate players and scores](docs/language.md#collecting-tuple-columns) to calculate each player's gap from the leader |
| [Checkpoints](examples/checkpoints.goo) | `goo run examples/checkpoints.goo` | [Test for points and route segments](docs/language.md#tuple-truth), including a point at the origin |
| [Walking route](examples/coordinates.goo) | `goo run examples/coordinates.goo` | [Pass two coordinate pairs](docs/language.md#tuple-arguments) to calculate the distance of each leg |
| [Instrument readings](examples/preamble.goo) | `goo run examples/preamble.goo` | [Skip the opening notes](docs/language.md#taking-and-dropping-a-leading-run) and preserve later comments among the readings |
| [Grades](examples/grades.goo) | `goo run examples/grades.goo` | Classify scores and check the boundaries of each grade with [integer range patterns](docs/language.md#integer-range-patterns) |
| [Route legs](examples/legs.goo) | `goo run examples/legs.goo` | Keep both endpoints of the longest walk with [whole-value bindings](docs/language.md#whole-value-bindings) |
| [Race bibs](examples/bibs.goo) | `goo run examples/bibs.goo` | Assign a starting group by checking each runner’s bib number against a [bounded range](docs/language.md#bounded-ranges) |
| [Bookings](examples/bookings.goo) | `goo run examples/bookings.goo` | Look up a show and a seat using [bindings in match guards](docs/language.md#bindings-in-match-guards) |
| [Departures](examples/departures.goo) | `goo run examples/departures.goo` | Filter a train board by time and assigned platform using [condition chains](docs/language.md#condition-chains) |
| [Ticket receipts](examples/tickets.goo) | `goo run examples/tickets.goo` | Set a [default error type](docs/language.md#default-type-parameters) and [infer the ticket type](docs/language.md#type-argument-placeholders) from a sale |
| [Sensor readings](examples/readings.goo) | `goo run examples/readings.goo` | Infer a [generic result](docs/language.md#results-from-callbacks) and a [lambda input](docs/language.md#lambda-inputs-from-callbacks) from a loop source |
| [Workshop schedule](examples/workshop.goo) | `goo run examples/workshop.goo` | Forward a [contextual callback](docs/language.md#contextual-callbacks) to count questions or just the talks |
| [Greenhouse readings](examples/greenhouse.goo) | `goo run examples/greenhouse.goo` | [Declare a lambda result](docs/language.md#declaring-a-lambda-result) to handle a missing reading without stopping the remaining checks |
| [Label sheets](examples/sheets.goo) | `goo run examples/sheets.goo` | [Unpack function parameters](docs/language.md#parameter-patterns) and calculate a default from the two dimensions of a sheet |
| [Delivery schedule](examples/shifts.goo) | `goo run examples/shifts.goo` | [Iterate a custom type](docs/language.md#user-defined-loop-sources) to list the hours when each desk accepts deliveries |
| [Token budget](examples/token_budget.goo) | `goo run examples/token_budget.goo` | [Yield one batch at a time](docs/language.md#lazy-iteration) while limiting the number of padded tokens |
| [Token preview](examples/token_prefix.goo) | `goo run examples/token_prefix.goo -- README.md` | [Expand each line on demand](docs/standard_library.md#expand-a-stream-of-groups) and stop at 16 byte IDs |
| [Dataset indexes](examples/shard_paths.goo) | `goo run examples/shard_paths.goo` | Map a training shard to its cache file using [lexical paths](docs/standard_library.md#lexical-paths) |
| [Training report](examples/training_report.goo) | `goo run examples/training_report.goo` | Use a pair of [context managers](docs/language.md#context-managers) in one header to close each tag even when a loss is missing |
| [Gradient update](examples/trace_training.goo) | `goo run examples/trace_training.goo` | Trace a training step and [inspect the mean gradient](docs/standard_library.md#logging) before updating a weight |
| [RMSNorm and softmax](examples/tile_ops/src/main.goo) | `goo run examples/tile_ops` | [Write parallel loops and reductions](docs/tilelang.md) in Goo for PyTorch tensors |
| [Mixed classifier](examples/mixed_pipeline) | `goo run examples/mixed_pipeline` | [Select native or Wasm per function](docs/targets.md#choose-a-backend-for-one-function) alongside a TileLang kernel |
| [Transformer kernels](examples/transformer_kernels) | `goo run examples/transformer_kernels` | Check tiled GEMM, SwiGLU, mHC Sinkhorn and FlashAttention forward and backward against PyTorch |
| [NumPy and Polars](examples/numpy_polars.goo) | `goo run examples/numpy_polars.goo` | [Set up both libraries](docs/python.md#use-numpy-and-polars) to measure batch throughput and find the three nearest points |
| [Fit batch times](examples/batch_fit/src/fit.goo) | `goo run examples/batch_fit` | Use [checked NumPy and Polars bindings](docs/python.md#use-the-numpy-and-polars-bindings) to fit the fixed cost per batch and the cost per token |
| [Model search](examples/model_neighbors/src/main.goo) | `goo run examples/model_neighbors -t native` | [Build the standalone array and frame packages](packages/standalone/README.md) to rank models by latency and memory without Python |
| [Native statistics](examples/native_statistics/src/main.goo) | `goo run examples/native_statistics -t native` | [Build the Rust archives](packages/native/README.md) to compare median and fitted throughput using Polars and NumPy's C API |
| [Seats](examples/seats.goo) | `goo run examples/seats.goo` | Find adjacent seats in rows of different widths using [loop labels](docs/language.md#loop-labels) |
| [Settings](examples/settings.goo) | `goo run examples/settings.goo` | Search settings in priority order, skipping blank values |
| [Turnstile](examples/turnstile.goo) | `goo run examples/turnstile.goo` | Trace each passenger count with [expression labels](docs/language.md#expression-labels) |
| [Field log](examples/field_log.goo) | `goo run examples/field_log.goo` | Write multilingual notes as numbered lines using [ASCII representations](docs/primitives.md#ascii-representations) |
| [Route labels](examples/labels.goo) | `goo run examples/labels.goo` | [Translate](docs/primitives.md#translation-tables) binary separators and expand letters for a sign printer |
| [Bus stops](examples/stops.goo) | `goo run examples/stops.goo` | [Count visits and locate each arrival](docs/language.md#counting-and-locating-equal-items) on a route with repeated stops |
| [Tides](examples/tides.goo) | `goo run examples/tides.goo` | [Sample](docs/language.md#sampling-every-kth-item) hourly readings every three hours and keep the original times |
| [History](examples/history.goo) | `goo run examples/history.goo` | Use [named arguments](docs/language.md#named-arguments) and [defaults](docs/language.md#default-parameters) to page through recent edits |
| [Traffic](examples/traffic.goo) | `goo run examples/traffic.goo` | Check error flags and total fixed-width readings with arbitrary precision |
| [Leaderboard](examples/leaderboard.goo) | `goo run examples/leaderboard.goo` | Update a player’s scores and rank players with stable ties |
| [Columns](examples/columns.goo) | `goo run examples/columns.goo` | Check ASCII spreadsheet labels, convert column numbers and uppercase headings in several scripts |
| [Headers](examples/headers.goo) | `goo run examples/headers.goo` | [Validate column names](docs/primitives.md#identifier-spelling) and keep the first matching position |
| [Headings](examples/headings.goo) | `goo run examples/headings.goo` | Find a column by folding case while keeping the first spelling for display |
| [Caret](examples/caret.goo) | `goo run examples/caret.goo` | Use [tab stops](docs/primitives.md#tab-stops) to line up a pointer under a word |
| [Timetable](examples/timetable.goo) | `goo run examples/timetable.goo` | [Reuse one format](docs/language.md#reusing-a-format) for the hour and minute of each event |
| [Receipt](examples/receipt.goo) | `goo run examples/receipt.goo` | [Align columns](docs/primitives.md#padding-fields) and print amounts in whole cents with two decimal places |
| [Signals](examples/phasors.goo) | `goo run examples/phasors.goo` | Add signals at a common frequency and [display both components](docs/language.md#complex-fields) next to the resulting amplitude |
| [Batch report](examples/batches.goo) | `goo run examples/batches.goo` | Compare pass rates against a target with [percentages and signed differences](docs/language.md#decimal-places-and-significant-digits) |
| [Byte dump](examples/dump.goo) | `goo run examples/dump.goo` | [Format](docs/language.md#field-formats) hexadecimal offsets and align the ASCII column on a partial row |
| [Records](examples/records.goo) | `goo run examples/records.goo` | Split a binary packet and clean its UTF-8 labels |
| [Palette](examples/palette.goo) | `goo run examples/palette.goo` | Decode [hex colors](docs/primitives.md#hexadecimal-bytes), invert RGB channels and print groups of three bytes |
| [Stamps](examples/stamps.goo) | `goo run examples/stamps.goo` | Save a [method as a callback](docs/language.md#saving-a-method) to mark two batches of binary data |
| [Rotation](examples/rotation.goo) | `goo run examples/rotation.goo` | Use a [modular inverse](docs/primitives.md#modular-powers) to find when a turntable reaches a slot |
| [Minutes](examples/minutes.goo) | `goo run examples/minutes.goo` | Use [`divmod`](docs/primitives.md#quotient-and-remainder) to split signed minute offsets into days and clock times |
| [Sampling](examples/sampling.goo) | `goo run examples/sampling.goo` | Use an [exact ratio](docs/primitives.md#exact-ratios-and-numeric-fields) to check whether a time falls on a frame boundary |
| [Modes](examples/modes.goo) | `goo run examples/modes.goo` | Read [octal numbers](docs/primitives.md#integer-bases) and show the permission bits as symbols and binary digits |
| [Sensor](examples/sensor.goo) | `goo run examples/sensor.goo` | Decode a [little-endian](docs/primitives.md#integer-bits-and-bytes) temperature reading and count active flags |
| [Seat labels](examples/seat_labels/src/main.goo) | `goo run examples/seat_labels` | Pass [named callbacks](docs/language.md#named-callbacks) to `map` to print door signs, row capacities and seat numbers |
| [Radio frames](examples/radio/src/main.goo) | `goo run examples/radio` | Encode text or binary messages with [public overloads](docs/language.md#public-overloads) and a `b"GO"` prefix |
| [Canteen](examples/canteen/src/main.goo) | `goo run examples/canteen` | Compare pickup and delivery totals with [overloaded methods](docs/language.md#shared-parameter-types), a local import and an explicit module call |
| [Kiosk](examples/kiosk.goo) | `goo run examples/kiosk.goo` | [Split a literal into editable tickets](docs/primitives.md#transforming-an-editable-literal) and mark an order ready while keeping the printer’s copy |
| [Line map](examples/line_map/src/main.goo) | `goo run examples/line_map` | [Join a route’s stops](docs/primitives.md#joining-an-iterable), reverse the trip and send a binary display message |
| [Packing](examples/packing/src/main.goo) | `goo run examples/packing` | [Infer types from later arguments](docs/language.md#types-from-later-arguments) while filling a carton and printing its labels |
| [Subnet](examples/subnet/src/main.goo) | `goo run examples/subnet` | [Build addresses](docs/primitives.md#integer-inputs-for-bytes) from integer octets and use the same call spelling for a method and an imported function |
| [Badges](examples/badges.goo) | `goo run examples/badges.goo` | [Select a byte template](docs/language.md#selecting-from-a-literal) by entrance and fill in a three-digit number |
| [Pantry](examples/pantry.goo) | `goo run examples/pantry.goo` | [Remove the first matching item](docs/language.md#removing-one-item) for each order and report missing stock |
| [Print queue](examples/priority_queue.goo) | `goo run examples/priority_queue.goo` | [Insert a job](docs/language.md#inserting-an-item) after earlier jobs of the same priority |
| [Graymap](examples/graymap.goo) | `goo run examples/graymap.goo` | [Extend a byte array](docs/language.md#extending-a-sequence) with two rows of grayscale pixels |
| [Frames](examples/frames.goo) | `goo run examples/frames.goo` | [Build a frame](docs/primitives.md#building-a-buffer-from-parts) from a byte view and check its length and checksum |
| [Sequences](examples/sequences.goo) | `goo run examples/sequences.goo` | Check packet prefixes, locate a delimiter, edit a byte and keep the original view |
| [Playlist](examples/playlist.goo) | `goo run examples/playlist.goo` | Repeat an encore, pair titles with durations and keep the track numbers |
| [Roster](examples/roster.goo) | `goo run examples/roster.goo` | Build a score index and select passing students with comprehensions |
| [Variable-length integers](examples/varints.goo) | `goo run examples/varints.goo` | [Shift](docs/language.md#operators) seven bits at a time to encode and validate unsigned integers |
| [Repair readings](examples/repair.goo) | `goo run examples/repair.goo` | Replace a block of samples using [the first and last positions](docs/language.md#inclusive-slices) |
| [Revision history](examples/revisions.goo) | `goo run examples/revisions.goo` | [Edit a slice](docs/language.md#slice-assignment) of UTF-8 bytes and branch from an earlier draft |
| [Vote tally](examples/tally.goo) | `goo run examples/tally.goo` | [Count each first write-in from zero](docs/language.md#lookup-with-a-fallback) and preserve ballot order |
| [Pickup](examples/pickup.goo) | `goo run examples/pickup.goo` | [Merge dispatch sheets and compare sets](docs/language.md#combining-sets-and-dictionaries) to find orders that still need a van |
| [Standings](examples/standings.goo) | `goo run examples/standings.goo` | [Start with an empty dictionary and set](docs/language.md#starting-with-an-empty-collection) and tally each team's scores |
| [Rehearsal](examples/rehearsal.goo) | `goo run examples/rehearsal.goo` | [Check set relationships](docs/language.md#testing-set-relationships) to find a studio with the right equipment and open hours |
| [Temperatures](examples/temperatures.goo) | `goo run examples/temperatures.goo` | [Look up a formatter](docs/language.md#dictionary-lookup-types) for a batch of readings in Celsius, Fahrenheit or kelvin |
| [Rainfall](examples/rainfall.goo) | `goo run examples/rainfall.goo` | [Use dictionary columns](docs/language.md#dictionary-projections) to total readings and find the wettest day after a correction |
| [Mailroom](examples/mailroom.goo) | `goo run examples/mailroom.goo` | [Start one tray per room](docs/language.md#building-a-dictionary-from-keys) and deliver letters in route order |
| [Collections](examples/collections.goo) | `goo run examples/collections.goo` | Count strings and numbers with one [generic dictionary](docs/language.md#inferred-type-requirements) and find missing names with a set |
| [Primitives](examples/primitives.goo) | `goo run examples/primitives.goo` | Large integers, complex numbers, bytes and missing values |
| [Trail planner](examples/trail/src/main.goo) | `goo run examples/trail` | [Re-export a route and its timings](docs/language.md#public-re-exports) and compare walking time with a trip including breaks |
| [Festival schedule](examples/festival) | `goo run examples/festival` | [Name a file](docs/language.md#file-aliases) to call `river::lineup()` and `patio::lineup()` side by side |
| [Judging panel](examples/panel) | `goo run examples/panel` | Give a list a local scoring rule while `sum(self)` still calls the card’s method |
| [Parity](examples/parity) | `goo run examples/parity/src/math` | Cross-file recursion and forward constants |
| [Transcript](examples/transcript.goo) | `goo run examples/transcript.goo` | [Pass built-ins as callbacks](docs/language.md#prelude-callbacks) to skip blank lines and count words |
| [Serial numbers](examples/serials.goo) | `goo run examples/serials.goo` | [Decode hexadecimal tags](docs/language.md#qualified-callbacks) and list the devices missing from a scan |
| [Closures](examples/closures.goo) | `goo run examples/closures.goo` | Generic functions, callback inference and Unicode |
| [Invoice](examples/invoice) | `goo run examples/invoice` | Share `Line::new` and the [`amount` method](examples/invoice/packages/model/src/line.goo) across three dependencies |
| [Checkout](examples/checkout) | `goo run examples/checkout` | Chained calls, overloads, unions and match guards |
| [Decimal](examples/decimal) | `goo run examples/decimal` | Parse digits with `try_fold`, stop a batch on its first error with `try_map` and describe typed errors |
| [Numbers](examples/numbers) | `goo test examples/numbers` | Library exports, host samples and package tests |

## Project status

The [Python migration and training roadmap](docs/roadmap.md) links
working examples to the next milestones and their verification criteria.

This is a working prototype. The compiler checks every module of a package together. Declare a local directory under `[dependencies]` in `Goo.toml`, then import public names with `use billing::{Amount, subtotal};`. The compiler links reachable code into each artifact. See [local dependencies](docs/language.md#local-dependencies) for the manifest and visibility rules. Registry downloads and version resolution remain future work. Values are garbage collected on all targets. You can keep using a value after passing it to a function or capturing it in a closure. See [RFC 0008](rfcs/0008-managed-values.md) for the sharing rules.

- The [standard library](docs/standard_library.md) covers arguments, settings, paths, [file I/O](docs/standard_library.md#files), [JSON](docs/standard_library.md#json), [streaming lines](docs/standard_library.md#streaming-lines), [seeded sampling](docs/standard_library.md#seeded-sampling), lazy iteration, statistics and logging. Try the [corpus inspection tool](examples/corpus_stats.goo) with `goo run examples/corpus_stats.goo -- README.md`.
- [Python interoperability](docs/python.md) covers [type inference from Python annotations and stubs](docs/python.md#read-python-type-information), [imported classes](docs/python.md#use-an-imported-class), [Python call signatures](docs/python.md#describe-python-calls-with-pyi), [named views](docs/python.md#give-a-python-object-a-named-view), [typed Python functions](docs/python.md#declare-a-typed-python-function), [recoverable calls](docs/python.md#recover-from-python-exceptions), [checked operations](docs/python.md#check-a-whole-operation), [Goo callbacks](docs/python.md#pass-a-goo-callback-to-python), [membership checks](docs/python.md#test-membership-in-a-python-object), [object identity](docs/python.md#check-python-identity), bytecode libraries and [compiled extension modules](docs/python.md#compile-a-python-extension).
- [Write a PyTorch layer in Goo](examples/torch_layers/README.md) with a registered child, trainable parameter and buffer. Import the [custom Python subclass](docs/python.md#define-a-python-subclass) into an existing model and train it with PyTorch autograd.
- [Write a custom backward pass](docs/python.md#write-a-custom-backward-pass) in Goo. Start with a square function, then pair the [FlashAttention kernels](examples/transformer_kernels/src/autograd.goo) in one `torch.autograd.Function`.
- [Move a training loop into Goo](workloads/causal_epoch/README.md) while keeping your Python model, data loader, optimizer and validation hooks.
- [Migrate a PyTorch model and collator](workloads/byte_predictor/README.md) and compare each update with the original Python client. A [typed batch example](workloads/byte_predictor/README.md#consume-a-pytorch-dataloader) keeps the existing PyTorch DataLoader, sampler and workers.
- [Train on uneven worker inputs](workloads/causal_epoch/README.md#train-on-uneven-worker-inputs) with token-weighted gradients and a local loader per CPU worker.
- [Move a rotary decoder into Goo](workloads/rotary_lm/README.md) and train it with the same Python loader, optimizer and held-out text.
- [Transfer a local Llama model](workloads/rotary_lm/README.md#transfer-a-local-llama-model) between an existing Transformers project and Goo, including tied and grouped attention models.
- [Train low-rank adapters](workloads/rotary_lm/README.md#train-low-rank-adapters) on frozen projections, [save just the adapters](workloads/rotary_lm/README.md#save-adapters-separately) and merge them for Python inference.
- [Read a local Llama directory](workloads/rotary_lm/README.md#load-a-local-llama-directory) directly from single or sharded safetensors files.
- [Continue a UTF-8 prompt](workloads/rotary_train/README.md#continue-a-text-prompt) with a checked local tokenizer and a dense or adapter checkpoint.
- [Export a trained model](workloads/rotary_train/README.md#export-a-local-model) as a new directory for Goo or Transformers.
- [Train on prompt and completion pairs](workloads/rotary_train/README.md#train-on-prompt-and-completion-pairs) from JSON Lines with loss on the answer tokens.
- [Score held-out completions](workloads/rotary_train/README.md#score-held-out-completions) to rank candidate answers or compare a base model with an adapted checkpoint.
- [Fine-tune transferred weights](workloads/rotary_train/README.md#fine-tune-local-llama-weights) on packed IDs, restart from a checkpoint and export for Python inference.
- [Resume adapter training](workloads/rotary_train/README.md#resume-low-rank-adapter-training) with the original base, then export just the adapter or a merged Llama model.
- [Run the experiment from Goo](workloads/rotary_train/README.md) and resume on either host with the same optimizer and next data shuffle.
- [Stream a collection of files](workloads/rotary_train/README.md#stream-a-collection-of-files) with a bounded shuffle and separate validation data.
- [Use a local tokenizer.json](workloads/rotary_train/README.md#use-a-local-tokenizerjson) to prepare documents or lines for [packed training](workloads/rotary_train/README.md#train-on-packed-token-ids) with 16-bit or 32-bit IDs.
- [Train with compact attention](workloads/rotary_lm/README.md#train-with-compact-attention) and [measure memory](workloads/attention_profile/README.md) on longer padded sequences.
- [Share vocabulary weights](workloads/rotary_lm/README.md#share-vocabulary-weights) to train one matrix for token lookup and prediction.
- [Bound large-vocabulary loss memory](workloads/rotary_train/README.md#bound-output-memory), [skip ignored labels](workloads/rotary_train/README.md#skip-ignored-positions) and [compare projection sizes](workloads/loss_profile/README.md) on CPU or CUDA.
- [Recompute decoder activations](workloads/rotary_train/README.md#recompute-block-activations) and [measure the time and memory trade-off](workloads/loss_profile/README.md#measure-activation-checkpointing) on a deeper model.
- [Stop inside a long epoch](workloads/rotary_train/README.md#stop-at-an-optimizer-update) and continue at the next shuffled batch on either host.
- [Share keys and values across query heads](workloads/rotary_lm/README.md#share-keys-and-values-across-query-heads) to train a decoder with a smaller generation cache.
- [Generate from padded prompts](workloads/rotary_lm/README.md#generate-from-padded-prompts) and measure when caching improves throughput.
- [Continue a prompt from a checkpoint](workloads/rotary_train/README.md#generate-from-saved-weights) with greedy decoding or seeded top-k sampling.
- [Train a byte-level transformer](workloads/byte_lm/README.md) using Goo and PyTorch on CPU or CUDA. Stream [text](workloads/byte_lm/README.md#stream-a-text-file) or [JSON Lines](workloads/byte_lm/README.md#train-from-json-lines) with optional [seeded shuffling](workloads/byte_lm/README.md#shuffle-windows-while-streaming), or try [CUDA graph replay](workloads/byte_lm/README.md#replay-training-on-cuda) with the random sampler.
- [Train on two CPU workers](workloads/byte_lm/README.md#train-on-two-cpu-workers) with different batch sizes, or [resume on separate JSON Lines files](workloads/byte_lm/README.md#restart-on-separate-json-lines-files) from each worker’s next row.
- [Prepare token IDs from bytes](workloads/byte_lm/README.md#prepare-token-ids-from-bytes) and compare the CPU cost of constructing overlapping windows from buffers and lists.
- [Resume a training run](workloads/byte_lm/README.md#resume-training) with the model, optimizer and exact next batch, even partway through a shuffled group.
- [Fine-tune on JSON Lines](workloads/byte_lm/README.md#fine-tune-on-json-lines) with one prompt and completion per record, or [reuse a Python data loader](workloads/byte_lm/README.md#train-on-prompt-and-completion-records).
- [Export a standalone model](workloads/byte_lm/README.md#export-a-standalone-model) with its architecture, weights and saved tokenizer.
- [Generate text or token IDs](workloads/byte_lm/README.md#generate-from-a-checkpoint) using greedy or seeded sampling with a [saved tokenizer](workloads/byte_lm/README.md#save-the-tokenizer-with-the-checkpoint) and an optional [attention cache](workloads/byte_lm/README.md#cache-attention-during-generation).
- [Measure loss and perplexity](workloads/byte_lm/README.md#evaluate-held-out-text) on a separate validation file from Goo or Python.
- [Fit a byte-pair tokenizer](packages/bpe/README.md) in Goo, reuse its vocabulary on held-out bytes and decode predictions from Python.
- [Reuse a Python tokenizer](workloads/byte_lm/README.md#train-on-packed-token-ids) by training on 16-bit or 32-bit token files and choosing a vocabulary size.
- [Inspect dataset manifests](packages/datasets/README.md) on any target and [train on ordered shards](workloads/byte_lm/README.md#train-on-shards) with bounded reads.
- [Check PyTorch tensors](packages/tensors/README.md) for dtype, shape, device and contiguity, then use types such as `Tensor<Int64>` in Goo.
- [Profile a training step](workloads/byte_lm/README.md#profile-a-complete-update) and compare both loss layouts at your vocabulary size.
- [Train a Llama-style decoder](workloads/rotary_lm/README.md#train-with-goo-kernels) with grouped FlashAttention and SwiGLU in Goo. Compare the [training step](examples/llama_step.goo) with local Transformers weights.
- [Use Goo attention in Byte LM](workloads/byte_lm/README.md#train-with-a-goo-attention-kernel) and [compare training with PyTorch](examples/transformer_kernels/README.md#byte-lm-measurements).
- [Write a TileLang kernel](docs/tilelang.md) in Goo and [override it](docs/tilelang.md#override-a-target) for a framework such as CANN or a device such as B200.
- [Numerical kernels](docs/kernels.md) compile Goo functions to CPU loops and NVIDIA PTX. [Reuse Python arrays or NumPy buffers](docs/kernels.md#reuse-a-cpu-output-buffer) on CPU, or use PyTorch tensors for first-order gradients and last-axis sums.
- [Python primitives](docs/primitives.md) shows how to choose `int`, `float`, `complex`, `bytes` and `None`.
- The [language guide](docs/language.md) covers syntax, type rules and executable examples.
- The [target guide](docs/targets.md) describes artifact formats, host interfaces and runtime limits.
- The [compiler guide](docs/compiler.md) explains the implementation and verification commands.
- The [RFC index](rfcs/README.md) tracks design decisions and includes a proposal template.

Use two spaces per indentation level in every language. In Goo, prefer `snake_case` for functions, variables, fields and source filenames, and `PascalCase` for types and enum variants. TypeScript may use `camelCase`. Reserve Python source for tests and samples. See [build and verify](docs/compiler.md#build-and-verify) for test dependencies, native toolchain requirements and checks across interpreter versions.
