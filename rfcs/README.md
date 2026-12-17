# Requests for comments

A Goolang RFC records a design decision where people can discuss the rules, try examples, and find out why the language behaves as it does. This process borrows the split between user guidance and precise semantics from the [Rust RFC process](https://github.com/rust-lang/rfcs) and its [template](https://github.com/rust-lang/rfcs/blob/main/0000-template.md).

## When to write one

Use an RFC for changes to syntax, type rules, observable behavior, package boundaries, target interfaces, or the RFC process itself. Fixes to match an existing rule, internal optimizations, and editorial changes can go directly through ordinary code review.

## Propose and review

1. Check the index for related designs. Copy [0000_template.md](0000_template.md) to `NNNN_short_name.md` with the next unused four-digit number. Keep numbers stable.
2. Add a row below. Use **Draft** while exploring, then **Proposed** when the guide, rules, trade-offs, and verification plan are ready for review.
3. Invite comments on the change through a pull request or a local design discussion. Include a runnable example, a rejected case, and the effects on both targets. Record important objections and revisions in the RFC.
4. The maintainer records a decision and rationale. **Accepted** sets the design direction, **Deferred** records what could reopen the discussion, and **Rejected** preserves the reason for declining. A prototype may accompany a proposal.
5. Use **Implemented** when the rules are available and tested. Link evidence and update this index in the implementation change. This describes observable behavior, independent of a release or formal stabilization.
6. A later incompatible decision gets a new RFC. Link both records, mark the earlier one **Superseded**, and explain migration.

## Index

| RFC | Design | Status |
| --- | --- | --- |
| [0001](0001_package_compilation.md) | Package compilation and declaration order | Implemented, shared scope superseded by [0082](0082_file_modules.md) |
| [0002](0002_language_core.md) | Expressions, data and dispatch | Implemented, pipe syntax superseded by [0083](0083_uniform_calls.md) |
| [0003](0003_targets.md) | One program on two targets | Implemented |
| [0004](0004_generic_data.md) | Generic data and recoverable errors | Implemented |
| [0005](0005_package_tests.md) | Tests as package members | Implemented |
| [0006](0006_public_constants.md) | Public scalar constants | Implemented |
| [0007](0007_union_dispatch.md) | Union conversion and overload selection | Implemented |
| [0008](0008_managed_values.md) | Automatic memory management | Implemented |
| [0009](0009_python_primitives.md) | Python scalar values | Implemented |
| [0010](0010_keyed_collections.md) | Dictionaries and sets | Implemented |
| [0011](0011_ranges_and_buffers.md) | Ranges, byte arrays and views | Implemented |
| [0012](0012_scalar_expansion.md) | Limits for scalar expansion | Implemented |
| [0013](0013_collection_display.md) | Displaying built-in collections | Implemented |
| [0014](0014_contextual_byte_literals.md) | Contextual byte literals | Implemented |
| [0015](0015_destructuring.md) | Destructuring bindings | Implemented |
| [0016](0016_nested_matches.md) | Nested match patterns | Implemented |
| [0017](0017_conditional_bindings.md) | Conditional bindings | Implemented |
| [0018](0018_generic_aliases.md) | Generic type aliases | Implemented |
| [0019](0019_explicit_type_arguments.md) | Explicit type arguments in expressions | Implemented, function references extended by [0105](0105_named_callbacks.md) |
| [0020](0020_local_dependencies.md) | Local package dependencies and imports | Implemented, import scope superseded by [0082](0082_file_modules.md) |
| [0021](0021_text_methods.md) | Text and binary sequence methods | Implemented |
| [0022](0022_interpolation.md) | String interpolation | Implemented |
| [0023](0023_comprehensions.md) | Collection comprehensions | Implemented |
| [0024](0024_value_equality.md) | Structural equality | Implemented |
| [0025](0025_data_display.md) | Displaying records and enum values | Implemented |
| [0026](0026_let_else.md) | Early exits from pattern bindings | Implemented |
| [0027](0027_pattern_alternatives.md) | Pattern alternatives | Implemented |
| [0028](0028_union_context.md) | Context from a union member | Implemented |
| [0029](0029_related_literals.md) | Inferring related data literals | Implemented |
| [0030](0030_enumerate_zip.md) | Enumerating and combining iterables | Implemented |
| [0031](0031_scalar_conversion.md) | Character codes and Unicode scalars | Implemented |
| [0032](0032_case_conversion.md) | Uppercase and lowercase conversion | Implemented |
| [0033](0033_extrema.md) | Selecting minima and maxima | Implemented |
| [0034](0034_stable_sorting.md) | Stable sorting | Implemented |
| [0035](0035_reversed.md) | Reversed traversal | Implemented |
| [0036](0036_direct_queries.md) | Direct queries over traversals | Implemented |
| [0037](0037_typed_reductions.md) | Typed reductions | Implemented |
| [0038](0038_list_patterns.md) | List patterns | Implemented |
| [0039](0039_sequence_windows.md) | Sequence windows and endpoints | Implemented |
| [0040](0040_option_result_defaults.md) | Option and Result defaults | Implemented |
| [0041](0041_outcome_chains.md) | Mapping and chaining Option and Result | Implemented |
| [0042](0042_iterable_search.md) | Searching and projecting iterable values | Implemented |
| [0043](0043_named_arguments.md) | Named function arguments | Implemented |
| [0044](0044_default_parameters.md) | Default parameter values | Implemented |
| [0045](0045_fallible_iteration.md) | Stopping iteration on a missing value or an error | Implemented |
| [0046](0046_callback_context.md) | Partial context for callbacks | Implemented |
| [0047](0047_record_updates.md) | Record updates | Implemented |
| [0048](0048_list_operators.md) | List concatenation and repetition | Implemented |
| [0049](0049_result_context.md) | Inferring type arguments from a call's result | Implemented |
| [0050](0050_lambda_patterns.md) | Destructuring lambda parameters | Implemented |
| [0051](0051_splitting.md) | Splitting lines and extracting fields | Implemented |
| [0052](0052_search_bounds.md) | Search bounds and replacement counts | Implemented |
| [0053](0053_search_patterns.md) | Octet searches and affix tuples | Implemented |
| [0054](0054_character_tests.md) | Character tests for text and binary data | Implemented |
| [0055](0055_case_methods.md) | Checking and changing case | Implemented |
| [0056](0056_associated_functions.md) | Associated functions in `impl` blocks | Implemented, function references extended by [0105](0105_named_callbacks.md) |
| [0057](0057_receiver_methods.md) | Receiver methods on structs and enums | Implemented, call priority superseded by [0083](0083_uniform_calls.md) |
| [0058](0058_bound_methods.md) | Bound method values | Implemented, pipe syntax superseded by [0083](0083_uniform_calls.md), function references extended by [0105](0105_named_callbacks.md) |
| [0059](0059_hexadecimal.md) | Hexadecimal byte conversions | Implemented |
| [0060](0060_integer_bytes.md) | Integer bits and byte order | Implemented |
| [0061](0061_integer_ratios.md) | Real numbers and exact integer ratios | Implemented |
| [0062](0062_hex_floats.md) | Hexadecimal floating-point text | Implemented |
| [0063](0063_integer_bases.md) | Integer bases | Implemented |
| [0064](0064_loop_expressions.md) | Loop expressions and break values | Implemented |
| [0065](0065_loop_labels.md) | Loop labels | Implemented |
| [0066](0066_divmod.md) | Paired quotient and remainder | Implemented |
| [0067](0067_modular_powers.md) | Modular powers | Implemented |
| [0068](0068_padding.md) | Field padding for text and binary data | Implemented |
| [0069](0069_tab_stops.md) | Tab stops in text and binary data | Implemented |
| [0070](0070_condition_chains.md) | Chains of conditional bindings | Implemented |
| [0071](0071_match_guard_bindings.md) | Conditional bindings in match guards | Implemented |
| [0072](0072_at_bindings.md) | Whole-value bindings in patterns | Implemented |
| [0073](0073_integer_range_patterns.md) | Integer range patterns | Implemented |
| [0074](0074_round.md) | Decimal rounding with ties to even | Implemented |
| [0075](0075_identifier_tests.md) | Unicode identifier checks on strings | Implemented |
| [0076](0076_step_by.md) | Sampling an iterable with `step_by` | Implemented |
| [0077](0077_field_formats.md) | Text and integer formats in interpolated strings | Implemented |
| [0078](0078_real_formats.md) | Real number formats in interpolated strings | Implemented |
| [0079](0079_complex_formats.md) | Complex numbers in interpolated strings | Implemented |
| [0080](0080_indexed_updates.md) | Indexed updates on mutable locals | Implemented |
| [0081](0081_shift_power_assignments.md) | Shift and power assignments | Implemented |
| [0082](0082_file_modules.md) | File modules and lexical imports | Implemented |
| [0083](0083_uniform_calls.md) | Uniform calls and lexical lookup | Implemented |
| [0084](0084_slice_assignment.md) | Slice assignment on lists and byte arrays | Implemented |
| [0085](0085_value_search.md) | Counting and locating equal items | Implemented |
| [0086](0086_block_imports.md) | Imports inside blocks | Implemented |
| [0087](0087_translation_tables.md) | Translation tables for text and bytes | Implemented |
| [0088](0088_get_default.md) | Supplying a fallback to `get` | Implemented |
| [0089](0089_module_aliases.md) | Qualified names for imported files | Implemented |
| [0090](0090_dict_fromkeys.md) | A dictionary from keys and a shared value | Implemented |
| [0091](0091_dictionary_projections.md) | Type inference and traversal for dictionary projections | Implemented |
| [0092](0092_set_relations.md) | Set relationships with iterable inputs | Implemented |
| [0093](0093_keyed_operators.md) | Type context for set and dictionary operators | Implemented |
| [0094](0094_binary_operators.md) | Byte literals and binary view operands | Implemented |
| [0095](0095_nominal_type_order.md) | Union tags across file modules | Implemented |
| [0096](0096_append_context.md) | Context for append and with_byte | Implemented |
| [0097](0097_extend.md) | Extending lists and byte arrays | Implemented |
| [0098](0098_checked_octets.md) | Checked integer inputs for bytes | Implemented |
| [0099](0099_argument_context.md) | Type context from later call arguments | Implemented |
| [0100](0100_iterable_join.md) | Joining text and binary iterables | Implemented |
| [0101](0101_binary_result_context.md) | Byte-array context for binary transformations | Implemented |
| [0102](0102_shared_parameter_types.md) | Shared parameter types in overloaded calls | Implemented |
| [0103](0103_named_reexports.md) | Explicit public re-exports | Implemented |
| [0104](0104_public_overloads.md) | Public overload groups | Implemented |
| [0105](0105_named_callbacks.md) | Named callbacks from expected types | Implemented |
| [0106](0106_literal_selection.md) | Result types for literal indexes and tuple fields | Proposed |
