import type { Artifacts } from "./compiler.ts";

export interface Example {
  id: string;
  file: string;
  title: string;
  group: string;
  summary: string;
  source: string;
  output: string | null;
  guide: string;
  python?: { code: string; packages?: string };
  preview?: { hir: Artifacts["hir"]; declaration: number };
}

export function defaultTab(example: Example, compact = false) {
  if (compact && !example.python) return "output";
  if (example.preview) return "hir";
  if (example.id === "ssa") return "mir";
  return example.python ? "bytecode" : "output";
}

type Definition = [
  id: string, title: string, group: string, summary: string, guide: string, python?: Example["python"],
];

export const examples: Definition[] = [
  ["squares", "Sum of squares", "Collections", "Chain map and sum to square five numbers and add the results.", "language/#uniform-calls"],
  ["call_selection", "Choosing a sum", "Basics", "Compare a cart’s discounted price, the checkout total with delivery and the original sum of its prices. See which function each call selects.", "standard_library/#choosing-a-function"],
  ["hello", "Hello, Goo!", "Basics", "Start with a main function and print a line of text.", "language/#source-and-values"],
  ["ssa", "Branches and loops", "Basics", "Change the limit to sum odd or even numbers. In MIR, follow the first value into the loop and see how the running total changes.", "compiler/#typed-ssa-mir"],
  ["add", "Gradual typing", "Python", "Choose add, add_integers or add_i32 to see how the same + uses Python dispatch, arbitrary precision or wrapping arithmetic.", "python/#accelerate-wrapping-addition",
    { code: 'import add\nprint(add.add("go", "o"))\nprint(add.add_integers(2147483647, 1))\nprint(add.add_i32(2147483647, 1))' }],
  ["nullable", "Nullable values", "Types", "Check None directly and use ?. to greet a user only when a name is available.", "language/#nullable-values"],
  ["propagation", "Returning a failure", "Types", "Compare two uses of n! + 1. Select advance to see its inferred Result in HIR and RAISE_VARARGS in Python bytecode.", "language/#propagating-a-failure"],
  ["saved_result", "Saving a result", "Types", "Choose delayed in MIR and find the print before branch_result. Switch to Bytecode to see when Python raises the saved failure.", "language/#saving-a-result"],
  ["exceptions", "Catching exceptions", "Types", "Read a setting and distinguish a missing key from an invalid number. Select read in MIR to see both operations share one handler.", "language/#capturing-a-runtime-exception"],
  ["context_outcomes", "Handling a failed batch", "Types", "Commit a batch, skip an empty one and turn a negative size into a message. Inspect step in HIR to see the exit hook.", "language/#handling-a-failure-in-exit"],
  ["transparent", "Transparent enums", "Types", "Pass strings, bytes and None directly to an enum, then match its named variants.", "language/#transparent-enums"],
  ["readings", "Union types", "Types", "Work with numbers and strings in one list, then narrow each value with is.", "language/#unions-and-overloads"],
  ["dispatch", "Multiple dispatch", "Types", "Render a temperature, a status message and a missing reading. Select a signature in HIR to find its implementation, then follow the branches in MIR.", "language/#unions-and-overloads"],
  ["sequence", "Structural interfaces", "Types", "Read the last item of a list or a string through the same Sequence interface.", "language/#interface-protocols"],
  ["collections", "Word counts", "Collections", "Count names with a generic dictionary. Inspect tally in the IR tab to see its inferred key requirement.", "language/#inferred-type-requirements"],
  ["closures", "Functions as values", "Basics", "Capture a value in a closure and pass it to a generic function.", "language/#collections-and-functions-as-values"],
  ["grades", "Matching ranges", "Types", "Match scores against ranges and handle missing and invalid grades.", "language/#named-data-and-matching"],
  ["primitives", "Python primitives", "Basics", "Calculate with large integers, complex numbers and UTF-8 bytes.", "primitives/"],
  ["patterns", "Matching events", "Collections", "Read an event stream with enum patterns and skip missing readings.", "language/#named-data-and-matching"],
  ["numpy_polars", "NumPy and Polars", "Python", "Calculate batch throughput and find the nearest points. Follow a Polars table into NumPy and back.", "python/#use-numpy-and-polars", {
    packages: "NumPy and Polars",
    code: `import numpy as np
import polars as pl
from numpy_polars import rank_by_distance

points = pl.DataFrame({
  "name": ["oak", "ash"],
  "x": [4.0, 3.0],
  "y": [5.0, 1.0],
})
print(rank_by_distance(points, np.array([1.0, 1.0])).rows())`,
  }],
  ["tensors", "PyTorch models", "Python", "Describe a model with a forward method and return the original tensor.", "python/#call-a-model-through-an-interface",
    { packages: "PyTorch", code: "import tensors, torch\nx = torch.tensor([1.0])\nassert tensors.run(torch.nn.Identity(), x) is x" }],
  ["records", "Binary records", "Collections", "Split UTF-8 labels from a binary payload and handle an absent separator.", "language/#ranges-slices-and-buffers"],
  ["context", "Context managers", "Python", "Write to a Python text stream and let with close it on return.", "python/#use-a-python-context-manager",
    { code: 'import context\nprint(context.greeting("Goo"))' }],
  ["badges", "Mutable byte arrays", "Collections", "Turn a byte literal into a bytearray and replace a slice with a formatted badge number.", "language/#ranges-slices-and-buffers"],
  ["trace_training", "Tracing a training step", "Types", "Watch a batch enter and exit a with block, even when an empty batch skips the update.", "macros/"],
];
