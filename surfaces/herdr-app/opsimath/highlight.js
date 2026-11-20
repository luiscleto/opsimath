// Splits code into runs of one kind each: comment, string, keyword, type, function, constant,
// attribute, property, or null for the rest. Rust in full; C-like languages, Python, TOML,
// shell and JSON in general. A language it does not know gives null.

const words = (text) => new Set(text.split(" "));

const RUST = words("as async await break const continue crate dyn else enum extern fn for if impl in let loop " +
  "match mod move mut pub ref return self Self static struct super trait type unsafe use where while yield");
const RUST_TYPES = words("bool char str i8 i16 i32 i64 i128 isize u8 u16 u32 u64 u128 usize f32 f64");
const C_LIKE = words("abstract async await break case catch class const continue default defer delete do else " +
  "enum export extends extern final finally for func function go goto if implements import in instanceof " +
  "interface let namespace new package private protected public range return select sizeof static struct " +
  "super switch this throw throws try type typedef typeof union var void volatile while with yield");
const C_TYPES = words("auto bool boolean byte char double float int int8 int16 int32 int64 long short signed " +
  "string uint uint8 uint16 uint32 uint64 unsigned");
const PYTHON = words("and as assert async await break class continue def del elif else except finally for from " +
  "global if import in is lambda nonlocal not or pass raise return try while with yield");
const SHELL = words("case do done elif else esac export fi for function if in local return then until while");
const CONSTANTS = words("true false null nil None True False undefined");

// Each rule is a kind and a pattern tried at the current position, in order.
const NUMBER = /(?:0x[\da-fA-F_]+|0o[0-7_]+|0b[01_]+|\d[\d_]*(?:\.\d[\d_]*)?(?:[eE][+-]?\d+)?)(?:[iu](?:8|16|32|64|128|size)|f32|f64|[uUlLfF]+)?(?!\w)/y;
const IDENT = /[A-Za-z_]\w*/y;

const RULES = {
  rust: [
    ["comment", /\/\/[^\n]*|\/\*[\s\S]*?(?:\*\/|$)/y],
    ["attribute", /#!?\[[^\]\n]*\]?/y],
    ["string", /b?r(#*)"[\s\S]*?(?:"\1|$)|b?"(?:\\[\s\S]|[^\\"])*"?/y],
    ["string", /b?'(?:\\(?:x[\da-fA-F]{2}|u\{[\da-fA-F_]{1,6}\}|.)|[^\\'\n])'/y],
    ["constant", /'[A-Za-z_]\w*/y],
    ["constant", NUMBER],
    ["function", /[A-Za-z_]\w*!(?=\s*[([{])/y],
  ],
  clike: [
    ["comment", /\/\/[^\n]*|\/\*[\s\S]*?(?:\*\/|$)/y],
    ["attribute", /(?<=^|\n)[ \t]*#[ \t]*\w+[^\n]*/y],
    ["string", /"(?:\\[\s\S]|[^\\"\n])*"?|'(?:\\[\s\S]|[^\\'\n])*'?|`(?:\\[\s\S]|[^\\`])*`?/y],
    ["attribute", /@[A-Za-z_]\w*/y],
    ["constant", NUMBER],
  ],
  python: [
    ["comment", /#[^\n]*/y],
    ["string", /[rbfuRBFU]{0,2}(?:"""[\s\S]*?(?:"""|$)|'''[\s\S]*?(?:'''|$)|"(?:\\[\s\S]|[^\\"\n])*"?|'(?:\\[\s\S]|[^\\'\n])*'?)/y],
    ["attribute", /@[A-Za-z_][\w.]*/y],
    ["constant", NUMBER],
  ],
  toml: [
    ["comment", /#[^\n]*/y],
    ["type", /(?<=^|\n)[ \t]*\[\[?[^\]\n]*\]?\]?/y],
    ["property", /(?<=^|\n)[ \t]*[\w.\-"']+(?=[ \t]*=)/y],
    ["string", /"""[\s\S]*?(?:"""|$)|'''[\s\S]*?(?:'''|$)|"(?:\\[\s\S]|[^\\"\n])*"?|'[^'\n]*'?/y],
    ["constant", /\d{4}-\d\d-\d\d(?:[T ][\d:.]+(?:Z|[+-]\d\d:\d\d)?)?/y],
    ["constant", NUMBER],
  ],
  shell: [
    ["comment", /(?<=^|[\s;])#[^\n]*/y],
    ["string", /"(?:\\[\s\S]|[^\\"])*"?|'[^']*'?/y],
    ["constant", /\$(?:\{[^}\n]*\}?|\w+|[@*#?$!-])/y],
    ["constant", NUMBER],
  ],
  json: [
    ["property", /"(?:\\.|[^\\"\n])*"(?=\s*:)/y],
    ["string", /"(?:\\.|[^\\"\n])*"?/y],
    ["constant", /-?\d+(?:\.\d+)?(?:[eE][+-]?\d+)?/y],
  ],
};

const LANGUAGES = {
  rust: "rust", rs: "rust",
  c: "clike", h: "clike", cpp: "clike", "c++": "clike", cc: "clike", hpp: "clike", cs: "clike", csharp: "clike",
  java: "clike", kotlin: "clike", kt: "clike", swift: "clike", go: "clike", golang: "clike",
  js: "clike", javascript: "clike", jsx: "clike", mjs: "clike", ts: "clike", typescript: "clike", tsx: "clike",
  python: "python", py: "python",
  toml: "toml",
  sh: "shell", bash: "shell", shell: "shell", zsh: "shell", console: "shell",
  json: "json", jsonc: "json", json5: "json",
};

function word(language, text, rest) {
  if (CONSTANTS.has(text)) return "constant";
  if (language === "rust") {
    if (RUST.has(text)) return "keyword";
    if (RUST_TYPES.has(text) || /^[A-Z]/.test(text)) return "type";
  } else if (language === "clike") {
    if (C_LIKE.has(text)) return "keyword";
    if (C_TYPES.has(text) || /^[A-Z]\w*[a-z]/.test(text)) return "type";
  } else if (language === "python") {
    if (PYTHON.has(text)) return "keyword";
    if (/^[A-Z]\w*[a-z]/.test(text)) return "type";
  } else if (language === "shell") {
    return SHELL.has(text) ? "keyword" : null;
  } else {
    return null;
  }
  return /^\s*\(/.test(rest) ? "function" : null;
}

// Lines of runs, or null when the language is not one this knows.
export function highlight(code, name) {
  const language = LANGUAGES[(name ?? "").toLowerCase()];
  if (!language) return null;
  const rules = RULES[language];
  const runs = [];
  const push = (kind, text) => {
    const last = runs.at(-1);
    if (last && last.kind === kind) last.text += text;
    else runs.push({ kind, text });
  };
  let at = 0;
  while (at < code.length) {
    let matched = false;
    for (const [kind, pattern] of rules) {
      pattern.lastIndex = at;
      const found = pattern.exec(code);
      if (found && found[0]) {
        push(kind, found[0]);
        at += found[0].length;
        matched = true;
        break;
      }
    }
    if (matched) continue;
    IDENT.lastIndex = at;
    const ident = IDENT.exec(code);
    if (ident) {
      at += ident[0].length;
      push(word(language, ident[0], code.slice(at, at + 40)), ident[0]);
    } else {
      push(null, code[at]);
      at += 1;
    }
  }
  const lines = [[]];
  for (const run of runs) {
    run.text.split("\n").forEach((part, i) => {
      if (i > 0) lines.push([]);
      if (part) lines.at(-1).push({ kind: run.kind, text: part });
    });
  }
  return lines;
}
