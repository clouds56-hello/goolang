import type { Artifacts, HirNode, HirTarget, SourceSpan } from "./compiler.ts";
import { escape, highlight } from "./syntax.ts";

export interface TypedRow {
  text: string;
  span?: SourceSpan;
}

export function entryDeclaration({ hir, ir }: Artifacts) {
  const index = hir.functions.findIndex(fn => fn.linked_function === (ir.entry ?? 0));
  return Math.max(0, index);
}

export function treeMarkup(rows: TypedRow[]) {
  return rows.map(({ text, span }) => {
    const line = highlight(text);
    if (!span || span.file !== 0 || span.end <= span.start) return line;
    // Preserve the text for copying. Align wrapped effects with their call.
    const indent = text.length - text.trimStart().length;
    return `<button class="hir-source" type="button" title="Select source" style="--depth:${indent}ch" data-start="${span.start}" data-end="${span.end}">${line}</button>`;
  }).join("\n");
}

function shortSignature(signature: string) {
  return signature.replaceAll(": dynamic Python value", ": dynamic");
}

function signature(hir: Artifacts["hir"], target: HirTarget) {
  const fn = hir.functions[target.declaration];
  const args = Object.entries(target.type_arguments ?? {}).map(([name, ty]) => name + " = " + ty);
  return shortSignature(fn.signature) + (args.length ? "  [" + args.join(", ") + "]" : "");
}

function resolution(hir: Artifacts["hir"], node: HirNode) {
  if (node.target) return signature(hir, node.target);
  switch (node.dispatch) {
    case "multi": return "multiple dispatch";
    case "python": return "Python dispatch";
    case "primitive": return node.ty === "int" && node.kind === "Binary" ? "arbitrary-precision integer" : "primitive";
    case "wrapping_i32": return "wrapping i32";
    case "indirect": return "indirect call";
    case "concatenation": return "concatenation";
    case "function": return "function call";
    default: return "";
  }
}

export function typedTree(hir: Artifacts["hir"], index: number, variant?: string): TypedRow[] {
  const fn = hir.functions[index];
  const selected = fn.body.kind === "TileKernel"
    ? fn.body.children?.find(node => node.label === variant) : undefined;
  const rows: TypedRow[] = [{ text: shortSignature(fn.signature), span: selected?.span ?? fn.span }];
  const contract = hir.type_requirements?.find(item => item.function === index);
  if (fn.linked_function === null) rows.push({ text: "  // Removed during linking" });
  if (fn.implicit_python_result) rows.push({ text: "  // Implicit Python result" });
  if (contract?.inferred.length) rows.push({ text: "  // Inferred " + contract.inferred.join(", ") });
  function visit(node: HirNode, indent: string) {
    let text = indent + node.kind;
    if (node.label) text += " " + node.label;
    if (node.ty) text += ": " + node.ty;
    if (node.coerced_to) text += " -> " + node.coerced_to;
    const choice = resolution(hir, node);
    const effects = node.effects?.map(e => e.access.replace("_", "/") + " " + e.buffer);
    const details = [choice, ...(effects ?? [])].filter(Boolean);
    if (details.length) text += "  // " + details.join(", ");
    rows.push({ text, span: node.span });
    for (const target of node.alternatives ?? []) {
      rows.push({
        text: indent + "  " + signature(hir, target),
        span: hir.functions[target.declaration].span,
      });
    }
    for (const child of node.children ?? []) visit(child, indent + "  ");
  }
  for (const param of fn.params) {
    if (!param.default) continue;
    rows.push({ text: "  Default " + param.pattern + ": " + param.ty, span: param.span });
    visit(param.default, "    ");
  }
  visit(selected ?? fn.body, "  ");
  return rows;
}

function value(data: unknown): string {
  if (data && typeof data === "object") {
    if ("PythonClass" in data) return String(data.PythonClass);
    if ("Tuple" in data && Array.isArray(data.Tuple)) return "(" + data.Tuple.map(value).join(", ") + ")";
  }
  return typeof data === "string" ? data : JSON.stringify(data);
}

function operation(op: unknown, ir: Artifacts["ir"]) {
  if (typeof op !== "object" || !op) return value(op);
  const [name, args] = Object.entries(op)[0];
  if (name === "TilePlan") return "TilePlan @" + args;
  if (name === "ListWithCapacity" || name === "Return") return name + " v" + args;
  if (name === "Push" && Array.isArray(args)) return "Push v" + args[0] + ", v" + args[1];
  if (name === "Python" && args && typeof args === "object" && "Imported" in args) {
    return "Python.Imported " + JSON.stringify(args.Imported);
  }
  if (name === "Call" && Array.isArray(args)) {
    const fn = ir.functions[args[0]];
    const regs = args[1].map((slot: number) => "v" + slot);
    return "Call @" + fn.name.replace(/^@/, "") + "(" + regs.join(", ") + ")";
  }
  if (name === "Scalar" && args && typeof args === "object") {
    if ("Float" in args) return "Scalar Float " + args.Float;
    if ("Complex" in args) return "Scalar Complex " + args.Complex.join(", ");
  }
  const operands = Array.isArray(args) ? args.map(arg => JSON.stringify(arg)).join(", ") : JSON.stringify(args);
  return name + " " + operands;
}

function exceptionFilter(type: unknown): string {
  if (type === "PyObject") return "Exception";
  if (type && typeof type === "object") {
    if ("Exception" in type) return String(type.Exception);
    if ("Union" in type && Array.isArray(type.Union)) return type.Union.map(exceptionFilter).join(" | ");
  }
  return value(type);
}

function block(items: unknown[], indent: string, ir: Artifacts["ir"]): string {
  return items.map(item => {
    if (!item || typeof item !== "object") return indent + value(item);
    const [name, args] = Object.entries(item)[0];
    const nested = (code: unknown[]) => " {\n" + block(code, indent + "  ", ir) + "\n" + indent + "}";
    switch (name) {
      case "Set":
        return indent + `v${args[0]} = ${operation(args[1], ir)}`;
      case "If":
        return indent + `If v${args[0]}` + nested(args[1]) + (args[2].length ? " Else" + nested(args[2]) : "");
      case "Loop":
        return indent + "Loop" + nested(args);
      case "With":
        return indent + "With " + (args[1] === null ? "" : `v${args[1]} = `) + `v${args[0]}` + nested(args[2]);
      case "Finally":
        return indent + "Try" + nested(args[0]) + " Finally" + nested(args[1]);
      case "Catch":
        return indent + "Try" + nested(args.body) +
          ` Catch v${args.error}: ${exceptionFilter(args.filter)}` + nested(args.handler);
      default:
        return indent + operation(item, ir);
    }
  }).join("\n");
}

// The host applies decorators and binds methods when it builds the class.
// Those operations do not appear in the function's own instruction stream.
function pythonBinding(ir: Artifacts["ir"], index: number) {
  for (const cls of Object.values(ir.python_classes ?? {})) {
    const method = Object.values(cls.methods).find(member => member.function === index);
    if (!method) continue;
    const binding = method.is_static ? "static" : "instance";
    const decorators = (method.decorators ?? []).map(path => `  // @${path}\n`).join("");
    return `  // Python ${binding} method on ${cls.name} · base ${cls.base}\n${decorators}`;
  }
  return "";
}

export function instructions(ir: Artifacts["ir"], index: number) {
  const fn = ir.functions[index];
  const contract = ir.type_requirements?.find(item => item.function === index);
  const signature = contract?.signature ?? `fn ${fn.name}(${fn.params.map(value).join(", ")}) -> ${value(fn.result)}`;
  const results = fn.result_slots?.map(reg => "v" + reg).join(", ");
  return `${signature}
${pythonBinding(ir, index)}  // ${fn.locals} locals${results ? " · Result slots " + results : ""}
${block(fn.body, "  ", ir)}`;
}

export function bytecode(source: string) {
  return escape(source).replace(/^(\s*\d+)( +)([A-Z0-9_]+)/gm,
    '<span class="syn-comment">$1</span>$2<span class="syn-call">$3</span>');
}

// Work on the compiler's plain text. Quoted data, including strings
// that look like block labels or markup, stays a single escaped token.
export function symbolMarkup(source: string, language: "goo" | "tile" = "goo") {
  const tile = language === "tile";
  const tokens = tile ? /"(?:\\.|[^"\\])*"|%\d+|[\p{ID_Start}_]\p{ID_Continue}*/gu : /"(?:\\.|[^"\\])*"|%\d+|(?<= )bb\d+\b/g;
  const buffers = new Set<string>();
  let scope = "";
  return source.split("\n").map(line => {
    // Every candidate has its own buffers and starts numbering at %0.
    if (tile) {
      const candidate = line.match(/^  candidate (\d+) of \d+$/);
      if (candidate) {
        scope = candidate[1] + ".";
        buffers.clear();
      }
    }
    let body = "";
    let end = 0;
    for (const token of line.matchAll(tokens)) {
      const name = token[0];
      if (name.startsWith('"')) continue;
      const start = token.index;
      const next = start + name.length;
      const block = !tile && name.startsWith("bb");
      // A type can itself be named bb1. Only a label at the start of
      // a block or a terminator can name a control-flow destination.
      if (block && start !== 2 && (!line.startsWith("    ") || line.startsWith("    %"))) continue;
      if (tile && !name.startsWith("%")) {
        if (line.startsWith(": Buffer<", next)) buffers.add(name);
        else if (!buffers.has(name) || !(line[next] === "[" || /(?:read|write) $/.test(line.slice(0, start))
          || line.startsWith("  return "))) continue;
      }
      body += highlight(line.slice(end, start), language);
      end = next;
      const definition = block ? start === 2 : line[end] === ":";
      const label = block ? "Go to block" : "Find definition of";
      body += `<button type="button" data-symbol="${scope}${escape(name)}"${definition ? ' data-definition' : ''} title="${label} ${escape(name)}">${escape(name)}</button>`;
    }
    return body + highlight(line.slice(end), language);
  }).join("\n");
}
