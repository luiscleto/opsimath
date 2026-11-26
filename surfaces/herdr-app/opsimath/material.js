// What a message shows, from the blocks opsi gives it, and the files it carries or the
// box will send, apart from drawing, so that node can check them:
// surfaces/herdr-app/conversation.test.mjs.

import { records, own } from "./conversation.js";

// What a session may send, as opsi allows it: each type with the extensions a file of it
// may have, how a reason names it, and the names `xdg-mime query filetype` may give it:
// its own, the aliases shared-mime-info lists for it, an animated PNG for a PNG, and for
// Ogg the kinds of Ogg audio.
const SESSION_TYPES = new Map([
  ["image/png", [["png"], "a PNG", ["image/png", "image/apng"]]],
  ["image/jpeg", [["jpg", "jpeg"], "a JPEG", ["image/jpeg", "image/pjpeg"]]],
  ["image/gif", [["gif"], "a GIF", ["image/gif"]]],
  ["image/webp", [["webp"], "a WebP", ["image/webp"]]],
  ["application/pdf", [["pdf"], "a PDF", ["application/pdf", "application/x-pdf", "application/acrobat", "application/nappdf", "image/pdf"]]],
  ["audio/mpeg", [["mp3"], "an MP3", ["audio/mpeg", "audio/mp3", "audio/x-mp3", "audio/x-mpeg", "audio/x-mpg"]]],
  ["audio/wav", [["wav"], "a WAV", ["audio/wav", "audio/x-wav", "audio/vnd.wave"]]],
  ["audio/mp4", [["m4a"], "an M4A", ["audio/mp4", "audio/x-m4a", "audio/m4a"]]],
  ["audio/ogg", [["ogg", "oga", "opus"], "an Ogg", ["audio/ogg", "audio/x-ogg", "audio/x-vorbis+ogg", "audio/x-opus+ogg", "audio/x-flac+ogg", "audio/x-speex+ogg"]]],
  ["audio/flac", [["flac"], "a FLAC", ["audio/flac", "audio/x-flac"]]],
  ["video/mp4", [["mp4", "m4v"], "an MP4", ["video/mp4", "video/mp4v-es", "video/x-m4v"]]],
  ["video/quicktime", [["mov"], "a QuickTime", ["video/quicktime"]]],
  ["video/webm", [["webm"], "a WebM", ["video/webm"]]],
  ["video/x-matroska", [["mkv"], "a Matroska", ["video/x-matroska", "video/matroska"]]],
]);
const TONES = new Map([["note", "note"], ["important", "note"], ["tip", "tip"], ["warning", "warning"], ["caution", "warning"]]);
const MARKER = /^ {0,3}> ?\[!(note|tip|warning|important|caution)\]\s*$/i;
const QUOTED = /^ {0,3}>/;
const FENCE = /^ {0,3}(`{3,}|~{3,})/;
const LIST_ITEM = /^ {0,3}([-*+]|\d{1,9}[.)])(\s|$)/;
const INDENTED = /^( {4}| {0,3}\t)/;
// Lines that are blocks of their own, which end a paragraph and so any code span in it.
const HEADING = /^ {0,3}#{1,6}(\s|$)/;
const RULE = /^ {0,3}([-*_])( *\1){2,} *$/;

const text = (value) => (typeof value === "string" ? value : null);
const trimmed = (value) => value.replace(/^([ \t]*\n)+/, "").replace(/\s+$/, "");

// Which lines are code, as Markdown reads them: inside a fence, or indented after a blank
// line outside a list.
function codeLines(lines) {
  const code = [];
  let fence = null;
  let indented = false;
  let list = false;
  let blank = true;
  for (const line of lines) {
    if (fence) {
      code.push(true);
      const close = /^ {0,3}(`{3,}|~{3,})\s*$/.exec(line);
      if (close && close[1][0] === fence[0] && close[1].length >= fence.length) fence = null;
      continue;
    }
    const empty = !line.trim();
    const open = FENCE.exec(line);
    if (open && !(open[1][0] === "`" && line.slice(line.indexOf(open[1]) + open[1].length).includes("`"))) {
      fence = open[1];
      indented = false;
      blank = false;
      code.push(true);
      continue;
    }
    if (indented && (empty || INDENTED.test(line))) {
      code.push(true);
      continue;
    }
    indented = !empty && INDENTED.test(line) && blank && !list;
    if (indented) {
      code.push(true);
      continue;
    }
    if (!empty && !INDENTED.test(line)) list = LIST_ITEM.test(line) || (list && !blank);
    blank = empty || HEADING.test(line) || RULE.test(line);
    code.push(false);
  }
  return code;
}

// Prose in parts: a quote whose first line is a callout's marker alone is a callout of its
// kind, without the marker; the rest stays prose. Each part is numbered by `seg`.
export function callouts(prose) {
  const found = [];
  let rows = [];
  const flush = () => {
    const body = trimmed(rows.join("\n"));
    if (body) found.push({ kind: "prose", text: body });
    rows = [];
  };
  const lines = prose.split("\n");
  const code = codeLines(lines);
  for (let i = 0; i < lines.length; i++) {
    const first = i === 0 || code[i - 1] || !QUOTED.test(lines[i - 1]);
    const marker = !code[i] && first ? MARKER.exec(lines[i]) : null;
    if (!marker) {
      rows.push(lines[i]);
      continue;
    }
    flush();
    const body = [];
    while (i + 1 < lines.length && !code[i + 1] && QUOTED.test(lines[i + 1])) body.push(lines[++i].replace(/^ {0,3}> ?/, ""));
    found.push({ kind: "callout", tone: TONES.get(marker[1].toLowerCase()), text: trimmed(body.join("\n")) });
  }
  flush();
  return found.map((part, seg) => ({ ...part, seg }));
}

// A session's message as the parts it shows, in order, each with `at`, the place of its
// block: prose and callouts, code, a formula, a hint, and a file with its caption. A
// block of a kind the panel does not know is its source, as prose, and a file no block
// places follows the rest. From an opsi that gives no blocks, the text is one prose block
// and the files follow it.
export function parts(message) {
  const files = Array.isArray(message?.attachments) ? message.attachments : [];
  if (!Array.isArray(message?.blocks)) {
    const said = trimmed(String(message?.text ?? ""));
    return [
      ...(said ? [{ kind: "prose", text: said, seg: 0, at: 0 }] : []),
      ...records(files).map((file, index) => ({ kind: "file", index, file, caption: "", at: 1 + index })),
    ];
  }
  const blocks = message.blocks;
  const shown = new Set();
  const found = [];
  blocks.forEach((block, at) => {
    if (block === null || typeof block !== "object" || Array.isArray(block)) return;
    const source = text(block.source) ?? "";
    if (block.kind === "prose") {
      for (const part of callouts(text(block.text) ?? source)) found.push({ ...part, at });
    } else if (block.kind === "code" && text(block.text) !== null) {
      const info = (text(block.info) ?? "").trim().split(/\s+/)[0];
      const kind = info.toLowerCase() === "hint" ? "hint" : info.toLowerCase() === "math" ? "formula" : "code";
      found.push({ kind, info, text: trimmed(block.text), at });
    } else if (block.kind === "file" && Number.isInteger(block.file) && records([files[block.file]]).length) {
      shown.add(block.file);
      found.push({ kind: "file", index: block.file, file: files[block.file], caption: text(block.caption) ?? "", at });
    } else if (source.trim()) {
      found.push({ kind: "prose", text: trimmed(source), seg: 0, at });
    }
  });
  files.forEach((file, index) => {
    if (!shown.has(index) && records([file]).length) found.push({ kind: "file", index, file, caption: "", at: blocks.length + index });
  });
  const hints = found.filter((part) => part.kind === "hint");
  hints.forEach((part, i) => { part.number = hints.length > 1 ? i + 1 : null; });
  return found;
}

// Prose for the text view, where picture syntax of any form reads as the text it is: the
// place of a file is opsi's to say. Code spans and code blocks stay as written.
export function markdownOf(prose) {
  const lines = prose.split("\n");
  const code = codeLines(lines);
  const out = [];
  let paragraph = [];
  const flush = () => {
    if (paragraph.length) out.push(...outsideSpans(paragraph.join("\n")).split("\n"));
    paragraph = [];
  };
  let quoted = false;
  lines.forEach((line, i) => {
    if (code[i] || !line.trim()) {
      flush();
      out.push(line);
      return;
    }
    if (HEADING.test(line) || RULE.test(line) || LIST_ITEM.test(line) || QUOTED.test(line) !== quoted) flush();
    quoted = QUOTED.test(line);
    paragraph.push(line);
    if (HEADING.test(line) || RULE.test(line)) flush();
  });
  flush();
  return out.join("\n");
}

// `![` outside code spans, escaped so that it opens no picture. A run of backticks opens a
// span only when a run of the same length closes it; a backslash before a run takes its
// first backtick out of it.
function outsideSpans(paragraph) {
  const runs = [...paragraph.matchAll(/`+/g)].map((m) => {
    const slashes = /\\*$/.exec(paragraph.slice(0, m.index))[0].length;
    return slashes % 2 ? { at: m.index + 1, length: m[0].length - 1 } : { at: m.index, length: m[0].length };
  }).filter((run) => run.length > 0);
  const escape = (part) => part.replaceAll("![", "!\\[");
  let out = "";
  let from = 0;
  for (let i = 0; i < runs.length; i++) {
    const close = runs.findIndex((run, j) => j > i && run.length === runs[i].length);
    if (close === -1) continue;
    out += escape(paragraph.slice(from, runs[i].at)) + paragraph.slice(runs[i].at, runs[close].at + runs[close].length);
    from = runs[close].at + runs[close].length;
    i = close;
  }
  return out + escape(paragraph.slice(from));
}

// A size as opsi counts it, in units of 1,000.
export function sizeWords(bytes) {
  if (!Number.isFinite(bytes)) return "";
  if (bytes < 1000) return `${bytes} B`;
  if (bytes < 1000000) return `${Math.round(bytes / 1000)} kB`;
  const mb = bytes / 1000000;
  return `${mb < 10 ? mb.toFixed(1) : mb.toFixed(0)} MB`;
}

// A media type in the learner's words.
export function typeWords(type) {
  if (typeof type !== "string") return "file";
  const [kind, sub = ""] = type.split("/");
  if (kind === "image") return `${sub === "svg+xml" ? "SVG" : sub.toUpperCase()} image`;
  if (kind === "text") return "text";
  if (kind === "audio" || kind === "video") return kind;
  return own({ "application/pdf": "PDF", "application/octet-stream": "file" }, type) ?? type;
}

export const fileWords = (file) => [typeWords(file.type), sizeWords(file.size)].filter(Boolean).join(" · ");

// A name opsi gives a copy: no separator or control character, no leading dot or dash, and
// `@` only in `@2x` or `@3x` just before the extension.
const COPY_NAME = /^(?![.-])(?:[^/\\@\p{Cc}]+|[^/\\@\p{Cc}]+@[23]x\.[^/\\@.\p{Cc}]+)$/u;

// The name of a file of message `id`, when opsi's path for it is the form opsi gives a
// copy: directly in `.opsimath/attachments/<id>/`, under an id of opsi's shape. Null
// otherwise.
export function placed(id, file) {
  const path = text(file?.path);
  if (!text(id) || !/^m\d+$/.test(id) || !path) return null;
  const prefix = `.opsimath/attachments/${id}/`;
  const name = path.startsWith(prefix) ? path.slice(prefix.length) : "";
  return COPY_NAME.test(name) ? name : null;
}

// Resolves a message's file and opens it, in one step on one resolved path: the vault and
// the file, links followed, the file a regular file directly in its message's folder of
// the vault, under a name opsi could give it, with no control character in either path.
// For a session's file, its first bytes are its type's signature, as opsi reads them, and
// its real name has an extension of that type, and where the opener is `xdg-open`, the
// classifier it asks, `xdg-mime query filetype`, gives one of that type's names. Every
// check fails closed: a missing path is not the message's file, and only a tool missing
// or failing on a path that exists is a tool's fault, whatever realpath does with a
// missing one. Exits 64 for a file that is not the message's, 65 for bytes or a name of
// another type, 67 when a tool it needs is missing or failed, 68 when the opener's
// classifier would not take it as that type, else with the opener's status.
// Arguments: vault, message id, name, opener, the session's type or "any", the type's
// names, one word each, then its extensions.
export const OPEN = `nl='
'
for tool in realpath od tr; do command -v "$tool" >/dev/null 2>&1 || exit 67; done
[ -d "$1" ] || exit 64
[ -e "$1/.opsimath/attachments/$2/$3" ] || exit 64
vault=$(realpath -- "$1" && echo x) || exit 67
vault=\${vault%x}; vault=\${vault%"$nl"}
file=$(realpath -- "$1/.opsimath/attachments/$2/$3" && echo x) || exit 67
file=\${file%x}; file=\${file%"$nl"}
case $vault$file in *[[:cntrl:]]*) exit 64;; esac
folder=$vault/.opsimath/attachments/$2
case $file in "$folder"/*) ;; *) exit 64;; esac
name=\${file#"$folder"/}
case $name in ''|*/*|.*|-*) exit 64;; esac
case \${name%.*} in @*|*@*@*) exit 64;; *@[23]x) ;; *@*) exit 64;; esac
case \${name##*.} in *@*) exit 64;; esac
[ -f "$file" ] || exit 64
opener=$4
type=$5
names=$6
shift 6
if [ "$type" != any ]; then
  case $name in *.*) ;; *) exit 65;; esac
  ext=$(printf '%s' "\${name##*.}" | tr '[:upper:]' '[:lower:]') || exit 67
  ok=
  for e do [ "$e" = "$ext" ] && ok=1; done
  [ -n "$ok" ] || exit 65
  bytes=$(od -An -tx1 -N64 "$file") || exit 67
  head=$(printf ' %s' "$bytes" | tr -s ' \\n' '  ') || exit 67
  riff=' 52 49 46 46 ?? ?? ?? ?? '
  ftyp=' ?? ?? ?? ?? 66 74 79 70 '
  case $head in
    ' 89 50 4e 47 0d 0a 1a 0a'*) found=image/png;;
    ' ff d8 ff'*) found=image/jpeg;;
    ' 47 49 46 38 37 61'*|' 47 49 46 38 39 61'*) found=image/gif;;
    ' 25 50 44 46 2d'*) found=application/pdf;;
    ' 1a 45 df a3'*) case $head in *' 42 82 84 77 65 62 6d'*) found=video/webm;; *) found=video/x-matroska;; esac;;
    ' 4f 67 67 53'*) found=audio/ogg;;
    ' 66 4c 61 43'*) found=audio/flac;;
    ' 49 44 33 0'[234]' 00'*|' ff e'[23]*|' ff f'[23ab]*) found=audio/mpeg;;
    $riff'57 45 42 50'*) found=image/webp;;
    $riff'57 41 56 45'*) found=audio/wav;;
    $ftyp'4d 34 41 20'*) found=audio/mp4;;
    $ftyp'71 74 20 20'*) found=video/quicktime;;
    $ftyp'69 73 6f 6d'*|$ftyp'69 73 6f 32'*|$ftyp'6d 70 34 31'*|$ftyp'6d 70 34 32'*|$ftyp'61 76 63 31'*|$ftyp'4d 34 56 20'*) found=video/mp4;;
    *) found=;;
  esac
  [ "$found" = "$type" ] || exit 65
  if [ "$opener" = xdg-open ]; then
    command -v xdg-mime >/dev/null 2>&1 || exit 67
    said=$(xdg-mime query filetype "$file") || exit 67
    case " $names " in *" $said "*) ;; *) exit 68;; esac
    case $said in ''|*[[:space:]]*) exit 68;; esac
  fi
fi
exec "$opener" "$file"`;

// How to open a message's file: the shell's arguments, or why it does not open. The
// learner's own files open whatever they are; a session's only as one of opsi's types,
// and never as an SVG, which runs as a program in whatever opens it.
export function opening(vault, id, file, mine, platform) {
  if (platform === "windows") return { refused: "opening a file here needs a POSIX shell, which this system does not have" };
  const name = placed(id, file);
  if (!name) return { refused: "it is not in its message's folder in the vault" };
  let check = ["any", ""];
  if (!mine) {
    const type = text(file.type) ?? "";
    if (type === "image/svg+xml") return { refused: "a picture of that kind is not shown" };
    const allowed = SESSION_TYPES.get(type);
    if (!allowed) return { refused: `${type || "a file of no type"} is not a type a session may send` };
    check = [type, allowed[2].join(" "), ...allowed[0]];
  }
  return { program: "sh", args: ["-c", OPEN, "sh", vault, id, name, platform === "macos" ? "open" : "xdg-open", ...check] };
}

// The names the desktop's classifier may give a file of a session's `type`.
export const namesOf = (type) => SESSION_TYPES.get(type)?.[2] ?? [];

// Why a file did not open, from the status of the step that opens it; null when it did.
export function notOpened(status, file) {
  if (status === 0) return null;
  if (status === 64) return "it is not a file in its message's folder of the vault";
  if (status === 65) return `its bytes or its name say it is not ${SESSION_TYPES.get(text(file?.type) ?? "")?.[1] ?? "what opsi logged"}`;
  if (status === 67) return "it could not be checked: a tool the check needs (realpath, od, tr or xdg-mime) is missing or failed";
  if (status === 68) return `the system would not open it as ${SESSION_TYPES.get(text(file?.type) ?? "")?.[1] ?? "what opsi logged"}`;
  if (status === 126 || status === 127) return "the system's opener could not be run";
  return "the system's opener could not open it";
}

// The limits on the files of one message, as `opsi config show --json` gives them; null
// from an opsi that cannot attach files.
export function limitsOf(config) {
  const limits = config?.attachments;
  const count = (n) => Number.isInteger(n) && n >= 1;
  return count(limits?.max_files) && count(limits?.max_mb) ? { max_files: limits.max_files, max_mb: limits.max_mb } : null;
}

// Prints one line for each path: "file <bytes>", "folder", "missing", "other" or
// "unreadable".
export const INSPECT = `for f do
  if [ -d "$f" ]; then echo folder
  elif [ ! -e "$f" ]; then echo missing
  elif [ ! -f "$f" ]; then echo other
  elif [ ! -r "$f" ]; then echo unreadable
  elif n=$(wc -c < "$f" 2>/dev/null); then echo "file $n"
  else echo unreadable; fi
done`;

const nameOf = (path) => path.split(/[\\/]/).filter(Boolean).at(-1) ?? path;

// Why opsi would not take the file at `path`, in its words.
const REFUSALS = {
  folder: (path) => `${path} is a folder; attach the files in it one by one, or as one archive`,
  missing: (path) => `there is no file at ${path}; check the path and attach it again`,
  other: (path) => `${path} is not a regular file; save what you want to send in a file and attach that`,
  unreadable: (path) => `${path} could not be read; check that you may open it`,
};

// Dropped paths as the inspection found them: each a file with its size, or opsi's
// refusal. An answer that is not one line of a known shape per path checks nothing, and
// every path of the batch is turned away.
export function inspected(paths, answer) {
  const lines = answer?.code === 0 ? String(answer.stdout).split("\n") : [];
  const known = (line) => /^file\s+\d+$/.test(line) || Object.hasOwn(REFUSALS, line);
  const read = lines.length === paths.length + 1 && lines.at(-1) === "" && lines.slice(0, -1).every((line) => known(line.trim()));
  if (!read) {
    const why = answer ? firstLine(answer.stderr) || "the check gave no answer it could read" : "the shell could not be run";
    return paths.map((path) => ({ path, refused: `${path} could not be checked (${why}); attach it again` }));
  }
  return paths.map((path, i) => {
    const line = lines[i].trim();
    if (Object.hasOwn(REFUSALS, line)) return { path, refused: REFUSALS[line](path) };
    return { path, name: nameOf(path), size: Number(/^file\s+(\d+)$/.exec(line)[1]) };
  });
}

const firstLine = (value) => String(value ?? "").trim().split("\n")[0];

// A size in megabytes with as few decimals as show it is over `max`, as opsi gives it.
function sizePast(bytes, max) {
  const mb = bytes / 1000000;
  for (let decimals = 0; decimals < 6; decimals++) {
    if (Number(mb.toFixed(decimals)) > max) return `${mb.toFixed(decimals)} MB`;
  }
  return `${mb.toFixed(6)} MB`;
}

// The box's files once one batch of dropped files is taken in: each in order unless it is
// there already or opsi's limits would refuse it. `refused` is why the first that could
// not go was turned away, in opsi's words.
export function take(files, found, limits) {
  const kept = [...files];
  let refused = null;
  for (const file of found) {
    if (file.refused) {
      refused ??= file.refused;
    } else if (kept.some((f) => f.path === file.path)) {
      continue;
    } else if (kept.length + 1 > limits.max_files) {
      refused ??= `a message takes at most ${limits.max_files} attached files and this one has ${kept.length + 1}; send the rest in `
        + "another message, or raise max_attachments under [learner] in opsimath.toml";
    } else if (file.size > limits.max_mb * 1000000) {
      refused ??= `${file.name} is ${sizePast(file.size, limits.max_mb)}, over the limit of ${limits.max_mb} MB a file; send a smaller `
        + "file, or raise max_attachment_mb under [learner] in opsimath.toml";
    } else {
      kept.push(file);
    }
  }
  return { files: kept, refused };
}
