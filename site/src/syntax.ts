export function escape(text: string) {
  return text.replaceAll("&", "&amp;").replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;").replaceAll('"', "&quot;").replaceAll("'", "&#39;");
}

export function json(data: unknown) {
  return JSON.stringify(data).replaceAll("<", "\\u003c");
}

const keywords = new Set((
  "as assert break const continue else enum false fn for from if impl import in interface is let " +
  "loop macro match mod multi mut pub return self struct true type use where while with yield def try except pass class"
).split(" "));
const types = new Set(("bool bytes bytearray char complex dict f32 f64 float int list set str tuple " +
  "i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 usize isize None Some Ok Err True False").split(" "));
const common = /(?:b|f|r)?"(?:\\[^\n]|[^"\\\n])*"?|'(?:\\[^\n]|[^'\\\n])*'?|\b(?:0x[\da-fA-F_]+|\d[\d_]*(?:\.[\d_]+)?)\b|[a-zA-Z_]\w*|=>|->|::|[+*=!%&|~-]/;
const tileKeywords = new Set("kernel target variant grid reverse order threads candidate parallel pipelined stages serial clip call read write".split(" "));
const tileOps = new Set(("alloc_fragment alloc_shared load store bind scalar index copy clear fill gemm " +
  "reduce_sum reduce_mean reduce_min reduce_max").split(" "));
const tokens = {
  tile: new RegExp("%\\d+|@[\\w:]+|" + common.source, "g"),
  goo: new RegExp(`//[^\\n]*|#\\w*|\\$|\\?\\.?|` + common.source, "g"),
  python: new RegExp(`#[^\\n]*|` + common.source, "g"),
};

function kind(value: string, next: string, language: keyof typeof tokens) {
  if (language === "tile") {
    if (tileKeywords.has(value)) return "kw";
    if (tileOps.has(value) || value.startsWith("@")) return "call";
    if (value.startsWith("%") || value === "dtype") return "type";
  }
  if (value.startsWith("//")) return "comment";
  if (value.startsWith("#")) return language === "python" ? "comment" : value === "#" ? "op" : "call";
  if (/^[bfr]?["']/.test(value)) return "str";
  if (/^\d/.test(value)) return "num";
  if (keywords.has(value)) return "kw";
  if (types.has(value) || /^[A-Z]/.test(value)) return "type";
  if (/^\W/.test(value)) return "op";
  if (next === "(") return "call";
}

// Match the source, then escape both the gaps and the tokens. Never run
// replacements over already highlighted HTML or use editor text as HTML.
export function highlight(source: string, language: keyof typeof tokens = "goo") {
  let result = "";
  let end = 0;
  for (const match of source.matchAll(tokens[language])) {
    const start = match.index;
    const value = match[0];
    const color = kind(value, source[start + value.length], language);
    if (!color) continue;
    result += escape(source.slice(end, start));
    let body = escape(value);
    if (value.startsWith('f"')) {
      body = body.replace(/\{[a-zA-Z_]\w*\}/g, '<span class="syn-num">$&</span>');
    }
    result += `<span class="syn-${color}">${body}</span>`;
    end = start + value.length;
  }
  return result + escape(source.slice(end));
}

export function lineNumbers(source: string) {
  return source.split("\n").map((_, i) => i + 1).join("\n");
}
