# Requests for comments

A Goolang RFC records a design decision where people can discuss the rules, try examples, and find out why the language behaves as it does. This process borrows the split between user guidance and precise semantics from the [Rust RFC process](https://github.com/rust-lang/rfcs) and its [template](https://github.com/rust-lang/rfcs/blob/main/0000-template.md).

## When to write one

Use an RFC for changes to syntax, type rules, observable behavior, package boundaries, target interfaces, or the RFC process itself. Fixes to match an existing rule, internal optimizations, and editorial changes can go directly through ordinary code review.

While the standard library is unstable, add or change individual APIs with tests and guide updates in the same change. A separate RFC is optional for those edits. Use an RFC for a new standard module, a change to module boundaries, or a change to the language or backend contract.

## Revising a language feature

During early development, Goo can make breaking changes without a compatibility period. When a new spelling replaces an old one, remove the old form and update the compiler, tests, examples and guides together.

You can revise an **Implemented** RFC in place. Keep its number, update the guide and rules, and record the decision and evidence. Git history preserves earlier versions.

Use a new RFC for a distinct design. If it replaces a previous design, link both records and mark the obsolete RFC or rule **Superseded**.

## Propose and review

1. Check the index for related designs. For a new RFC, copy [0000-template.md](0000-template.md) to `NNNN-short-name.md` with the next unused four-digit number. Keep numbers stable.
2. Add a row below. Use **Draft** while exploring, then **Proposed** when the guide, rules, trade-offs, and verification plan are ready for review.
3. Invite comments on the change through a pull request or a local design discussion. Include a runnable example, a rejected case, and the effects on both targets. Record important objections and revisions in the RFC.
4. The maintainer records a decision and rationale. **Accepted** sets the design direction, **Deferred** records what could reopen the discussion, and **Rejected** preserves the reason for declining. A prototype may accompany a proposal.
5. Use **Implemented** when the rules are available and tested. Link evidence and update this index in the implementation change. This describes observable behavior, independent of a release or formal stabilization.

## Index

| RFC | Design | Status |
| --- | --- | --- |
| [0001](0001-package-compilation.md) | Package compilation and declaration order | Implemented, shared scope superseded by [0082](0082-file-modules.md) |
| [0002](0002-language-core.md) | Expressions, data and dispatch | Implemented, pipe syntax superseded by [0083](0083-uniform-calls.md) |
| [0003](0003-targets.md) | One program on two targets | Implemented, extended by [0315](0315-function-targets.md) |
| [0004](0004-generic-data.md) | Generic data and recoverable errors | Implemented, extended by [0139](0139-type-parameter-defaults.md) |
| [0005](0005-package-tests.md) | Tests as package members | Implemented |
| [0006](0006-public-constants.md) | Public scalar constants | Implemented |
| [0007](0007-union-dispatch.md) | Union conversion and overload selection | Implemented |
| [0008](0008-managed-values.md) | Automatic memory management | Implemented |
| [0009](0009-python-primitives.md) | Python scalar values | Implemented |
| [0010](0010-keyed-collections.md) | Dictionaries and sets | Implemented, extended by [0294](0294-type-requirements.md) |
| [0011](0011-ranges-and-buffers.md) | Ranges, byte arrays and views | Implemented |
| [0012](0012-scalar-expansion.md) | Limits for scalar expansion | Implemented |
| [0013](0013-collection-display.md) | Displaying built-in collections | Implemented |
| [0014](0014-contextual-byte-literals.md) | Contextual byte literals | Implemented |
| [0015](0015-destructuring.md) | Destructuring bindings | Implemented, extended by [0138](0138-exhaustive-bindings.md) |
| [0016](0016-nested-matches.md) | Nested match patterns | Implemented |
| [0017](0017-conditional-bindings.md) | Conditional bindings | Implemented |
| [0018](0018-generic-aliases.md) | Generic type aliases | Implemented, extended by [0139](0139-type-parameter-defaults.md) and [0294](0294-type-requirements.md) |
| [0019](0019-explicit-type-arguments.md) | Explicit type arguments in expressions | Implemented, function references extended by [0105](0105-named-callbacks.md) and placeholders by [0137](0137-type-argument-placeholders.md), defaults by [0139](0139-type-parameter-defaults.md) |
| [0020](0020-local-dependencies.md) | Local package dependencies and imports | Implemented, import scope superseded by [0082](0082-file-modules.md) |
| [0021](0021-text-methods.md) | Text and binary sequence methods | Implemented |
| [0022](0022-interpolation.md) | String interpolation | Implemented |
| [0023](0023-comprehensions.md) | Collection comprehensions | Implemented |
| [0024](0024-value-equality.md) | Structural equality | Implemented, extended by [0154](0154-operator-protocols.md) |
| [0025](0025-data-display.md) | Displaying records and enum values | Implemented |
| [0026](0026-let-else.md) | Early exits from pattern bindings | Implemented |
| [0027](0027-pattern-alternatives.md) | Pattern alternatives | Implemented, extended by [0138](0138-exhaustive-bindings.md) |
| [0028](0028-union-context.md) | Context from a union member | Implemented |
| [0029](0029-related-literals.md) | Inferring related data literals | Implemented |
| [0030](0030-enumerate-zip.md) | Enumerating and combining iterables | Implemented |
| [0031](0031-scalar-conversion.md) | Character codes and Unicode scalars | Implemented |
| [0032](0032-case-conversion.md) | Uppercase and lowercase conversion | Implemented |
| [0033](0033-extrema.md) | Selecting minima and maxima | Implemented |
| [0034](0034-stable-sorting.md) | Stable sorting | Implemented |
| [0035](0035-reversed.md) | Reversed traversal | Implemented |
| [0036](0036-direct-queries.md) | Direct queries over traversals | Implemented |
| [0037](0037-typed-reductions.md) | Typed reductions | Implemented, tuple truth superseded by [0127](0127-tuple-truth.md) |
| [0038](0038-list-patterns.md) | List patterns | Implemented |
| [0039](0039-sequence-windows.md) | Sequence windows and endpoints | Implemented |
| [0040](0040-option-result-defaults.md) | Option and Result defaults | Implemented |
| [0041](0041-outcome-chains.md) | Mapping and chaining Option and Result | Implemented |
| [0042](0042-iterable-search.md) | Searching and projecting iterable values | Implemented |
| [0043](0043-named-arguments.md) | Named function arguments | Implemented |
| [0044](0044-default-parameters.md) | Default parameter values | Implemented |
| [0045](0045-fallible-iteration.md) | Stopping iteration on a missing value or an error | Implemented |
| [0046](0046-callback-context.md) | Partial context for callbacks | Implemented |
| [0047](0047-record-updates.md) | Record updates | Implemented |
| [0048](0048-list-operators.md) | List concatenation and repetition | Implemented |
| [0049](0049-result-context.md) | Inferring type arguments from a call's result | Implemented |
| [0050](0050-lambda-patterns.md) | Destructuring lambda parameters | Implemented, extended by [0138](0138-exhaustive-bindings.md) |
| [0051](0051-splitting.md) | Splitting lines and extracting fields | Implemented |
| [0052](0052-search-bounds.md) | Search bounds and replacement counts | Implemented |
| [0053](0053-search-patterns.md) | Octet searches and affix tuples | Implemented |
| [0054](0054-character-tests.md) | Character tests for text and binary data | Implemented |
| [0055](0055-case-methods.md) | Checking and changing case | Implemented |
| [0056](0056-associated-functions.md) | Associated functions in `impl` blocks | Implemented, function references extended by [0105](0105-named-callbacks.md) |
| [0057](0057-receiver-methods.md) | Receiver methods on structs and enums | Implemented, call priority superseded by [0083](0083-uniform-calls.md) |
| [0058](0058-bound-methods.md) | Bound method values | Implemented, pipe syntax superseded by [0083](0083-uniform-calls.md), function references extended by [0105](0105-named-callbacks.md) |
| [0059](0059-hexadecimal.md) | Hexadecimal byte conversions | Implemented, callbacks extended by [0112](0112-qualified-callbacks.md) |
| [0060](0060-integer-bytes.md) | Integer bits and byte order | Implemented |
| [0061](0061-integer-ratios.md) | Real numbers and exact integer ratios | Implemented |
| [0062](0062-hex-floats.md) | Hexadecimal floating-point text | Implemented |
| [0063](0063-integer-bases.md) | Integer bases | Implemented |
| [0064](0064-loop-expressions.md) | Loop expressions and break values | Implemented |
| [0065](0065-loop-labels.md) | Loop labels | Implemented |
| [0066](0066-divmod.md) | Paired quotient and remainder | Implemented |
| [0067](0067-modular-powers.md) | Modular powers | Implemented |
| [0068](0068-padding.md) | Field padding for text and binary data | Implemented |
| [0069](0069-tab-stops.md) | Tab stops in text and binary data | Implemented |
| [0070](0070-condition-chains.md) | Chains of conditional bindings | Implemented |
| [0071](0071-match-guard-bindings.md) | Conditional bindings in match guards | Implemented |
| [0072](0072-at-bindings.md) | Whole-value bindings in patterns | Implemented |
| [0073](0073-integer-range-patterns.md) | Integer range patterns | Implemented |
| [0074](0074-round.md) | Decimal rounding with ties to even | Implemented |
| [0075](0075-identifier-tests.md) | Unicode identifier checks on strings | Implemented |
| [0076](0076-step-by.md) | Sampling an iterable with `step_by` | Implemented |
| [0077](0077-field-formats.md) | Text and integer formats in interpolated strings | Implemented |
| [0078](0078-real-formats.md) | Real number formats in interpolated strings | Implemented |
| [0079](0079-complex-formats.md) | Complex numbers in interpolated strings | Implemented |
| [0080](0080-indexed-updates.md) | Indexed updates on mutable locals | Implemented |
| [0081](0081-shift-power-assignments.md) | Shift and power assignments | Implemented |
| [0082](0082-file-modules.md) | File modules and lexical imports | Implemented |
| [0083](0083-uniform-calls.md) | Uniform calls and lexical lookup | Implemented |
| [0084](0084-slice-assignment.md) | Slice assignment on lists and byte arrays | Implemented |
| [0085](0085-value-search.md) | Counting and locating equal items | Implemented |
| [0086](0086-block-imports.md) | Imports inside blocks | Implemented |
| [0087](0087-translation-tables.md) | Translation tables for text and bytes | Implemented |
| [0088](0088-get-default.md) | Supplying a fallback to `get` | Implemented |
| [0089](0089-module-aliases.md) | Qualified names for imported files | Implemented |
| [0090](0090-dict-fromkeys.md) | A dictionary from keys and a shared value | Implemented, callbacks extended by [0112](0112-qualified-callbacks.md) |
| [0091](0091-dictionary-projections.md) | Type inference and traversal for dictionary projections | Implemented |
| [0092](0092-set-relations.md) | Set relationships with iterable inputs | Implemented |
| [0093](0093-keyed-operators.md) | Type context for set and dictionary operators | Implemented |
| [0094](0094-binary-operators.md) | Byte literals and binary view operands | Implemented |
| [0095](0095-nominal-type-order.md) | Union tags across file modules | Implemented |
| [0096](0096-append-context.md) | Context for append and with_byte | Implemented |
| [0097](0097-extend.md) | Extending lists and byte arrays | Implemented |
| [0098](0098-checked-octets.md) | Checked integer inputs for bytes | Implemented |
| [0099](0099-argument-context.md) | Type context from later call arguments | Implemented |
| [0100](0100-iterable-join.md) | Joining text and binary iterables | Implemented |
| [0101](0101-binary-result-context.md) | Byte-array context for binary transformations | Implemented |
| [0102](0102-shared-parameter-types.md) | Shared parameter types in overloaded calls | Implemented |
| [0103](0103-named-reexports.md) | Explicit public re-exports | Implemented |
| [0104](0104-public-overloads.md) | Public overload groups | Implemented |
| [0105](0105-named-callbacks.md) | Named callbacks from expected types | Implemented |
| [0106](0106-literal-selection.md) | Result types for literal indexes and tuple fields | Implemented |
| [0107](0107-dictionary-lookups.md) | Type context for dictionary lookups | Implemented |
| [0108](0108-ascii-display.md) | ASCII representations | Implemented |
| [0109](0109-interpolation-labels.md) | Expression labels in interpolation | Implemented |
| [0110](0110-inclusive-slices.md) | Inclusive slice bounds | Implemented |
| [0111](0111-prelude-callbacks.md) | Prelude functions as callbacks | Implemented, qualified references added by [0112](0112-qualified-callbacks.md) |
| [0112](0112-qualified-callbacks.md) | Qualified built-ins as callbacks | Implemented |
| [0113](0113-range-expressions.md) | Bounded ranges as values | Implemented |
| [0114](0114-tuple-sequences.md) | Tuples as typed sequences | Implemented, tuple truth superseded by [0127](0127-tuple-truth.md) |
| [0115](0115-format-calls.md) | Checked format calls | Implemented |
| [0116](0116-sequence-insert.md) | Inserting a list item or byte | Implemented |
| [0117](0117-tuple-concatenation.md) | Concatenating tuples | Implemented |
| [0118](0118-keyed-updates.md) | Types for dictionary and set updates | Implemented |
| [0119](0119-sequence-remove.md) | Removing a list item or byte | Implemented |
| [0120](0120-tuple-repetition.md) | Repeating a tuple | Implemented |
| [0121](0121-tuple-rest-patterns.md) | Tuple rest patterns | Implemented |
| [0122](0122-reduce.md) | Reduction from the first item | Implemented |
| [0123](0123-scan.md) | Running accumulators | Implemented |
| [0124](0124-predicate-windows.md) | Taking and dropping a leading run | Implemented |
| [0125](0125-tuple-arguments.md) | Tuple arguments | Implemented |
| [0126](0126-pairwise.md) | Adjacent pairs | Implemented |
| [0127](0127-tuple-truth.md) | Tuple truth | Implemented |
| [0128](0128-unzip.md) | Collecting tuple columns | Implemented |
| [0129](0129-flatten.md) | Flattening one level of iterables | Implemented |
| [0130](0130-literal-exits.md) | Type evidence across exits in literals | Implemented |
| [0131](0131-loop-sources.md) | User-defined loop sources | Implemented, extended by [0151](0151-protocol-methods.md) and [0156](0156-lazy-iteration.md) |
| [0132](0132-parameter-patterns.md) | Patterns in function parameters | Implemented, extended by [0138](0138-exhaustive-bindings.md) |
| [0133](0133-lambda-results.md) | Declared lambda results | Implemented |
| [0134](0134-contextual-callbacks.md) | Contextual callback parameters | Implemented, result inference extended by [0135](0135-callback-result-inference.md) |
| [0135](0135-callback-result-inference.md) | Inferring results from contextual callbacks | Implemented, lambda inputs extended by [0136](0136-contextual-lambda-inputs.md) |
| [0136](0136-contextual-lambda-inputs.md) | Inferring lambda inputs from contextual callbacks | Implemented |
| [0137](0137-type-argument-placeholders.md) | Type argument placeholders | Implemented, extended by [0139](0139-type-parameter-defaults.md) and [0294](0294-type-requirements.md) |
| [0138](0138-exhaustive-bindings.md) | Exhaustive binding patterns | Implemented |
| [0139](0139-type-parameter-defaults.md) | Default type parameters | Implemented |
| [0140](0140-standard-library.md) | A portable standard library written in Goo | Implemented, extended by [0153](0153-logging-macros.md) and [0297](0297-standard-namespace.md) |
| [0141](0141-python-imports.md) | Calling Python from Goo | Implemented, extended by [0143](0143-native-python.md) |
| [0142](0142-native-aot.md) | Native ahead-of-time compilation | Implemented |
| [0143](0143-native-python.md) | Opting in to Python from a native application | Implemented, extended by [0144](0144-python-extensions.md) |
| [0144](0144-python-extensions.md) | Importable native Python extensions | Implemented, extended by [0145](0145-numerical-kernels.md) and [0278](0278-python-callable-parameters.md) |
| [0145](0145-numerical-kernels.md) | Elementwise CPU and CUDA kernels | Implemented, extended by [0146](0146-kernel-gradients.md) |
| [0146](0146-kernel-gradients.md) | Differentiable elementwise kernels | Implemented, extended by [0147](0147-kernel-sums.md) |
| [0147](0147-kernel-sums.md) | Last-axis kernel sums | Implemented |
| [0148](0148-python-contexts.md) | Python context managers | Implemented, extended by [0150](0150-core-context-managers.md) |
| [0149](0149-python-member-names.md) | Python names that coincide with Goo keywords | Implemented |
| [0150](0150-core-context-managers.md) | Context managers written in Goo | Implemented, extended by [0151](0151-protocol-methods.md) |
| [0151](0151-protocol-methods.md) | Protocol methods | Implemented, extended by [0154](0154-operator-protocols.md) and [0156](0156-lazy-iteration.md) |
| [0152](0152-compile-time-macros.md) | Compile-time expression and declaration macros | Implemented |
| [0153](0153-logging-macros.md) | Tracing calls and inspecting values | Implemented |
| [0154](0154-operator-protocols.md) | Operator protocols and computed properties | Implemented, extended by [0293](0293-interface-protocols.md) |
| [0155](0155-streaming-training.md) | Streaming training batches | Implemented, byte overloads added by [0168](0168-byte-windows.md) |
| [0156](0156-lazy-iteration.md) | Lazy iteration | Implemented |
| [0157](0157-lexical-paths.md) | Lexical paths | Implemented |
| [0158](0158-process-inputs.md) | Process arguments and environment | Implemented |
| [0159](0159-file-io.md) | Bounded file I/O | Implemented |
| [0160](0160-json.md) | JSON values and documents | Implemented |
| [0161](0161-streaming-lines.md) | Streaming text and JSON Lines | Implemented |
| [0162](0162-jsonl-training.md) | Training from JSON Lines | Implemented |
| [0163](0163-seeded-random.md) | Reproducible random sampling | Implemented |
| [0164](0164-shuffled-training.md) | Shuffled training with bounded memory | Implemented |
| [0165](0165-typed-python-bindings.md) | Typed Python function bindings | Implemented, extended by [0166](0166-python-results.md) |
| [0166](0166-python-results.md) | Recoverable Python calls | Implemented |
| [0167](0167-python-callbacks.md) | Goo callbacks for Python | Implemented |
| [0168](0168-byte-windows.md) | Packed byte windows for training | Implemented |
| [0169](0169-python-kernel-buffers.md) | Writable output buffers for Python kernels | Implemented |
| [0170](0170-checked-tensors.md) | Checked PyTorch tensors in Goo | Implemented |
| [0171](0171-training-state.md) | Restartable training | Implemented |
| [0172](0172-held-out-evaluation.md) | Held-out evaluation | Implemented |
| [0173](0173-ordered-shards.md) | Ordered dataset shards | Implemented |
| [0174](0174-packed-token-ids.md) | Packed token IDs and configurable vocabularies | Implemented |
| [0175](0175-token-loss-layout.md) | Contiguous rows for token loss | Implemented |
| [0176](0176-python-wheels.md) | Installable Python modules | Implemented |
| [0177](0177-lazy-flat-map.md) | Lazy `flat_map` | Implemented |
| [0178](0178-tensor-kernel-outputs.md) | Reusable PyTorch kernel outputs | Implemented |
| [0179](0179-python-package-metadata.md) | Python wheel metadata in Goo packages | Implemented |
| [0180](0180-transformer-dimensions.md) | Configurable transformer dimensions | Implemented |
| [0181](0181-training-windows.md) | Training context and batch size | Implemented |
| [0182](0182-gradient-accumulation.md) | Gradient accumulation within a training batch | Implemented |
| [0183](0183-python-keyword-arguments.md) | Python keyword arguments for Goo exports | Implemented |
| [0184](0184-python-default-arguments.md) | Opt-in Goo defaults for Python calls | Implemented |
| [0185](0185-learning-rate-schedules.md) | Learning rates for restartable training | Implemented |
| [0186](0186-token-generation.md) | Generate tokens from a trained model | Implemented |
| [0187](0187-python-result-errors.md) | Expose Goo Result errors to Python | Implemented, automatic for outer results under [0302](0302-python-result-propagation.md) |
| [0188](0188-byte-pair-encoding.md) | Portable byte-pair encoding | Implemented |
| [0189](0189-python-sequence-inputs.md) | Check typed Python sequence inputs | Implemented, string dictionary checks superseded by [0199](0199-python-dictionaries.md) |
| [0190](0190-streaming-byte-pairs.md) | Streaming byte-pair encoding | Implemented |
| [0191](0191-tied-embeddings.md) | Shared token embeddings | Implemented |
| [0192](0192-checkpoint-vocabulary.md) | Checkpoint vocabulary for text generation | Implemented |
| [0193](0193-gradient-norm-clipping.md) | Clip the global gradient norm | Implemented |
| [0194](0194-python-sequence-results.md) | Checked Python list and tuple results | Implemented, string dictionaries added by [0199](0199-python-dictionaries.md) |
| [0195](0195-best-validation-state.md) | Select a checkpoint by validation loss | Implemented |
| [0196](0196-python-batch-callbacks.md) | Typed batches and errors in Python callbacks | Implemented, string dictionaries added by [0199](0199-python-dictionaries.md) |
| [0197](0197-causal-batches.md) | Variable-length batches for a causal language model | Implemented |
| [0198](0198-activation-checkpointing.md) | Recompute transformer layers during backward | Implemented |
| [0199](0199-python-dictionaries.md) | Typed string dictionaries at the Python boundary | Implemented, hosted dictionary identity revised by [0305](0305-shared-python-dictionaries.md) |
| [0200](0200-prompt-completion-records.md) | Tokenize prompt and completion records for training | Implemented |
| [0201](0201-standalone-models.md) | Standalone model export | Implemented |
| [0202](0202-supervised-fine-tuning.md) | Supervised fine-tuning from JSON Lines | Implemented |
| [0203](0203-completion-evaluation.md) | Evaluate completion predictions on held-out records | Implemented |
| [0204](0204-python-object-assignment.md) | Assign Python attributes and items | Implemented |
| [0205](0205-python-iteration.md) | Iterate over Python objects | Implemented |
| [0206](0206-fine-tuning-epoch-selection.md) | Select a fine-tuning epoch by validation loss | Implemented |
| [0207](0207-python-arithmetic.md) | Arithmetic with Python objects | Implemented |
| [0208](0208-low-rank-fine-tuning.md) | Low-rank fine-tuning of frozen transformers | Implemented |
| [0209](0209-python-slices.md) | Python slices and multiple axes | Implemented |
| [0210](0210-adapter-files.md) | Compact adapter files | Implemented |
| [0211](0211-python-unpacking.md) | Unpack Python iterables in bindings | Implemented |
| [0212](0212-causal-attention.md) | Causal scaled dot product attention | Implemented |
| [0213](0213-python-call-expansion.md) | Expand arguments in Python calls | Implemented |
| [0214](0214-data-parallel-training.md) | Token-weighted data parallel training | Implemented |
| [0215](0215-generation-cache.md) | Reuse attention keys and values during generation | Implemented |
| [0216](0216-parallel-record-restart.md) | Restart data parallel training on JSON Lines shards | Implemented |
| [0217](0217-python-comparisons.md) | Rich comparisons with Python objects | Implemented |
| [0218](0218-python-training-epoch.md) | Train a Python model for one epoch in Goo | Implemented |
| [0219](0219-python-keyword-callbacks.md) | Python keyword arguments for Goo callbacks | Implemented |
| [0220](0220-rotary-decoder.md) | A rotary decoder written in Goo | Implemented |
| [0221](0221-deterministic-training.md) | Opt into deterministic training | Implemented |
| [0222](0222-rotary-training-command.md) | Train a rotary decoder from a Goo command | Implemented |
| [0223](0223-rotary-generation.md) | Batched rotary generation with cached attention | Implemented |
| [0224](0224-multiple-context-managers.md) | Several managers in one with header | Implemented |
| [0225](0225-rotary-sampling.md) | Sample continuations from saved rotary checkpoints | Implemented |
| [0226](0226-rotary-streaming.md) | Stream rotary training windows across files | Implemented |
| [0227](0227-rotary-update-restarts.md) | Restart rotary training inside an epoch | Implemented |
| [0228](0228-rotary-token-ids.md) | Train a rotary decoder on packed token IDs | Implemented |
| [0229](0229-compact-rotary-attention.md) | Compact padded sequences for rotary attention | Implemented |
| [0230](0230-python-membership.md) | Membership with Python objects | Implemented |
| [0231](0231-python-identity.md) | Python identity and negated type tests | Implemented |
| [0232](0232-short-circuit-narrowing.md) | Union narrowing in short-circuit expressions | Implemented |
| [0233](0233-chunked-projection-loss.md) | Chunked output projection and loss | Implemented |
| [0234](0234-grouped-query-attention.md) | Grouped-query attention for the rotary decoder | Implemented |
| [0235](0235-python-rest-bindings.md) | Tuple rest bindings for Python iterables | Implemented |
| [0236](0236-activation-checkpointing.md) | Activation checkpointing for the rotary decoder | Implemented |
| [0237](0237-rotary-weight-tying.md) | Tied vocabulary weights for the rotary decoder | Implemented |
| [0238](0238-python-callback-defaults.md) | Explicit defaults for Python keyword callbacks | Implemented |
| [0239](0239-llama-weight-transfer.md) | Transfer weights between Python and Goo rotary decoders | Implemented |
| [0240](0240-parallel-causal-epoch.md) | Train a causal epoch on uneven worker inputs | Implemented |
| [0241](0241-rotary-fine-tuning.md) | Fine-tune transferred weights with the rotary command | Implemented |
| [0242](0242-python-identity-expressions.md) | Computed Python identity references | Implemented |
| [0243](0243-rotary-low-rank-adapters.md) | Train low-rank adapters on a rotary decoder | Implemented |
| [0244](0244-rotary-adapter-state.md) | Save rotary adapters separately from their base | Implemented |
| [0245](0245-rotary-adapter-training.md) | Resume adapter training from the rotary command | Implemented |
| [0246](0246-local-llama-directories.md) | Load a local Llama safetensors directory | Implemented |
| [0247](0247-llama-directory-export.md) | Export a local Llama decoder directory | Implemented |
| [0248](0248-python-attempt.md) | Handle Python exceptions in a Goo operation | Implemented |
| [0249](0249-local-tokenizer-inputs.md) | Prepare training IDs with a local tokenizer | Implemented |
| [0250](0250-rotary-text-generation.md) | Continue a text prompt with a local tokenizer | Implemented |
| [0251](0251-rotary-completion-training.md) | Train a rotary decoder on prompt and completion pairs | Implemented |
| [0252](0252-project-scored-positions.md) | Project only scored token positions | Implemented |
| [0253](0253-score-completions.md) | Score held-out completions | Implemented |
| [0254](0254-initial-rotary-checkpoint.md) | Save a rotary model before the first update | Deferred |
| [0255](0255-postfix-type-ascription.md) | Check a value with `$Type` and convert it with `.as::<Type>()` | Implemented |
| [0256](0256-python-class-types.md) | Use imported Python classes as checked Goo types | Implemented |
| [0257](0257-python-call-signatures.md) | Infer Python calls from `#[pyi]` declarations | Implemented |
| [0258](0258-python-callable-ascription.md) | Check a saved Python callable with a Goo function type | Implemented |
| [0259](0259-python-type-sources.md) | Infer Python calls from stubs and annotated modules | Implemented |
| [0260](0260-python-inherited-methods.md) | Infer inherited Python methods and bind `Self` to the receiver | Implemented |
| [0261](0261-python-attribute-reads.md) | Infer Python attribute and property reads | Implemented |
| [0262](0262-python-overloads.md) | Infer calls from Python overloads | Implemented |
| [0263](0263-python-union-types.md) | Check Python optionals and unions | Implemented |
| [0264](0264-byte-predictor-migration.md) | Move the existing byte predictor into Goo | Implemented |
| [0265](0265-python-attribute-signatures.md) | Declare Python attribute reads in `#[pyi]` | Implemented |
| [0266](0266-named-python-views.md) | Describe distinct Python objects with named views | Implemented |
| [0267](0267-byte-predictor-view.md) | Expose the byte predictor to Goo callers | Implemented |
| [0268](0268-python-constructed-fields.md) | Infer Python fields initialized with a class call | Implemented |
| [0269](0269-python-item-reads.md) | Check Python item reads | Implemented |
| [0270](0270-python-iterator-items.md) | Keep Python iterator items typed and lazy | Implemented |
| [0271](0271-python-typed-dicts.md) | Read Python TypedDict fields by name | Implemented |
| [0272](0272-python-typed-dict-get.md) | Infer TypedDict.get results | Implemented |
| [0273](0273-python-iterable-items.md) | Accept Python iterables of known items | Implemented |
| [0274](0274-python-cursor-calls.md) | Keep Python item types through iter and next | Implemented |
| [0275](0275-python-enumerate-zip.md) | Preserve Python items through enumerate and zip | Implemented |
| [0276](0276-causal-epoch-parameters.md) | Keep PyTorch parameters and optional gradients typed during an epoch | Implemented |
| [0277](0277-python-metaclass-stubs.md) | Resolve inherited Python members through plain metaclass stubs and scalar re-exports | Implemented |
| [0278](0278-python-callable-parameters.md) | Accept Python callables in exported Goo function parameters | Implemented |
| [0279](0279-python-optional-callbacks.md) | Accept optional Python callbacks on Goo exports | Implemented |
| [0280](0280-causal-epoch-reporters.md) | Check the reporters used by a causal epoch | Implemented |
| [0281](0281-python-literal-key-signatures.md) | Declare literal Python keys in Goo interfaces | Implemented |
| [0282](0282-causal-epoch-reports.md) | Carry typed epoch reports into rotary training | Implemented |
| [0283](0283-optimizer-parameter-identity.md) | Keep checked model parameters in Python optimizer order | Implemented |
| [0284](0284-unannotated-python-functions.md) | Unannotated parameters in Python functions | Implemented |
| [0285](0285-python-mapping-reads.md) | Read live Python mappings by key | Implemented |
| [0286](0286-python-instance-methods.md) | Use a Goo export as a Python instance method | Implemented |
| [0287](0287-byte-predictor-forward.md) | Move BytePredictor.forward independently | Implemented |
| [0288](0288-python-stub-output.md) | Generate Python stubs from Goo exports | Implemented |
| [0289](0289-python-assigned-methods.md) | Infer methods assigned on a Python class | Implemented |
| [0290](0290-python-sequence-reads.md) | Read a typed Python sequence in place | Implemented |
| [0291](0291-structural-interfaces.md) | Structural interfaces | Implemented, extended by [0292](0292-interface-bounds.md) and [0293](0293-interface-protocols.md) |
| [0292](0292-interface-bounds.md) | Interface bounds on function type parameters | Implemented |
| [0293](0293-interface-protocols.md) | Length and indexing through structural interfaces | Implemented |
| [0294](0294-type-requirements.md) | Inferred type requirements | Implemented |
| [0295](0295-python-i32-addition.md) | Automatic i32 addition on CPython | Implemented |
| [0296](0296-typed-hir.md) | Typed high-level intermediate representation | Implemented |
| [0297](0297-standard-namespace.md) | The standard namespace and explicit calls | Implemented |
| [0298](0298-nullable-values.md) | Nullable values and safe navigation | Implemented |
| [0299](0299-failure-propagation.md) | Failure propagation and Result returns | Implemented |
| [0300](0300-transparent-enums.md) | Transparent enums | Implemented |
| [0301](0301-context-outcomes.md) | Context managers that handle failures | Implemented |
| [0302](0302-python-result-propagation.md) | Result propagation on CPython | Implemented |
| [0303](0303-ssa-mir.md) | Typed SSA control flow | Implemented |
| [0304](0304-runtime-exceptions.md) | Capturing runtime exceptions | Implemented |
| [0305](0305-shared-python-dictionaries.md) | Sharing Goo dictionaries with Python | Implemented |
| [0306](0306-live-python-containers.md) | Live Python lists, dictionaries and sets | Implemented |
| [0307](0307-multiple-dispatch.md) | Multiple dispatch on values | Implemented |
| [0308](0308-python-container-literals.md) | Fresh containers in Python arguments | Implemented |
| [0309](0309-numpy-polars-bindings.md) | Reusable NumPy and Polars bindings | Implemented |
| [0310](0310-native-bindings.md) | Calling native libraries from Goo | Implemented, extended by [0311](0311-native-objects.md) |
| [0311](0311-native-objects.md) | Managed native objects | Implemented |
| [0312](0312-standalone-scientific-packages.md) | Standalone array and data frame packages | Implemented |
| [0313](0313-tilelang-kernels.md) | Explicit kernel schedules through TileLang | Implemented |
| [0314](0314-block-kernels.md) | Multidimensional TileLang kernels | Implemented |
| [0315](0315-function-targets.md) | Function targets in a Python module | Implemented |
| [0316](0316-tile-parameters.md) | Constant tile parameters and schedule selection | Implemented |
| [0317](0317-pipeline-bounds.md) | Per-block pipeline bounds | Implemented |
| [0318](0318-python-classes.md) | Define a Python subclass in Goo | Implemented |
| [0319](0319-typed-tile-buffers.md) | Typed tile buffers and intrinsic effects | Implemented |
| [0320](0320-python-static-methods.md) | Static methods and decorators on Python subclasses | Implemented |
