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
    return `<button class="hir-source" type="button" title="Select source" data-start="${span.start}" data-end="${span.end}">${line}</button>`;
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

export function typedTree(hir: Artifacts["hir"], index: number): TypedRow[] {
  const fn = hir.functions[index];
  const rows: TypedRow[] = [{ text: shortSignature(fn.signature), span: fn.span }];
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
    if (choice) text += "  // " + choice;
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
  visit(fn.body, "  ");
  return rows;
}

function value(data: unknown): string {
  return typeof data === "string" ? data : JSON.stringify(data);
}

function operation(op: unknown) {
  if (typeof op !== "object" || !op) return value(op);
  const [name, args] = Object.entries(op)[0];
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

function block(items: unknown[], indent: string): string {
  return items.map(item => {
    if (!item || typeof item !== "object") return indent + value(item);
    const [name, args] = Object.entries(item)[0];
    const nested = (code: unknown[]) => " {\n" + block(code, indent + "  ") + "\n" + indent + "}";
    switch (name) {
      case "Set":
        return indent + `v${args[0]} = ${operation(args[1])}`;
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
        return indent + operation(item);
    }
  }).join("\n");
}

export function instructions(ir: Artifacts["ir"], index: number) {
  const fn = ir.functions[index];
  const contract = ir.type_requirements?.find(item => item.function === index);
  const signature = contract?.signature ?? `fn ${fn.name}(${fn.params.map(value).join(", ")}) -> ${value(fn.result)}`;
  const results = fn.result_slots?.map(reg => "v" + reg).join(", ");
  return `${signature}
  // ${fn.locals} locals${results ? " · Result slots " + results : ""}
${block(fn.body, "  ")}`;
}

export function bytecode(source: string) {
  return escape(source).replace(/^(\s*\d+)( +)([A-Z0-9_]+)/gm,
    '<span class="syn-comment">$1</span>$2<span class="syn-call">$3</span>');
}

// Work on the compiler's plain text. Quoted data, including strings
// that look like block labels or markup, stays a single escaped token.
export function mirMarkup(source: string) {
  return source.split("\n").map(line => {
    let body = "";
    let end = 0;
    for (const token of line.matchAll(/"(?:\\.|[^"\\])*"|%\d+|(?<= )bb\d+\b/g)) {
      const name = token[0];
      const start = token.index;
      const block = name.startsWith("bb");
      // A type can itself be named bb1. Only a label at the start of
      // a block or a terminator can name a control-flow destination.
      if (name.startsWith('"')) continue;
      if (block && start !== 2 && (!line.startsWith("    ") || line.startsWith("    %"))) continue;
      body += highlight(line.slice(end, start));
      end = start + name.length;
      const definition = block ? start === 2 : line[end] === ":";
      const label = block ? "Go to block" : "Find definition of";
      body += `<button type="button" data-mir="${name}"${definition ? ' data-definition' : ''} title="${label} ${name}">${name}</button>`;
    }
    return body + highlight(line.slice(end));
  }).join("\n");
}
