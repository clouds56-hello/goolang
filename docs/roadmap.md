# Python migration and training roadmap

Goo’s first priority is to help teams improve an existing Python
project one component at a time. Keep Python callers and tests working
as each component moves to Goo. CPython can remain part of the deployed
application.

Judge the migration by the code the team has to maintain, too. Can it
use a library’s objects and callbacks directly? Look for unnecessary
copies, repeated type declarations and wrappers that translate exceptions.

For example, the [training loop](../workloads/causal_epoch/README.md)
runs with a Python model, data loader and optimizer. The
[same client](../tests/causal_epoch.py) runs a Python reference and
Goo on the same batches and compares gradients, updated weights,
optimizer state and validation results.

When Python compatibility and standalone deployment compete for design
time, prioritize the Python use case. Keep existing native and WebAssembly
builds working. Revisit broader standalone language goals after we have
more experience migrating Python projects.

## What comes next

Evaluate the boundary between Goo interfaces and Python callers.
Today, a Goo helper can require a `Model` or `Sequence<T>`, while its
public Python wrapper accepts a dynamic object. Try describing those
operations to Python tooling without asking callers to subclass,
register or copy a value. Check the design against a real model
and a dataset.

In the [Byte LM measurements](../examples/transformer_kernels/README.md#byte-lm-measurements)
Goo now leads PyTorch flash SDPA with CUDA graph replay at the three
tested lengths on an RTX 3080 Ti. For eager training, focus on the
cost of launching small kernels and on the backward pass at 8192
tokens. B200 and Ascend execution still need hardware checks.

Inference for Python's built-in `len`, the new trainer checkpoint and
the file-split experiment remain on hold.

The [CUDA checks](../workloads/byte_lm/README.md#check-attention-on-cuda)
record both the short exact restarts and longer runs where the
same seed gave different results. Hardware tests stay optional.

## Where to start

| Goal | Entry point | What to check |
| --- | --- | --- |
| Call Goo from Python | [Try the tokenizer](../README.md#try-it) | Pass Python bytes and keyword arguments, get token IDs and recover the original bytes |
| Move a function into Goo | [Start without annotations](python.md#start-without-annotations) and [compile an extension](python.md#compile-a-python-extension) | Existing Python callers keep working with the same values and exceptions |
| Install a Goo component | [Build a wheel](python.md#install-a-compiled-module) | A fresh Python environment runs the original client without the source package |
| Work with a library that keeps a callable | [Callbacks](python.md#pass-a-goo-callback-to-python) and a [gradient hook](../workloads/byte_lm/README.md#scale-a-parameter-gradient) | The hook remains usable after its creator returns and can be removed |
| Define a PyTorch layer | [Goo subclass of `nn.Module`](../examples/torch_layers/README.md) | Match gradients and an optimizer step, run hooks and restore the state into a Python subclass |
| Give a kernel a custom gradient | [Goo autograd function](python.md#write-a-custom-backward-pass) and [FlashAttention](../examples/transformer_kernels/src/autograd.goo) | Check the saved tensors, all input gradients and checkpoint replay in a training step |
| Consume a PyTorch loader | [Typed predictor batches](../workloads/byte_predictor/README.md#consume-a-pytorch-dataloader) | The sampler controls order, tensor identity and gradients survive, and workers import the compiled collator |
| Read mixed data | [Tensor inputs, file names and optional labels](../workloads/byte_predictor/README.md#read-mixed-batches-with-typeddict) | Keep the original batch and pass only the requested fields to the model |
| Prepare batches | [Packed byte windows](../workloads/byte_lm/README.md#prepare-token-ids-from-bytes) and [seeded shuffling](../workloads/byte_lm/README.md#shuffle-windows-while-streaming) | Repeated runs preserve row order, shifted labels and partial batches |
| Keep learned weights | [Llama transfer](../workloads/rotary_lm/README.md#transfer-a-local-llama-model) | The original Python module can load the new weights with strict checking |
| Train a decoder end to end | [Rotary training command](../workloads/rotary_train/README.md) | Run from Goo and resume the next epoch on another host |
| Continue a batch of prompts | [Rotary generation](../workloads/rotary_lm/README.md#generate-from-padded-prompts) | Compare generated IDs, cache memory and latency on the target device |
| Optimize a numerical operation | [CPU and CUDA kernels](kernels.md) | Compare outputs and gradients with an independent implementation before timing |
| Combine reductions and elementwise work | [TileLang kernels](tilelang.md) | Compare RMSNorm and softmax with PyTorch on the same device |
| Write a tiled attention kernel | [Transformer kernels](../examples/transformer_kernels) | Inspect the two products per key tile and check all three gradients |
| Verify a complete step | [Training checks](../workloads/byte_lm/README.md#verify-against-pytorch) | Compare logits, loss, gradients, updated parameters and saved weights |
| Process a corpus without installing Python packages | [Corpus statistics](../examples/corpus_stats.goo) and [JSON Lines](../examples/jsonl_stats.goo) | The same counts on Wasm, bytecode and native Linux |

The [byte language model](../workloads/byte_lm/README.md) shows how
both kinds of code fit together. Its [loader](../workloads/byte_lm/src/loader.goo)
uses PyTorch and the [Goo tokenizer](../packages/bpe/README.md).
The tokenizer can also run on its own on WebAssembly or native Linux.
The model still [needs CPython](targets.md) when compiled to native code.

## Completed milestones

### 1. Typed data at the Python boundary

Goo kernels now reuse [CPU buffers](kernels.md#reuse-a-cpu-output-buffer)
and [PyTorch tensors](kernels.md#reuse-a-pytorch-tensor).
The [tensors package](../packages/tensors/README.md) checks dtype,
shape and device while preserving live views and gradient history.
The trainer checks its fixed probe before the first update. See
[RFC 0169](../rfcs/0169-python-kernel-buffers.md) and
[RFC 0170](../rfcs/0170-checked-tensors.md).

### 2. Restartable training

The [trainer](../workloads/byte_lm/README.md#resume-training) saves
model and optimizer state, generators and the next minibatch.
[Restart tests](../tests/resume.py) interrupt shuffled groups, switch
hosts and compare every weight with an uninterrupted CPU run. The
weights-only output is still available to Python inference code.
See [RFC 0171](../rfcs/0171-training-state.md).

### 3. Held-out evaluation

[Evaluate a separate corpus](../workloads/byte_lm/README.md#evaluate-held-out-text)
from Goo or Python. The evaluator scores each predicted byte once.
[Tests](../tests/evaluation.py) check that the score matches independent
predictions and that periodic evaluation leaves gradients, model modes
and subsequent training unchanged. See [RFC 0172](../rfcs/0172-held-out-evaluation.md).

### 4. Larger datasets

The trainer accepts [ordered shards](../workloads/byte_lm/README.md#train-on-shards)
and keeps windows and shuffle groups within one file.
[Inspect a manifest](../packages/datasets/README.md) before training.
[Packed ID files](../workloads/byte_lm/README.md#train-on-packed-token-ids)
let a Python project reuse its tokenizer and choose up to 262,144
vocabulary entries. [Tests](../tests/token_ids.py) check labels, loss
and optimizer state across read sizes, file boundaries and restarts.
The [token preview](../examples/token_prefix.goo) shows how to
[expand variable-length records](standard_library.md#expand-a-stream-of-groups)
and stop after a fixed number of IDs.

### 5. Profile CPU training

[Whole-step profiles](../workloads/byte_lm/README.md#profile-a-complete-update)
identified avoidable copies in the loss for larger vocabularies.
[CPU measurements](../workloads/byte_lm/README.md#measure-throughput-and-peak-memory)
compare the two layouts, including peak memory and variability.

The [clipped SGD comparison](../workloads/byte_lm/README.md#compare-clipped-sgd-updates)
checks four optimizer implementations on identical inputs. The
[training kernel](../workloads/train_ops/src/updates.goo) writes back
into each parameter after backward, removing a temporary result and
a copy per parameter. The CPU comparison covers full updates.
Verifying stream selection, replay and timing on a CUDA host
remains on the [hardware roadmap](#what-comes-next).

### 6. Deployment in another project

[Local wheels](python.md#install-a-compiled-module) package a whole
Goo module as CPython bytecode or a native extension. The
[installation tests](../tests/wheel_install.py) check imports after
removing the source package, incompatible CPython tags and missing
dependencies. The PyTorch check installs the trainer and kernel wheels
and runs the same independent reference client against both targets.
The [installed bytecode trainer](../workloads/byte_lm/README.md#run-from-a-python-environment)
can run, save state and resume with `python3 -m byte_lm`.

[Python requirements in Goo.toml](python.md#keep-wheel-settings-in-gootoml)
travel with a library. A wheel built from the whole package graph
contains one compatible requirement per distribution. The installer
test supplies a missing transitive dependency from a local wheel and
runs the client after removing the original sources.

### 7. Scale the training workload

The [configurable transformer](../workloads/byte_lm/README.md#choose-transformer-dimensions)
supports independent layers, hidden width, attention heads and
feed-forward size. [PyTorch comparisons](../tests/transformer.py)
check causal predictions, parameter registration, optimizer state
and checkpoint compatibility. The small default model still loads
its previous training state.

[Context length and batch size](../workloads/byte_lm/README.md#choose-context-length-and-batch-size)
now vary independently. [Sampling tests](../tests/windows.py) check
short final batches, overlapping rows, mixed shards, validation and
restarts. A shuffled checkpoint keeps each token in its group once.

[Gradient accumulation](../workloads/byte_lm/README.md#accumulate-gradients-in-smaller-passes)
can split one sampled batch into several forward and backward passes.
[CPU measurements](../workloads/byte_lm/README.md#measure-microbatch-memory)
show when a smaller limit reduces peak memory and when throughput
suffers. The default still runs one forward per batch.

### 8. Preserve Python call sites

A Python client can [use Goo parameter names](python.md#call-a-goo-function-by-name)
with local builds and installed wheels. The [same tests](../tests/fixtures/python_keywords.py)
check mixed positional and keyword calls, introspection and errors on
both Python targets. A package can [offer per-call defaults](python.md#offer-defaults-to-python-callers)
on selected exports. [Installed clients](../tests/wheel_install.py)
build a model, prepare tokens, train and score a file with those
defaults on both hosts.

A library can [return a checked error](python.md#return-a-checked-error-to-python)
with `Result`. Python callers receive a value or an exception
automatically. Goo callers can [save the result](language.md#saving-a-result)
and propagate it later. The
[host tests](../tests/cli/python_raises.rs) also check that a Python
exception keeps its identity when returned across a Goo call.

[Typed sequence inputs](python.md#check-list-and-tuple-inputs)
reject invalid IDs before any default expressions run. The
[bytecode tests](../tests/fixtures/python_sequences.py) check that
an in-range argument keeps its original lists and tuples.

### 9. Control longer training runs

The [learning-rate schedule](../workloads/byte_lm/README.md#schedule-the-learning-rate)
counts optimizer updates. [Reference tests](../tests/learning_rate.py)
restart inside warmup and decay, compare per-step rates and gradients
and check the final optimizer and model state. The
[three-seed comparison](../workloads/byte_lm/README.md#compare-schedules-on-held-out-text)
keeps a fixed-rate baseline alongside cosine decay.

### 10. Use the trained model

[Generate text or token IDs](../workloads/byte_lm/README.md#generate-from-a-checkpoint)
from saved models. [Independent predictions](../tests/generation.py)
check greedy and seeded sampling, stopping, sliding windows and custom
vocabularies. A live model keeps its gradients, training flags and
random streams when a client requests a sample.

### 11. Prepare a tokenizer in Goo

[Fit, save and reuse a vocabulary](../packages/bpe/README.md#fit-train-and-generate)
from Goo or Python. A [three-seed comparison](../packages/bpe/README.md#compare-vocabularies)
measures held-out bits per byte, token counts and CPU training cost.
The smaller token count still took more storage than the source text
when packed into 16-bit IDs.

### 12. Tokenize large training files

[Stream a file](../packages/bpe/README.md#stream-large-files) without
changing the IDs at read boundaries. The [large-file check](../tests/token_stream.py)
compares all packed bytes and a shuffled restart across hosts. The
[measurements](../packages/bpe/README.md#measure-streaming-cost)
show how read size affects throughput and peak memory.

### 13. Share model weights

[Share the input and output weights](../workloads/byte_lm/README.md#share-token-embeddings)
on either model. [CPU measurements](../workloads/byte_lm/README.md#measure-sharing-costs)
show the effect on live tensors and peak memory. Checkpoint tests
verify that both uses still share one trainable parameter after loading.

### 14. Keep the tokenizer with the model

[Store the fitted tokenizer](../workloads/byte_lm/README.md#save-the-tokenizer-with-the-checkpoint)
in a full training checkpoint. [Cross-host checks](../tests/saved_vocabulary.py)
verify the saved rules, reject changed vocabularies and generate
from an isolated checkpoint with the original inputs removed.

### 15. Control large gradients

[Clip the global gradient norm](../workloads/byte_lm/README.md#clip-the-global-gradient-norm)
after accumulating a full batch. [Reference checks](../tests/gradient_norm.py)
cover frozen parameters, shared weights, nonfinite gradients and
cross-host restarts. A [three-seed comparison](../workloads/byte_lm/README.md#compare-gradient-limits-on-held-out-text)
found no consistent loss improvement from a limit of 0.5.

### 16. Read structured data from Python

[Typed sequence results](python.md#check-list-and-tuple-results)
reject mismatched fields while snapshotting lists and byte arrays.
The trainer reads checkpoint names and generated IDs directly.
[Cross-host checks](../tests/fixtures/python_sequence_results.py)
exercise type errors, numeric bounds, object identity and cleanup.

### 17. Select a checkpoint using validation loss

[Keep the best validation checkpoint](../workloads/byte_lm/README.md#save-the-best-validation-checkpoint)
alongside the latest restart state. [Cross-host tests](../tests/best_validation.py)
check the selected step against independent PyTorch losses and resume
from each file. A [separate test split](../workloads/byte_lm/selection.md)
improved for two of three seeds.

### 18. Reduce tokenizer fitting time

[Faster integer sorting](native.md#measure-integer-sorting) reduced
the median time to learn a 512-token vocabulary on 28,713 bytes
from 7.35 to 4.15 seconds on one Linux machine. The Wasm change
was smaller. [Ordering checks](../tests/conformance/ordering.rs)
cover both directions and stable ties on all targets.

### 19. Pass batches through a Python callback

[Typed batch callbacks](python.md#receive-a-batch-and-report-a-bad-row)
validate nested lists and tuples, snapshot mutable fields and report
bad rows through Python exceptions. [Retained callback tests](../tests/fixtures/python_batch_callbacks.py)
check error recovery, threads and both garbage collectors.

### 20. Train on independent examples

[Variable-length batches](../workloads/byte_lm/README.md#train-on-independent-examples)
preserve example boundaries, mask padding by position and optionally
score only completions. [Independent PyTorch checks](../tests/collation.py)
compare against single-row forward passes without padding.

### 21. Trade training time for activation memory

[Layer recomputation](../workloads/byte_lm/README.md#recompute-transformer-layers-during-backward)
reduced the six-layer model's storage saved for backward from 38.6
to 5.0 MiB. The [CPU comparison](../workloads/byte_lm/README.md#measure-activation-memory-and-time)
also measured slower updates. Keep this opt-in and measure locally.

### 22. Read Python records

[String dictionaries](python.md#check-string-dictionaries) let typed
Python bindings and retained callbacks handle named fields. The
[record checks](../tests/fixtures/python_dictionaries.py) cover insertion
order, nested values, opaque objects and recovery after a bad field.

### 23. Train on text records

[Text collation](../workloads/byte_lm/README.md#train-on-prompt-and-completion-records)
keeps prompt and answer tokens separate. A [Goo example](../workloads/learn_records/src/main.goo)
uses PyTorch's data loader, learns four short completions and checks
every generated byte including the stop token.

### 24. Export a model for another project

A [standalone model](../workloads/byte_lm/README.md#export-a-standalone-model)
keeps weights, architecture and tokenizer together. The
[cross-host checks](../tests/standalone_model.py) remove the original
data and checkpoint, compare generated IDs and start a new optimizer.

### 25. Fine-tune on a file of records

[Supervised fine-tuning](../workloads/byte_lm/README.md#fine-tune-on-json-lines)
streams JSON Lines and publishes a new model. The [comparison](../tests/fine_tune.py)
matched every PyTorch parameter across uneven updates and checked
that a bad record late in the file preserved the existing output.

### 26. Check predictions on unseen prompts

[Completion evaluation](../workloads/byte_lm/README.md#evaluate-completion-predictions)
measures token loss and whole-answer matches separately. A
[three-seed comparison](../workloads/byte_lm/README.md#compare-predictions-on-unseen-letter-pairs)
got 15, 16 and 16 of 16 unseen pairs correct on a small copying task.

### 27. Simplify updates to Python objects

[Attribute and item assignment](python.md#assign-python-attributes-and-items)
updates the optimizer's learning rate, stored model configuration and
training flags. [Both Python hosts](../tests/fixtures/python_writes.py)
check aliases, setter exceptions, evaluation order and captures.

### 28. Iterate over Python data

[Python iteration](python.md#iterate-over-python-objects) consumes
loaders and one-shot generators lazily. The [training example](../workloads/learn_records/src/main.goo)
handles a short final batch. The [installed comparison](../tests/loader_iteration.py)
checks every gradient, parameter and optimizer update against PyTorch.

### 29. Select a fine-tuning epoch

[Epoch selection](../workloads/byte_lm/README.md#select-the-best-fine-tuning-epoch)
publishes the lowest-loss validation model after a successful run.
[Tests](../tests/epoch_selection.py) verify the weights against
separate training prefixes and check recovery after late failures.

### 30. Write numerical expressions with Python values

[Python arithmetic](python.md#arithmetic-with-python-values) keeps
tensor results attached to their gradient history. The
[model](../workloads/byte_lm/src/model.goo) uses operators to combine
embeddings, normalize activations and scale gradients.

### 31. Reduce the cost of fine-tuning

[Low-rank tuning](../workloads/byte_lm/README.md#fine-tune-a-frozen-model)
froze 34,304 original parameters and trained 1,536 values. The
[CPU comparison](../workloads/byte_lm/README.md#measure-optimizer-state-and-accuracy)
used less AdamW storage and gave higher test loss on both tasks.

### 32. Slice arrays and tensors from Goo

[Python slices](python.md#slice-python-objects) select multiple axes
in one lookup. [Cross-host tests](../tests/fixtures/python_slice_views.py)
verify shared storage and gradients. The trainer uses these views
for shifted labels, microbatches and generation.

### 33. Share a fine-tuned variant

[Adapter files](../workloads/byte_lm/README.md#share-a-compact-adapter)
preserve the predictions of merged output when applied to the exact
base. A two-layer rank 4 example used 9,251 bytes for the adapter
and 144,861 bytes for a standalone model.

### 34. Unpack Python batches in bindings

[Tuple bindings](python.md#unpack-python-iterables) accept one-shot
Python iterables. The [loader test](../tests/loader_iteration.py)
compares every parameter, gradient and AdamW update, including
short final batches. A missing or extra field stops that update.

### 35. Reduce attention memory for longer contexts

[Causal scaled dot product attention](../workloads/byte_lm/README.md#choose-causal-attention)
cut storage retained for backward from 118.6 to 54.6 MiB at a context
length of 2,048 tokens in the CPU comparison. Both paths remain
available because the speed difference varies with workload.

### 36. Forward a Python call

[Argument expansion](python.md#forward-a-python-call) forwards a
Python iterable and a mapping to the original callable. The installed
[DataLoader test](../tests/loader_iteration.py) passes batching options
from Python and checks that the Goo collator stays in place.

### 37. Train a shared model on two CPU workers

[Data parallel training](../workloads/byte_lm/README.md#train-on-two-cpu-workers)
synchronizes gradients after the last local microbatch. The
[two-worker comparison](../tests/data_parallel.py) matched every
parameter, gradient and AdamW moment for uneven batches and
workers with no scored labels.

### 38. Reuse attention during generation

[Cached generation](../workloads/byte_lm/README.md#cache-attention-during-generation)
reuses each layer’s keys and values until the context window slides.
On one CPU thread with a 1,024-token prompt, 32 greedy tokens went
from 31 to 448 tokens/s on bytecode and 28 to 378 on native. The
2,110 KiB of buffers helped less on short prompts.

### 39. Resume distributed training from each worker’s next row

[Distributed fine-tuning](../workloads/byte_lm/README.md#restart-on-separate-json-lines-files)
saves each worker’s byte offset with a shared model and optimizer.
Switching hosts mid-epoch in either direction matched uninterrupted
training, including when one shard ended early.

### 40. Use Python comparisons to build masks

[Rich comparisons](python.md#compare-python-values) keep Python
objects intact, so `labels != -100` selects the scored tokens.
[NumPy and PyTorch tests](../tests/fixtures/python_masks.py) check
indexing, gradients and explicit conversion to a truth value.

### 41. Move the training loop while keeping a Python model

The [Goo epoch loop](../workloads/causal_epoch/README.md) accepts a
Python model, optimizer, scheduler and batch iterator. Both installed
wheels matched an independent loop at all nine updates, including
[validation inside an update hook](../tests/causal_epoch.py). The
[sample client](../examples/causal_epoch/host.py) used 28,712 training
targets per epoch and lowered loss from 5.56 to 3.11 on a separate
document.

### 42. Check CUDA training and recovery

On a shared RTX 3080 Ti the [GPU checks](../workloads/byte_lm/README.md#check-attention-on-cuda)
matched every gradient and optimizer update and recovered a short
training run in either host. For four 512-token rows, bytecode FP32
training measured 251k tokens/s with a square mask and 342k with
SDPA. Longer BF16 SDPA runs needed deterministic algorithms to
repeat exactly.

### 43. Let Python call a Goo forward method by keyword

[A named callback](python.md#call-a-goo-function-by-keyword) accepts
`model(**batch)`. In both installed wheel types the
[example model](../tests/fixtures/keyword_model/src/model.goo)
matched an independent model on predictions, gradients and three
AdamW updates through the Goo epoch loop.

### 44. Train a rotary decoder with an existing loader

The [decoder](../workloads/rotary_lm/README.md) uses rotary positions,
RMS normalization, gated feed-forward blocks and a named Goo forward
method. Both wheels matched the [independent model](../tests/rotary_reference.py)
on padded inputs and training gradients. Across three seeds, four
epochs on one document reduced mean next-byte loss on another from
5.73–5.78 to 2.88–2.91. On both CPU and CUDA, reloading the optimizer
and model on the other host reproduced the fourth update exactly.

### 45. Repeat a longer BF16 attention run after a host switch

[Deterministic training](../workloads/byte_lm/README.md#repeat-a-training-run-on-one-device)
uses strict PyTorch algorithms on request. At 512 tokens per row,
both 23 + 44 and 35 + 32 steps matched the uninterrupted state on
one RTX 3080 Ti. The strict mode cost about 16% of median throughput
on bytecode and 11% on native in the separate 128-step timing run.

### 46. Run the whole rotary experiment in Goo

The [training command](../workloads/rotary_train/README.md) takes
two files and can restart after any completed epoch. All five
evaluations matched the Python sample at each of three seeds.
One native epoch followed by three bytecode epochs reproduced every
saved field after 76 uninterrupted updates. On CPU and CUDA, a
separate Python loop matched each gradient, AdamW moment and
updated parameter for a smaller padded corpus in FP32 and BF16.

### 47. Decode padded batches with rotary attention

[Greedy generation](../workloads/rotary_lm/README.md#generate-from-padded-prompts)
preserves the prompt and counts only present tokens. At 1,024
columns and two rows, caching improved median CPU throughput
from 19.5 to 381 tokens/s on bytecode and 18.8 to 291.5 on native
using 4,220 KiB for keys and values. The same small model showed
no consistent gain on a shared RTX 3080 Ti.

### 48. Enter several scopes with one header

The [`with` statement](language.md#context-managers) allows a later
manager to use an earlier entry value. The [CUDA warmup](../workloads/byte_lm/src/steps.goo)
uses this to choose its side stream. The [training report](../examples/training_report.goo)
uses the first element's indentation for the second. Grouped and
nested code produced identical Wasm, Python bytecode and native
executables.

### 49. Continue a binary prompt from saved weights

[The command](../workloads/rotary_train/README.md#generate-from-saved-weights)
uses the checkpoint and a prompt file directly. Both hosts reproduced
the [independent sampling loop](../tests/rotary_sampling.py) on CPU
and CUDA, including top-k selection and different stop times. The
same seed produced different continuations across devices.

### 50. Stream a collection of training files

The [streaming loader](../workloads/rotary_train/README.md#stream-a-collection-of-files)
preserves document boundaries and can shuffle groups of consecutive
windows. Two CPU updates on a 34 GiB sparse file used 648,492 KiB
of peak process memory. On two actual documents, a restart between
hosts matched 92 uninterrupted updates. Each launch still scans the
complete input once.

### 51. Resume inside a shuffled epoch

[Periodic saves](../workloads/rotary_train/README.md#stop-at-an-optimizer-update)
capture exact loss totals and the next row after a complete
optimizer step. The [restart tests](../tests/rotary_updates.py)
check every following batch and step. On two documents, strict
BF16 runs switched hosts at updates 49 and 67. All checkpoint
fields matched uninterrupted training after 92 updates on CPU
and CUDA.

### 52. Train and generate with an existing tokenizer

The [packed ID commands](../workloads/rotary_train/README.md#train-on-packed-token-ids)
read unsigned 16-bit and 32-bit files and continue a prompt in
the same units. A 320-entry tokenizer and both new wheel installs
agreed with the reference on 40 IDs after a 52-update run.
[The comparison](../workloads/rotary_train/README.md#compare-vocabulary-sizes)
reports held-out bits per source byte.

### 53. Reduce mask storage for long sequences

[Compact attention](../workloads/rotary_lm/README.md#train-with-compact-attention)
uses PyTorch's causal flag for padded training and validation.
[All 128 masks](../tests/rotary_compact.py) on seven columns
matched the dense model's scores and gradients on CPU and CUDA.
[Measurements](../workloads/attention_profile/README.md) cover
both right padding and gaps through 4,096 columns.

### 54. Test Python membership in Goo

[Membership tests](python.md#test-membership-in-a-python-object)
now work directly on Python objects. A mapping tests keys and
an iterator advances through the first match. The data, training
and checkpoint code now uses `in` and `not in` for 33 such checks.
Static collections also accept `not in` on every target.

### 55. Compare Python references and exclude a union member

[Identity checks](python.md#check-python-identity) distinguish
shared parameters from equal values and recognize missing gradients.
The training and tensor modules now use them directly in 32 places.
On Goo unions, `is not` narrows immutable locals in the opposite
branch from `is`. The [tests](../tests/conformance/condition_chains.rs)
exercise multi-member unions, guards and early returns.

### 56. Guard optional values in Boolean expressions

Use `name is not None && name.len() > 0` in a predicate or
`if name is None || name.len() == 0 { return; }` before using
the string. The [guard tests](../tests/conformance/short_circuit.rs)
check skipped calls, multiple names, closures, shadowing and
overload selection on bytecode, Wasm and native Linux.

### 57. Reduce the memory used by a large output layer

[Chunked loss](../workloads/causal_epoch/README.md#score-token-positions-in-chunks)
scores the whole vocabulary a few positions at a time. In a
[local profile](../workloads/loss_profile/README.md) with 65,536
entries and 1,024 targets, a chunk size of 64 cut peak CUDA
allocations from 874 to 170 MiB on bytecode and from 1,386 to
186 MiB on native Linux. Median GPU steps took 19 to 20 ms,
up from about 14 ms. Dense scoring remains the default.

### 58. Store fewer keys and values during generation

[Grouped-query attention](../workloads/rotary_lm/README.md#share-keys-and-values-across-query-heads)
lets a model train with a smaller set of key/value heads. With
four query heads and one key/value head, two prompts of width
1,024 used 1,055 KiB of cache in place of 4,220 KiB. The
[profile](../workloads/rotary_lm/README.md#measure-grouped-caches)
shows why storage and throughput need separate measurements.

### 59. Unpack variable-width Python batches

Use `for (inputs, ..features, labels) in loader` on finite Python
rows. The [unpacking guide](python.md#unpack-python-iterables)
also shows how to collect leading dimensions from a tensor shape.
The [loader test](../tests/fixtures/python_rest_tensors.py)
checks that the original tensors carry gradients through each
binding, including rows without extra features.

### 60. Trade extra computation for activation memory

Set [`GOO_CHECKPOINT_BLOCKS=1`](../workloads/rotary_train/README.md#recompute-block-activations)
to recompute block internals during backward. The
[eight-layer profile](../workloads/loss_profile/README.md#measure-activation-checkpointing)
used about 62% less peak CUDA allocation on both hosts. Median
step time rose from 30–36 ms to 53–54 ms. The ordinary path stays
enabled by default.

### 61. Use one matrix for token lookup and prediction

[Shared vocabulary weights](../workloads/rotary_lm/README.md#share-vocabulary-weights)
saved 1,048,576 parameters and 8 MiB of AdamW moments in a
16,384-token decoder of width 64. Checkpoints keep both weight
names over one storage buffer. The [tests](../tests/rotary_tying.py)
check that both gradient paths reach the same parameter after
device changes and reloads.

### 62. Omit optional arguments when Python calls Goo

[Callback defaults](python.md#give-a-callback-default-arguments)
let a Python client pass `model(input_ids=ids)` to the
[rotary decoder](../workloads/rotary_lm/README.md#use-the-model-in-an-existing-client).
Supplying the mask by position or name still works. Both hosts
expose the registered defaults to Python signature inspection.

### 63. Move trained Llama weights between Python and Goo

[Import or export a local model](../workloads/rotary_lm/README.md#transfer-a-local-llama-model)
with bias-free SiLU layers and unscaled rotary positions. On
small [Transformers examples](../tests/llama_transfer.py), two
more FP32 AdamW updates kept the largest weight difference below
3 × 10⁻⁷ on CPU and CUDA. Six greedy tokens matched with and
without caching. Transfer weights separately from optimizer state.

### 64. Train an epoch with uneven input on CPU workers

[Parallel training](../workloads/causal_epoch/README.md#train-on-uneven-worker-inputs)
sums gradients and scored tokens across a Gloo group. An exhausted
worker continues to receive updates. In a mixed bytecode and native
[run](../tests/parallel_epoch.py), all three updates matched a
single-process reference, including the last group with input
from just one worker.

### 65. Fine-tune a transferred decoder from the command line

[Start from Python weights](../workloads/rotary_train/README.md#fine-tune-local-llama-weights)
with `GOO_INIT_LLAMA`. A partial or complete checkpoint can resume
on another host without the initial bundle. In the
[Transformers example](../tests/llama_fine_tuning.py), all 21
exported tensors matched the four-update Python reference to
within 6.29 × 10⁻⁸ on CPU.

### 66. Compare Python attributes and stored objects directly

Write `tokens.weight is (head.weight)` to compare the parameters
themselves. The [identity check](python.md#check-python-identity)
evaluates both properties once in source order. In the
[rotary decoder](../workloads/rotary_lm/src/decoder.goo)
it only runs when the model uses shared weights.

### 67. Fine-tune a frozen rotary decoder

[Low-rank adapters](../workloads/rotary_lm/README.md#train-low-rank-adapters)
keep the original weights frozen. With rank four on query and value
matrices, the [four-block example](../tests/rotary_lora.py)
trained 3,584 parameters and used 28 KiB for AdamW moments. The
[Transformers check](../tests/llama_transfer.py) compares three
updates and verifies the merged model with strict loading and
greedy generation.

### 68. Save a compact adaptation

[Save only the factors](../workloads/rotary_lm/README.md#save-adapters-separately)
and attach them to a fresh copy of the matching base. In the
[cross-host test](../tests/rotary_adapter_state.py) the adapter
occupied 19,699 bytes on disk. Reloading preserved six generated
tokens, strict merged export and the next optimizer update.

### 69. Restart a compact training job

[Adapter training](../workloads/rotary_train/README.md#resume-low-rank-adapter-training)
combines small, restartable checkpoints with a separately supplied
base. The [command check](../tests/rotary_adapter_training.py)
measured 67,744 bytes after one AdamW update on the four-block
example. Both CPython hosts resumed a six-update run on CPU and CUDA.

### 70. Train from local safetensors

[Load a model directory](../workloads/rotary_lm/README.md#load-a-local-llama-directory)
from Python or supply its path in `GOO_INIT_LLAMA`. The
[training comparison](../tests/rotary_directory_training.py)
reproduced six updates, strict merged export and generated IDs
across equivalent PyTorch bundles, single files and indexed shards
on CPU and CUDA.

### 71. Open a trained model directly in Python

[Export a model directory](../workloads/rotary_train/README.md#export-a-local-model)
from a dense or adapter checkpoint. The
[reload test](../tests/llama_directory_export.py) matched every
tensor in three dtypes. Goo and Transformers generated the same
six tokens from FP32 weights on CPU and CUDA.

### 72. Handle Python failures inside a Goo function

[PyObject::attempt](python.md#check-a-whole-operation) keeps the
successful value in its Goo type and preserves the exception on
failure. The [model loader](../workloads/rotary_train/src/base.goo)
checks a keyword call directly. The
[parallel trainer](../workloads/byte_lm/src/parallel_state.goo)
reports validation and Python failures to both workers.

### 73. Encode an existing Python project's text

[Load a local tokenizer.json](../workloads/rotary_train/README.md#use-a-local-tokenizerjson)
to convert documents or lines into packed inputs. An
[offline comparison](../tests/rotary_tokenizer.py) matched Python's
IDs byte for byte, reproduced six training updates, resumed between
hosts and generated the same 12 sampled IDs on CPU and CUDA.

### 74. Continue a text prompt from a checked training run

[Text generation](../workloads/rotary_train/README.md#continue-a-text-prompt)
checks the tokenizer digest when present. The
[sampling comparison](../tests/rotary_text.py) matched Python prompt
IDs and decoded text on CPU and CUDA with dense and low-rank weights,
including partial checkpoints and cross-host restarts.

### 75. Train on prompt and completion pairs

[Supervised fine-tuning](../workloads/rotary_train/README.md#train-on-prompt-and-completion-pairs)
reads text or pretokenized JSON Lines. The
[reference tests](../tests/rotary_pairs.py) compare masks, gradients,
updates and shuffled restarts on unequal answers. A small copy task
checks whether the trained model can generate the complete answer
from a held-out prompt.

### 76. Skip vocabulary scores for ignored labels

[Selected projection](../workloads/causal_epoch/README.md#skip-ignored-positions)
keeps all prompt context and computes the vocabulary scores for
each supervised prediction. In the [short-answer profile](../workloads/loss_profile/README.md#measure-short-answers)
the projection handled 32 of 2,048 positions. The two hosts used
about 88 and 92 MiB of peak CUDA memory with selection enabled.

### 77. Compare held-out candidate answers

The [scoring command](../workloads/rotary_train/README.md#score-held-out-completions)
writes per-row log probabilities and exact answers without training.
An existing Python loader can use
[the same loop](../workloads/causal_epoch/README.md#score-held-out-completions).
[Checks](../tests/rotary_scoring.py) compare unpadded Python scores,
mixed precision, pending gradients, module modes and random states.

### 78. Release temporary Python references in native loops

[Native calls](native.md#lifetime-of-python-temporaries) can release a
temporary after its last use. The collector also checks for work between
iterations and after chains of Python operations. In a
[chunked training run](../workloads/loss_profile/README.md#native-python-temporaries)
the native CUDA peak fell from 203.7 to 171.7 MiB. The
[projection test](../tests/rotary_loss.py) checks for overlapping
logits during training, evaluation and scoring.

### 79. Infer calls to existing Python libraries

A [postfix check](../rfcs/0255-postfix-type-ascription.md) such as
`layer(x)$Tensor` validates one result. An [imported class](../rfcs/0256-python-class-types.md)
keeps the original Python reference and autograd history. A
[file-local signature](../rfcs/0257-python-call-signatures.md) or
[a checked saved callable](../rfcs/0258-python-callable-ascription.md)
describes the cases that need more type information.

The [static reader](../rfcs/0259-python-type-sources.md) uses
[existing stubs and annotations](python.md#read-python-type-information)
without executing Python. The [integration test](../tests/cli/python_types.rs)
checks `torch.nn.Linear` through the installed package's re-exports.
Goo infers `Tensor` for `layer.forward(x)`. The ordinary module call
still runs its hook once. Both paths give the expected gradients.

### 80. Use PyTorch tensor types inside a migrated training loop

The [epoch loop](../workloads/causal_epoch/README.md#keep-tensors-typed-inside-the-loop)
keeps tensor references through ordinary and chunked loss computation,
completion scoring and worker reductions. The
[Python client](../tests/causal_epoch.py) still supplies the model,
loader and optimizer. A [mixed-worker test](../tests/parallel_epoch.py)
compares bytecode and native workers against the same PyTorch reference.

### 81. Keep the receiver type across Python method chains

[Inherited signatures](../rfcs/0260-python-inherited-methods.md)
let `layer.eval().forward(x)` keep both `Linear` and `Tensor`.
[Tests with a diamond hierarchy](../tests/cli/python_inheritance.rs)
check Python's lookup order, re-exports, untyped overrides and a
runtime `Self` mismatch. Python still executes the selected method.

### 82. Read Python data through the original object

[Typed attribute reads](python.md#read-attributes-and-properties)
keep `layer.weight` as a `Tensor` and `layer.training` as a
`bool`. [Property tests](../tests/cli/python_attributes.rs)
trace getter, setter and call order and check that writes through
mutable fields reach Python.

### 83. Infer Python overloads from arguments

[Overload selection](python.md#use-overloaded-functions) keeps
`Linear` through `layer.to(x).eval()`. [Tests](../tests/cli/python_overloads.rs)
cover distinct result types, keyword-only calls, dynamic arguments
and a runtime implementation with side effects.

### 84. Carry Python optional values through calls

[Optional and union types](python.md#handle-optional-and-union-values)
let a Goo guard narrow a Python result. [Boundary tests](../tests/cli/python_unions.rs)
pass plain Python values through callbacks, containers and public
exports. The [PyTorch test](../tests/cli/python_types.rs) reads
`CrossEntropyLoss.weight` and compares loss and gradients with and
without class weights on both hosts.

### 85. Migrate the existing byte predictor and collator

The [same Python client](../examples/causal_epoch/host.py) accepts
`--goo` to use a [Goo model and collator](../workloads/byte_predictor/README.md).
Bytecode and native wheels reproduced all five validation lines.
[Update comparisons](../tests/byte_predictor.py) also matched every
gradient, parameter and AdamW moment in FP32 and FP64. The
[model](../workloads/byte_predictor/src/model.goo) uses `#[pyi]`
to check child results before the next layer runs.

### 86. Declare live Python attributes

A [file-local field signature](../rfcs/0265-python-attribute-signatures.md)
gives `layer.weight` a checked `Tensor` type even without installed
annotations. [Tests](../tests/cli/python_fields.rs) check that a
getter runs once per read, the setter keeps its own argument rules
and a registered callable is checked before its arguments run.

### 87. Describe two models of the same Python class

[Named views](../rfcs/0266-named-python-views.md) carry field and call
signatures across Goo files and packages. In the [PyTorch comparison](../tests/fixtures/torch_views.py),
one model's `embedding` is an embedding table and the other's is a
linear projection. Both hosts preserve the original parameters,
run hooks and match gradients after a child is replaced.

### 88. Use the registered predictor from another Goo package

The [predictor view](../rfcs/0267-byte-predictor-view.md) types
`model.embedding.weight` and `model(**batch)["logits"]` as tensors
in a [second package](../tests/cli/python_predictor.rs). The
[caller comparison](../tests/fixtures/predictor_client.py) verifies
live child lookup, hooks, direct `forward` calls and gradients.
The original Python training command still accepts the same wheels.

### 89. Infer layers in the original Python model

[Direct constructor assignments](python.md#infer-layers-from-python-constructors)
let Goo recognize the embedding, GRU and output projection in
the [original Python predictor](../examples/causal_epoch/host.py).
The [PyTorch test](../tests/fixtures/constructed_layers.py) checks
the actual parameters, hooks, gradients and replacement, then
reads the attention and feedforward weights in a transformer layer.

### 90. Read an indexed transformer layer

The [item protocol](../rfcs/0269-python-item-reads.md) lets a view
describe the layers of one PyTorch `ModuleList`. The [comparison](../tests/fixtures/torch_items.py)
reads `model.layers[index].self_attn.out_proj.weight`, replaces a
registered block and checks the original parameters, hook effects,
outputs and gradients on bytecode and native hosts.

### 91. Iterate over live layers and parameters

A [loop over an encoder](python.md#keep-python-iterator-items-typed)
checks each transformer block when Python yields it. The
[PyTorch comparison](../tests/fixtures/torch_iterators.py) covers
the whole stack, including each parameter from `named_parameters()`,
forward hooks, replacements and exact CPU gradients in FP32 and
FP64. The [standard-library example](../rfcs/0270-python-iterator-items.md#guide)
shows how an early exit leaves the cursor ready to resume.

### 92. Read predictor batches from the existing DataLoader

The [Goo client](../workloads/byte_predictor/README.md#consume-a-pytorch-dataloader)
uses separate views for the loader and its tensor dictionary.
[Batch checks](../tests/fixtures/predictor_batches.py) cover real
zero bytes, padding masks, sampler order, partial batches, early
exit, hook effects and exact gradients. [Two PyTorch workers](../tests/fixtures/predictor_workers.py)
import the bytecode or extension collator and produce the same
shuffled rows as a single-process loader.

### 93. Infer mixed fields from a Python TypedDict

[Literal dictionary reads](../rfcs/0271-python-typed-dicts.md)
use the Python declaration for each field. The [mixed loader](../workloads/byte_predictor/README.md#read-mixed-batches-with-typeddict)
passes tensors to the model and keeps the file name and optional
labels for the callback. The [comparison](../tests/fixtures/predictor_mixed.py)
checks identical tensors, hook order, logits, gradients and AdamW
updates on both Python hosts, with FP32 and FP64 weights.

### 94. Keep the result of a Python dictionary default typed

[TypedDict.get](../rfcs/0272-python-typed-dict-get.md) gives
`Tensor | None` for `batch.get("labels")`. An integer field and an
integer default give `int`, as in [PyTorch attention options](python.md#read-a-python-typeddict).
[Method tests](../tests/fixtures/typed_dict_get.py) verify default
evaluation on a hit, custom overrides, unchanged exceptions and
the identity of objects returned through either path.

### 95. Share one batch loop across Python producers

An [iterable parameter](python.md#accept-a-python-iterable)
accepts a loader, a one-shot generator and a list of prepared
batches. [Producer tests](../tests/fixtures/iterables.py) count
the calls to `iter` and `next`. The [predictor comparison](../tests/fixtures/predictor_mixed.py)
pauses a generator after one batch, resumes it and checks the
same final weights for all three inputs in FP32 and FP64.

### 96. Inspect one batch and continue the same pass

Python's [iter and next](python.md#read-one-item-with-iter-and-next)
keep the item type, including `MixedBatch | None` for a call
with a `None` default. The [mixed client](../tests/cli/python_predictor.rs)
returns the live first batch and its remaining cursor. Consuming
both gives the same AdamW updates as a single loop. A missing
field in the first batch leaves the next one available.

### 97. Connect named parameters to the original gradients

The [encoder client](python.md#pair-named-parameters-with-gradients)
uses Python's `enumerate` and `zip` to match parameters to the
output of `torch.autograd.grad`. The [comparison](../tests/fixtures/torch_iterators.py)
checks each index, name, parameter and gradient after replacing a
transformer block. [Protocol tests](../tests/fixtures/enumerate_zip.py)
compare the remaining inputs with direct Python calls, including
when unequal lengths cause a strict zip to raise.

### 98. Keep optimizer parameters and gradients live

The [epoch optimizer](../workloads/causal_epoch/src/optimizer.goo)
reads the current `Tensor | None` gradient from each parameter.
The [reference client](../tests/causal_epoch.py) checks the original
parameter groups and new gradients between updates. The
[two-worker checks](../tests/parallel_epoch_errors.py) cover gradients
used on one worker only, replacement with a noncontiguous view,
unused weights and failures before the first broadcast.

### 99. Read PyTorch gradients from installed annotations

The [gradient client](python.md#read-a-live-tensor-gradient) reads
`grad` and `requires_grad` on tensors and named parameters without
local declarations. The [resolver](../rfcs/0277-python-metaclass-stubs.md)
recognizes plain metaclass stubs and built-in scalar re-exports.
[Tests](../tests/cli/python_metaclasses.rs) check tied, frozen and
unused weights, replacement and clearing. [Chunked loss](../workloads/causal_epoch/src/chunked.goo)
now keeps one gradient read from the absence check through the copy.

### 100. Pass Python reporters to typed Goo parameters

The [loader](../workloads/byte_predictor/README.md#consume-a-pytorch-dataloader)
and [mixed batch client](../workloads/byte_predictor/README.md#read-mixed-batches-with-typeddict)
declare their [callback parameters](python.md#accept-a-python-callback)
directly. [Python callers](../tests/fixtures/callable_inputs.py) can
pass a bound method or function to either host. A non-callable
fails before consuming an input. A callback exception stops the
current batch and preserves the rest of the stream.

### 101. Allow a Python reporter to be disabled

The [gradient reader](python.md#read-a-live-tensor-gradient) counts
elements in the gradients attached to a live model. Python can omit
the reporter, supply `None` or pass a function that receives each
name and tensor. The [PyTorch comparison](../tests/fixtures/torch_gradients.py)
checks that a callback can change the next gradient and that raising
stops the loop. [Default tests](../tests/fixtures/callable_inputs.py)
distinguish omission from explicit absence on both hosts.

### 102. Check training, validation and completion reporters

The [causal epoch](../workloads/causal_epoch/README.md#updates-and-validation)
checks the callback for each operation during setup. The optimizer
passes the current update dictionary, validation passes two detached
tensors and scoring passes a list of row reports. [Parallel setup](../workloads/causal_epoch/src/parallel_plan.goo)
retains the checked function on its own worker. The [two-worker tests](../tests/parallel_epoch_errors.py)
check that a bad reporter on one worker leaves both input streams,
optimizers and models untouched.

### 103. Share typed Python dictionary keys from Goo

A [quoted key](python.md#declare-python-keys-in-goo) in a Goo view
gives each read its own result type. A public view carries those
types to the package consuming a live dictionary. The
[interface tests](../tests/cli/python_literal_keys.rs) check that
subscripts and `get` see changes made through other Python references.

### 104. Read typed epoch reports in the rotary experiment

The [epoch loop](../workloads/causal_epoch/README.md#read-epoch-reports-in-goo)
exports one `EpochReport` for training, validation and update hooks.
The [experiment](../workloads/rotary_train/src/experiment.goo) and
[profiler](../workloads/loss_profile/src/main.goo) read the counts
and loss directly. [Restart tests](../tests/rotary_training.py)
compare the saved reports with Python and reject missing or
mistyped fields before resuming.

### 105. Keep model parameters alive during optimizer setup

PyTorch 2.15.0 types its optimizer groups as `list[dict[str, Any]]`.
The [epoch setup](../workloads/causal_epoch/src/optimizer.goo) uses the
model's checked objects to resolve `group["params"]` in optimizer order.
The [client](../tests/causal_epoch.py) exercises AdamW and a
[custom optimizer](../rfcs/0283-optimizer-parameter-identity.md#guide)
without annotations. Both keep the original objects, including a
parameter whose model iterator releases its last reference before
the optimizer supplies its groups.

### 106. Move a function before choosing all its types

[Unannotated parameters](python.md#start-without-annotations) let
`fn add(a, b) { a + b }` run Python operators on numbers, lists and
tensors. Each written type remains checked. The
[tests](../tests/cli/python_dynamic.rs) compare Python dispatch and
gradients and show when a package can build for WebAssembly again.
The [epoch loop](../workloads/causal_epoch/src/training.goo) uses
the same rule for Python models, optimizers and data loaders. Its
[client](../tests/causal_epoch.py) checks that the loop reads each
key of a batch dictionary subclass once, preserves the original labels
and gives the model the same tensors and nested metadata as Python.

### 107. Forward a Python batch without building positional arguments

For [`model(**batch)`](python.md#what-happens-to-a-batch-dictionary),
Goo can release a temporary source after the keyword merge. A native
extension can also avoid an intermediate dictionary when calling a
Python function with plain string keys. The
[checks](../tests/fixtures/python_expansion.py) cover custom key
comparisons, reentrant finalizers, duplicate keys and Python exceptions.
Both hosts matched PyTorch gradients through a module and its bound
`forward` method.

These are medians from three runs of the
[benchmark](../scripts/benchmark_keywords.ts) on one Ryzen 9 5900X
core with CPython 3.14.10, comparing release builds against `bdf4440`
in the same process. The callable returns one input.

| Call | Host | Before | After |
| --- | --- | ---: | ---: |
| Function, 4 keys | Bytecode | 331 ns | 270 ns |
| Function, 4 keys | Extension | 1,003 ns | 603 ns |
| Callable instance, 4 keys | Bytecode | 411 ns | 367 ns |
| Callable instance, 4 keys | Extension | 992 ns | 718 ns |
| Function, 512 keys | Extension | 15,891 ns | 15,928 ns |

The wide function call took about the same time. Its peak traced Python
allocations fell from 44,968 to 31,976 bytes in the extension. When the
caller made a shallow copy to remove `labels` before calling an instance,
bytecode's peak fell from 57,912 to 44,920 bytes. Returning the original
dictionary directly preserved identity at every width, with a peak of
0 traced bytes for bytecode and 128 for the extension. The timings
exclude model computation and vary with CPU load.

### 108. Read selected fields of a live Python batch

Goo can use [`Mapping[str, Tensor]`](python.md#read-a-live-python-mapping)
from an existing Python annotation or check `Mapping<str, Tensor>` on
a Goo parameter. The caller keeps the original object. Goo checks each
key and value as the program uses it.

The [PyTorch test](../tests/cli/python_mappings.rs) loads only the
requested input and `target`. The batch raises if code asks for its
length or iterates over it. Both targets passed the original tensor
to the model hook and matched Python's gradients. A Python override of
`load_state_dict` also received the original state dictionary through
its inherited `Mapping[str, Any]` annotation. The long-term representation
of Goo dictionaries remains open.

### 109. Move one method and keep the Python subclass

Mark a Goo export [`#[python(method)]`](python.md#move-one-method-from-a-python-class)
and assign `forward = ops.forward` on an existing Python class.
Python supplies the instance when the method is called. It continues
to handle inheritance, including overrides that call `super()`.

The [PyTorch comparison](../tests/fixtures/torch_methods.py) checked
module hooks, a replaced layer and both input and parameter gradients.
[Both targets](../tests/cli/python_methods.rs) kept the bound signature
and released unused receivers. The native module's standalone method
descriptor cannot be pickled. Ordinary exports keep their behavior.

### 110. Keep the original Python predictor and move its forward pass

The [client](../examples/causal_epoch/host.py) now takes
[`--goo-forward`](../workloads/byte_predictor/README.md#move-only-the-forward-pass).
It keeps the original Python constructor, collator and loader and
uses the same Goo method body as `--goo`.

The [comparison](../tests/byte_predictor.py) checked each of three
AdamW updates in FP32 and FP64 against the Python implementation.
With wheels installed for each target, both migrations reproduced
the [five validation reports](../workloads/causal_epoch/README.md#run-the-client)
on CPU. The last report had mean loss 3.114082 and 1,048 correct
predictions out of 4,868.

### 111. Keep Python callers type checked after moving a function

[`goo build -t pyi`](python.md#generate-type-declarations-for-python-callers)
generates declarations from the same exported signatures used by
Python callers. It does not run Python. Both a Python type checker
and a [second Goo package](../tests/cli/python_stubs.rs) can read
the resulting file.

Before generating the stub, mypy could not find a compiled test
module and inferred `Any`. With the stub, mypy inferred `int` for a
module call and a bound method and diagnosed invalid calls. The
checks also covered all 90 functions exported by eight local packages,
including the tokenizer, predictor and epoch loop.

### 112. Keep the signature of a method assigned in a Python class

After a Python class assigns `forward = ops.forward`, a
[second Goo caller](python.md#call-the-assigned-method-from-goo)
can use `block.forward(x)` as a `Tensor`. Python still supplies the
receiver and calls the active override. The generated stub carries
the binding information. A plain annotated Python function supplies
that information directly.

The [tests](../tests/cli/python_assigned.rs) check both hosts with
inherited calls, defaults, keyword arguments, class-local aliases,
constructor writes and an override that returns the wrong type. A CPU
PyTorch layer also matched Python's output and gradients.

### 113. Read the requested items of a Python sequence

The [sequence guide](python.md#read-a-live-python-sequence) reads a
PyTorch `Subset` using its installed annotation. Goo infers `int` on
each lookup. Changing the original indices in Python changes the next
result. A caller can also use `Sequence<Tensor>` directly.

The [tests](../tests/cli/python_sequence_reads.rs) recorded only `0`
and `-1` when reading endpoints. They checked a custom sequence that
rejects length requests, a list with an invalid unused row, and a CPU
PyTorch batch whose two selected tensors retained their gradients.

### 114. Keep Python index sequences typed in the streaming trainer

The [shard table](../workloads/rotary_train/src/files.goo) and
[batch collator](../workloads/rotary_train/src/windows.goo) now use
`Sequence<int>`. The loader passes the original offsets to Python's
`bisect_right`. The collator needs only the first batch index and the
number of rows, including for a partial batch.

In the [two-shard CPU run](../workloads/rotary_train/README.md#stream-a-collection-of-files)
with seed 42, both hosts matched every saved field after 92 updates.
That included all 85 tensors. A native restart from the previous
bytecode loader's first epoch produced the same state. Mean validation
loss was 2.795025 with 1,246 correct predictions out of 4,868.

### 115. Share an algorithm through a structural interface

A [Goo interface](language.md#structural-interfaces) can describe
the operations a model provides. A Goo receiver supplies its own
method. The checker uses known Python signatures and checks dynamic
results when the method runs. The [PyTorch client](python.md#call-a-model-through-an-interface)
keeps the original tensors and their gradients in both bytecode
and a native extension.

### 116. Keep the caller's type through a generic helper

An [interface bound](language.md#interface-bounds) lets an algorithm
call an operation such as `forward` while preserving its receiver’s
concrete type. The caller can still use the fields of a Goo struct
or the methods of an imported Python class. The same constraint
applies when saving the function as a callback.

### 117. Read lists and Python datasets through one interface

[`std::collections::Sequence<T>`](standard_library.md#reading-a-sequence)
is written in Goo. Its length and indexing requirements work on
built-in sequences, user-defined receivers and Python objects.
The [PyTorch dataset example](python.md#share-a-dataset-algorithm-with-goo)
reads two tensors without touching the middle record. A separate
[Python sequence annotation](python.md#read-a-live-python-sequence)
still checks the Python ABC when that is part of the API.

### 118. Recover from exceptions at the operation that can fail

[Inline capture](language.md#capturing-a-runtime-exception) lets
`int(settings[key]).#try(KeyError | ValueError)` protect the whole
expression. [Python host checks](../tests/cli/exceptions.rs) verify
that the exception keeps its identity and traceback. The
[same reader](../site/examples/exceptions.goo) runs on CPython, Wasm
and standalone native builds. A [context manager](language.md#handling-a-runtime-exception-in-exit)
can distinguish a returned error from a raised exception.

### 119. Share a Goo dictionary with a Python caller

A [shared dictionary](python.md#share-a-goo-dictionary-with-python)
passes `isinstance(state, dict)`. Python can save the reference, change
a counter and let Goo see the new value. Both Python hosts check
ordinary insertions and validate entries on typed reads. The
[interoperability tests](../tests/fixtures/shared_dictionaries.py)
also exercise nullable fields, generic constructors and direct writes
through the CPython dictionary API.

### 120. Read a Python container one item at a time

[`List`, `Dict` and `Set`](python.md#read-live-python-containers)
keep the original Python object and check each requested item.
The [NumPy and Polars example](python.md#use-numpy-and-polars)
uses `List<(str, float)>` for ranked points. Reading the first result
checks its name and distance without converting the other rows.

### 121. Dispatch an operation on the values it receives

[Multiple dispatch](language.md#unions-and-overloads) uses every input
to choose a `multi fn` implementation. Known calls stay direct. Union
arguments select by tag on all targets. A [Python object](python.md#dispatch-on-python-objects)
can select a subclass implementation through a base class or `PyObject`
annotation. Use the [readings example](../site/examples/dispatch.goo)
to inspect the possible declarations in HIR and follow the branches in MIR.

### 122. Build Python containers at the call site

[Fresh literals](python.md#build-containers-at-a-python-call) let a
Polars data frame take a dictionary of string and numeric columns,
including empty columns and missing values. A discovered signature
such as `dict[str, Any]` checks the keys. Ordinary Goo lists and
dictionaries keep their element contracts.

### 123. Share NumPy and Polars bindings between packages

The [batch fit example](python.md#use-the-numpy-and-polars-bindings)
filters a Polars lazy query and passes the resulting columns to NumPy's
least-squares solver. A [custom binding](python.md#write-a-custom-binding)
can let Python interpret a shape and still check keyword-only options
and the return type.

### 124. Call native libraries from Goo

Goo can [link static archives](native.md#call-rust-or-c-from-goo)
and call C ABI functions in Rust and C++. The
[native statistics example](native.md#run-native-polars-and-numpy)
passes Goo lists to Rust Polars and live arrays to NumPy's C API.

### 125. Run array and frame programs without Python

[Model search](native.md#run-array-and-data-frame-programs-without-python)
uses native arrays and Rust Polars. The same two packages can
[run the batch fit](../packages/standalone/README.md#switch-an-existing-application)
by changing its dependency paths. Existing Python clients can try
[isolated imports](../packages/standalone/README.md#try-unchanged-python-imports)
of the supported operations.

### 126. Compile Goo kernels through TileLang

The [tile example](../examples/tile_ops/src) uses explicit launches,
fragments, parallel loops and reductions for RMSNorm and softmax.
Framework and device overrides share one typed host call. The
[target preview](tilelang.md#inspect-the-generated-code) shows how the
B200 implementation keeps a row in a second fragment for reuse.

### 127. Train with tiled matrix operations

[Physical grids](tilelang.md#tile-a-matrix-product) support pipelined
copies, matrix products and reductions across either axis. The
[transformer examples](../examples/transformer_kernels) port operations
from DeepSeek, TileLang and FlashAttention. A [Goo autograd
function](../examples/transformer_kernels/src/autograd.goo) runs the Goo
attention forward and backward programs through `loss.backward()`.
The kernels read views of a packed QKV projection directly.

### 128. Choose a backend for one function

The [mixed classifier](../examples/mixed_pipeline) keeps PyTorch
orchestration in Python bytecode. In the same file, Goo compiles the
tokenizer to native code, the probability kernel through TileLang and
the decision function to Wasm. The [target guide](targets.md#choose-a-backend-for-one-function)
describes the data transfers and the files in a mixed wheel.

### 129. Bound the work in causal attention

[Per-block bounds](tilelang.md#bound-a-pipeline) skip whole key or
query tiles outside the causal mask. The three score sweeps use
[constant tile sizes](../examples/transformer_kernels/README.md#select-an-attention-schedule)
with declared defaults. Goo callers can request a search explicitly.

### 130. Run Goo attention in Byte LM

[Swap the attention operation](../workloads/byte_lm/README.md#train-with-a-goo-attention-kernel)
on a live PyTorch model. The same optimizer and projections exercise
both implementations. Tests compare losses, gradients, weights and
optimizer moments and replay the forward pass during backward.

### 131. Define and train a Python subclass in Goo

The [projection layer](../examples/torch_layers/README.md) subclasses
`torch.nn.Module` in Goo. PyTorch registers its child module, parameter
and buffer. A Python caller can train the layer, attach hooks and
restore its state into a Python subclass. See
[the class guide](python.md#define-a-python-subclass) and
[RFC 0318](../rfcs/0318-python-classes.md).

### 132. Define a first-order PyTorch backward pass in Goo

The [square example](../examples/torch_layers/src/autograd.goo) uses
static methods and an imported decorator to define a custom derivative.
[FlashAttention](../examples/transformer_kernels/src/autograd.goo)
uses the same mechanism to pair the TileLang forward and backward
kernels. PyTorch owns the graph and saved tensors. Byte LM can import
the compiled function and reuse it during activation checkpointing.
See the [guide](python.md#write-a-custom-backward-pass) and
[RFC 0320](../rfcs/0320-python-static-methods.md).

### 133. Train a Llama-style decoder with Goo kernels

The [training step](../examples/llama_step.goo) connects grouped
FlashAttention and SwiGLU to a [rotary decoder](../workloads/rotary_lm/README.md#train-with-goo-kernels).
[Grouped reads](tilelang.md#share-key-and-value-heads) keep keys and
values compact. The [optional runtime](tilelang.md#optional-cuda-launch-helper)
reduces eager launch overhead. Tests compare gradients, AdamW weights
and cached tokens with a local Transformers model on CPU and CUDA.

The [RFC index](../rfcs/README.md) records the design decisions
and the checks supporting each implementation.
