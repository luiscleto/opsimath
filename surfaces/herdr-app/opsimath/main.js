import { View, div, svg } from "gpui-kit";
import { v_flex, h_flex, ScrollHandle, TextareaState, Textarea, CalendarState } from "gpui-base";
import Prism from "./prism.js";
import { props, exec, watchFolder, terminals, theme, settings, notify, home, window } from "herdr";

const INSTALL = "opsi is not installed. Install it with: cargo install --git https://github.com/luiscleto/opsimath";
const REFRESH_MS = 60000;
// opsi writes its own bookkeeping under .opsimath on every read, so changes there must not trigger one.
const BOOKKEEPING = /[\\/]\.opsimath([\\/]|$)/;
const MESSAGES = /[\\/]messages\.jsonl$/;
const REPLY_WAIT_SECONDS = 30;
// exec stops a program after its timeout, 30 s unless given. opsi bounds a send by --wait
// itself, so the panel waits well past that and opsi always answers first.
const SEND_TIMEOUT_MS = (REPLY_WAIT_SECONDS + 30) * 1000;
const START_TIMEOUT_MS = 60000;
// Away from the window this long counts as coming back to the panel later.
const AWAY_MS = 5 * 60000;

// A failure in the learner's words, without the host's wrapping such as "Error: `herdr.exec`:".
function plainError(e) {
  const text = String(e?.message ?? e).replace(/^(\s*(error|uncaught)\s*:\s*|\s*`[^`]+`\s*:\s*)+/i, "").trim();
  if (/program not found/i.test(text)) return INSTALL;
  if (/timed? ?out/i.test(text)) return "opsi did not answer in time.";
  return text || "opsi could not be run.";
}

async function call(vault, args, timeout) {
  try {
    return await exec("opsi", ["--vault", vault, ...args], timeout ? { timeout } : undefined);
  } catch (e) {
    throw new Error(plainError(e));
  }
}

const firstLine = (text) => text.trim().split("\n")[0].replace(/^error: /i, "");

async function opsi(vault, args) {
  const result = await call(vault, [...args, "--json"]);
  if (result.code !== 0) throw new Error(firstLine(result.stderr));
  return JSON.parse(result.stdout);
}

async function sources(vault, node) {
  const [topic, id] = node.split("/");
  return (await opsi(vault, ["resources", topic, id])).flatMap((entry) => entry.items);
}

// Keeps the last good value of a view, so a failed refresh still shows what was there.
async function settle(view, load) {
  try {
    Object.assign(view, { value: await load(), at: Date.now(), error: null });
  } catch (e) {
    view.error = plainError(e);
  }
}

function age(ms) {
  const minutes = Math.floor(ms / 60000);
  if (minutes < 1) return "under a minute";
  if (minutes < 60) return `${minutes} min`;
  return `${Math.floor(minutes / 60)} h`;
}

function openUrl(url) {
  const platform = window()?.platform;
  const opener = platform === "macos" ? "open" : platform === "windows" ? "explorer" : "xdg-open";
  exec(opener, [url]).catch((e) => notify({ title: "Could not open the link", body: plainError(e), level: "error" }));
}

// `sessions focus` exits 1 when it cannot show the session, and still prints why on stdout.
async function showSession(vault, id) {
  try {
    const result = await call(vault, ["sessions", "focus", id, "--json"]);
    if (!result.stdout.trim()) throw new Error(firstLine(result.stderr));
    const answer = JSON.parse(result.stdout);
    if (!answer.shown) notify({ title: `Could not show ${answer.name ?? id}`, body: answer.reason, level: "warning" });
  } catch (e) {
    notify({ title: "Could not show the session", body: plainError(e), level: "error" });
  }
}

// The panel speaks to the learner, so engine words become these.
function marks(t) {
  return {
    focus: { label: "next", color: t.accent, pill: true },
    gate_ready: { label: "exam ready", color: t.done, pill: true },
    review_due: { label: "review due", color: t.blocked, pill: true },
    teach: { label: "teach-back", color: t.working, pill: true },
    stale: { label: "fading", color: t.blocked },
    provisional: { label: "placed, unconfirmed", color: t.dim },
    locked: { label: "locked", color: t.dim },
    under_appeal: { label: "under appeal", color: t.muted },
  };
}

// A graded record and where it stands on appeal, in the learner's words.
const GRADED = { review: "review", gate: "exam", teach: "teach-back" };
const RULINGS = { open: "under appeal", upheld: "appeal upheld", regraded: "regraded: passed", "set-aside": "set aside" };
const capital = (text) => text[0].toUpperCase() + text.slice(1);
// A result worth a line: one that did not pass and can be appealed, or one appealed.
const contested = (result) => Boolean(result.appeal) || (!result.passed && result.appealable);
const isToday = (ts) => new Date(ts).toDateString() === new Date().toDateString();

const ROLES = { dean: "Dean", tutor: "Tutor", examiner: "Examiner" };
const SAY = {
  review: "A few questions to check it stuck.",
  exam: "Exam: a fresh examiner checks you can do it alone.",
  teach: "Teach-back: explain it to the examiner.",
  placement: "A few questions on what you already know, so the lessons start at the right place.",
  levels: "Bars show how well you know each lesson: 1 heard of it, 2 can follow along, 3 can do with help, 4 can do alone, 5 can teach it.",
  pale: "A pale bar is a placement that a review or exam has not confirmed yet.",
};
const subjectOf = (key) => key.split("/")[0];
const plural = (count, one, many) => `${count} ${count === 1 ? one : many}`;

// A warning in the learner's words. A kind the panel does not know shows opsi's own text.
function plain(warning, subject = (name) => name) {
  if (warning.kind !== "active_modules") return warning.text;
  return `You have ${warning.modules.length} parts of ${subject(warning.topic)} open at once. Finishing one before starting another works better.`;
}

// Minutes in the learner's words: "45 min", "1 h", "1 h 30 min".
function duration(minutes) {
  const hours = Math.floor(minutes / 60);
  const rest = minutes % 60;
  if (!hours) return `${minutes} min`;
  return rest ? `${hours} h ${rest} min` : `${hours} h`;
}

// A step's length, and that it is under way when it began today.
const length = (step) => (step.started ? `${duration(step.minutes)}, started` : duration(step.minutes));

// The time choices for a day, in minutes.
const DAY = [30, 45, 60, 120];

// Kept per vault in the app's storage; without storage every row starts collapsed.
function remembered(vault) {
  try {
    return new Set(JSON.parse(globalThis.localStorage?.getItem(`opsimath.open:${vault}`) ?? "[]"));
  } catch {
    return new Set();
  }
}

function remember(vault, open) {
  try {
    globalThis.localStorage?.setItem(`opsimath.open:${vault}`, JSON.stringify([...open]));
  } catch {
    // Not stored: the rows still open and close for this run.
  }
}

function tag(mark) {
  if (!mark) return div();
  if (!mark.pill) return div().flex_none().text_size(11).text_color(mark.color).child(mark.label);
  return div().flex_none().px(6).h(18).rounded(5).bg(mark.color + "26").text_size(10.5).font_semibold()
    .text_color(mark.color).flex().items_center().child(mark.label);
}

function levelBar(node, t) {
  const fill = node.provisional ? t.accent + "80" : t.accent;
  return h_flex().flex_none().gap(2).children([1, 2, 3, 4, 5].map((step) =>
    div().w(9).h(7).rounded(2).bg(step <= node.level ? fill : t.foreground + "1f")));
}

function heading(text, t, aside) {
  return h_flex().h(20).items_center().justify_between().text_size(11.5).font_medium().text_color(t.dim)
    .child(text)
    .when(Boolean(aside), (el) => el.child(div().text_size(11.5).text_color(t.dim).child(aside)));
}

function line(text, color) {
  return div().text_size(12).text_color(color).whitespace_normal().child(text);
}

function sessionStatus(status, t) {
  if (status === "working") return svg("mods/workspace-chrome/spinner.svg").size(12).mx(1).flex_none().text_color(t.working).spin(900);
  if (status === "blocked") return div().flex_none().px(6).h(18).rounded(5).bg(t.blocked + "26").text_size(10.5).font_semibold().text_color(t.blocked).flex().items_center().child("Needs you");
  if (status === "done") return div().size(7).mx(3).flex_none().rounded(4).bg(t.done);
  return div().size(7).mx(3).flex_none().rounded(4).border(1.5).border_color(t.idle ?? t.dim);
}

const mono = () => settings().font_family ?? "monospace";

const LINE = "21px";
const MONTHS = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
// A chat session shows this many messages at first, and this many more on each request.
const PAGE = 60;

function clock(ts) {
  const d = new Date(ts);
  return `${String(d.getHours()).padStart(2, "0")}:${String(d.getMinutes()).padStart(2, "0")}`;
}

function day(ts) {
  const d = new Date(ts);
  return d.toDateString() === new Date().toDateString() ? "today" : `${d.getDate()} ${MONTHS[d.getMonth()]}`;
}

const WEEKDAYS = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
// Coming up shows this many dated items before "Show N more".
const SOON = 5;

// A calendar day in local time: Today, Tomorrow, or "Mon 23 Nov".
function calendarDay(ts) {
  const d = new Date(ts);
  const midnight = (x) => new Date(x.getFullYear(), x.getMonth(), x.getDate());
  const days = Math.round((midnight(d) - midnight(new Date())) / 86400000);
  if (days === 0) return "Today";
  if (days === 1) return "Tomorrow";
  if (days === -1) return "Yesterday";
  return `${WEEKDAYS[d.getDay()]} ${d.getDate()} ${MONTHS[d.getMonth()]}`;
}

// When something opens: a review on its day, an exam from its time.
function opensAt(ts, kind) {
  return kind === "gate" ? `${calendarDay(ts)} from ${clock(ts)}` : calendarDay(ts);
}

// The same, inside a sentence: "tomorrow from 17:20", "on Mon 23 Nov".
function opensIn(ts, kind) {
  const when = opensAt(ts, kind);
  return /^(Today|Tomorrow)/.test(when) ? when[0].toLowerCase() + when.slice(1) : `on ${when}`;
}

// Days as opsi writes them, "YYYY-MM-DD", in local time.
const isoDay = (d) => `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
const localDay = (text) => new Date(Number(text.slice(0, 4)), Number(text.slice(5, 7)) - 1, Number(text.slice(8, 10)));
function dayFromNow(days) {
  const d = new Date();
  d.setDate(d.getDate() + days);
  return isoDay(d);
}

// A held subject in the learner's words. `until` is the day it comes back.
function holdText(hold) {
  if (!hold.until) return "On hold";
  if (hold.until === dayFromNow(1)) return "Not today, back tomorrow";
  return `On hold until ${calendarDay(localDay(hold.until))}`;
}

const stamp = (ts) => (day(ts) === "today" ? clock(ts) : `${day(ts)} ${clock(ts)}`);

function textLines(text) {
  return text.split("\n").map((row) => div().whitespace_normal().child(row || " "));
}

// Code spans, links, bold and italics, as agents write them. Everything else is text. The
// learner's own text gets only its bare URLs as links.
const MARKDOWN = /`([^`]+)`|\[([^\]]+)\]\((https?:\/\/(?:[^\s()]+|\([^\s()]*\))+)\)|<(https?:\/\/[^>\s]+)>|(https?:\/\/[^\s<>]+)|\*\*([^*]+)\*\*|__([^_]+)__|(?<![\w*])\*([^*\s][^*]*?)\*(?![\w*])|(?<!\w)_([^_\s][^_]*?)_(?!\w)/g;
const URLS = /(https?:\/\/[^\s<>]+)/g;

// Punctuation that ends a sentence is not part of the URL before it, nor is an unmatched ")".
function trimUrl(url) {
  const count = (text, char) => text.split(char).length - 1;
  while (/[.,;:!?'"*_]$/.test(url) || (url.endsWith(")") && count(url, "(") < count(url, ")"))) url = url.slice(0, -1);
  return url;
}

function inline(row, markdown = true) {
  const pieces = [];
  let at = 0;
  for (const match of row.matchAll(markdown ? MARKDOWN : URLS)) {
    if (match.index < at) continue;
    if (match.index > at) pieces.push({ text: row.slice(at, match.index) });
    const [whole, ...groups] = match;
    const [code, label, target, angle, bare, bold, bold2, italic, italic2] = markdown ? groups : [undefined, undefined, undefined, undefined, groups[0]];
    let end = match.index + whole.length;
    if (code) pieces.push({ text: code, code: true });
    else if (label) pieces.push({ text: label, url: target });
    else if (angle) pieces.push({ text: angle, url: angle });
    else if (bare) {
      const url = trimUrl(bare);
      pieces.push({ text: url, url });
      end = match.index + url.length;
    } else if (bold || bold2) pieces.push({ text: bold || bold2, bold: true });
    else pieces.push({ text: italic || italic2, italic: true });
    at = end;
  }
  if (at < row.length) pieces.push({ text: row.slice(at) });
  return pieces;
}

// A line with marked spans wraps word by word, and a span keeps the punctuation it touches.
// A URL wraps only after a slash in its path, so it never breaks at its scheme, and a link
// opens on click.
function proseLine(row, t, { strong = false, markdown = true, key = "" } = {}) {
  const pieces = inline(row, markdown);
  if (pieces.every((piece) => !piece.code && !piece.bold && !piece.italic && !piece.url)) {
    return div().whitespace_normal().when(strong, (el) => el.font_bold().text_size(15.5)).child(row || " ");
  }
  // Each word keeps a space after it, except where a URL wraps.
  const words = [{ parts: [], space: true }];
  const next = (space = true) => words.push({ parts: [], space });
  let links = 0;
  const link = (text, url) => div().id(`link-${key}-${links++}`).min_w(0).whitespace_normal().text_color(t.accent).cursor_pointer()
    .hover((el) => el.underline()).tooltip(url).on_click(() => openUrl(url)).child(text);
  for (const piece of pieces) {
    if (piece.code) {
      words.at(-1).parts.push(div().min_w(0).whitespace_normal().px(4).rounded(4).bg(t.background + "99").font_family(mono()).text_size(12.5)
        .child(piece.text));
      continue;
    }
    if (piece.url && piece.text === piece.url) {
      piece.text.split(/(?<=[^/]\/)(?=[^/])/).forEach((part, i) => {
        if (i > 0) {
          words.at(-1).space = false;
          next();
        }
        words.at(-1).parts.push(link(part, piece.url));
      });
      continue;
    }
    piece.text.split(" ").forEach((word, j) => {
      if (j > 0) next();
      if (!word) return;
      words.at(-1).parts.push(piece.url ? link(word, piece.url) : div().child(word)
        .when(Boolean(piece.bold) || strong, (el) => el.font_bold())
        .when(Boolean(piece.italic), (el) => el.italic()));
    });
  }
  return h_flex().flex_wrap().children(words.filter((word) => word.parts.length)
    .map((word) => h_flex().items_end().max_w_full().when(word.space, (el) => el.pr(3.5)).children(word.parts)));
}

// Fenced blocks and blocks indented by four spaces after a blank line are code, as in Markdown;
// a fence may name the language. Only session text is read this way: the learner's messages
// show as typed.
function blocks(text) {
  const found = [];
  const add = (kind, rows, language) => {
    const body = rows.join("\n").replace(/^\n+|\n+$/g, "");
    if (body) found.push({ kind, body, language });
  };
  // The split keeps each fence's info string between the parts it separates.
  const parts = text.split(/^```(.*)$/m);
  parts.filter((_part, i) => i % 2 === 0).forEach((part, i) => {
    if (i % 2) return add("code", [part], parts[i * 2 - 1].trim().split(/\s+/)[0]);
    let rows = [];
    let code = false;
    for (const row of part.split("\n")) {
      const indented = /^( {4}|\t)/.test(row);
      if (code && !indented && row.trim()) {
        add("code", rows.map((r) => r.replace(/^( {4}|\t)/, "")));
        rows = [];
        code = false;
      } else if (!code && indented && !rows.at(-1)?.trim()) {
        add("prose", rows);
        rows = [];
        code = true;
      }
      rows.push(row);
    }
    add(code ? "code" : "prose", code ? rows.map((r) => r.replace(/^( {4}|\t)/, "")) : rows);
  });
  return found;
}

// One paragraph's lines: list items hang under their marker, and a heading is a bold line.
function paragraph(body, t, key) {
  return v_flex().gap(2).children(body.split("\n").map((row, i) => {
    const item = /^(\s*)([-*•]|\d+[.)])\s+(.*)$/.exec(row);
    if (item) {
      const marker = /\d/.test(item[2]) ? item[2] : "•";
      return h_flex().items_start().gap(8).pl(Math.min(item[1].length, 8) * 4)
        .child(div().flex_none().min_w(14).text_color(t.muted).child(marker))
        .child(div().flex_1().min_w(0).child(proseLine(item[3], t, { key: `${key}-${i}` })));
    }
    const head = /^#{1,6}\s+(.*)$/.exec(row);
    return head ? proseLine(head[1].replace(/#+\s*$/, ""), t, { strong: true, key: `${key}-${i}` }) : proseLine(row, t, { key: `${key}-${i}` });
  }));
}

// Fence names Prism does not know itself, by the language it does.
const FENCES = {
  rs: "rust", zsh: "bash", console: "bash", "c++": "cpp", cc: "cpp", cxx: "cpp", h: "c", hpp: "cpp",
  golang: "go", jsonc: "json", json5: "json", jsx: "javascript", mjs: "javascript", cjs: "javascript", tsx: "typescript",
};

// Prism's token types and aliases by the colour they get; the innermost one that has a colour wins.
const KINDS = {
  comment: "comment", prolog: "comment", doctype: "comment", cdata: "comment",
  string: "string", char: "string", "template-string": "string", "attr-value": "string", regex: "string", url: "string",
  inserted: "string", keyword: "keyword", important: "keyword", atrule: "keyword", rule: "keyword", tag: "keyword",
  "class-name": "type", builtin: "type", namespace: "type", selector: "type", table: "type",
  function: "function", "function-definition": "function", macro: "function",
  number: "constant", boolean: "constant", constant: "constant", symbol: "constant", "lifetime-annotation": "constant",
  variable: "constant", entity: "constant", deleted: "removed",
  attribute: "attribute", annotation: "attribute", decorator: "attribute", directive: "attribute",
  property: "property", "attr-name": "property", key: "property",
};

// Highlighted lines by language and text, so a redraw does not tokenize every block again.
const highlighted = new Map();

// Lines of runs, each { kind, text } with kind null for plain text, or null when Prism does
// not know the fence's language.
function highlight(code, name) {
  const id = (name ?? "").toLowerCase();
  const language = FENCES[id] ?? id;
  const grammar = Object.prototype.hasOwnProperty.call(Prism.languages, language) ? Prism.languages[language] : null;
  if (!id || !grammar || typeof grammar !== "object") return null;
  const key = `${language}\n${code}`;
  if (highlighted.has(key)) return highlighted.get(key);
  const lines = [[]];
  const walk = (content, kind) => {
    if (typeof content === "string") {
      content.split("\n").forEach((part, i) => {
        if (i > 0) lines.push([]);
        const last = lines.at(-1).at(-1);
        if (!part) return;
        if (last && last.kind === kind) last.text += part;
        else lines.at(-1).push({ kind, text: part });
      });
    } else if (Array.isArray(content)) {
      content.forEach((token) => walk(token, kind));
    } else {
      // A macro is a call in Rust and a preprocessor line in C and its kin.
      const own = content.type === "macro" && language !== "rust" ? "attribute"
        : [content.type, ...[].concat(content.alias ?? [])].map((type) => KINDS[type]).find(Boolean);
      walk(content.content, own ?? kind);
    }
  };
  walk(Prism.tokenize(code, grammar), null);
  if (highlighted.size >= 300) highlighted.delete(highlighted.keys().next().value);
  highlighted.set(key, lines);
  return lines;
}

// Hex colours as [r, g, b], and back.
const rgb = (hex) => [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16));
const hex = (c) => `#${c.map((v) => Math.round(v).toString(16).padStart(2, "0")).join("")}`;
const mix = (a, b, share) => a.map((v, i) => v + (b[i] - v) * share);

function contrast(a, b) {
  const lum = (c) => c.map((v) => v / 255).map((v) => (v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4))
    .reduce((sum, v, i) => sum + v * [0.2126, 0.7152, 0.0722][i], 0);
  const [x, y] = [lum(a), lum(b)].sort((p, q) => q - p);
  return (x + 0.05) / (y + 0.05);
}

// Code colours from the theme's terminal colours, each moved toward the text colour until it
// reads on the code background, so light and dark themes both work. Colour only eases reading.
let palette = { key: null, colors: null };
function codeColors(t) {
  const key = [t.background, t.raised, t.foreground, t.muted, t.ansi1, t.ansi2, t.ansi3, t.ansi4, t.ansi5, t.ansi6].join();
  if (palette.key === key) return palette.colors;
  const background = mix(rgb(t.raised), rgb(t.background), 0.6);
  const readable = (color) => {
    if (!/^#[\da-f]{6}/i.test(color ?? "")) return t.foreground;
    let c = rgb(color);
    for (let i = 0; i < 6 && contrast(c, background) < 4.5; i++) c = mix(c, rgb(t.foreground), 0.35);
    return hex(c);
  };
  const colors = {
    comment: readable(t.muted), string: readable(t.ansi2), keyword: readable(t.ansi5), type: readable(t.ansi3),
    function: readable(t.ansi4), property: readable(t.ansi4), constant: readable(t.ansi6), attribute: readable(t.muted),
    removed: readable(t.ansi1),
  };
  palette = { key, colors };
  return colors;
}

// A block in a language Prism knows keeps its lines and scrolls sideways; any other block wraps.
function codeBlock(body, language, t, key) {
  const box = () => v_flex().px(10).py(8).font_family(mono()).text_size(12.5).line_height("19px");
  const lines = highlight(body.replace(/\t/g, "    "), language);
  if (!lines) return box().rounded(8).bg(t.background + "99").children(textLines(body));
  const colors = codeColors(t);
  return div().id(`code-${key}`).w_full().min_w(0).rounded(8).bg(t.background + "99").overflow_x_scrollbar()
    .child(box().flex_none().children(lines.map((runs) => h_flex().flex_none().children(runs.length
      ? runs.map((run) => div().flex_none().whitespace_nowrap().when(Boolean(run.kind), (el) => el.text_color(colors[run.kind])).child(run.text))
      : [div().child(" ")]))));
}

function messageText(message, t) {
  return v_flex().gap(10).children(blocks(message.text).flatMap(({ kind, body, language }, i) => kind === "prose"
    ? body.split(/\n\s*\n/).filter((part) => part.trim()).map((part, j) => paragraph(part.replace(/^\n+|\n+$/g, ""), t, `${message.id}-${i}-${j}`))
    : [codeBlock(body, language, t, `${message.id}-${i}`)]));
}

function action(id, label, t, onClick) {
  return div().id(id).flex_none().h(24).px(10).flex().items_center().rounded(6).bg(t.raised).text_size(12)
    .cursor_pointer().hover((el) => el.bg(t.hover)).on_click((_e, cx) => onClick(cx)).child(label);
}

function button(id, label, t, onClick) {
  return h_flex().id(id).flex_none().h(30).px(14).items_center().rounded(7).bg(t.solid).text_color(t.solid_foreground)
    .text_size(13).font_medium().cursor_pointer().hover((el) => el.opacity(0.85)).on_click((_e, cx) => onClick(cx)).child(label);
}

function busy(label, t) {
  return h_flex().flex_none().h(30).px(14).gap(8).items_center().rounded(7).bg(t.raised).text_size(13).text_color(t.muted)
    .child(sessionStatus("working", t)).child(label);
}

function kicker(text, t) {
  return div().text_size(11.5).text_color(t.dim).truncate().child(text);
}

function chevron(open, t) {
  return svg(`mods/workspace-chrome/chevron-${open ? "down" : "right"}.svg`).size(12).flex_none().text_color(t.dim);
}

function links(items, t, { notes = true, key = "" } = {}) {
  return items.map((item, i) => v_flex().id(`source-${key}${item.url ?? item.text}-${i}`).mx(-8).px(8).py(notes ? 4 : 2).gap(2).rounded(7)
    .when(Boolean(item.url), (el) => el.cursor_pointer().hover((s) => s.bg(t.hover)).tooltip(item.url)
      .on_click(() => openUrl(item.url)))
    .child(div().whitespace_normal().text_color(item.url ? t.accent : t.foreground).child(item.text))
    .when(notes && Boolean(item.note), (el) => el.child(div().text_size(11.5).text_color(t.dim).whitespace_normal().child(item.note))));
}

export default class Opsimath extends View {
  init(_props, cx) {
    this.vault = props()?.vault?.replace(/^~(?=$|[\\/])/, home()) ?? null;
    this.views = { today: {}, map: {}, sessions: {}, messages: {} };
    // One view per lesson whose reading is shown, by node.
    this.reading = {};
    this.queues = {};
    this.starting = {};
    this.failed = {};
    this.open = this.vault ? remembered(this.vault) : new Set();
    this.scroll = ScrollHandle.new();
    this.chat = ScrollHandle.new();
    // How far the chat is scrolled up from its end, from the bounds wheel events report.
    this.away = 0;
    this.shown = {};
    // When the latest session seen under each terminal id started.
    this.began = new Map();
    this.calendar = CalendarState.new();
    this.holdBusy = {};
    this.holdFailed = {};
    this.box = TextareaState.new({ placeholder: "Write a message" });
    this.box.set_auto_grow(1, 8);
    this.box.on("change", (_e, cx) => cx.notify());
    this.box.on("submit", (event, cx) => {
      if (!event.shift) this.send(cx);
    });
    this.box.on("focus", (_e, cx) => { this.typing = true; cx.notify(); });
    this.box.on("blur", (_e, cx) => { this.typing = false; cx.notify(); });
    if (!this.vault) return;
    this.watch(cx, this.vault, (paths, cx) => paths.some((path) => !BOOKKEEPING.test(path)) && this.refresh(cx));
    // Linux skips the git-ignored .opsimath when watching the vault, so it gets its own watch.
    this.watch(cx, `${this.vault}/.opsimath`, (paths, cx) => paths.some((path) => MESSAGES.test(path)) && this.follow(cx));
    cx.timer.every(REFRESH_MS, (cx) => this.refresh(cx));
  }

  watch(cx, folder, changed) {
    cx.spawn(async (cx) => {
      try {
        for (;;) changed(await watchFolder(folder), cx);
      } catch {
        // Too large to watch, or not there yet: the timer still refreshes.
      }
    });
  }

  // One load of a kind at a time, and one more if it was asked for again meanwhile.
  queue(kind, cx, work) {
    const queue = (this.queues[kind] ??= {});
    if (queue.busy) {
      queue.again = true;
      return;
    }
    queue.busy = true;
    cx.spawn(async (cx) => {
      await work((view, read) => settle(view, read).then(() => cx.notify()));
      queue.busy = false;
      if (queue.again) {
        queue.again = false;
        this.queue(kind, cx, work);
      }
    });
  }

  refresh(cx) {
    const { vault, views } = this;
    this.queue("all", cx, (load) => Promise.all([
      load(views.today, () => opsi(vault, ["today"])).then(() => {
        const today = views.today.value;
        if (!today) return;
        const lessons = new Set([
          ...today.focus.filter((focus) => focus.kind === "continue").map((focus) => focus.node),
          ...(today.agenda ?? []).filter((step) => step.kind === "lesson" && step.status !== "done").map((step) => step.nodes[0]),
        ]);
        return Promise.all([
          ...[...lessons].map((node) => load((this.reading[node] ??= {}), () => sources(vault, node))),
          today.channel && load(views.messages, () => opsi(vault, ["messages"])),
        ]);
      }),
      load(views.map, () => opsi(vault, ["map"])),
      load(views.sessions, () => opsi(vault, ["sessions"])),
    ]));
  }

  // A new message also opens or closes a question, which `sessions` reports.
  follow(cx) {
    const { vault, views } = this;
    if (!views.today.value?.channel) return;
    this.queue("messages", cx, (load) => Promise.all([
      load(views.messages, () => opsi(vault, ["messages"])),
      load(views.sessions, () => opsi(vault, ["sessions"])),
    ]));
  }

  // An open question gets a reply; anything else is told to the session the box names.
  // When opsi gives no answer, the messages it logged decide what happened to the text.
  send(cx) {
    const session = this.target();
    const text = this.box.value();
    if (this.sending || !session || !text.trim()) return;
    this.sending = session.role;
    this.refused = null;
    this.unconfirmed = null;
    cx.notify();
    const before = this.views.messages.value?.length ?? 0;
    cx.spawn(async (cx) => {
      const how = session.question ? ["reply", session.question] : ["tell", session.id];
      let answer = null;
      try {
        const result = await call(this.vault, [...how, "--wait", String(REPLY_WAIT_SECONDS), "--json", "--", text], SEND_TIMEOUT_MS);
        if (result.stdout.trim()) answer = JSON.parse(result.stdout);
        else if (result.code !== 0 && result.stderr.trim()) answer = { delivered: false, reason: firstLine(result.stderr) };
      } catch {
        // Stopped or never answered: the log below says whether the text went.
      }
      if (!answer || typeof answer.delivered !== "boolean") {
        await settle(this.views.messages, () => opsi(this.vault, ["messages"]));
        const logged = (this.views.messages.value ?? []).slice(before)
          .findLast((m) => (m.kind === "reply" || m.kind === "tell") && m.session === session.id && m.text === text.trim());
        answer = typeof logged?.delivered === "boolean" ? logged : null;
      }
      if (answer?.delivered) {
        this.box.set_value("");
        if (this.to?.id === session.id) this.to.after = this.views.messages.value?.length ?? before;
        this.toEnd();
      }
      else if (answer) this.refused = answer.reason;
      else this.unconfirmed = session.role;
      this.sending = null;
      cx.notify();
      this.follow(cx);
    });
  }

  // The live sessions the learner can write to. opsi closes a session when it strikes it, so
  // none of them is struck, though an earlier session under the same id may have been.
  speakers() {
    return (this.views.sessions.value ?? []).filter((s) => ROLES[s.role]);
  }

  // The session the learner picked, while it lives and no other session has spoken since.
  // Text in the box keeps the pick, so what they are typing goes where they meant it to.
  picked() {
    const session = this.to && this.speakers().find((s) => s.id === this.to.id);
    if (!session) return null;
    const since = (this.views.messages.value ?? []).slice(this.to.after);
    const others = since.some((m) => m.session !== session.id && !m.struck && (m.kind === "say" || m.kind === "ask"));
    return others && !this.box.value().trim() ? null : session;
  }

  // The session the box writes to: the picked one, else the one with an open question, else
  // the one that spoke last, else the newest. What an earlier run under its id said is not its.
  target() {
    const sessions = this.speakers();
    const picked = this.picked();
    if (picked) return picked;
    const messages = this.views.messages.value ?? [];
    const own = (m, s) => m.session === s.id && !m.struck
      && (m.run && s.run ? Date.parse(m.run) === Date.parse(s.run) : Date.parse(m.ts) >= Date.parse(s.run ?? s.started));
    const rank = (s) => [s.question ? 1 : 0, messages.findLastIndex((m) => own(m, s)), s.started];
    return [...sessions].sort((a, b) => {
      const [x, y] = [rank(a), rank(b)];
      return y[0] - x[0] || y[1] - x[1] || String(y[2]).localeCompare(String(x[2]));
    })[0] ?? null;
  }

  // Points the box at a session and shows the conversation.
  write(id, cx) {
    this.to = { id, after: this.views.messages.value?.length ?? 0 };
    this.refused = null;
    this.unconfirmed = null;
    this.choose("conversation");
    this.toEnd();
    this.box.focus();
    cx.notify();
  }

  // Conversation while a tutor or examiner is open or a question waits, else the plan.
  basis() {
    return this.speakers().some((s) => s.role !== "dean" || s.question) ? "conversation" : "plan";
  }

  // The default tab, or the learner's choice while the default stays what it was. When a
  // session ends, the conversation stays in view, so its last words can be read; the plan
  // comes back when the learner returns to the panel later.
  tab() {
    if (!this.views.today.value?.channel) return "plan";
    const basis = this.basis();
    if (this.chosen && this.chosen.basis !== basis) this.chosen = null;
    if (!this.chosen && basis === "plan" && this.lastTab === "conversation") this.chosen = { tab: "conversation", basis, held: true };
    return this.chosen?.tab ?? basis;
  }

  choose(tab) {
    if (!this.views.today.value?.channel) return;
    this.chosen = { tab, basis: this.basis() };
  }

  // Time away from the window ends a held conversation.
  returned() {
    if (window()?.active === false) {
      this.left ??= Date.now();
      return;
    }
    if (this.left !== undefined && Date.now() - this.left >= AWAY_MS && this.chosen?.held) {
      this.chosen = null;
      this.lastTab = null;
    }
    this.left = undefined;
  }

  tabs(t) {
    const current = this.tab();
    const count = this.views.messages.value?.length ?? 0;
    const mark = current === "plan" && (this.speakers().some((s) => s.question) || count > (this.seen ?? count));
    const tab = (id, label, extra) => h_flex().id(`tab-${id}`).h_full().px(4).gap(6).items_center().border_b(2)
      .border_color(current === id ? t.accent : t.background)
      .text_size(13).text_color(current === id ? t.foreground : t.muted).when(current === id, (el) => el.font_medium())
      .when(current !== id, (el) => el.cursor_pointer().hover((h) => h.text_color(t.foreground))
        .on_click((_e, cx) => { this.choose(id); if (id === "conversation") this.toEnd(); cx.notify(); }))
      .child(label).when(Boolean(extra), (el) => el.child(extra));
    return h_flex().flex_none().h(38).px(16).gap(18).items_end().border_b_1().border_color(t.border)
      .child(tab("conversation", "Conversation", mark ? div().size(7).rounded(4).bg(t.accent) : null))
      .child(tab("plan", "Plan"));
  }

  // Messages by run, in the order the runs first spoke: a run is one session id from its start
  // to its close, and a terminal id comes back for a later session. A message whose run opsi
  // does not give goes by the start of the latest session seen under its id: what was said
  // before it belongs to an earlier one. What a struck run said is a group of its own.
  sessionsOf(messages) {
    for (const s of this.views.sessions.value ?? []) this.began.set(s.id, Date.parse(s.run ?? s.started));
    const groups = new Map();
    const struck = new Map();
    for (const message of messages) {
      const run = message.run ? Date.parse(message.run) : null;
      const earlier = !run && Date.parse(message.ts) < this.began.get(message.session);
      const at = run ? `${message.session}@${run}` : earlier ? `${message.session}:earlier` : message.session;
      const key = !message.struck ? at
        : run ? `${at}:struck` : struck.get(message.session) ?? `${message.session}:struck:${message.id}`;
      struck.set(message.session, message.struck ? key : null);
      if (!groups.has(key)) groups.set(key, { id: message.session, run, first: message, messages: [], struck: Boolean(message.struck), earlier });
      groups.get(key).messages.push(message);
    }
    return [...groups.values()];
  }

  // The session the box writes to, in full. Above it, one collapsed row per other open session,
  // and the closed ones together behind one row.
  conversation(messages, t) {
    const { title } = this.index();
    const groups = this.sessionsOf(messages);
    const target = this.target();
    // The picked session, else one that waits for an answer, else the last to say anything.
    const spoke = messages.findLast((m) => !m.struck)?.session;
    const shown = this.picked()?.id ?? (target?.question ? target.id : spoke ?? target?.id);
    // A live session's own run, else the latest run of the id.
    const live = (this.views.sessions.value ?? []).find((s) => s.id === shown);
    const runs = groups.filter((g) => g.id === shown && !g.struck && !g.earlier);
    const current = live?.run ? runs.find((g) => g.run === Date.parse(live.run)) : runs.at(-1);
    const { subject } = this.index();
    const work = (m) => (m.node ? title(`${m.topic}/${m.node}`) : m.role === "dean" || !m.topic ? "" : subject(m.topic));
    const who = (m) => [ROLES[m.role] ?? m.role, work(m)].filter(Boolean).join(" · ");
    const sessions = this.views.sessions.value ?? [];
    const isOpen = (g) => !g.struck && !g.earlier
      && sessions.some((s) => s.id === g.id && (!g.run || g.run === Date.parse(s.run ?? s.started)));
    const others = groups.filter((g) => g !== current);
    const closed = others.filter((g) => !isOpen(g));
    const folded = closed.length > 1;
    const items = [];
    if (folded) {
      const open = this.open.has("sessions:closed");
      items.push(h_flex().id("sessions:closed").min_h(34).px(10).gap(8).items_center().rounded(8).border_1().border_color(t.border)
        .cursor_pointer().hover((el) => el.bg(t.hover)).on_click((_e, cx) => this.toggle("sessions:closed", cx))
        .child(chevron(open, t))
        .child(div().flex_1().min_w(0).truncate().text_size(12.5).child("Earlier sessions"))
        .child(div().flex_none().text_size(11.5).text_color(t.dim).child(plural(closed.length, "session", "sessions"))));
    }
    const hidden = folded && !this.open.has("sessions:closed");
    for (const group of [...closed, ...others.filter(isOpen)]) {
      if (hidden && !isOpen(group)) continue;
      const key = `session:${group.id}:${group.first.id}`;
      const open = this.open.has(key);
      if (group.struck) {
        const at = group.first.ts;
        const when = isToday(at) ? `today at ${clock(at)}` : `${calendarDay(at) === "Yesterday" ? "yesterday" : `on ${calendarDay(at)}`} at ${clock(at)}`;
        const role = (ROLES[group.first.role] ?? group.first.role ?? "").toLowerCase();
        items.push(h_flex().flex_wrap().gap(6).items_center().px(2).text_size(12).text_color(t.dim)
          .child(div().whitespace_normal().child(`A ${role ? `${role} ` : ""}session ${when} was struck from the record`))
          .child(div().id(key).text_color(t.accent).cursor_pointer().hover((h) => h.underline())
            .on_click((_e, cx) => this.toggle(key, cx)).child(open ? "Hide" : "Show")));
        if (open) items.push(div().opacity(0.6).child(this.thread(group, t, key)));
        continue;
      }
      items.push(h_flex().id(key).min_h(34).px(10).gap(8).items_center().rounded(8).border_1().border_color(t.border)
        .cursor_pointer().hover((el) => el.bg(t.hover)).on_click((_e, cx) => this.toggle(key, cx))
        .child(chevron(open, t))
        .child(div().flex_1().min_w(0).truncate().text_size(12.5).child(who(group.first)))
        .child(div().flex_none().text_size(11.5).text_color(t.dim)
          .child(`${day(group.first.ts)} · ${plural(group.messages.length, "message", "messages")}`)));
      if (open) items.push(this.thread(group, t, key));
    }
    if (current) {
      items.push(h_flex().gap(8).items_center().pt(items.length ? 6 : 0)
        .child(div().flex_1().h(1).bg(t.border))
        .child(div().flex_none().max_w("80%").truncate().text_size(11.5).text_color(t.dim)
          .child(`${who(current.first)} · ${day(current.first.ts)}`))
        .child(div().flex_1().h(1).bg(t.border)));
      items.push(this.thread(current, t, `current:${current.id}`));
      const over = this.views.sessions.value && !this.speakers().some((s) => s.id === current.id || s.question);
      if (over) items.push(this.ended(current, t));
    } else if (target) {
      items.push(div().py(24).text_size(12.5).text_color(t.dim).whitespace_normal().text_center()
        .child(`Nothing said yet. Write to the ${target.role} below; it answers here.`));
    } else if (!groups.length) {
      items.push(div().py(24).text_size(12.5).text_color(t.dim).text_center().child("No messages yet."));
    }
    return items;
  }

  // Under a session that has closed, with nothing waiting for the learner: that it is over,
  // and the next thing the plan offers, in short. A learner at the end sees it arrive.
  ended(group, t) {
    const last = group.messages.at(-1);
    const role = group.first.role;
    const over = role === "tutor" ? "The lesson is over" : role === "examiner" ? "The examiner has finished" : `The ${role} has closed`;
    if (this.over !== `${group.id}:${last.id}`) {
      this.over = `${group.id}:${last.id}`;
      if (this.away < 40) this.toEnd();
    }
    const today = this.views.today.value;
    // What this run graded that did not pass or went to appeal, and what it ruled: by its id
    // between its start and the next run's. An older opsi that names no grader or no ruler
    // leaves its time to stand in.
    const from = Date.parse(group.first.ts);
    const to = Date.parse(last.ts) + 60000;
    const during = (ts) => Boolean(ts) && Date.parse(ts) >= from && Date.parse(ts) <= to;
    const start = group.run ?? (group.earlier ? -Infinity : this.began.get(group.id) ?? -Infinity);
    const next = Math.min(...[
      ...(this.views.messages.value ?? []).filter((m) => m.session === group.id).map((m) => Date.parse(m.run)),
      ...(this.views.sessions.value ?? []).filter((s) => s.id === group.id).map((s) => Date.parse(s.run ?? s.started)),
      this.began.get(group.id),
    ].filter((run) => run > start), Infinity);
    const inRun = (ts) => Boolean(ts) && Date.parse(ts) >= start && Date.parse(ts) < next;
    const graded = (today?.results ?? []).filter((r) => contested(r)
      && ((r.session ? r.session === group.id && inRun(r.at) : during(r.at))
        || (r.ruled_by !== undefined ? r.ruled_by === group.id && inRun(r.ruled) : role === "dean" && during(r.ruled))));
    const { title } = this.index();
    return v_flex().gap(12).pt(14)
      .child(h_flex().gap(8).items_center()
        .child(div().flex_1().h(1).bg(t.border))
        .child(div().flex_none().text_size(11.5).text_color(t.dim).child(`${over} · ${stamp(last.ts)}`))
        .child(div().flex_1().h(1).bg(t.border)))
      .when(Boolean(today), (el) => el.child(v_flex().w_full().max_w(520).p(14).gap(10).rounded(12).border_1().border_color(t.border)
        .when(graded.length > 0, (card) => card.child(v_flex().gap(4)
          .children(graded.map((r) => this.result(r, t, `${capital(GRADED[r.kind])} on ${title(r.node)}${isToday(r.at) ? "" : `, ${calendarDay(r.at) === "Yesterday" ? "yesterday" : calendarDay(r.at)}`}`, "end")))))
        .child(h_flex().gap(8).items_center()
          .child(div().flex_1().text_size(12).font_medium().text_color(t.muted).child("Next"))
          .child(div().id("open-plan").flex_none().text_size(12).text_color(t.accent).cursor_pointer().hover((h) => h.underline())
            .on_click((_e, cx) => { this.choose("plan"); cx.notify(); }).child("Open the plan")))
        .child(this.nextStep(today, t))
        .when(Boolean(this.dated(today)), (el) => el.child(line(this.dated(today), t.dim)))));
  }

  // The first open step of the day, in short; past today's time, the first step beyond it.
  nextStep(today, t) {
    const open = (today.agenda ?? []).filter((step) => step.status !== "done" && !step.daily_limit);
    const first = open.find((step) => step.status === "today" && !step.daily_limit);
    if (first) return this.stepCard(first, t, true);
    if (open.length) {
      return v_flex().gap(10)
        .child(line("Nothing else fits today's time.", t.muted))
        .child(kicker("If you have more time", t))
        .child(this.stepCard(open[0], t, true));
    }
    if (this.views.map.value?.length === 0) return this.noSubjects(t, true);
    return line("Nothing more to do today.", t.muted);
  }

  // The next dated item, when the short card offers nothing to start today: "come back when".
  dated(today) {
    const first = (today.agenda ?? []).find((step) => step.status === "today" && !step.daily_limit);
    const { title } = this.index();
    const item = today.upcoming?.[0];
    if ((first && !this.waits(first)) || !item) return null;
    const what = item.kind === "gate" ? `the exam on ${title(item.node)}` : `a review of ${title(item.node)}`;
    return `Opens next: ${what}, ${opensIn(item.opens, item.kind)}.`;
  }

  // One session's messages in runs by speaker. A long session shows its last messages and
  // a row that adds more, so a long history never renders all at once.
  thread(group, t, key) {
    const limit = this.shown[key] ?? PAGE;
    const shown = group.messages.slice(-limit);
    const hidden = group.messages.length - shown.length;
    const speaker = (m) => (m.kind === "reply" || m.kind === "tell" ? "you" : m.kind === "poke" ? "event" : "session");
    return v_flex().gap(4)
      .when(hidden > 0, (el) => el.child(h_flex().id(`more-${key}`).h(28).justify_center().items_center().rounded(8)
        .text_size(12).text_color(t.muted).cursor_pointer().hover((h) => h.bg(t.hover))
        .on_click((_e, cx) => { this.shown[key] = limit + PAGE; cx.notify(); })
        .child(`Show ${Math.min(hidden, PAGE)} earlier ${Math.min(hidden, PAGE) === 1 ? "message" : "messages"}`)))
      .children(shown.map((m, i) => {
        const prev = shown[i - 1];
        const starts = !prev || speaker(prev) !== speaker(m) || Date.parse(m.ts) - Date.parse(prev.ts) > 10 * 60000;
        return this.message(m, t, starts && speaker(m) !== "event");
      }));
  }

  message(m, t, header) {
    if (m.kind === "poke") {
      const missed = m.delivered === false ? " · not delivered" : "";
      return div().py(6).text_center().text_size(11.5).text_color(t.dim).whitespace_normal()
        .child(`You asked the ${m.role} how it is going · ${stamp(m.ts)}${missed}`);
    }
    const mine = m.kind === "reply" || m.kind === "tell";
    const name = mine ? "You" : ROLES[m.role] ?? m.role;
    const open = m.kind === "ask" && m.state === "open" && !m.struck;
    // Long messages take the width up to about 65 characters a line; short ones fit their text.
    const bubble = v_flex().min_w(0).max_w(mine ? 440 : 520).px(14).py(10).rounded(14).line_height(LINE).text_size(13.5)
      .when(m.text.length > 50 || m.text.includes("\n"), (el) => el.w_full());
    const note = mine && m.delivered === false ? `Not delivered: ${m.reason}` : mine && m.delivered === null ? "Could not confirm that it arrived." : null;
    return v_flex().gap(4).pt(header ? 12 : 0).when(mine, (el) => el.items_end().pl(36)).when(!mine, (el) => el.items_start().pr(20))
      .when(header, (el) => el.child(h_flex().gap(6).px(4).items_center().text_size(11.5)
        .child(div().font_semibold().text_color(t.muted).child(name))
        .child(div().text_color(t.dim).child(stamp(m.ts)))))
      .child(mine
        ? bubble.bg(t.accent + "2e").when(m.delivered === false, (el) => el.text_color(t.muted))
          .children(m.text.replace(/\n{3,}/g, "\n\n").split("\n").map((row, i) => proseLine(row, t, { markdown: false, key: `${m.id}-${i}` })))
        : bubble.bg(t.raised).when(open, (el) => el.border_1().border_color(t.accent)).child(messageText(m, t)))
      .when(open, (el) => el.child(div().px(4).text_size(11.5).text_color(t.accent).child("Waiting for your answer")))
      .when(Boolean(note), (el) => el.child(div().px(4).max_w(520).whitespace_normal().text_size(11.5).text_color(t.dim).child(note)));
  }

  // One quiet line that says who the box writes to and what that session is doing, then the box.
  composer(t) {
    const { title } = this.index();
    const session = this.target();
    const sessions = this.speakers();
    const status = session && (new Map(terminals().map((term) => [term.address, term.status])).get(session.id) ?? session.status);
    const { subject } = this.index();
    const label = (s) => (s.role === "dean" ? "Dean" : [ROLES[s.role], s.node ? title(`${s.topic}/${s.node}`) : s.topic && subject(s.topic)].filter(Boolean).join(" · "));
    let doing;
    let closed = null;
    if (!session) {
      closed = "Nobody is open. Ask the dean, or start a lesson from the plan.";
    } else if (this.sending) {
      doing = "sending, waiting while it works";
    } else if (status === "blocked") {
      closed = `The ${session.role} needs you in its terminal.`;
    } else if (session.question) {
      doing = status === "working" ? "asked you a question, still working" : "asked you a question";
    } else if (status === "working") {
      doing = "working; your message waits for it";
    } else {
      doing = "waiting for you";
    }
    const chip = (s) => div().id(`to-${s.id}`).flex_none().max_w(220).h(22).px(8).flex().items_center().rounded(11).text_size(12).truncate()
      .when(s.id === session?.id, (el) => el.bg(t.selected).text_color(t.foreground).font_medium())
      .when(s.id !== session?.id, (el) => el.text_color(t.muted).cursor_pointer().hover((h) => h.bg(t.hover)).on_click((_e, cx) => this.write(s.id, cx)))
      .child(s.question && s.id !== session?.id ? `${label(s)} · asked you` : label(s));
    const quiet = h_flex().flex_wrap().min_h(22).gap_x(6).gap_y(4).items_center().text_size(12).text_color(t.muted);
    const top = closed
      ? quiet.child(div().flex_1().min_w(0).whitespace_normal().child(closed))
        .when(Boolean(session), (el) => el.child(action("show-terminal", "Show terminal", t, () => showSession(this.vault, session.id))))
      : quiet
        .when(this.sending || status === "working", (el) => el.child(sessionStatus("working", t)))
        .child("To")
        .when(sessions.length > 1, (el) => el.children(sessions.map(chip)))
        .when(sessions.length <= 1, (el) => el.child(div().font_medium().text_color(t.foreground).child(`the ${session.role}`)))
        .child(div().text_color(t.dim).child(`· ${doing}`));
    const empty = !this.box.value().trim();
    return v_flex().flex_none().w_full().max_w(720).mx_auto().px(12).pt(8).pb(10).gap(6)
      .child(div().px(4).child(top))
      .when(!closed, (el) => el.child(h_flex().gap(8).items_end()
        .child(div().id("answer").flex_1().min_w(0).px(12).py(7).rounded(10).border_1()
          .border_color(this.typing ? t.accent : t.border).bg(t.raised).cursor_text()
          .child(Textarea.new(this.box).w_full().text_size(13.5).text_color(t.foreground)))
        .child(empty || this.sending
          ? div().flex_none().h(36).px(14).flex().items_center().rounded(10).bg(t.raised).text_size(13).text_color(t.dim).child("Send")
          : button("send", "Send", t, (cx) => this.send(cx)).h(36).rounded(10))))
      .when(this.typing && !closed, (el) => el.child(div().px(4).text_size(11).text_color(t.dim).child("Enter sends. Shift+Enter starts a new line.")))
      .when(Boolean(this.refused) && !closed, (el) => el.child(div().px(4).whitespace_normal().text_size(12).text_color(t.blocked).child(`Not delivered: ${this.refused}`)))
      .when(Boolean(this.unconfirmed) && !this.sending, (el) => el.child(div().px(4).whitespace_normal().text_size(12).text_color(t.blocked)
        .child(`Could not confirm that the ${this.unconfirmed} got this. Check the conversation above before sending it again.`)));
  }

  // The chat fills the pane: messages scroll above, the composer stays below.
  chatView(t) {
    const { messages } = this.views;
    const items = messages.value === undefined
      ? [line(messages.error ? `The conversation could not load: ${messages.error}` : "Loading…", t.dim)]
      : this.conversation(messages.value, t);
    const stale = messages.value !== undefined && messages.error
      ? line(`The conversation could not refresh: ${messages.error}`, t.blocked) : null;
    // Wheel events carry the bounds of the element they reach: the viewport and the content.
    const measure = (which) => (event) => {
      this[which] = event.bounds;
      if (!this.viewport || !this.content) return;
      const gap = this.content.y + this.content.height - (this.viewport.y + this.viewport.height);
      this.away = Math.max(0, gap + (event.delta?.y ?? 0));
      if (this.away < 40) this.fresh = false;
    };
    return v_flex().flex_1().min_h(0)
      .child(div().flex_1().min_h(0).relative()
        .child(v_flex().id("chat").size_full().overflow_y_scrollbar().track_scroll(this.chat).on_scroll_wheel(measure("viewport"))
          // A resized pane or a growing box keeps a learner at the end there.
          .on_size_change((_size, cx) => this.away < 40 && this.toEnd(cx))
          .child(v_flex().w_full().max_w(720).mx_auto().px(16).pt(14).pb(8).gap(6).on_scroll_wheel(measure("content"))
            .when(Boolean(stale), (el) => el.child(stale)).children(items))
          .child(div().h(1)))
        .when(Boolean(this.fresh), (el) => el.child(h_flex().absolute().bottom(10).left(0).right(0).justify_center()
          .child(h_flex().id("new-messages").h(28).px(12).gap(6).items_center().rounded(14).bg(t.solid).text_color(t.solid_foreground)
            .text_size(12).font_medium().cursor_pointer().on_click((_e, cx) => this.toEnd(cx)).child("New messages ↓")))))
      .child(div().flex_none().border_t_1().border_color(t.border).child(this.composer(t)));
  }

  toEnd(cx) {
    this.fresh = false;
    this.away = 0;
    this.chat.scroll_to_item(1);
    cx?.notify();
  }

  // A section that has never loaded says so in one line; one that failed to refresh keeps its last result.
  section(view, name, draw, t) {
    if (view.value === undefined) return view.error ? line(`${name} could not load: ${view.error}`, t.dim) : null;
    const drawn = draw(view.value);
    if (!view.error) return drawn;
    const stale = line(`${name} could not refresh: ${view.error}. Showing the result from ${age(Date.now() - view.at)} ago.`, t.blocked);
    return drawn ? v_flex().gap(6).child(stale).child(drawn) : stale;
  }

  toggle(key, cx) {
    if (!this.open.delete(key)) this.open.add(key);
    remember(this.vault, this.open);
    cx.notify();
  }

  // Titles of lessons and course parts by "subject/id", and of subjects by name.
  index() {
    const titles = new Map(Object.entries(this.views.today.value?.titles ?? {}));
    const subjects = new Map(Object.entries(this.views.today.value?.topic_titles ?? {}));
    for (const topic of this.views.map.value ?? []) {
      if (topic.title) subjects.set(topic.name, topic.title);
      for (const module of topic.modules) {
        titles.set(`${topic.name}/${module.id}`, module.title);
        for (const node of module.nodes) titles.set(`${topic.name}/${node.id}`, node.title);
      }
    }
    return { title: (key) => titles.get(key) ?? key, subject: (name) => subjects.get(name) ?? name };
  }

  // A vault has one dean and one examiner. A tutor is the one for this lesson: a tutor for
  // another lesson of the subject is replaced when this one starts.
  live(role, topic, node) {
    return (this.views.sessions.value ?? []).find((s) => s.role === role && (role === "dean" || role === "examiner" || s.topic === topic)
      && (role !== "tutor" || !node || s.node === node)) ?? null;
  }

  // Starts a session with `opsi start`, or reaches the one already doing this work: with the
  // channel on the box writes to it, otherwise its terminal comes forward.
  work(t, { key, role, topic, node, args, start, short = "Start", go, always = false, brief = false, small = false }) {
    const session = this.live(role, topic, node);
    const channel = Boolean(this.views.today.value?.channel);
    if (session && !always && channel && this.target()?.id === session.id) {
      return line(brief ? `Write to the ${role} below.` : `Your ${role} is with you in the Conversation tab.`, t.muted);
    }
    const failed = !session && this.failed[key];
    const press = small ? action : button;
    const control = session
      ? press(`go-${key}`, small ? "Go to it" : go, t, (cx) => (channel ? this.write(session.id, cx) : showSession(this.vault, session.id)))
      : this.starting[key]
        ? (small ? div().text_size(12).text_color(t.muted).child("Starting…") : busy("Starting…", t))
        : press(`start-${key}`, small ? short : start, t, (cx) => this.start(key, args ?? [role, topic, node].filter(Boolean), cx));
    return v_flex().gap(6).items_start().child(control)
      .when(Boolean(failed), (el) => el.child(line(`Could not start: ${failed}`, t.blocked)));
  }

  start(key, args, cx) {
    if (this.starting[key]) return;
    this.starting[key] = true;
    delete this.failed[key];
    cx.notify();
    cx.spawn(async (cx) => {
      try {
        const result = await call(this.vault, ["start", ...args, "--json"], START_TIMEOUT_MS);
        const answer = result.stdout.trim() ? JSON.parse(result.stdout) : { reason: firstLine(result.stderr) };
        if (result.code !== 0 || !answer.id) this.failed[key] = answer.reason ?? firstLine(result.stderr);
        else if (this.views.today.value?.channel) this.write(answer.id, cx);
      } catch (e) {
        this.failed[key] = plainError(e);
      }
      delete this.starting[key];
      cx.notify();
      this.refresh(cx);
    });
  }

  // A lesson or placement check: what it is, what to read first, and how to start it.
  lesson(today, focus, t, brief = false) {
    const { title, subject: named } = this.index();
    const subject = subjectOf(focus.node);
    if (focus.kind === "diagnostic") {
      return v_flex().gap(10)
        .child(v_flex().gap(2)
          .child(kicker(`Placement check · ${named(subject)}`, t))
          .child(div().text_size(15).font_semibold().whitespace_normal().child(title(focus.module))))
        .child(line(SAY.placement, t.muted))
        .child(this.work(t, { key: "dean", role: "dean", start: "Start placement check", go: "Go to the dean", brief }));
    }
    const reading = brief ? null : this.section(this.reading[focus.node] ?? {}, "Reading", (items) => (items.length
      ? v_flex().gap(2).child(kicker("Read first", t)).children(links(items, t))
      : null), t);
    const step = (today.agenda ?? []).find((s) => s.kind === "lesson" && s.nodes[0] === focus.node);
    const waits = Boolean(step?.daily_limit);
    return v_flex().gap(10)
      .child(v_flex().gap(2)
        .child(kicker(step?.started ? `Lesson · ${named(subject)} · started` : `Lesson · ${named(subject)}`, t))
        .child(div().text_size(15).font_semibold().whitespace_normal().child(title(focus.node))))
      .when(Boolean(reading), (el) => el.child(reading))
      .child(waits
        ? line(`You have started ${plural(today.new_today, "new lesson", "new lessons")} today, your daily limit. This one waits for tomorrow.`, t.muted)
        : this.work(t, { key: `tutor:${subject}`, role: "tutor", topic: subject, node: focus.node.split("/")[1],
          start: step?.started ? "Continue lesson" : "Start lesson", go: "Go to lesson", brief }));
  }

  // What one step of the day's agenda is, in the learner's words.
  describe(step) {
    const { title, subject } = this.index();
    const node = step.nodes[0];
    const named = step.topic ? subject(step.topic) : "";
    if (step.kind === "reviews") {
      const counts = new Map();
      step.nodes.forEach((n) => counts.set(subjectOf(n), (counts.get(subjectOf(n)) ?? 0) + 1));
      const several = counts.size > 1;
      return {
        what: "Reviews", label: "Start reviews", go: "Go to the reviews", say: SAY.review,
        title: several ? [...counts].map(([name, count]) => `${subject(name)} ${count}`).join(" · ")
          : `${plural(step.nodes.length, "lesson", "lessons")} in ${subject([...counts.keys()][0])}`,
        done: `Reviews · ${plural(step.nodes.length, "lesson", "lessons")}`,
      };
    }
    if (step.kind === "gate") return { what: `Exam · ${named}`, title: title(node), label: "Start exam", go: "Go to the exam", say: SAY.exam };
    if (step.kind === "teach") return { what: `Teach-back · ${named}`, title: title(node), label: "Start teach-back", go: "Go to the teach-back", say: SAY.teach };
    if (step.kind === "diagnostic") {
      return { what: `Placement check · ${named}`, title: title(step.module), label: "Start placement check", go: "Go to the dean", say: SAY.placement };
    }
    return { what: `Lesson · ${named}`, title: title(node), label: step.started ? "Continue lesson" : "Start lesson", go: "Go to lesson" };
  }

  // A new lesson past the day's limit of new lessons waits for tomorrow.
  waits(step) {
    return Boolean(step.daily_limit);
  }

  // How to start a step: its `opsi start` arguments, or a note that the session of the step
  // above takes it too.
  control(step, t, { brief = false, small = false } = {}) {
    const today = this.views.today.value;
    const { label, go } = this.describe(step);
    if (this.waits(step)) {
      return line(`You have started ${plural(today.new_today, "new lesson", "new lessons")} today, your daily limit. This one waits for tomorrow.`, t.muted);
    }
    if (!step.start) return line("In the same session as above.", t.dim);
    const [role, topic, node] = step.start;
    const key = role === "tutor" ? `step:${step.start.join(" ")}` : `step:${role}`;
    return this.work(t, { key, role, topic: role === "tutor" ? topic : undefined, node, args: step.start,
      start: label, short: step.started ? "Continue" : "Start", go, brief, small });
  }

  // A step as a card: what it is, how long, what to read first, and its button. With `fold`,
  // its first line closes it again.
  stepCard(step, t, brief = false, fold = null) {
    const { what, title, say } = this.describe(step);
    const node = step.nodes[0];
    const reading = brief || step.kind !== "lesson" ? null : this.section(this.reading[node] ?? {}, "Reading", (items) => (items.length
      ? v_flex().gap(2).child(kicker("Read first", t)).children(links(items, t, { key: `${step.status}-` }))
      : null), t);
    const head = kicker(`${what} · ${length(step)}`, t);
    return v_flex().gap(10)
      .child(v_flex().gap(2)
        .child(fold
          ? h_flex().id(`fold-${fold.key}`).gap(8).items_center().cursor_pointer().on_click((_e, cx) => fold.flip(cx))
            .child(div().flex_1().min_w(0).child(head)).when(fold.side, (el) => el.child(chevron(true, t)))
          : head)
        .child(div().text_size(15).font_semibold().whitespace_normal().child(title)))
      .when(Boolean(say) && !brief, (el) => el.child(line(say, t.muted)))
      .when(Boolean(reading), (el) => el.child(reading))
      .child(step.kind === "lesson" && !brief && !step.daily_limit
        ? h_flex().gap(14).items_center().child(this.control(step, t, { brief })).child(this.holdLink(step.topic, "card", "Not today…", t))
        : this.control(step, t, { brief }));
  }

  // The card in its frame, with the hold choices under it at the frame's width, so the four
  // fit one line on a narrow panel.
  framed(step, t, fold = null) {
    const strip = step.kind === "lesson" && !step.daily_limit ? this.holdChoices(step.topic, "card", t) : null;
    return v_flex().flex_1().min_w(0).gap(6)
      .child(v_flex().p(14).rounded(10).border_1().border_color(t.border).child(this.stepCard(step, t, false, fold)))
      .when(Boolean(strip), (el) => el.child(strip));
  }

  // An open step of the day: a row that opens into its card. The first step of today starts
  // open; what the learner opens or closes is remembered like the other rows.
  stepItem(step, mark, t, first = false) {
    const key = `step:${step.kind}:${step.nodes.join(",")}`;
    const open = first ? !this.open.has(`fold:${key}`) : this.open.has(key);
    const flip = (cx) => this.toggle(first ? `fold:${key}` : key, cx);
    // A numbered step keeps its number in the left column; a step beyond today or waiting for
    // tomorrow puts its chevron there, as the Subjects rows do. A lone step of today has no
    // number, and its card takes the whole width.
    const beyond = step.status === "beyond" || Boolean(step.daily_limit);
    const resting = Boolean(step.daily_limit);
    const left = beyond
      ? div().id(`open-${key}`).flex_none().w(18).h(18).flex().items_center().cursor_pointer().on_click((_e, cx) => flip(cx)).child(chevron(open, t))
      : div().flex_none().w(18).text_size(12).text_color(first ? t.foreground : t.dim).when(first, (el) => el.font_medium()).child(mark);
    if (open && !mark && !beyond) return this.framed(step, t, { key, flip, side: true });
    if (open) return h_flex().gap(10).items_start().child(left.mt(beyond ? 14 : 0).when(!beyond, (el) => el.pt(15))).child(this.framed(step, t, { key, flip, side: !beyond }));
    const { what, title } = this.describe(step);
    const shared = !resting && !step.start;
    return h_flex().gap(10).items_start()
      .child(beyond ? left : left.pt(1))
      .child(v_flex().id(`row-${key}`).flex_1().min_w(0).gap(1).cursor_pointer().on_click((_e, cx) => flip(cx))
        .child(h_flex().gap(6).items_center()
          .child(div().flex_1().min_w(0).text_size(12).text_color(t.muted).truncate().child(`${what} · ${length(step)}`))
          .when(!beyond, (el) => el.child(chevron(false, t))))
        .child(div().whitespace_normal().child(title))
        .when(shared, (el) => el.child(this.control(step, t, { small: true }))))
      .when(!shared && !resting, (el) => el.child(div().flex_none().pt(6).child(this.control(step, t, { small: true }))));
  }


  // A step done today: one quiet, ticked line, and under it each of its results that did not
  // pass or was appealed.
  doneRow(step, t) {
    const { what, title, done } = this.describe(step);
    const results = this.results(step);
    const several = step.nodes.length > 1;
    return v_flex()
      .child(h_flex().h(24).gap(10).items_center().text_color(t.dim)
        .child(div().flex_none().w(18).text_size(12).child("✓"))
        .child(div().flex_1().min_w(0).truncate().text_size(12.5).child(done ?? `${what} · ${title}`))
        .child(div().flex_none().text_size(12).child(duration(step.minutes))))
      .when(results.length > 0, (el) => el.child(v_flex().ml(28).pb(4).gap(4)
        .children(results.map((result) => this.result(result, t, several ? this.index().title(result.node) : null, "done")))));
  }

  // The contested results a done step took today.
  results(step) {
    const kind = step.kind === "reviews" ? "review" : step.kind;
    return (this.views.today.value?.results ?? []).filter((r) => r.kind === kind && step.nodes.includes(r.node) && contested(r) && isToday(r.at));
  }

  // One result: "not passed" with the way to appeal it, or where its appeal stands.
  result(result, t, label, where) {
    const said = result.appeal ? RULINGS[result.appeal] : "not passed";
    const open = !result.appeal && !result.passed && result.appealable;
    const failed = open && this.failed.appeal;
    return v_flex().gap(4)
      .child(h_flex().flex_wrap().gap(8).items_center()
        .child(div().text_size(12).text_color(t.dim).whitespace_normal().child(label ? `${label} · ${said}` : capital(said)))
        .when(open, (el) => el.child(this.starting.appeal
          ? div().text_size(12).text_color(t.muted).child("Starting the dean…")
          : action(`appeal-${where}-${result.node}-${result.at}`, "Appeal this result", t, (cx) => this.appeal(result, cx)))))
      .when(Boolean(result.reason), (el) => el.child(line(`The dean: ${result.reason}`, t.dim)))
      .when(Boolean(failed), (el) => el.child(line(`Could not start the dean: ${failed}`, t.blocked)));
  }

  // An appeal is the learner's to write: the box gets a draft addressed to the examiner, or
  // the dean when no examiner is open, and the session files it once the learner sends it.
  appeal(result, cx) {
    const session = this.live("examiner") ?? this.live("dean");
    if (!this.views.today.value?.channel) {
      if (session) showSession(this.vault, session.id);
      else this.start("appeal", ["dean"], cx);
      return;
    }
    const draft = `I want to appeal the result of the ${GRADED[result.kind]} on ${this.index().title(result.node)}: `;
    const typed = this.box.value().trim();
    const text = typed ? `${typed}\n\n${draft}` : draft;
    this.box.set_value(text);
    this.box.set_selected_range({ start: text.length, end: text.length });
    if (session) this.write(session.id, cx);
    else this.start("appeal", ["dean"], cx);
  }

  // An appeal the dean has not ruled on: what was graded, the learner's objection, who rules.
  appealed(item, t) {
    const { title } = this.index();
    return v_flex().gap(4).p(12).rounded(8).bg(t.raised + "80")
      .child(kicker(`Under appeal · ${capital(GRADED[item.kind])} · ${title(item.node)}`, t))
      .when(Boolean(item.objection), (el) => el.child(div().text_size(13).whitespace_normal().child(item.objection)))
      .child(line("The dean rules on it.", t.dim));
  }

  // An appeal ruled today on a result of an earlier day: what was graded, the ruling, why.
  ruled(result, t) {
    const { title } = this.index();
    return v_flex().gap(4).p(12).rounded(8).bg(t.raised + "80")
      .child(kicker(`Appeal · ${capital(GRADED[result.kind])} · ${title(result.node)}`, t))
      .child(div().text_size(13).whitespace_normal().child(capital(RULINGS[result.appeal])))
      .when(Boolean(result.reason), (el) => el.child(line(`The dean: ${result.reason}`, t.dim)));
  }

  noSubjects(t, brief = false) {
    return v_flex().gap(10)
      .child(div().text_size(15).font_semibold().child("No subjects yet"))
      .child(line("The dean plans your education with you: what you want to learn, and why. Start there.", t.muted))
      .child(this.work(t, { key: "dean", role: "dean", start: "Ask the dean", go: "Go to the dean", brief }));
  }

  // The time choices for today. The engine keeps the choice for the rest of the day.
  dayChoices(today, t) {
    return h_flex().flex_none().gap(2).p(2).rounded(8).bg(t.raised).children(DAY.map((minutes) => {
      const on = (this.choosing ?? today.budget_minutes) === minutes;
      return div().id(`day-${minutes}`).h(22).px(8).flex().items_center().rounded(6).text_size(12)
        .when(on, (el) => el.bg(t.selected).text_color(t.foreground).font_medium())
        .when(!on, (el) => el.text_color(t.muted).cursor_pointer().hover((h) => h.text_color(t.foreground))
          .on_click((_e, cx) => this.setDay(minutes, cx)))
        .child(duration(minutes));
    }));
  }

  setDay(minutes, cx) {
    if (this.choosing) return;
    this.choosing = minutes;
    this.dayFailed = null;
    cx.notify();
    cx.spawn(async (cx) => {
      try {
        const result = await call(this.vault, ["today", "--minutes", String(minutes), "--json"]);
        if (result.code !== 0) throw new Error(firstLine(result.stderr));
        Object.assign(this.views.today, { value: JSON.parse(result.stdout), at: Date.now(), error: null });
      } catch (e) {
        this.dayFailed = plainError(e);
      }
      this.choosing = null;
      cx.notify();
      this.refresh(cx);
    });
  }

  // The day as one agenda across subjects: done steps ticked, today's numbered with the first
  // one prominent, and the rest under "If you have more time".
  today(today, t) {
    if (this.views.map.value?.length === 0) {
      return v_flex().gap(8).child(heading("Today", t)).child(v_flex().p(14).rounded(10).border_1().border_color(t.border).child(this.noSubjects(t)));
    }
    const { subject } = this.index();
    const agenda = today.agenda ?? [];
    const done = agenda.filter((step) => step.status === "done");
    const due = agenda.filter((step) => step.status === "today" && !step.daily_limit);
    const waiting = agenda.filter((step) => step.status !== "done" && step.daily_limit);
    const rulings = (today.results ?? []).filter((r) => r.ruled && isToday(r.ruled) && !isToday(r.at));
    const beyond = agenda.filter((step) => step.status === "beyond");
    const budget = today.budget_minutes;
    const spent = today.minutes_done ?? 0;
    const progress = !spent ? `${duration(budget)} planned today`
      : spent < budget ? `${duration(spent)} of ${duration(budget)} done` : `${duration(spent)} done, all of today's ${duration(budget)}`;
    const showDone = done.length <= 3 || this.open.has("done-today");
    // A folded list keeps in view the steps whose results need a word.
    const marked = showDone ? [] : done.filter((step) => this.results(step).length);
    const showBeyond = this.open.has("beyond") ? beyond : beyond.slice(0, 3);
    const more = (key, open, label) => h_flex().id(key).h(24).mx(-6).px(6).gap(8).items_center().rounded(7)
      .cursor_pointer().hover((h) => h.bg(t.hover)).on_click((_e, cx) => this.toggle(key, cx))
      .child(chevron(open, t)).child(div().text_size(12.5).text_color(t.muted).child(label));
    let finished = null;
    if (!due.length) {
      const title = spent ? "Done for today" : agenda.length ? `Nothing fits in ${duration(budget)}` : "Nothing to do today";
      const left = budget - spent;
      const say = beyond.length
        ? (!spent ? "Give the day more time above, or start something below."
          : left > 0 ? `The next step does not fit the ${duration(left)} left.`
            : "That was today's time.")
        : "Nothing else is open. Coming up shows what opens next.";
      finished = v_flex().gap(4).p(14).rounded(10).border_1().border_color(t.border)
        .child(div().text_size(15).font_semibold().child(title)).child(line(say, t.muted));
    }
    return v_flex().gap(10)
      .child(h_flex().gap(10).items_center()
        .child(div().flex_1().text_size(11.5).font_medium().text_color(t.dim).child("Today"))
        .child(this.dayChoices(today, t)))
      .child(v_flex().gap(4)
        .child(div().text_size(12).text_color(t.muted).child(progress))
        .child(div().h(3).rounded(2).bg(t.raised).child(div().h_full().rounded(2).bg(t.accent).w(`${Math.min(100, Math.round(100 * spent / Math.max(1, budget)))}%`))))
      .when(Boolean(this.dayFailed), (el) => el.child(line(`Could not change today's time: ${this.dayFailed}`, t.blocked)))
      .children((today.appeals ?? []).map((item) => this.appealed(item, t)))
      .children(rulings.map((result) => this.ruled(result, t)))
      .when(done.length > 0, (el) => el.child(v_flex()
        .when(!showDone, (list) => list.children(marked.map((step) => this.doneRow(step, t)))
          .when(done.length > marked.length, (l) => l.child(more("done-today", false,
            `${plural(done.length - marked.length, marked.length ? "more step" : "step", marked.length ? "more steps" : "steps")} done today`))))
        .when(showDone, (list) => list.children(done.map((step) => this.doneRow(step, t)))
          .when(done.length > 3, (l) => l.child(more("done-today", true, "Fold the steps done today"))))))
      .when(Boolean(finished), (el) => el.child(finished))
      .when(due.length > 0, (el) => el.child(v_flex().gap(12).children(due.map((step, i) => this.stepItem(step, due.length > 1 ? String(i + 1) : "", t, i === 0)))))
      .when(beyond.length > 0, (el) => el.child(v_flex().gap(10).pt(4)
        .child(div().text_size(12).font_medium().text_color(t.muted).child("If you have more time"))
        .children(showBeyond.map((step) => this.stepItem(step, "", t)))
        .when(beyond.length > 3, (list) => list.child(more("beyond", this.open.has("beyond"),
          this.open.has("beyond") ? "Show fewer" : `Show ${beyond.length - 3} more`)))))
      .when(waiting.length > 0, (el) => el.child(v_flex().gap(10).pt(4)
        .child(v_flex().gap(2)
          .child(div().text_size(12).font_medium().text_color(t.muted).child("Waits for tomorrow"))
          .child(line(`You have started ${plural(today.new_today, "new lesson", "new lessons")} today, your daily limit.`, t.dim)))
        .children(waiting.map((step) => this.stepItem(step, "", t)))))
      .children((today.warning_items ?? []).map((w) => line(plain(w, subject), t.muted)))
      .when((today.held ?? []).length > 0, (el) => el.child(line(`On hold: ${today.held.map((h) => (h.until
        ? `${subject(h.topic)} until ${calendarDay(localDay(h.until)).replace(/^Tomorrow/, "tomorrow")}` : subject(h.topic))).join(", ")}.`, t.dim)));
  }

  // Reviews and exams that open in the next two weeks, earliest first.
  comingUp(today, t) {
    const items = today.upcoming ?? [];
    if (!items.length) return null;
    const { title, subject } = this.index();
    const several = (this.views.map.value?.length ?? 0) > 1;
    const open = this.open.has("coming-up");
    const hidden = items.length - SOON;
    return v_flex().gap(8)
      .child(heading("Coming up", t))
      .child(v_flex().children((open ? items : items.slice(0, SOON)).map((item) => {
        const what = `${item.kind === "gate" ? "Exam" : "Review"} · ${title(item.node)}`;
        return h_flex().id(`soon-${item.kind}-${item.node}`).h(26).gap(10).items_center().tooltip(what)
          .child(div().flex_none().w(136).text_color(t.muted).child(opensAt(item.opens, item.kind)))
          .child(div().flex_1().min_w(0).truncate().child(what))
          .when(several, (el) => el.child(div().flex_none().max_w(110).truncate().text_size(12).text_color(t.dim)
            .child(subject(subjectOf(item.node)))));
      })))
      .when(hidden > 0, (el) => el.child(h_flex().id("coming-up").h(24).mx(-6).px(6).gap(8).items_center().rounded(7)
        .cursor_pointer().hover((h) => h.bg(t.hover)).on_click((_e, cx) => this.toggle("coming-up", cx))
        .child(chevron(open, t))
        .child(div().text_size(12.5).text_color(t.muted).child(open ? "Show fewer" : `Show ${hidden} more`))))
      .child(line("The earliest each one opens, not a deadline: nothing is lost by coming later.", t.dim));
  }

  subjects(topics, t) {
    if (!topics.length) return null;
    const ordered = [...topics.filter((topic) => !topic.hold), ...topics.filter((topic) => topic.hold)];
    return v_flex().gap(6)
      .child(heading("Subjects", t))
      .children(ordered.map((topic) => this.subject(topic, t)));
  }

  // Puts a subject on hold for today, until a day, or until resumed, with `opsi topic hold`.
  hold(topic, args, cx) {
    this.change(topic, ["topic", "hold", topic, ...args, "--json"], cx);
  }

  resume(topic, cx) {
    this.change(topic, ["topic", "resume", topic, "--json"], cx);
  }

  change(topic, args, cx) {
    if (this.holdBusy[topic]) return;
    this.holdBusy[topic] = true;
    delete this.holdFailed[topic];
    cx.notify();
    cx.spawn(async (cx) => {
      try {
        const result = await call(this.vault, args);
        if (result.code !== 0) throw new Error(firstLine(result.stderr));
        this.holding = null;
      } catch (e) {
        this.holdFailed[topic] = plainError(e);
      }
      delete this.holdBusy[topic];
      cx.notify();
      this.refresh(cx);
    });
  }

  // A quiet link that opens the hold choices for a subject, here.
  holdLink(topic, where, label, t) {
    const key = `${topic}:${where}`;
    const open = this.holding?.key === key;
    return div().id(`hold-${key}`).flex_none().text_size(12).text_color(open ? t.foreground : t.dim).cursor_pointer()
      .hover((h) => h.text_color(t.foreground))
      .on_click((_e, cx) => {
        cx.stop_propagation();
        this.holding = open ? null : { key, topic, picking: false };
        cx.notify();
      })
      .child(label);
  }

  // Four choices on one line, and a month to pick a day from.
  holdChoices(topic, where, t) {
    const key = `${topic}:${where}`;
    if (this.holding?.key !== key) return null;
    const { subject } = this.index();
    const week = dayFromNow(7);
    const chip = (id, label, run) => div().id(`hold-${key}-${id}`).flex_none().h(24).px(7).flex().items_center().rounded(6)
      .bg(id === "pick" && this.holding.picking ? t.selected : t.raised).text_size(11.5).cursor_pointer().hover((el) => el.bg(t.hover))
      .on_click((_e, cx) => { cx.stop_propagation(); run(cx); })
      .child(label);
    return v_flex().gap(8).px(8).py(10).rounded(8).bg(t.raised + "80")
      .child(div().text_size(12).text_color(t.muted).child(`Pause ${subject(topic)}`))
      .child(h_flex().flex_wrap().gap(4)
        .child(chip("today", "Not today", (cx) => this.hold(topic, ["--today"], cx)))
        .child(chip("week", "Next week", (cx) => this.hold(topic, ["--until", week], cx)).tooltip(`Back on ${calendarDay(localDay(week))}`))
        .child(chip("pick", "Pick a date…", (cx) => { this.holding.picking = !this.holding.picking; cx.notify(); }))
        .child(chip("hold", "On hold", (cx) => this.hold(topic, [], cx))))
      .when(this.holding.picking, (el) => el.child(this.month(t)))
      .when(Boolean(this.holdBusy[topic]), (el) => el.child(line("Pausing…", t.muted)))
      .when(Boolean(this.holdFailed[topic]), (el) => el.child(line(`Could not pause it: ${this.holdFailed[topic]}`, t.blocked)));
  }

  // The host's month grid, drawn here; days up to today cannot be picked.
  month(t) {
    const today = isoDay(new Date());
    const weeks = this.calendar.month_days()[0] ?? [];
    const label = `${MONTHS[this.calendar.month() - 1]} ${this.calendar.year()}`;
    const step = (id, text, move) => div().id(`month-${id}`).w(24).h(24).flex().items_center().justify_center().rounded(6)
      .text_color(t.muted).cursor_pointer().hover((h) => h.bg(t.hover))
      .on_click((_e, cx) => { cx.stop_propagation(); move(); cx.notify(); }).child(text);
    const cell = (day) => {
      const here = Number(day.slice(5, 7)) === this.calendar.month();
      const open = day > today;
      return div().id(`day-${day}`).w(32).h(26).flex().items_center().justify_center().rounded(6).text_size(12)
        .text_color(!here || !open ? t.dim : t.foreground)
        .when(open, (el) => el.cursor_pointer().hover((h) => h.bg(t.hover))
          .on_click((_e, cx) => { cx.stop_propagation(); this.calendar.set_value(day); this.hold(this.holding.topic, ["--until", day], cx); }))
        .child(String(Number(day.slice(8))));
    };
    return v_flex().gap(4).items_start()
      .child(h_flex().w(224).items_center()
        .child(step("prev", "‹", () => this.calendar.prev_month()))
        .child(div().flex_1().text_center().text_size(12.5).font_medium().child(label))
        .child(step("next", "›", () => this.calendar.next_month())))
      .child(h_flex().children((weeks[0] ?? []).map((day) => div().w(32).text_center().text_size(11).text_color(t.dim)
        .child(WEEKDAYS[localDay(day).getDay()].slice(0, 2)))))
      .children(weeks.map((week) => h_flex().children(week.map(cell))));
  }

  subject(topic, t) {
    const today = this.views.today.value;
    const { title } = this.index();
    const key = `subject:${topic.name}`;
    const open = this.open.has(key);
    const focus = today?.focus.find((f) => subjectOf(f.node) === topic.name);
    const next = !focus ? "Nothing new open" : focus.kind === "diagnostic" ? `Next: placement check, ${title(focus.module)}` : `Next: ${title(focus.node)}`;
    // The lesson that leads the day is not shown twice.
    const first = today?.agenda?.find((step) => step.status === "today" && !step.daily_limit);
    const inCard = Boolean(first) && ["lesson", "diagnostic"].includes(first.kind) && first.topic === topic.name;
    const notes = today?.resumes?.find((r) => r.topic === topic.name)?.lines ?? [];
    const resume = notes.filter((text) => text.trim() && !text.startsWith("#"));
    const pale = topic.modules.some((module) => module.nodes.some((node) => node.provisional));
    const held = topic.hold;
    return v_flex().rounded(8).border_1().border_color(open ? t.border : t.background)
      .child(v_flex().id(key).px(10).py(8).gap(5).rounded(8).cursor_pointer().hover((el) => el.bg(t.hover))
        .on_click((_e, cx) => this.toggle(key, cx))
        .child(h_flex().gap(8).items_center()
          .child(chevron(open, t))
          .child(div().flex_1().min_w(0).truncate().font_semibold().when(Boolean(held), (el) => el.text_color(t.muted)).child(topic.title ?? topic.name))
          .when(Boolean(held), (el) => el.child(this.holdBusy[topic.name]
            ? div().text_size(12).text_color(t.muted).child("Resuming…")
            : div().id(`resume-${topic.name}`).flex_none().h(22).px(8).flex().items_center().rounded(6).bg(t.raised).text_size(12)
              .cursor_pointer().hover((h) => h.bg(t.hover))
              .on_click((_e, cx) => { cx.stop_propagation(); this.resume(topic.name, cx); }).child("Resume")))
          .child(div().flex_none().text_size(12).text_color(t.muted).child(`${topic.percent}%`)))
        .child(div().ml(20).h(4).rounded(2).bg(t.raised).child(div().h_full().rounded(2).bg(held ? t.dim : t.accent).w(`${topic.percent}%`)))
        .child(div().ml(20).text_size(12).text_color(held ? t.dim : t.muted).truncate().child(held ? holdText(held) : next))
        .when(Boolean(held && this.holdFailed[topic.name]), (el) => el.child(div().ml(20).child(line(`Could not resume it: ${this.holdFailed[topic.name]}`, t.blocked)))))
      .when(open, (el) => el.child(v_flex().px(10).pb(10).pt(4).gap(14)
        .when(Boolean(focus) && !inCard && !held, (body) => body.child(v_flex().p(12).rounded(8).bg(t.raised + "80").child(this.lesson(today, focus, t))))
        .child(v_flex().gap(4)
          .child(line(SAY.levels, t.dim))
          .when(pale, (body) => body.child(line(SAY.pale, t.dim))))
        .child(this.curriculum(topic, t))
        .when(resume.length > 0, (body) => body.child(this.notes(topic.name, resume, t)))
        .when(!held, (body) => body.child(v_flex().gap(8).items_start()
          .child(this.holdLink(topic.name, "subject", "Pause this subject…", t))
          .when(Boolean(this.holdChoices(topic.name, "subject", t)), (b) => b.child(this.holdChoices(topic.name, "subject", t)))))));
  }

  curriculum(topic, t) {
    const m = marks(t);
    // A result of an earlier day that did not pass and can still be appealed sits under its
    // lesson; today's are under Today.
    const older = new Map((this.views.today.value?.results ?? [])
      .filter((r) => !r.passed && r.appealable && !r.appeal && !isToday(r.at)).map((r) => [r.node, r]));
    const when = (ts) => (calendarDay(ts) === "Yesterday" ? "yesterday" : `on ${calendarDay(ts)}`);
    return v_flex().gap(10).children(topic.modules.map((module) => v_flex()
      .child(h_flex().h(24).gap(8).items_center().text_size(12.5)
        .text_color(module.nodes.length ? t.muted : t.dim).font_medium()
        .child(div().flex_none().text_size(11).text_color(t.dim).child(module.id))
        .child(div().flex_1().min_w(0).truncate().child(module.title)))
      .children(module.nodes.map((node) => {
        const waits = node.gate_opens && Date.parse(node.gate_opens) > Date.now();
        const result = older.get(`${topic.name}/${node.id}`);
        return h_flex().min_h(28).mx(-6).px(6).py(waits || result ? 4 : 0).gap(10).items_center().rounded(7)
          .when(node.focus, (el) => el.bg(t.selected))
          .child(levelBar(node, t))
          .child(v_flex().flex_1().min_w(0)
            .child(div().truncate().text_color(node.unlocked ? t.foreground : t.dim).child(node.title))
            .when(waits, (el) => el.child(div().text_size(11.5).text_color(t.dim).truncate()
              .child(`Exam ${opensIn(node.gate_opens, "gate")}`)))
            .when(Boolean(result), (el) => el.child(div().pt(3)
              .child(this.result(result, t, `${capital(GRADED[result?.kind] ?? "")} ${result ? when(result.at) : ""}`, "subject")))))
          .child(tag(m[node.annotation]));
      }))));
  }

  notes(subject, lines, t) {
    const key = `notes:${subject}`;
    const open = this.open.has(key);
    return v_flex().gap(6)
      .child(h_flex().id(key).h(26).mx(-6).px(6).gap(8).items_center().rounded(7).cursor_pointer().hover((el) => el.bg(t.hover))
        .on_click((_e, cx) => this.toggle(key, cx))
        .child(chevron(open, t))
        .child(div().text_size(12.5).text_color(t.muted).child("Notes from the last session")))
      .when(open, (el) => el.child(v_flex().gap(4).ml(20).pl(10).border_l(2).border_color(t.border)
        .text_size(12.5).text_color(t.muted)
        .children(lines.map((text) => div().whitespace_normal().child(text)))));
  }

  // Who is around: the dean, tutors and examiners by name of their work; helpers in one line.
  people(running, t) {
    if (!running.length) return null;
    const { title } = this.index();
    const live = new Map(terminals().map((term) => [term.address, term.status]));
    const front = running.filter((s) => ROLES[s.role]);
    const back = running.length - front.length;
    const { subject } = this.index();
    const on = (s) => (s.role === "dean" ? "your whole plan" : s.node ? title(`${s.topic}/${s.node}`) : s.topic ? subject(s.topic) : "");
    return v_flex().gap(2)
      .child(heading("Who is here", t))
      .children(front.map((s) => h_flex().h(32).gap(8).items_center()
        .child(sessionStatus(live.get(s.id) ?? s.status, t))
        .child(div().flex_none().font_medium().child(ROLES[s.role]))
        .child(div().flex_1().min_w(0).truncate().text_color(t.muted).child(on(s)))
        .child(action(`show-${s.id}`, "Show", t, () => showSession(this.vault, s.id)))))
      .when(back > 0, (el) => el.child(line(`${back} preparing material`, t.dim)));
  }

  // With the channel on and nobody live, the last conversation stays one click away.
  footer(t) {
    if (!this.views.today.value) return null;
    return v_flex().flex_none().px(16).py(10).gap(6).border_t_1().border_color(t.border).bg(t.background)
      .child(h_flex().gap(10).items_center()
        .child(div().flex_1().min_w(0).whitespace_normal().text_size(12.5).text_color(t.muted).child("Lost, or want to change the plan?"))
        .child(this.work(t, { key: "ask-dean", role: "dean", start: "Ask the dean", go: "Ask the dean", always: true })));
  }

  plan(t) {
    const { today, map, sessions } = this.views;
    return [
      this.section(today, "Today", (value) => this.today(value, t), t),
      today.value ? this.comingUp(today.value, t) : null,
      this.section(map, "Subjects", (value) => this.subjects(value, t), t),
      this.section(sessions, "Who is here", (value) => this.people(value, t), t),
    ].filter(Boolean);
  }

  // Before anything has loaded, one line says why.
  waiting(t) {
    if (!this.vault) return line("No vault. Open this panel with props.vault set to a vault folder.", t.dim);
    const views = Object.values(this.views);
    if (!views.every((view) => view.value === undefined)) return null;
    return line(views.find((view) => view.error)?.error ?? "Loading…", t.dim);
  }

  render(cx) {
    const addresses = terminals().map((term) => term.address).join(" ");
    if (this.vault && addresses !== this.addresses) {
      this.addresses = addresses;
      this.refresh(cx);
    }
    const t = theme();
    const root = v_flex().id("opsimath").size_full().min_h(0).bg(t.background).text_color(t.foreground).text_size(13);
    const waiting = this.waiting(t);
    if (waiting) return root.child(div().px(16).py(14).child(waiting));
    const channel = Boolean(this.views.today.value?.channel);
    this.returned();
    const tab = this.tab();
    this.lastTab = tab;
    const count = this.views.messages.value?.length;
    if (count !== undefined && this.seen === undefined) this.seen = count;
    if (tab === "conversation" && count !== undefined) {
      // New messages pull the view down only when the learner is at the end.
      if (count !== this.counted) {
        if (this.counted === undefined || this.away < 40) this.toEnd();
        else this.fresh = true;
      }
      this.seen = count;
    }
    this.counted = count;
    const footer = this.footer(t);
    return root
      .when(channel, (el) => el.child(this.tabs(t)))
      .child(tab === "conversation"
        ? this.chatView(t)
        : v_flex().id("opsimath-scroll").flex_1().min_h(0).overflow_y_scrollbar().track_scroll(this.scroll)
          .px(16).py(14).gap(24).children(this.plan(t)))
      .when(Boolean(footer), (el) => el.child(footer));
  }
}
