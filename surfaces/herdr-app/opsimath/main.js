import { View, div, svg } from "gpui-kit";
import { v_flex, h_flex, ScrollHandle, TextareaState, Textarea, CalendarState, TextView, Button } from "gpui-base";
import Prism from "./prism.js";
import {
  ROLES, MONTHS, WEEKDAYS, END, byLearner, plural, clock, clockWords, ms, startOf, speaks, runsOf, isLive, chapterOf, layout, closedAt,
  follows, startOfRun, whatItWas, liveExaminerTitle, runKindOf, examined, who, isRun, continues, endLine, struckLine, sameMinute, recipient, pinOf, opened,
  delivery, afterSend, pinAfterSend, twin, boxLine, notReply, rowKey, folded, logged, matchSend, cannotRun, tooOld, appealText,
  webLink, plainError, fault, records, own, stayAfter, NO_STAY, TOO_OLD, appealing, drafts, heldTo, pastAsked, saysClosed, tint, settle, beginRead, newest, enqueue, viewNote, capital, graded, ruling, codeColors, stateWords,
} from "./conversation.js";
import { parts, callouts, markdownOf, fileWords, opening, notOpened, limitsOf, INSPECT, inspected, take, sizeWords } from "./material.js";
import { props, exec, watchFolder, terminals, theme, settings, notify, home, window, pickFiles } from "herdr";

const REFRESH_MS = 60000;
// How many past runs a read asks for at first; more while the oldest run shown is older.
const PAST_RUNS = 20;
// opsi writes its own bookkeeping under .opsimath on every read, so changes there must not trigger one.
const BOOKKEEPING = /[\\/]\.opsimath([\\/]|$)/;
const MESSAGES = /[\\/]messages\.jsonl$/;
const SESSIONS = /[\\/]sessions\.json$/;
const REPLY_WAIT_SECONDS = 30;
// exec stops a program after its timeout, 30 s unless given. opsi bounds a send by --wait
// itself, so the panel waits well past that and opsi always answers first.
const SEND_TIMEOUT_MS = (REPLY_WAIT_SECONDS + 30) * 1000;
const START_TIMEOUT_MS = 90000;
// How long a box waiting for a session it asked for waits for opsi to list it.
const OPEN_WAIT_MS = 30000;
// Away from the window this long counts as coming back to the panel later.
const AWAY_MS = 5 * 60000;

// How often the panel looks at the terminals and the window, which change without telling it,
// while it has something to look for.
const TICK_MS = 1000;
// The space under the chat's last item, below the box's conversation.
const PAD = 8;

// Arguments that come from data follow "--", so opsi never reads one as an option.
async function call(vault, args, timeout) {
  try {
    return await exec("opsi", ["--vault", vault, ...args], timeout ? { timeout } : undefined);
  } catch (e) {
    throw new Error(plainError(e), { cause: e });
  }
}

// A note under a placement check's button is about the check, and no open session is the check.
const THE_CHECK = { role: null };
const checkKey = (step) => `step:dean ${nodesOf(step).join(",")}`;

const firstLine = (text) => text.trim().split("\n")[0].replace(/^error: /i, "");

async function opsi(vault, args, data = []) {
  const result = await call(vault, [...args, "--json", ...(data.length ? ["--", ...data] : [])]);
  if (result.code !== 0) throw new Error(firstLine(result.stderr));
  return JSON.parse(result.stdout);
}

async function sources(vault, node) {
  const [topic, id] = String(node ?? "").split("/");
  const entries = await opsi(vault, ["resources"], [topic, id].filter(Boolean));
  return records(entries).flatMap((entry) => records(entry.items));
}

function age(ms) {
  const minutes = Math.floor(ms / 60000);
  if (minutes < 1) return "under a minute";
  if (minutes < 60) return `${minutes} min`;
  return `${Math.floor(minutes / 60)} h`;
}

// Only a web address opens; anything else would have the system run what it names.
function openUrl(url) {
  if (!webLink(url)) return;
  const platform = window()?.platform;
  const opener = platform === "macos" ? "open" : platform === "windows" ? "explorer" : "xdg-open";
  exec(opener, [url]).catch((e) => notify({ title: "Could not open the link", body: plainError(e), level: "error" }));
}

// `sessions focus` exits 1 when it cannot show the session, and still prints why on stdout.
async function showSession(vault, id) {
  try {
    const result = await call(vault, ["sessions", "focus", "--json", "--", id]);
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
    capstone_ready: { label: "walkthrough ready", color: t.done, pill: true },
    gate_ready: { label: "exam open", color: t.done, pill: true },
    teach: { label: "teach-back", color: t.working, pill: true },
    provisional: { label: "placed, unconfirmed", color: t.dim },
    under_appeal: { label: "under appeal", color: t.muted },
  };
}

function joinAnd(parts) {
  if (parts.length <= 1) return parts[0] ?? "";
  return `${parts.slice(0, -1).join(", ")} and ${parts.at(-1)}`;
}

// Splits a capstone module's other lessons into confirmed vs unconfirmed for a walkthrough
// run, treating any lesson missed in `outcomes` as unconfirmed even if a later check confirmed it.
function walkthroughSplit(capstonePart, topicName, outcomes = []) {
  const others = list(capstonePart.module.nodes).filter((other) => other.id !== capstonePart.node.id);
  const confirmed = [];
  const unconfirmed = [];
  for (const other of others) {
    const key = `${topicName}/${other.id}`;
    const missedInRun = records(outcomes).some((r) => r.node === key && !r.passed && r.appeal !== "regraded" && r.appeal !== "set-aside");
    const name = firstText(other.title, other.id);
    if (!missedInRun && other.level >= 4) confirmed.push(name);
    else unconfirmed.push(name);
  }
  return { confirmed, unconfirmed };
}

// How a result moved its lesson's standing, or what a walkthrough confirmed and left for recap.
function moved(result, capstonePart = null, confirmModule = null, outcomes = []) {
  const passed = Boolean(result.passed) || result.appeal === "regraded";
  const setAside = result.appeal === "set-aside";
  if (capstonePart && passed) {
    const { confirmed, unconfirmed } = walkthroughSplit(capstonePart, subjectOf(result.node), outcomes);
    if (!unconfirmed.length) {
      return confirmed.length
        ? `Part “${firstText(capstonePart.module.title, capstonePart.module.id)}” confirmed: ${joinAnd(confirmed)}.`
        : `Part “${firstText(capstonePart.module.title, capstonePart.module.id)}” confirmed.`;
    }
    const parts = [];
    if (confirmed.length) parts.push(`Confirmed: ${joinAnd(confirmed)}.`);
    parts.push(`Still worked through for a short recap: ${joinAnd(unconfirmed)}.`);
    return parts.join(" ");
  }
  if (confirmModule && passed && list(confirmModule.nodes).every((other) => other.level >= 4)) {
    return `Part “${firstText(confirmModule.title, confirmModule.id)}” confirmed.`;
  }
  const [before, after] = [result.level_before, result.level_after];
  if (!passed && !setAside && result.kind === "review" && Number.isInteger(after) && after >= 3) {
    return `Still ${stateWords(after)}; a short recap is on your plan.`;
  }
  if (!Number.isInteger(before) || !Number.isInteger(after) || after <= before) return null;
  const word = stateWords(after);
  return word !== stateWords(before) ? `Now: ${word}.` : null;
}

// What examines a lesson next, omitting scheduled review dates because there is no review queue.
function nextOf(next, capstone = false) {
  if (!next || next.kind === "review") return null;
  const work = (kind) => (kind === "gate" && capstone ? "the part project walkthrough"
    : own({ gate: "an exam", teach: "a teach-back" }, kind) ?? `a ${graded(kind)}`);
  if (next?.after === "date" && !Number.isNaN(ms(next.opens))) {
    return ms(next.opens) <= Date.now() ? `Next: ${work(next.kind)}, open now.` : `Next: ${work(next.kind)} ${opensIn(next.opens, next.kind)}.`;
  }
  if (next?.after === "level" && Number.isInteger(next.level)) return `Next: ${work(next.kind)} once it is “${stateWords(next.level)}”.`;
  if (next?.after === "ruling") return "Next: the dean's ruling on the appeal.";
  return null;
}

// A result worth a line: one that did not pass and can be appealed, or one appealed.
const contested = (result) => Boolean(result.appeal) || (!result.passed && result.appealable);
const isToday = (ts) => new Date(ts).toDateString() === new Date().toDateString();

const SAY = {
  review: "A short optional check across recent lessons.",
  partConfirm: "One short question on the lesson left unconfirmed after your walkthrough, to finish the part.",
  capstoneBuild: "Build the part project with the tutor. Once it passes its check, a short walkthrough opens later.",
  capstone: "Talk through what you built with the examiner (about five to eight minutes) to confirm the part.",
  exam: "Exam: a fresh examiner checks you can do it alone.",
  teach: "Teach-back: explain it to the examiner.",
  placement: "A few questions on what you already know, so the lessons start at the right place.",
  pale: "Placed, unconfirmed marks a placement that a check or part project has not confirmed yet.",
};
const subjectOf = (key) => String(key ?? "").split("/")[0];
const list = records;
// What opsi named, as text: the first of `names` that is text, else nothing.
const firstText = (...names) => names.find((name) => typeof name === "string") ?? "";
// A graded result, for what was said about appealing it.
const resultKey = (result) => `${result.kind}:${result.node}:${result.at}`;
// The conversation the box writes to, for sizes measured for it.
const boxKey = (to) => (to?.session ? `${to.session.id}@${startOf(to.session)}` : null);
// The lessons a step of the day covers, by "subject/id".
const nodesOf = (step) => (Array.isArray(step?.nodes) ? step.nodes.filter((node) => typeof node === "string") : []);

// A warning in the learner's words. A kind the panel does not know shows opsi's own text,
// and one without text shows nothing.
function plain(warning, subject = (name) => name) {
  if (warning.kind !== "active_modules") return typeof warning.text === "string" ? warning.text : null;
  const count = Array.isArray(warning.modules) ? warning.modules.length : 0;
  return `You have ${count} parts of ${subject(warning.topic)} open at once. Finishing one before starting another works better.`;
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
  return div().flex_none().px(6).h(18).rounded(5).bg(tint(mark.color, "26")).text_size(10.5).font_semibold()
    .text_color(mark.color).flex().items_center().child(mark.label);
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
  if (status === "blocked") return div().flex_none().px(6).h(18).rounded(5).bg(tint(t.blocked, "26")).text_size(10.5).font_semibold().text_color(t.blocked).flex().items_center().child("Needs you");
  if (status === "done") return div().size(7).mx(3).flex_none().rounded(4).bg(t.done);
  return div().size(7).mx(3).flex_none().rounded(4).border(1.5).border_color(t.idle ?? t.dim);
}

const mono = () => settings().font_family ?? "monospace";

const LINE = "21px";
// A chat session shows this many messages at first, and this many more on each request.
const PAGE = 60;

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

function textLines(text) {
  return text.split("\n").map((row) => div().whitespace_normal().child(row || " "));
}

// The learner's own text gets only its bare URLs as links.
const URLS = /(https?:\/\/[^\s<>]+)/g;

// Punctuation that ends a sentence is not part of the URL before it, nor is an unmatched ")".
function trimUrl(url) {
  const count = (text, char) => text.split(char).length - 1;
  while (/[.,;:!?'"*_]$/.test(url) || (url.endsWith(")") && count(url, "(") < count(url, ")"))) url = url.slice(0, -1);
  return url;
}

// The learner's text as pieces: plain text, and each bare URL in it.
function inline(row) {
  const pieces = [];
  let at = 0;
  for (const match of row.matchAll(URLS)) {
    if (match.index < at) continue;
    if (match.index > at) pieces.push({ text: row.slice(at, match.index) });
    const url = trimUrl(match[0]);
    pieces.push({ text: url, url });
    at = match.index + url.length;
  }
  if (at < row.length) pieces.push({ text: row.slice(at) });
  return pieces;
}

// A line of the learner's text wraps word by word. A URL wraps only after a slash in its
// path, so it never breaks at its scheme, and a link opens on click.
function proseLine(row, t, key) {
  const pieces = inline(row);
  if (pieces.every((piece) => !piece.url)) return div().whitespace_normal().child(row || " ");
  // Each word keeps a space after it, except where a URL wraps.
  const words = [{ parts: [], space: true }];
  const next = (space = true) => words.push({ parts: [], space });
  let links = 0;
  const link = (text, url) => !webLink(url) ? div().child(text) : div().id(`link-${key}-${links++}`).min_w(0).whitespace_normal().text_color(t.accent).cursor_pointer()
    .hover((el) => el.underline()).tooltip(url).on_click(() => openUrl(url)).child(text);
  for (const piece of pieces) {
    if (piece.url) {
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
      if (word) words.at(-1).parts.push(div().child(word));
    });
  }
  return h_flex().flex_wrap().children(words.filter((word) => word.parts.length)
    .map((word) => h_flex().items_end().max_w_full().when(word.space, (el) => el.pr(3.5)).children(word.parts)));
}

// A session's prose: paragraphs, lists, tables, quotes, headings, emphasis and links, drawn
// by the text view, which opens only web addresses.
function prose(text, t, id) {
  return TextView.markdown(id, markdownOf(text)).raw_html(false).selectable(true).on_link_click((url) => openUrl(url))
    .w_full().min_w(0).text_size(13.5).text_color(t.foreground);
}

const CALLOUTS = { note: ["Note", "accent"], tip: ["Tip", "done"], warning: ["Warning", "blocked"] };

// A note, tip or warning: a box with an edge in its colour, naming its kind.
function callout(part, t, id) {
  const [label, color] = own(CALLOUTS, part.tone);
  return v_flex().id(id).gap(4).px(12).py(8).rounded(8).border_l_4().border_color(t[color]).bg(tint(t[color], "14"))
    .child(div().text_size(12).font_semibold().text_color(t[color]).child(label))
    .child(prose(part.text, t, `${id}-body`));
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
  const language = own(FENCES, id) ?? id;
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
      const found = content.type === "macro" && language !== "rust" ? "attribute"
        : [content.type, ...[].concat(content.alias ?? [])].map((type) => own(KINDS, type)).find(Boolean);
      walk(content.content, found ?? kind);
    }
  };
  walk(Prism.tokenize(code, grammar), null);
  if (highlighted.size >= 300) highlighted.delete(highlighted.keys().next().value);
  highlighted.set(key, lines);
  return lines;
}

// A block in a language Prism knows keeps its lines and scrolls sideways; any other block wraps.
function codeBlock(body, language, t, key) {
  const box = () => v_flex().px(10).py(8).font_family(mono()).text_size(12.5).line_height("19px");
  const lines = highlight(body.replace(/\t/g, "    "), language);
  if (!lines) return box().rounded(8).bg(tint(t.background, "99")).children(textLines(body));
  const colors = codeColors(t);
  return div().id(`code-${key}`).w_full().min_w(0).rounded(8).bg(tint(t.background, "99")).overflow_x_scrollbar()
    .child(box().flex_none().children(lines.map((runs) => h_flex().flex_none().children(runs.length
      ? runs.map((run) => div().flex_none().whitespace_nowrap().when(Boolean(run.kind), (el) => el.text_color(colors[run.kind])).child(run.text))
      : [div().child(" ")]))));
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

// A reading whose link is not a web address shows as text.
function links(items, t, { notes = true, key = "" } = {}) {
  return items.map((item, i) => {
    const url = webLink(item.url) ? item.url : null;
    return v_flex().id(`source-${key}${url ?? item.text}-${i}`).mx(-8).px(8).py(notes ? 4 : 2).gap(2).rounded(7)
    .when(Boolean(url), (el) => el.cursor_pointer().hover((s) => s.bg(t.hover)).tooltip(url)
      .on_click(() => openUrl(url)))
    .child(div().whitespace_normal().text_color(url ? t.accent : t.foreground).child(String(item.text ?? item.url ?? "")))
    .when(notes && Boolean(item.note), (el) => el.child(div().text_size(11.5).text_color(t.dim).whitespace_normal().child(item.note)));
  });
}

export default class Opsimath extends View {
  init(_props, cx) {
    // A folder given with a trailing slash is the same folder; paths built on it must match.
    this.vault = props()?.vault?.replace(/^~(?=$|[\\/])/, home()).replace(/(.)[\\/]+$/, "$1") ?? null;
    this.views = { today: {}, map: {}, sessions: {}, messages: {}, past: {} };
    // What `opsi config show` gives, for the limits on attached files.
    this.config = {};
    // The files dropped on the box or picked for it, which wait with its text, and why the
    // last batch could not all go in.
    this.attached = [];
    this.attachRefused = null;
    // Why a file a row was pressed for did not open, by the row's id; the hints opened, for
    // as long as the panel is open.
    this.unopened = new Map();
    this.hints = new Set();
    // One view per lesson whose reading is shown, by node.
    this.reading = Object.create(null);
    this.queues = Object.create(null);
    this.starting = Object.create(null);
    // The role each start in `starting` asked for.
    this.startRoles = Object.create(null);
    this.failed = Object.create(null);
    // What went wrong around a start that worked, by its button: a session it replaced that
    // could not be closed, say; with the run it started and the read it came after.
    this.warned = Object.create(null);
    // What each button's start was for: a role, and for a lesson its subject and lesson; for
    // an appeal, the result appealed. And when its note was made, so that only a read of who
    // is open that began later, and worked, can find it moot.
    this.about = Object.create(null);
    this.notedAt = Object.create(null);
    this.open = this.vault ? remembered(this.vault) : new Set();
    this.scroll = ScrollHandle.new();
    this.chat = ScrollHandle.new();
    // How far the chat is scrolled up from its end, from the bounds pointer events report;
    // the chat's height and that of the box's conversation and what follows it, from layout.
    this.away = 0;
    this.bounds = Object.create(null);
    this.viewport = undefined;
    this.below = undefined;
    this.shown = Object.create(null);
    // The session the learner chose, and, while the box has text, the run it holds to.
    this.pick = null;
    this.pin = null;
    // The stay on a run that ended while the learner read it: see `stayAfter`.
    this.stay = NO_STAY;
    // When the panel last knew the learner was at the window. Five minutes or more behind
    // the clock is away: a laptop that slept shows as a gap, as a window left in the
    // background does, whichever timers ran.
    this.seenAt = Date.now();
    // What the panel last put in the box itself, which a change event it fires is not
    // the learner typing.
    this.wrote = null;
    this.calendar = CalendarState.new();
    this.holdBusy = Object.create(null);
    this.holdFailed = Object.create(null);
    this.box = TextareaState.new({ placeholder: "Write a message" });
    this.box.set_auto_grow(1, 8);
    this.box.on("change", (_e, cx) => this.typed(cx));
    this.box.on("submit", (event, cx) => {
      if (!event.shift) this.send(cx);
    });
    this.box.on("focus", (_e, cx) => {
      this.typing = true;
      this.back(cx);
      cx.notify();
    });
    this.box.on("blur", (_e, cx) => { this.typing = false; cx.notify(); });
    this.pastAsked = PAST_RUNS;
    if (!this.vault) return;
    this.watch(cx, this.vault, (paths, cx) => paths.some((path) => !BOOKKEEPING.test(path)) && this.refresh(cx));
    // Away from the window, the minute's refresh only notes that it is due.
    cx.timer.every(REFRESH_MS, (cx) => {
      this.missed = true;
      if (window()?.active !== false) this.back(cx);
    });
    this.refresh(cx);
  }

  watch(cx, folder, changed, ended = () => {}) {
    cx.spawn(async (cx) => {
      try {
        for (;;) changed(await watchFolder(folder), cx);
      } catch {
        // Too large to watch, or not there yet: the timer still refreshes.
        ended();
      }
    });
  }

  // Linux skips the git-ignored .opsimath when watching the vault, so it gets its own watch.
  // opsi makes the folder on its first read, so until it is watched, every load tries again.
  watchOwn(cx) {
    if (this.watchingOwn || !this.vault) return;
    this.watchingOwn = true;
    const folder = `${this.vault}/.opsimath`;
    this.watch(cx, folder, (paths, cx) => {
      // A batch that names the folder itself stands for more changes than it lists.
      if (paths.some((path) => path.replace(/[\\/]+$/, "") === folder)) this.refresh(cx);
      if (paths.some((path) => MESSAGES.test(path))) this.follow(cx);
      if (paths.some((path) => SESSIONS.test(path))) this.who(cx);
    }, () => { this.watchingOwn = false; });
  }

  // Something changes without telling the panel: the terminals of this vault's sessions,
  // which end or start and stop working, and the window, time away from which ends a held
  // conversation.
  watching() {
    return list(this.views.sessions.value).length > 0 || Boolean(this.stay.run);
  }

  // Looks again in a second, while there is something to look for and the window is in front.
  wake(cx) {
    if (this.ticking || !this.watching() || window()?.active === false) return;
    this.ticking = true;
    cx.timer.after(TICK_MS, (cx) => this.tick(cx));
  }

  // On finding the window in the background, it stops: what it would do waits for the
  // learner to come back. With the window in front, the learner is there.
  tick(cx) {
    this.ticking = false;
    if (window()?.active === false) return;
    if (this.attend()) cx.notify();
    this.look(cx);
    this.wake(cx);
  }

  // The learner is at the window: a refresh that came due while they were away runs, a held
  // conversation they were away from long enough ends, and looking at the terminals resumes.
  // Herdr tells a mod nothing when its window comes to the front, so this runs on the
  // pointer moving over the panel, on the box taking the keyboard, and on the minute's timer.
  back(cx) {
    if (window()?.active === false) return;
    const returned = this.attend();
    if (this.missed) {
      this.missed = false;
      this.refresh(cx);
    }
    if (returned) cx.notify();
    this.wake(cx);
  }

  // A terminal of this vault's that is gone means its session ended: opsi is read again,
  // once for each such state. One that changed status is drawn again. Both count from the
  // first look after who is open was read. Other terminals do not concern the panel. Once
  // none is gone, the next that goes is read again, though its id went once before.
  look(cx) {
    const ids = list(this.views.sessions.value).map((s) => s.id).filter((id) => typeof id === "string").sort();
    const status = new Map(terminals().map((term) => [term.address, term.status]));
    const gone = `${ids.join(" ")}|${ids.filter((id) => !status.has(id)).join(" ")}`;
    if (gone.endsWith("|")) this.reloadedFor = null;
    else if (gone !== this.reloadedFor) {
      this.reloadedFor = gone;
      this.refresh(cx);
    }
    const statuses = ids.map((id) => `${id}:${status.get(id) ?? ""}`).join(" ");
    if (statuses !== this.statuses) cx.notify();
    this.statuses = statuses;
  }

  // One load of a kind at a time, and one more if it was asked for again meanwhile. Each view
  // is drawn as it arrives; what follows from the data is worked out once all have.
  queue(kind, cx, work) {
    enqueue((this.queues[kind] ??= {}), (body) => cx.spawn(body), async (cx) => {
      await work((view, read) => settle(view, read).then(() => cx.notify()));
      this.sync();
      this.watchOwn(cx);
      this.reachBack(cx);
      this.wake(cx);
      cx.notify();
    });
  }

  // Past runs as far back as the oldest run the conversation shows, as opsi lists them
  // newest first: while the runs asked for may leave it out, twice as many.
  reachBack(cx) {
    const more = pastAsked(runsOf(list(this.views.messages.value)), list(this.views.past.value), this.pastAsked);
    if (!more || this.views.past.error) return;
    this.pastAsked = more;
    this.who(cx);
  }

  pastArgs() {
    return ["sessions", "--past", "-n", String(this.pastAsked)];
  }

  refresh(cx) {
    const { vault, views } = this;
    this.queue("all", cx, (load) => Promise.all([
      load(views.today, () => opsi(vault, ["today"])).then(() => {
        const today = views.today.value;
        if (!today) return;
        const lessons = new Set([
          ...list(today.focus).filter((focus) => focus?.kind === "continue").map((focus) => focus.node),
          ...list(today.agenda).filter((step) => step?.kind === "lesson" && step.status !== "done").map((step) => step.nodes?.[0]),
        ].filter(Boolean));
        return Promise.all([
          ...[...lessons].map((node) => load((this.reading[node] ??= {}), () => sources(vault, node))),
          today.channel && load(views.messages, () => opsi(vault, ["messages"])),
          today.channel && load(views.past, () => opsi(vault, this.pastArgs())),
        ]);
      }),
      load(views.map, () => opsi(vault, ["map"])),
      load(views.sessions, () => opsi(vault, ["sessions"])),
      load(this.config, () => opsi(vault, ["config", "show"])),
    ]));
  }

  // Who is open, when opsi writes it down: a session that started or closed, or a role claimed.
  who(cx) {
    const { vault, views } = this;
    this.queue("sessions", cx, (load) => Promise.all([
      load(views.sessions, () => opsi(vault, ["sessions"])),
      views.today.value?.channel && load(views.past, () => opsi(vault, this.pastArgs())),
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

  // What follows from new data or a choice, outside drawing: which tab shows, the dot on
  // Conversation, the view pulled to the end for a learner who is there, and a box waiting
  // for a session that has now opened.
  sync() {
    try {
      this.catchUp();
    } catch (e) {
      console.error("opsimath: the panel could not take in what opsi said", e);
    }
  }

  catchUp() {
    this.settleNotes();
    if (this.views.today.value?.channel) {
      const basis = this.basis();
      if (this.chosen && this.chosen.basis !== basis) this.chosen = null;
      if (!this.chosen && basis === "plan" && this.lastTab === "conversation") this.chosen = { tab: "conversation", basis, held: true };
    }
    const tab = this.tab();
    this.lastTab = tab;
    const session = opened(this.pin, this.speakers());
    // The start's token stays with the pin, so files given while it ran still find it.
    if (session) this.pin = { ...pinOf({ session }, { appeal: this.pin.appeal }), start: this.pin.start };
    this.observe(tab);
    const count = this.views.messages.value === undefined ? undefined : this.shownMessages().length;
    if (count !== undefined && this.seen === undefined) this.seen = count;
    if (tab === "conversation" && count !== undefined) {
      // New messages pull the view down only when the learner is at the end, and not while
      // the panel stays on a run that has ended.
      if (count !== this.counted && !this.stay.run) {
        if (this.counted === undefined || this.away < END) this.toEnd();
        else this.fresh = true;
      }
      this.seen = count;
    }
    this.counted = count;
    // A session that has just ended pulls a learner near the end down to how it ended.
    const { view } = this.pane();
    const over = view.held ?? view.next;
    const key = over ? `${rowKey(over)}:${over.messages.at(-1).id}` : null;
    if (key !== this.over) {
      this.over = key;
      if (key && tab === "conversation" && this.away < END && !this.stay.run) this.toEnd();
    }
  }

  // Takes in how things stand for the stay: the live run at the bottom of the Conversation
  // tab, which runs are live and what each has said, and whether the learner is at a run's
  // conversation, from where they are now: on that tab, and not scrolled up past it.
  observe(tab) {
    const speakers = this.speakers();
    const groups = runsOf(this.shownMessages());
    const at = this.to()?.session;
    const runKey = (run) => `${run.id}@${run.run}`;
    const was = this.stay.run;
    this.stay = stayAfter(this.stay, {
      kind: "look",
      bottom: at ? { id: at.id, run: startOf(at), role: at.role, topic: at.topic ?? null } : null,
      live: (run) => speakers.some((s) => s.id === run.id && Object.is(startOf(s), run.run)),
      said: (run) => groups.some((g) => !g.struck && isRun(g, run.id, run.run)),
      struck: (run) => groups.some((g) => g.struck && isRun(g, run.id, run.run)),
      here: (run) => tab === "conversation"
        && !notReply({ away: this.away, viewport: this.viewport, below: this.below?.key === runKey(run) ? this.below.height : undefined }),
      day: new Date().toDateString(),
      offer: !speakers.some((s) => s.role === "tutor" || s.role === "examiner"),
      kept: speakers.map((s) => runKey({ id: s.id, run: startOf(s) })),
      away: this.wasAway(),
    });
    if (was && !this.stay.run) this.toEnd();
  }

  // The first character typed holds the box to whom it writes to now, and brings the view to
  // that conversation when another is what the learner sees; an empty box follows again.
  typed(cx) {
    this.attend();
    // Text the panel put in the box itself is not the learner typing.
    const own = this.box.value() === this.wrote;
    this.wrote = null;
    this.refused = null;
    if (!own) this.attachRefused = null;
    this.unconfirmed = null;
    this.occupied = null;
    this.pinBox();
    this.observe(this.tab());
    cx.notify();
  }

  // What the box holds, text or files, holds it to whom it writes to now; an empty box
  // follows again.
  pinBox() {
    if (!this.holds()) this.pin = null;
    else if (!this.pin) {
      if (this.newMessage()) this.toEnd();
      this.pin = pinOf(this.to());
    }
  }

  holds() {
    return Boolean(this.box.value().trim()) || this.attached.length > 0;
  }

  // The box takes files where opsi gives the limits on them and a POSIX shell can check
  // them.
  takesFiles() {
    return Boolean(limitsOf(this.config.value)) && window()?.platform !== "windows";
  }

  // Files dropped on the box wait above it, each checked at once against opsi's limits.
  drop(paths, cx) {
    const given = [].concat(paths ?? []).filter((path) => typeof path === "string" && path);
    const target = this.pin ?? pinOf(this.to());
    if (!this.takesFiles() || !given.length || !target) return;
    this.attachRefused = null;
    cx.spawn(async (cx) => {
      await this.takeIn(target, given);
      cx.notify();
    });
  }

  // The "+" beside the box: files the system's picker gives go as dropped files go.
  attachFiles(cx) {
    const target = this.pin ?? pinOf(this.to());
    if (!this.takesFiles() || !target) return;
    this.attachRefused = null;
    cx.spawn(async (cx) => {
      try {
        const paths = await pickFiles({ prompt: "Attach", multiple: true });
        if (paths?.length) await this.takeIn(target, paths);
      } catch (e) {
        this.refuseFiles(`the file picker failed: ${plainError(e)}`);
      }
      cx.notify();
    });
  }

  // Checks `paths` on disk and adds those that fit to the box, for `target`, the run the box
  // wrote to when they were given, or the dean being started for it. Why none could go is
  // said under the box as it is then.
  async takeIn(target, paths) {
    let answer = null;
    try {
      answer = await exec("sh", ["-c", INSPECT, "sh", ...paths]);
    } catch {
      // `inspected` turns away what it could not check.
    }
    const limits = limitsOf(this.config.value);
    if (!limits) return;
    this.refused = null;
    // While the panel stays on a run that ended, files given earlier wait in the box as a
    // draft for that run does: held to it, closed, to be cleared or taken to the dean.
    const stayed = this.stay.run;
    const why = stayed && this.pin ? `the ${stayed.role} has closed` : stayed ? null : this.unfit(target);
    if (why) {
      this.refuseFiles(why);
      return;
    }
    const { files, refused } = take(this.attached, inspected(paths, answer), limits);
    this.attached = files;
    this.refuseFiles(refused);
    if (!this.pin && files.length) this.pin = stayed ? { id: stayed.id, run: stayed.run, role: stayed.role, appeal: null } : target;
    this.observe(this.tab());
  }

  // Why files given for `target` cannot go in the box now; null when they can. Files given
  // while a dean starts go with that start, by its token, and a wait once ended stays so.
  unfit(target) {
    const pin = this.pin;
    if (target.waiting) {
      if (!pin || pin.start !== target.start) return `the box no longer waits for the ${target.role}`;
      if (pin.waiting) return pin.failed ? `the ${target.role} did not open` : null;
      return recipient(this.speakers(), this.shownMessages(), { pin })?.session ? null : `the ${target.role} has closed`;
    }
    if (!recipient(this.speakers(), this.shownMessages(), { pin: target })?.session) return `the ${target.role} has closed`;
    const same = Boolean(pin) && !pin.waiting && pin.id === target.id && Object.is(pin.run, target.run);
    if (pin && !same) return `they were for the ${target.role}, and the box now holds a message for the ${pin.role}`;
    return null;
  }

  // Why files were turned away. It shows until the learner does something: types, sends,
  // picks a session, changes tab, takes a file off or attaches again.
  refuseFiles(why) {
    this.attachRefused = why ?? null;
  }

  unattach(index, cx) {
    this.attached = this.attached.filter((_file, i) => i !== index);
    this.attachRefused = null;
    this.refused = null;
    this.pinBox();
    this.observe(this.tab());
    if (!this.holds()) this.occupied = null;
    this.dropUnconfirmed();
    cx.notify();
  }

  // Sends the box's text to the run it is pinned to: the answer to the question that session
  // has open now, else a tell that names the run. When opsi gives no answer, the messages it
  // logged decide what happened. What the learner types or chooses meanwhile stays theirs.
  send(cx) {
    const text = this.box.value();
    const to = this.to();
    const session = to?.session;
    this.attend();
    if (this.sending || !session || !this.holds()) return;
    const how = delivery(this.pin ?? pinOf(to), session, text);
    this.refused = null;
    this.attachRefused = null;
    this.unconfirmed = null;
    this.occupied = null;
    if (!how) {
      this.refused = { role: session.role, reason: `opsi did not say when this ${session.role} began, so the message cannot name it`, text };
      cx.notify();
      return;
    }
    const messages = list(this.views.messages.value);
    // The log records seconds; a second early leaves no doubt the send's line counts.
    const sent = { after: messages.at(-1)?.id ?? null, since: Math.floor(Date.now() / 1000) * 1000 - 1000, session: session.id,
      run: startOf(session), question: how.question, kind: how.kind, text, files: this.attached.map((file) => file.path) };
    this.sending = { role: session.role, sent };
    cx.notify();
    cx.spawn(async (cx) => {
      try {
        const landed = await this.deliver(sent, how, session, text);
        this.sending = null;
        if (landed && this.pick?.id === session.id) this.pick.after = this.shownMessages().length;
      } finally {
        this.sending = null;
        this.sync();
        cx.notify();
        this.follow(cx);
      }
    });
  }

  // Runs the send and takes in what came of it. A refusal saying the session has closed
  // closes the box at once, whether or not who is open can be read again.
  async deliver(sent, how, session, text) {
    let result = null;
    let failed = null;
    try {
      const attach = sent.files.map((path) => `--attach=${path}`);
      result = await call(this.vault, [...how.command, "--wait", String(REPLY_WAIT_SECONDS), "--json", ...attach, "--", how.target, text], SEND_TIMEOUT_MS);
      if (result.code !== 0) failed = tooOld(result.stderr);
    } catch (e) {
      failed = cannotRun(e.cause ?? e);
    }
    let answer = null;
    try {
      if (failed) answer = null;
      else if (result?.stdout.trim()) answer = JSON.parse(result.stdout);
      else if (result && result.code !== 0 && result.stderr.trim()) answer = { delivered: false, reason: firstLine(result.stderr) };
    } catch {
      // Not opsi's answer: the log below says whether the text went.
    }
    if (!failed && typeof answer?.delivered !== "boolean") {
      await settle(this.views.messages, () => opsi(this.vault, ["messages"]));
      answer = logged(list(this.views.messages.value), sent);
    }
    if (answer?.delivered) {
      // Only text still held to the run it went to can be what was sent.
      this.took(sent, session);
      this.toEnd();
      return true;
    } else if (failed || answer) {
      const reason = failed ?? answer.reason ?? "opsi did not say why";
      this.refused = { role: session.role, reason, text };
      if (saysClosed(reason, session.role)) this.forget(session);
    } else this.unconfirmed = { role: session.role, sent };
    return false;
  }

  // What a send that arrived took from the box: the files it carried and its text, from a
  // box still held to the run it went to. What the learner added meanwhile stays.
  took(sent, session) {
    if (!heldTo(this.pin, session)) return;
    const rest = afterSend(this.box.value(), sent.text);
    this.attached = this.attached.filter((file) => !sent.files.includes(file.path));
    if (rest !== null) {
      this.wrote = rest;
      this.box.set_value(rest);
    }
    this.pin = pinAfterSend(rest ?? this.box.value(), this.pin, this.attached.length);
  }

  // The box still holds what `sent` was, looking unsent: its text and all its files.
  stillHolds(sent) {
    return afterSend(this.box.value(), sent.text) !== null && sent.files.every((path) => this.attached.some((file) => file.path === path));
  }

  // Drops a run opsi said has closed from who is open, until opsi lists who is open again. It
  // counts as a read, so one that began before the refusal cannot bring the run back.
  forget(session) {
    const view = this.views.sessions;
    view.began = beginRead();
    if (Array.isArray(view.value)) view.value = view.value.filter((s) => !(s?.id === session.id && startOf(s) === startOf(session)));
  }

  // The live sessions the learner can write to. opsi closes a session when it strikes it, so
  // none of them is struck, though an earlier session under the same id may have been.
  speakers() {
    return list(this.views.sessions.value).filter(speaks);
  }

  // Whom the box writes to.
  to() {
    return recipient(this.speakers(), this.shownMessages(), { pick: this.pick, pin: this.pin });
  }

  // The messages shown in the panel, leaving out the log line of a send still in flight
  // until delivery settles so it never shows as unconfirmed or beside the locked box.
  shownMessages() {
    const messages = list(this.views.messages.value);
    const hidden = this.sending ? matchSend(messages, this.sending.sent) : null;
    return hidden ? messages.filter((m) => m !== hidden) : messages;
  }

  // What the Conversation tab shows: the runs, how they stand above the box, and whom the
  // box writes to.
  pane() {
    const sessions = list(this.views.sessions.value);
    const past = list(this.views.past.value);
    const groups = runsOf(this.shownMessages());
    const to = this.to();
    // A box held to a session that has ended writes to no one, so the pane shows what has
    // ended as it would with nobody open.
    const stayed = this.stay.run;
    const box = stayed ? { id: stayed.id, run: stayed.run, stay: true, offer: stayed.offer, kept: stayed.kept }
      : to?.session ? { id: to.session.id, run: startOf(to.session) } : null;
    return { groups, sessions, past, to, view: layout(groups, sessions, past, box, Date.now()) };
  }

  // Points the box at a session and shows the conversation. With `repin`, the learner chose
  // the session in the line above the box, so text already there goes to it too, and an
  // appeal stays one.
  write(id, cx, { repin = false } = {}) {
    const session = this.speakers().find((s) => s.id === id);
    this.reached(session);
    this.pick = { id, run: session ? startOf(session) : undefined, after: this.shownMessages().length };
    if (repin && session && this.holds()) this.pin = pinOf({ session }, { appeal: this.pin?.appeal ?? null });
    this.refused = null;
    this.dropUnconfirmed();
    this.occupied = null;
    this.choose("conversation");
    this.toEnd();
    this.box.focus();
    this.sync();
    cx.notify();
  }

  // Shows the conversation of a session a button reaches. Text in the box for another
  // session stays where it is, and the box says so; once the learner sends or clears it, the
  // box writes to this session.
  reach(id, cx) {
    const to = this.to();
    const holding = this.holds() && to?.session?.id !== id;
    const session = this.speakers().find((s) => s.id === id);
    this.reached(session);
    if (!holding) {
      this.write(id, cx);
      return;
    }
    this.pick = { id, run: session ? startOf(session) : undefined, after: this.shownMessages().length };
    this.refused = null;
    this.dropUnconfirmed();
    this.occupied = this.holding(to, `write to the ${session?.role ?? "session"}`);
    const group = session && chapterOf(this.pane().groups, session);
    if (group && !this.open.has(rowKey(group))) {
      this.open.add(rowKey(group));
      remember(this.vault, this.open);
    }
    this.choose("conversation");
    this.box.focus();
    this.sync();
    cx.notify();
  }

  // Text in the box for someone other than where the learner is going: whom it is for, and
  // whether that session has closed, so the words never ask them to send it there.
  holding(to, then) {
    return { role: to?.session?.role ?? to?.closed ?? to?.waiting ?? "session", closed: !to?.session, then };
  }

  // Ask the dean: the conversation with the dean, which starts if none is open. Text in a box
  // whose session has closed, or never opened, goes to the dean, as the line above it says.
  askDean(cx) {
    const dean = this.live("dean");
    const to = this.to();
    const stranded = this.holds() && Boolean(to?.closed || to?.failed);
    const appeal = this.pin?.appeal ?? null;
    if (dean && stranded) {
      this.reached(dean);
      this.pick = { id: dean.id, run: startOf(dean), after: this.shownMessages().length };
      this.pin = pinOf({ session: dean }, { appeal });
      this.refused = null;
      this.dropUnconfirmed();
      this.occupied = null;
      this.show(cx);
    } else if (dean) this.reach(dean.id, cx);
    else {
      this.start("ask-dean", ["dean"], cx, stranded ? { hold: { role: "dean", appeal } } : {});
      if (stranded) this.show(cx);
    }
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
    return this.chosen && this.chosen.basis === basis ? this.chosen.tab : basis;
  }

  choose(tab) {
    if (!this.views.today.value?.channel) return;
    this.chosen = { tab, basis: this.basis() };
    this.lastTab = tab;
  }

  // Whether the learner has been away five minutes or more, by the clock.
  wasAway() {
    return Math.abs(Date.now() - this.seenAt) >= AWAY_MS;
  }

  // The learner is at the window: if they were away five minutes or more, a stay ends and a
  // held conversation gives way to the default tab; a new day ends a stay too. True when
  // either changed what shows. Only `back` asks, with the window in front.
  attend() {
    const away = this.wasAway();
    this.seenAt = Date.now();
    const day = Boolean(this.stay.run) && this.stay.run.day !== new Date().toDateString();
    if (!away && !day) return false;
    if (away && this.chosen?.held) {
      this.chosen = null;
      this.lastTab = null;
    }
    if (this.stay.run) this.endStay("away");
    this.sync();
    return true;
  }

  // Ends a stay by `kind`, "press" or "away", and watches what is the bottom now. A stay that
  // ends by itself lands at the newest words there; a press goes where it goes.
  endStay(kind) {
    const was = this.stay.run;
    this.stay = stayAfter(this.stay, { kind });
    this.observe(this.tab());
    if (was && kind !== "press") this.toEnd();
  }

  tabs(t) {
    const current = this.tab();
    const count = this.shownMessages().length;
    const mark = current === "plan" && (this.speakers().some((s) => s.question) || count > (this.seen ?? count));
    const tab = (id, label, extra) => h_flex().id(`tab-${id}`).h_full().px(4).gap(6).items_center().border_b(2)
      .border_color(current === id ? t.accent : t.background)
      .text_size(13).text_color(current === id ? t.foreground : t.muted).when(current === id, (el) => el.font_medium())
      .when(current !== id, (el) => el.cursor_pointer().hover((h) => h.text_color(t.foreground))
        .on_click((_e, cx) => {
          this.attachRefused = null;
          this.choose(id);
          if (id === "conversation") this.toEnd();
          this.sync();
          cx.notify();
        }))
      .child(label).when(Boolean(extra), (el) => el.child(extra));
    return h_flex().flex_none().h(38).px(16).gap(18).items_end().border_b_1().border_color(t.border)
      .child(tab("conversation", "Conversation", mark ? div().size(7).rounded(4).bg(t.accent) : null))
      .child(tab("plan", "Plan"));
  }

  // From the top: closed runs, together behind one row when there are several; one row per
  // other open session; the run that has just ended, in full with how it ended; and last the
  // conversation of the session the box writes to, in full. A run that another continues
  // sits folded just above it.
  conversation(pane, t) {
    const { title, subject } = this.index();
    const now = Date.now();
    const { groups, sessions, past, to, view } = pane;
    const exact = sameMinute(groups);
    const results = this.views.today.value?.results;
    const isCap = (node) => Boolean(this.capstonePart(node));
    const samePart = (a, b) => this.samePart(a, b);
    const isPartConfirm = (r, items) => Boolean(this.partConfirmModule(r, items));
    const liveExam = liveExaminerTitle(this.views.today.value);
    const what = (g) => {
      const live = isLive(g, sessions);
      const kinds = live ? null : examined(g, groups, sessions, past, results, isCap, samePart, isPartConfirm);
      return whatItWas(g, title, subject, kinds, isCap, live ? liveExam : null);
    };
    const when = (g) => who(g.role, startOfRun(g), isLive(g, sessions) ? null : closedAt(g, past), now, exact.has(g));
    const from = (g) => {
      const earlier = follows(g, groups, sessions, past);
      return earlier ? continues(startOfRun(earlier), startOfRun(g)) : null;
    };
    const items = [];
    // The box's own conversation is measured, to tell whether it is what the learner reads.
    const boxed = [];
    // A part that cannot be drawn is said in its place, and the rest still shows.
    const guarded = (name, draw) => {
      try {
        draw();
      } catch (e) {
        items.push(this.faultLine(name, e, t));
      }
    };
    const row = (group) => {
      const key = rowKey(group);
      const open = this.open.has(key);
      if (group.struck) {
        items.push(h_flex().flex_wrap().gap(6).items_center().px(2).text_size(12).text_color(t.dim)
          .child(div().whitespace_normal().child(struckLine(group, now)))
          .child(div().id(key).text_color(t.accent).cursor_pointer().hover((h) => h.underline())
            .on_click((_e, cx) => this.toggle(key, cx)).child(open ? "Hide" : "Show")));
        if (open) items.push(div().opacity(0.6).child(this.thread(group, t, key)));
        return;
      }
      items.push(h_flex().id(key).min_h(34).px(10).py(5).gap(8).items_center().rounded(8).border_1().border_color(t.border)
        .cursor_pointer().hover((el) => el.bg(t.hover)).on_click((_e, cx) => this.toggle(key, cx))
        .child(chevron(open, t))
        .child(v_flex().flex_1().min_w(0)
          .child(div().truncate().text_size(12.5).child(what(group)))
          .child(div().truncate().text_size(11.5).text_color(t.dim)
            .child(`${when(group)} · ${plural(group.messages.length, "message", "messages")}`))));
      if (open) items.push(this.chapter(null, from(group), this.thread(group, t, key), t));
      if (open && !isLive(group, sessions)) items.push(this.ended(group, false, pane, t));
    };
    if (folded(view)) {
      const open = this.open.has("sessions:closed");
      items.push(h_flex().id("sessions:closed").min_h(34).px(10).gap(8).items_center().rounded(8).border_1().border_color(t.border)
        .cursor_pointer().hover((el) => el.bg(t.hover)).on_click((_e, cx) => this.toggle("sessions:closed", cx))
        .child(chevron(open, t))
        .child(div().flex_1().min_w(0).truncate().text_size(12.5).child("Earlier sessions"))
        .child(div().flex_none().text_size(11.5).text_color(t.dim).child(plural(view.closed.length, "session", "sessions"))));
    }
    const hidden = folded(view) && !this.open.has("sessions:closed");
    for (const group of [...view.closed, ...view.live]) {
      if (!(hidden && view.closed.includes(group))) guarded("A conversation", () => row(group));
    }
    const session = this.stay.run ? null : to?.session;
    for (const { group, how } of view.tail) {
      if (how === "folded") {
        guarded("A conversation", () => row(group));
        continue;
      }
      const into = session && how === "bottom" ? boxed : items;
      try {
        const head = [what(group), when(group), plural(group.messages.length, "message", "messages")].join(" · ");
        into.push(this.chapter(head, from(group), this.thread(group, t, `chapter:${rowKey(group)}`), t, items.length > 0));
        if (!isLive(group, sessions)) into.push(this.ended(group, view.next === group, pane, t));
      } catch (e) {
        into.push(this.faultLine("A conversation", e, t));
      }
    }
    if (session && !view.bottom) {
      const head = `${whatItWas(session, title, subject, null, isCap, session.role === "examiner" ? liveExam : null)} · ${who(session.role, startOf(session), null, now)}`;
      boxed.push(this.chapter(head, null, div().py(24).text_size(12.5).text_color(t.dim).whitespace_normal().text_center()
        .child(`Nothing said yet. Write to the ${session.role} below; it answers here.`), t, items.length > 0));
    } else if (!groups.length) {
      items.push(div().py(24).text_size(12.5).text_color(t.dim).text_center().child("No messages yet."));
    }
    const status = session && (new Map(terminals().map((term) => [term.address, term.status])).get(session.id) ?? session.status);
    if (session && (this.sending || status === "working")) {
      boxed.push(h_flex().gap(8).pt(6).px(4).items_center().text_size(12).text_color(t.dim)
        .child(sessionStatus("working", t)).child(`The ${session.role} is writing`));
    }
    if (boxed.length) {
      const key = boxKey(to);
      items.push(v_flex().id("box-chapter").gap(6).on_size_change((size, cx) => this.measured({ below: { key, height: size.height + PAD } }, cx))
        .children(boxed));
    }
    return items;
  }

  // A run's messages under the divider that names it, and the run it continues, if any.
  chapter(name, from, body, t, gap = false) {
    return v_flex().gap(6).pt(gap && name ? 6 : 0)
      .when(Boolean(name), (el) => el.child(h_flex().gap(8).items_center()
        .child(div().flex_1().h(1).bg(t.border))
        .child(div().flex_none().max_w("80%").truncate().text_size(11.5).text_color(t.dim).child(name))
        .child(div().flex_1().h(1).bg(t.border))))
      .when(Boolean(from), (el) => el.child(div().text_center().text_size(11.5).text_color(t.dim).whitespace_normal().child(from)))
      .child(body);
  }

  // Under a run that has closed: its end line, what it graded that did not pass or went to
  // appeal and what it ruled, and, for the run that has just ended while no lesson or exam
  // is open, the next thing the plan offers, in short.
  ended(group, offer, pane, t) {
    const role = group.role;
    const today = this.views.today.value;
    // What this run graded and ruled: by its id between its start and the next run's. An
    // older opsi that names no grader or no ruler leaves its time to stand in.
    const during = (ts) => ms(ts) >= group.first && ms(ts) <= group.last + 60000;
    const start = startOfRun(group);
    const runs = [
      ...list(this.views.messages.value).filter((m) => m.session === group.id).map((m) => ms(m.run)),
      ...[...pane.sessions, ...pane.past].filter((s) => s.id === group.id).map(startOf),
    ].filter((run) => run > start);
    const next = Math.min(Infinity, ...runs);
    const inRun = (ts) => ms(ts) >= start && ms(ts) < next;
    // What an examiner's run graded, each with whether it passed and how its level moved:
    // as opsi lists it under the run, else today's results the run gave.
    const known = records(pane.past).find((p) => isRun(group, p.id, ms(p.run)));
    const outcomes = role !== "examiner" ? []
      : Array.isArray(known?.results) ? records(known.results) : list(today?.results).filter((r) => r.session === group.id && inRun(r.at));
    const told = new Set(outcomes.map(resultKey));
    const marked = list(today?.results).filter((r) => contested(r) && !told.has(resultKey(r))
      && ((r.session ? r.session === group.id && inRun(r.at) : during(r.at))
        || (r.ruled_by !== undefined ? r.ruled_by === group.id && inRun(r.ruled) : role === "dean" && during(r.ruled))));
    const { title } = this.index();
    const capNodes = outcomes.filter((r) => r.kind === "gate" && Boolean(this.capstonePart(r.node))).map((r) => r.node);
    const inWalkthrough = (r) => r.kind === "review" && capNodes.some((cap) => this.samePart(r.node, cap));
    const confirmMod = (r) => this.partConfirmModule(r, outcomes);
    const label = (r) => {
      const cap = (r.kind === "gate" && Boolean(this.capstonePart(r.node))) || inWalkthrough(r);
      const kind = cap ? "part project walkthrough" : confirmMod(r) ? "confirming check" : graded(r.kind);
      return `${capital(kind)} on ${title(r.node)}${isToday(r.at) ? "" : `, ${calendarDay(r.at) === "Yesterday" ? "yesterday" : calendarDay(r.at)}`}`;
    };
    const isCap = (node) => Boolean(this.capstonePart(node));
    const isPartConfirm = (r, items) => Boolean(this.partConfirmModule(r, items));
    const runKinds = role === "examiner" ? examined(group, pane.groups, pane.sessions, pane.past, list(today?.results), isCap, (a, b) => this.samePart(a, b), isPartConfirm) : null;
    const runKind = runKindOf(group, runKinds, isCap);
    const card = Boolean(today) && (outcomes.length > 0 || marked.length > 0 || offer);
    return v_flex().gap(12).pt(14)
      .child(h_flex().gap(8).items_center()
        .child(div().flex_1().h(1).bg(t.border))
        .child(div().flex_none().text_size(11.5).text_color(t.dim).child(endLine(role, closedAt(group, pane.past), runKind)))
        .child(div().flex_1().h(1).bg(t.border)))
      .when(card, (el) => el.child(v_flex().w_full().max_w(520).p(14).gap(10).rounded(12).border_1().border_color(t.border)
        .when(outcomes.length > 0, (c) => c.child(v_flex().gap(6)
          .children(outcomes.map((r) => {
            const cap = r.kind === "gate" ? this.capstonePart(r.node) : null;
            const confirm = !cap ? confirmMod(r) : null;
            const allConfirmed = cap
              ? walkthroughSplit(cap, subjectOf(r.node), outcomes).unconfirmed.length === 0
              : Boolean(confirm) && list(confirm.nodes).every((n) => n.level >= 4);
            return this.result(r, t, label(r), "end", [moved(r, cap, confirm, outcomes), nextOf(r.next, Boolean(cap))].filter(Boolean).join(" "), {
              capstone: Boolean(cap) || (Boolean(confirm) && allConfirmed),
              allConfirmed,
              walkthrough: inWalkthrough(r),
              confirmCheck: Boolean(confirm),
            });
          }))))
        .when(marked.length > 0, (c) => c.child(v_flex().gap(4)
          .children(marked.map((r) => this.result(r, t, label(r), "end", null, { capstone: r.kind === "gate" && Boolean(this.capstonePart(r.node)) })))))
        .when(offer, (c) => c
          .child(h_flex().gap(8).items_center()
            .child(div().flex_1().text_size(12).font_medium().text_color(t.muted).child("Next"))
            .child(div().id("open-plan").flex_none().text_size(12).text_color(t.accent).cursor_pointer().hover((h) => h.underline())
              .on_click((_e, cx) => { this.attachRefused = null; this.choose("plan"); this.sync(); cx.notify(); }).child("Open the plan")))
          .child(this.nextStep(today, t))
          .when(Boolean(this.dated(today)), (d) => d.child(line(this.dated(today), t.dim))))));
  }

  // The first open non-optional step of the day, in short; past today's time, the first beyond it.
  nextStep(today, t) {
    const open = list(today.agenda).filter((step) => step.status !== "done" && !step.daily_limit && !step.optional);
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
    const first = list(today.agenda).find((step) => step.status === "today" && !step.daily_limit && !step.optional);
    const { title } = this.index();
    const item = list(today.upcoming).find((u) => u.kind !== "review");
    if ((first && !this.waits(first)) || !item) return null;
    const what = item.capstone ? `the part project walkthrough ${title(item.node)}` : `the exam on ${title(item.node)}`;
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
        const starts = !prev || speaker(prev) !== speaker(m) || ms(m.ts) - ms(prev.ts) > 10 * 60000;
        return this.shielded("A message", () => this.message(m, t, starts && speaker(m) !== "event"), t);
      }));
  }

  message(m, t, header) {
    const text = String(m.text ?? "");
    const at = clockWords(ms(m.ts), Date.now());
    if (m.kind === "poke") {
      const missed = m.delivered === false ? " · not delivered" : "";
      return div().py(6).text_center().text_size(11.5).text_color(t.dim).whitespace_normal()
        .child(`You asked the ${m.role} how it is going · ${at}${missed}`);
    }
    const mine = m.kind === "reply" || m.kind === "tell";
    const name = mine ? "You" : own(ROLES, m.role) ?? m.role;
    const open = m.kind === "ask" && m.state === "open" && !m.struck;
    // Long messages take the width up to about 65 characters a line; short ones fit their text.
    const files = records(m.attachments);
    const bubble = v_flex().min_w(0).max_w(mine ? 440 : 520).px(14).py(10).rounded(14).line_height(LINE).text_size(13.5)
      .when(text.length > 50 || text.includes("\n") || files.length > 0, (el) => el.w_full());
    const note = mine && m.delivered === false ? `Not delivered: ${m.reason}` : mine && m.delivered === null ? "Could not confirm that it arrived." : null;
    return v_flex().gap(4).pt(header ? 12 : 0).when(mine, (el) => el.items_end().pl(36)).when(!mine, (el) => el.items_start().pr(20))
      .when(header, (el) => el.child(h_flex().gap(6).px(4).items_center().text_size(11.5)
        .child(div().font_semibold().text_color(t.muted).child(name))
        .child(div().text_color(t.dim).child(at))))
      .child(mine
        ? bubble.bg(tint(t.accent, "2e")).when(m.delivered === false, (el) => el.text_color(t.muted))
          .when(Boolean(text.trim()) || !files.length, (el) => el.children(text.replace(/\n{3,}/g, "\n\n").split("\n")
            .map((row, i) => proseLine(row, t, `${m.id}-${i}`))))
          .when(files.length > 0, (el) => el.child(v_flex().gap(6).pt(text.trim() ? 8 : 0)
            .children(files.map((file, index) => this.fileRow(m, index, file, true, t)))))
        : bubble.bg(t.raised).when(open, (el) => el.border_1().border_color(t.accent)).child(this.said(m, t)))
      .when(open, (el) => el.child(div().px(4).text_size(11.5).text_color(t.accent).child("Waiting for your answer")))
      .when(Boolean(note), (el) => el.child(div().px(4).max_w(520).whitespace_normal().text_size(11.5).text_color(t.dim).child(note)));
  }

  // A session's message, part by part, as opsi gives its blocks.
  said(m, t) {
    return v_flex().gap(10).children(parts(m).map((part) => {
      const key = `${m.id}-${part.at}`;
      if (part.kind === "prose") return prose(part.text, t, `prose-${key}-${part.seg}`);
      if (part.kind === "callout") return callout(part, t, `callout-${key}-${part.seg}`);
      if (part.kind === "code") return codeBlock(part.text, part.info, t, key);
      if (part.kind === "formula") {
        return v_flex().id(`formula-${key}`).gap(4)
          .child(div().px(2).text_size(11.5).text_color(t.dim).child("Formula"))
          .child(codeBlock(part.text, null, t, key));
      }
      if (part.kind === "hint") return this.hint(part, t, `hint-${key}`);
      return v_flex().gap(4)
        .child(this.fileRow(m, part.at, part.file, false, t))
        .when(Boolean(part.caption), (el) => el.child(div().px(2).whitespace_normal().text_size(12.5).text_color(t.muted).child(part.caption)));
    }));
  }

  // A hint shows closed, as a button that opens it in place; once opened it stays open, in
  // a box titled as it, for as long as the panel is open.
  hint(part, t, key) {
    const name = part.number ? `hint ${part.number}` : "hint";
    if (this.hints.has(key)) {
      return v_flex().id(`${key}-open`).px(12).py(8).gap(6).rounded(8).border_1().border_color(t.border).bg(tint(t.background, "66"))
        .child(div().text_size(12).font_semibold().text_color(t.muted).child(capital(name)))
        .children(callouts(part.text).map((piece) => (piece.kind === "callout"
          ? callout(piece, t, `${key}-callout-${piece.seg}`)
          : prose(piece.text, t, `${key}-prose-${piece.seg}`))));
    }
    return Button.new(key).tab_index(0).accessibility_label(`Show ${name}, closed`)
      .min_h(30).px(10).gap(8).flex().items_center().justify_start().rounded(8).border_1().border_color(t.border)
      .text_size(12.5).text_color(t.muted).cursor_pointer().hover((el) => el.bg(t.hover).text_color(t.foreground))
      .on_click((_e, cx) => {
        this.hints.add(key);
        cx.notify();
      })
      .child(`Show ${name}`);
  }

  // A file as a row with its name, type and size, at `place` in its message. It opens with
  // the system's opener only as `opening` allows; a row that opens nothing says why, and so
  // does one whose file did not open when pressed.
  fileRow(m, place, file, mine, t) {
    const id = `file-${m.id}-${place}`;
    const how = opening(this.vault, m.id, file, mine, window()?.platform);
    const name = typeof file.name === "string" && file.name ? file.name : "file";
    const why = how.refused ? `Opens nothing: ${how.refused}.` : this.unopened.has(id) ? `Not opened: ${this.unopened.get(id)}.` : null;
    return v_flex().gap(2).max_w(360).min_w(0)
      .child(h_flex().id(id).min_w(0).px(10).py(6).gap(10).items_center().rounded(8)
        .border_1().border_color(t.border).bg(mine ? tint(t.background, "66") : t.background)
        .when(!how.refused, (el) => el.cursor_pointer().hover((h) => h.bg(t.hover)).tooltip("Open with the system's opener")
          .on_click((_e, cx) => this.openFile(id, file, how, cx)))
        .child(div().min_w(0).truncate().text_size(13).text_color(t.foreground).child(name))
        .child(div().flex_none().text_size(12).text_color(t.muted).child(fileWords(file))))
      .when(Boolean(why), (el) => el.child(div().px(2).whitespace_normal().text_size(11.5).text_color(t.dim).child(why)));
  }

  // Runs the one step that resolves, checks and opens a message's file, and keeps why it
  // did not open for its row.
  openFile(id, file, how, cx) {
    cx.spawn(async (cx) => {
      let why;
      try {
        why = notOpened((await exec(how.program, how.args)).code, file);
      } catch (e) {
        why = `the shell could not be run: ${plainError(e)}`;
      }
      if (why) this.unopened.set(id, why);
      else this.unopened.delete(id);
      cx.notify();
    });
  }

  // One quiet line that says whom the box writes to and the state it is in, then the box.
  // The box keeps its text when there is no one to send it to; Send waits for someone.
  composer(pane, t) {
    if (this.stay.run && !this.holds()) return this.handOff(pane, t);
    const { title, subject } = this.index();
    const to = pane.to;
    const session = to?.session ?? null;
    const sessions = this.speakers();
    const status = session && (new Map(terminals().map((term) => [term.address, term.status])).get(session.id) ?? session.status);
    const label = (s) => {
      if (s.role === "dean") return "Dean";
      const topic = twin(s, sessions);
      return [own(ROLES, s.role), topic && subject(topic), s.node ? title(`${s.topic}/${s.node}`) : !topic && s.topic && subject(s.topic)]
        .filter(Boolean).join(" · ");
    };
    const opening = this.openingRole();
    const unknown = this.views.sessions.value === undefined ? viewNote("Who is open", this.views.sessions) ?? "Loading…"
      : opening ? `The ${opening} is opening.` : null;
    const topic = twin(session, sessions);
    const question = Boolean(session && delivery(this.pin ?? pinOf(to), session, this.box.value())?.question);
    const { who: name, note, closed } = boxLine(to, {
      question,
      fresh: this.newMessage(),
      blocked: status === "blocked",
      twin: topic && subject(topic),
      unknown,
    });
    const chip = (s) => div().id(`to-${s.id}`).flex_none().max_w(220).h(22).px(8).flex().items_center().rounded(11).text_size(12).truncate()
      .when(s === session, (el) => el.bg(t.selected).text_color(t.foreground).font_medium())
      .when(s !== session, (el) => el.text_color(t.muted).cursor_pointer().hover((h) => h.bg(t.hover)).on_click((_e, cx) => this.pressed((cx) => this.write(s.id, cx, { repin: true }))(cx)))
      .child(s.question && s !== session ? `${label(s)} · asked you` : label(s));
    const quiet = h_flex().flex_wrap().min_h(22).gap_x(6).gap_y(4).items_center().text_size(12).text_color(t.muted);
    const top = closed
      ? quiet.child(div().flex_1().min_w(0).whitespace_normal().child(closed))
      : quiet
        .when(question || status === "blocked", (el) => el.child(div().id("to-dot").size(7).rounded(4).bg(t.accent)))
        .child("To")
        .when(Boolean(session) && sessions.length > 1, (el) => el.children(sessions.map(chip)))
        .when(!session || sessions.length <= 1, (el) => el.child(div().font_medium().text_color(t.foreground).child(name)))
        .when(Boolean(note), (el) => el.child(div().min_w(0).whitespace_normal().text_color(status === "blocked" ? t.accent : t.dim).child(`· ${note}`)))
        .when(status === "blocked", (el) => el.child(action("show-terminal", "Show terminal", t, () => showSession(this.vault, session.id))));
    const ready = Boolean(session) && !this.sending && this.holds();
    const files = this.takesFiles() && !closed && !to?.closed;
    const fileChip = (file, i) => h_flex().id(`attached-${i}`).flex_none().max_w(260).h(26).pl(10).pr(4).gap(6).items_center().rounded(13)
      .border_1().border_color(t.border).bg(t.raised).text_size(12)
      .child(div().min_w(0).truncate().text_color(t.foreground).child(file.name))
      .when(Number.isFinite(file.size), (el) => el.child(div().flex_none().text_color(t.dim).child(sizeWords(file.size))))
      .when(!this.sending, (el) => el.child(div().id(`attached-off-${i}`).flex_none().size(18).flex().items_center().justify_center()
        .rounded(9).cursor_pointer().hover((h) => h.bg(t.hover)).tooltip(`Take ${file.name} off`)
        .on_click((_e, cx) => this.unattach(i, cx))
        .child(svg("mods/workspace-chrome/x.svg").size(10).text_color(t.muted))));
    return v_flex().flex_none().w_full().max_w(720).mx_auto().px(12).pt(8).pb(10).gap(6)
      .when(files, (el) => el.on_drop((event, cx) => this.drop(event.paths, cx)))
      .child(div().px(4).child(top))
      .when(this.attached.length > 0 && !closed, (el) => el.child(h_flex().flex_wrap().gap(6).px(4).children(this.attached.map(fileChip))))
      .when(Boolean(this.attachRefused), (el) => el.child(div().px(4).whitespace_normal().text_size(12).text_color(t.blocked)
        .child(`Not attached: ${String(this.attachRefused).replace(/\.$/, "")}.`)))
      .when(!closed, (el) => el.child(h_flex().gap(8).items_end()
        .when(files, (row) => row.child(Button.new("attach-files").tab_index(0).accessibility_label("Attach files")
          .tooltip("Attach files, or drop them on the box").flex_none().size(36).rounded(18).flex().items_center().justify_center()
          .bg(t.raised).cursor_pointer().hover((h) => h.bg(t.hover)).on_click((_e, cx) => this.attachFiles(cx))
          .child(svg("mods/workspace-chrome/plus.svg").size(14).text_color(t.muted))))
        .child(div().id("answer").flex_1().min_w(0).px(12).py(7).rounded(10).border_1()
          .border_color(this.typing ? t.accent : t.border).bg(t.raised).cursor_text()
          .child(Textarea.new(this.box).w_full().text_size(13.5).text_color(t.foreground)))
        .child(ready
          ? button("send", "Send", t, (cx) => this.send(cx)).h(36).rounded(10)
          : div().flex_none().h(36).px(14).flex().items_center().rounded(10).bg(t.raised).text_size(13).text_color(t.dim).child("Send"))))
      .when(this.typing && !closed && !this.sending, (el) => el.child(div().px(4).text_size(11).text_color(t.dim).child("Enter sends. Shift+Enter starts a new line.")))
      .when(Boolean(this.sending), (el) => el.child(div().px(4).text_size(11.5).text_color(t.dim)
        .child(`Sending to the ${this.sending?.role}…`)))
      .when(Boolean(this.refused) && !closed, (el) => el.child(div().px(4).whitespace_normal().text_size(12).text_color(t.blocked)
        .child(this.refusal())))
      .when(Boolean(this.unconfirmed) && !this.sending, (el) => el.child(div().px(4).whitespace_normal().text_size(12).text_color(t.blocked)
        .child(`Could not confirm that the ${this.unconfirmed?.role} got this. Check the conversation above before sending it again.`)))
      .when(Boolean(this.occupied), (el) => el.child(div().px(4).whitespace_normal().text_size(12).text_color(t.blocked)
        .child(this.occupiedWords())));
  }

  // In the box's place while the panel stays on a run that has ended: who closed, who is
  // open or opening next, or that nobody is, and one button to go to who is open. Two of
  // one role are told apart by their subject.
  handOff(pane, t) {
    const { subject } = this.index();
    const closed = this.stay.run;
    const speakers = this.speakers();
    const next = recipient(speakers, this.shownMessages())?.session ?? null;
    const opening = next ? null : this.openingRole();
    // "Has written" when that session itself has said something in its run.
    const spoke = Boolean(next) && Boolean(chapterOf(pane.groups, next)?.messages.some((m) => !byLearner(m) && m.kind !== "poke"));
    const doing = !next ? "" : next.question ? " and has asked you something" : spoke ? " and has written" : "";
    // A role is named with its subject when another of that role is in the line: for the
    // session open next, another open or the one that closed; for the one that closed, the
    // one open next.
    const name = (run, others) => (others.some((s) => s.role === run.role) && run.topic ? `the ${run.role} for ${subject(run.topic)}` : `the ${run.role}`);
    const nextName = next ? name(next, [...speakers.filter((s) => s !== next), closed]) : "";
    const closedName = name(closed, next ? [next] : []);
    const words = next ? `${capital(nextName)} is open${doing}.` : opening ? `The ${opening} is opening.`
      : "Nobody else is open. Ask the dean, or start a lesson from the plan.";
    return v_flex().flex_none().w_full().max_w(720).mx_auto().px(16).pt(10).pb(12).gap(8)
      .child(div().whitespace_normal().text_size(12.5).text_color(t.muted).child(`${capital(closedName)} has closed. ${words}`))
      .when(Boolean(next), (el) => el.child(h_flex().child(button("go-next", `Go to ${nextName}`, t,
        this.pressed((cx) => this.write(next.id, cx))))))
      .when(Boolean(this.attachRefused), (el) => el.child(div().whitespace_normal().text_size(12).text_color(t.blocked)
        .child(`Not attached: ${String(this.attachRefused).replace(/\.$/, "")}.`)));
  }

  // The role of a session the panel is starting, if any.
  openingRole() {
    return Object.values(this.startRoles).find((role) => typeof role === "string") ?? null;
  }

  // What the box says when it holds text for someone else. A session that has closed is
  // never one to send to.
  occupiedWords() {
    const { role, closed, then } = this.occupied;
    if (closed) return `Your message to the ${role} is still in the box, and the ${role} is not open to take it. Clear it, or ask the dean to take it.`;
    return `Your message to the ${role} is still in the box. Send it or clear it, then ${then}.`;
  }

  // A refusal names the session it came from, and says whether the box still holds that text.
  refusal() {
    const { role, reason, text } = this.refused;
    const still = this.box.value().trim() === text.trim() ? " Your message is still in the box." : "";
    return `Not delivered to the ${role}: ${String(reason).replace(/\.$/, "")}.${still}`;
  }

  // Whether what the learner types now is a new message rather than a reply to what they
  // read, from the size measured for the conversation the box writes to now.
  newMessage() {
    const below = this.below?.key === boxKey(this.to()) ? this.below.height : undefined;
    return notReply({ away: this.away, viewport: this.viewport, below });
  }

  // A size or a scroll position measured after layout. A change to what the line above the
  // box says draws it again.
  measured(sizes, cx) {
    const before = this.newMessage();
    Object.assign(this, sizes);
    if (this.newMessage() !== before) cx.notify();
  }

  // The chat fills the pane: messages scroll above, the composer stays below.
  chatView(t) {
    const { messages, sessions, past } = this.views;
    let pane;
    try {
      pane = this.pane();
    } catch (e) {
      return v_flex().flex_1().min_h(0).px(16).py(14).child(this.faultLine("The conversation", e, t));
    }
    const items = messages.value === undefined
      ? [line(viewNote("The conversation", messages) ?? "Loading…", t.dim)]
      : this.shielded("The conversation", () => this.conversation(pane, t), t);
    const notes = [
      messages.value !== undefined && viewNote("The conversation", messages),
      viewNote("Who is open", sessions),
      viewNote("The times of ended sessions", past),
    ].filter(Boolean).map((text) => line(text, t.blocked));
    // Wheel, move and release events carry the bounds of the element they reach: the
    // viewport and the content. The host gives no scroll position, so these are all the
    // panel sees of where the learner has scrolled.
    const measure = (which) => (event, cx) => {
      if (this.attend()) cx.notify();
      if (!event?.bounds) return;
      this.bounds[which] = event.bounds;
      const { viewport, content } = this.bounds;
      if (!viewport || !content) return;
      // Herdr does not say whether a wheel event's bounds are from before its scroll or after,
      // so only the bounds count; the next event brings them up to date.
      const away = Math.max(0, content.y + content.height - (viewport.y + viewport.height));
      const back = away < END && this.fresh;
      if (back) this.fresh = false;
      const moved = (away < END) !== (this.away < END);
      this.measured({ away }, cx);
      if (moved || back) cx.notify();
    };
    const watched = (el, which) => el.on_scroll_wheel(measure(which)).on_mouse_move(measure(which)).on_mouse_up("left", measure(which));
    return v_flex().flex_1().min_h(0)
      .child(div().flex_1().min_h(0).relative()
        .child(watched(v_flex().id("chat").size_full().overflow_y_scrollbar().track_scroll(this.chat), "viewport")
          // A resized pane or a growing box keeps a learner at the end there.
          .on_size_change((size, cx) => {
            this.measured({ viewport: size.height }, cx);
            if (this.away < END) this.toEnd(cx);
          })
          .child(watched(v_flex().id("chat-content").w_full(), "content")
            .child(v_flex().w_full().max_w(720).mx_auto().px(16).pt(14).pb(8).gap(6).children(notes).children([items].flat())))
          .child(div().h(1)))
        .when(Boolean(this.fresh), (el) => el.child(h_flex().absolute().bottom(10).left(0).right(0).justify_center()
          .child(h_flex().id("new-messages").h(28).px(12).gap(6).items_center().rounded(14).bg(t.solid).text_color(t.solid_foreground)
            .text_size(12).font_medium().cursor_pointer().on_click((_e, cx) => this.toEnd(cx)).child("New messages ↓")))))
      .child(div().flex_none().border_t_1().border_color(t.border).child(this.shielded("The reply box", () => this.composer(pane, t), t)));
  }

  toEnd(cx) {
    this.fresh = false;
    this.away = 0;
    this.chat.scroll_to_item(1);
    cx?.notify();
  }

  // Draws a part of the panel; what it cannot draw is said in its place, so the rest of the
  // panel still shows.
  shielded(name, draw, t) {
    try {
      return draw();
    } catch (e) {
      return this.faultLine(name, e, t);
    }
  }

  // Drawing failed in the panel's own code, whatever opsi said: the console gets the stack.
  faultLine(name, e, t) {
    console.error(`opsimath: ${name} could not be shown`, e);
    return line(fault(name, e), t.blocked);
  }

  // A section that has never loaded says so in one line; one that failed to refresh keeps its last result.
  section(view, name, draw, t) {
    if (view.value === undefined) return view.error ? line(`${name} could not load: ${view.error}`, t.dim) : null;
    const drawn = this.shielded(name, () => draw(view.value), t);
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
    for (const topic of list(this.views.map.value)) {
      if (topic.title) subjects.set(topic.name, topic.title);
      for (const module of list(topic.modules)) {
        titles.set(`${topic.name}/${module.id}`, module.title);
        for (const node of list(module.nodes)) titles.set(`${topic.name}/${node.id}`, node.title);
      }
    }
    return { title: (key) => titles.get(key) ?? key, subject: (name) => subjects.get(name) ?? name };
  }

  // The part and capstone node in the map if `key` (`topic/id`) is a capstone.
  capstonePart(key) {
    const [topicName, id] = String(key ?? "").split("/");
    const topic = list(this.views.map.value).find((t) => t.name === topicName);
    if (!topic) return null;
    for (const module of list(topic.modules)) {
      const node = list(module.nodes).find((n) => n.id === id && n.capstone);
      if (node) return { module, node };
    }
    return null;
  }

  // Whether `a` and `b` (`topic/id`) are distinct lessons of the same module in the map.
  samePart(a, b) {
    if (typeof a !== "string" || typeof b !== "string" || a === b || !a.includes("/") || !b.includes("/")) return false;
    const [topicA, idA] = a.split("/", 2);
    const [topicB, idB] = b.split("/", 2);
    if (topicA !== topicB) return false;
    const topic = list(this.views.map.value).find((t) => t.name === topicA);
    return list(topic?.modules).some((module) => {
      const ids = list(module.nodes).map((n) => n.id);
      return ids.includes(idA) && ids.includes(idB);
    });
  }

  // The module in the map if `result` is a part-confirming review for a lesson left at level 3
  // in a module whose part project walkthrough already passed (`capstone.level >= 4`).
  partConfirmModule(result, items = []) {
    if (result?.kind !== "review" || result.level_before !== 3 || typeof result.node !== "string") return null;
    const capNodes = records(items).filter((r) => r.kind === "gate" && Boolean(this.capstonePart(r.node))).map((r) => r.node);
    if (capNodes.some((cap) => this.samePart(result.node, cap))) return null;
    const [topicName, id] = result.node.split("/", 2);
    const topic = list(this.views.map.value).find((t) => t.name === topicName);
    if (!topic) return null;
    return list(topic.modules).find((module) => {
      const nodes = list(module.nodes);
      return nodes.some((n) => n.id === id && !n.capstone) && nodes.some((n) => n.capstone && n.level >= 4);
    }) ?? null;
  }

  // Whether every lesson of `module` is confirmed (`level >= 4`).
  moduleFinished(module) {
    const nodes = list(module?.nodes);
    return nodes.length > 0 && nodes.every((n) => n.level >= 4);
  }

  // Lessons of the latest finished faded part of `topic` for a re-entry sitting.
  reentryAbout(topicName) {
    const topic = list(this.views.map.value).find((t) => t.name === topicName);
    if (!topic) return [];
    const modules = list(topic.modules);
    for (let i = modules.length - 1; i >= 0; i--) {
      const module = modules[i];
      const nodes = list(module.nodes);
      if (this.moduleFinished(module) && nodes.some((n) => n.freshness === "faded")) {
        return nodes.filter((n) => n.capstone || n.freshness === "faded").map((n) => n.id).filter((id) => typeof id === "string" && id);
      }
    }
    return [];
  }

  // A vault has one dean and one examiner. A tutor is the one for this lesson (or a
  // subject-scoped tutor when `node === null`): a tutor for another lesson of the subject is
  // replaced when this one starts.
  live(role, topic, node) {
    return list(this.views.sessions.value).find((s) => s.role === role && (role === "dean" || role === "examiner" || s.topic === topic)
      && (role !== "tutor" || (node === null ? !s.node : (!node || s.node === node)))) ?? null;
  }

  // Starts a session with `opsi start`, or reaches the one already doing this work: with the
  // channel on the box writes to it, otherwise its terminal comes forward.
  work(t, { key, id = key, role, topic, node, args, start, short = "Start", go, always = false, brief = false, small = false, unstarted = false }) {
    // A placement check is the dean's to run, and an open dean has not begun it.
    const session = unstarted ? null : this.live(role, topic, node);
    const channel = Boolean(this.views.today.value?.channel);
    const failed = (!session || this.failed[key] === TOO_OLD) && this.failed[key];
    const warnings = (this.warned[key]?.lines ?? []).map((warning) => line(warning, t.blocked));
    const status = session && (new Map(terminals().map((term) => [term.address, term.status])).get(session.id) ?? session.status);
    const blocked = status === "blocked";
    if (brief && session && !always && channel && !this.stay.run && this.to()?.session?.id === session.id) {
      return v_flex().gap(6).items_start()
        .child(line(`Write to the ${role} below.`, t.muted))
        .when(blocked, (el) => el.child(h_flex().gap(8).items_center()
          .child(line("Needs you in its terminal", t.accent))
          .child(action(`show-terminal-${id}`, "Show terminal", t, () => showSession(this.vault, session.id)))))
        .when(Boolean(failed), (el) => el.child(line(`Could not start: ${failed}`, t.blocked)))
        .children(warnings);
    }
    const press = small ? action : button;
    const control = session
      ? press(`go-${id}`, small ? (go || "Go to it") : go, t, this.pressed((cx) => (!channel ? showSession(this.vault, session.id)
        : key === "ask-dean" ? this.askDean(cx) : this.reach(session.id, cx))))
      : this.starting[key]
        ? (small ? div().text_size(12).text_color(t.muted).child("Starting…") : busy("Starting…", t))
        : press(`start-${id}`, small ? short : start, t, this.pressed((cx) => (channel && key === "ask-dean" ? this.askDean(cx)
          : this.start(key, args ?? [role, topic, node].filter(Boolean), cx, unstarted ? { about: THE_CHECK } : undefined))));
    return v_flex().gap(6).items_start().child(control)
      .when(blocked, (el) => el.child(h_flex().gap(8).items_center()
        .child(line("Needs you in its terminal", t.accent))
        .child(action(`show-terminal-${id}`, "Show terminal", t, () => showSession(this.vault, session.id)))))
      .when(Boolean(failed), (el) => el.child(line(`Could not start: ${failed}`, t.blocked)))
      .children(warnings);
  }

  // A press of the learner's that goes to a session: Start, Go, Ask the dean, a session
  // picked in the line above the box, Go to in its place. Why files were not attached has
  // had its moment then, and a stay ends. A session reached by itself, as a dean the panel
  // was starting when it opens, comes through `reach` or `show` without this, and leaves
  // both.
  pressed(then) {
    return (cx) => {
      this.attachRefused = null;
      this.attend();
      if (this.stay.run) this.endStay("press");
      then(cx);
    };
  }

  // Starts a session. With the channel on, what opened is shown once `sessions` lists it.
  // Only a box that `hold`s for this start, as one holding an appeal does, writes to it: the
  // box waits, for a bounded time, for `sessions` to list the run `opsi start` gave, with
  // the role asked for. Text written for someone else stays theirs. An opsi whose start
  // gives no run cannot name it in a tell, so it is too old for the panel.
  start(key, args, cx, { hold = null, about = null } = {}) {
    if (this.starting[key]) {
      if (hold) this.pin = { waiting: true, ...hold, start: this.starting[key] };
      return;
    }
    const token = {};
    this.starting[key] = token;
    this.startRoles[key] = typeof args[0] === "string" ? args[0] : null;
    if (hold) this.pin = { waiting: true, ...hold, start: token };
    delete this.failed[key];
    delete this.warned[key];
    const [role, topic, node] = args;
    // A vault has one dean and one examiner, whatever subject they were started for.
    this.about[key] = about ?? { role, topic: role === "tutor" ? topic : undefined, node: role === "tutor" ? node : undefined };
    cx.notify();
    cx.spawn(async (cx) => {
      try {
        await this.launch(key, args, token, cx);
      } finally {
        // A start that stopped before the box's wait was given its time ends the wait.
        if (this.pin?.waiting && this.pin.start === token && !token.timed && !this.pin.failed) {
          this.pin = { ...this.pin, failed: this.failed[key] ?? "the panel could not finish starting it" };
        }
        delete this.starting[key];
        delete this.startRoles[key];
        this.sync();
        cx.notify();
        this.refresh(cx);
      }
    });
  }

  // Runs `opsi start` and takes in what came of it. An answer with a reason did not start
  // what was asked, though opsi exited 0 and named a session; the reason shows under the
  // button. Warnings come with a start that worked, and show there too.
  async launch(key, args, token, cx) {
    let started = null;
    let warnings = [];
    try {
      const aboutAt = args.indexOf("--about");
      const positional = aboutAt >= 0 ? args.slice(0, aboutAt) : args;
      const about = aboutAt >= 0 ? args.slice(aboutAt + 1).map((node) => `--about=${node}`) : [];
      const command = ["start", "--json", ...about, ...(positional.length ? ["--", ...positional] : [])];
      const result = await call(this.vault, command, START_TIMEOUT_MS);
      let answer = { reason: firstLine(result.stderr) || "opsi did not say why." };
      try {
        if (result.stdout.trim()) answer = JSON.parse(result.stdout);
      } catch {
        // Not opsi's answer: its error output says why.
      }
      if (result.code !== 0 || typeof answer?.id !== "string" || typeof answer.reason === "string") {
        this.failed[key] = answer?.reason ?? firstLine(result.stderr);
      } else started = answer;
      if (started && Number.isNaN(ms(started.run))) this.failed[key] = TOO_OLD;
      warnings = (Array.isArray(started?.warnings) ? started.warnings : []).filter((w) => typeof w === "string" && w.trim());
    } catch (e) {
      this.failed[key] = plainError(e);
    }
    const opened = started && !this.failed[key];
    const waiting = this.pin?.waiting && this.pin.start === token ? this.pin : null;
    if (waiting && opened) {
      this.pin = { ...waiting, id: started.id, run: ms(started.run) };
      cx.timer.after(OPEN_WAIT_MS, (cx) => this.gaveUp(token, cx));
      token.timed = true;
    } else if (waiting) this.pin = { ...waiting, failed: this.failed[key] };
    if (opened && this.views.today.value?.channel) {
      await settle(this.views.sessions, () => opsi(this.vault, ["sessions"]));
      if (this.pin?.waiting && this.pin.start === token) this.show(cx);
      // A request the dean did not get is said under the button pressed, so the learner stays by it.
      else if (!waiting && !this.stay.run && !(warnings.length && this.about[key] === THE_CHECK)) this.reach(started.id, cx);
    }
    if (opened && warnings.length) this.warned[key] = { id: started.id, run: ms(started.run), lines: warnings };
    this.notedAt[key] = beginRead();
  }

  // Notes under buttons and under the box that what they were about has made moot: a start
  // that failed whose session is open now, warnings about a start whose session has closed
  // since, and a send that could not be confirmed whose outcome the log now holds. An opsi
  // too old stays too old, whatever is open.
  settleNotes() {
    const speakers = this.speakers();
    const read = this.views.sessions.read ?? 0;
    for (const key of Object.keys(this.failed)) {
      if (this.failed[key] === TOO_OLD || read <= (this.notedAt[key] ?? 0)) continue;
      if (speakers.some((s) => this.isAbout(key, s))) delete this.failed[key];
    }
    for (const [key, warned] of Object.entries(this.warned)) {
      if (read <= (this.notedAt[key] ?? 0)) continue;
      if (!speakers.some((s) => s.id === warned.id && startOf(s) === warned.run)) delete this.warned[key];
    }
    const found = this.unconfirmed && logged(list(this.views.messages.value), this.unconfirmed.sent);
    if (found) this.confirmed(found);
  }

  // Could-not-confirm goes when the learner turns elsewhere, unless the box still holds what
  // was sent, looking unsent.
  dropUnconfirmed() {
    if (this.unconfirmed && this.stillHolds(this.unconfirmed.sent)) return;
    this.unconfirmed = null;
  }

  // What the log holds of a send opsi gave no answer to, taken in as its answer would have
  // been. Could-not-confirm stays while the sent text is in the box looking unsent.
  confirmed(found) {
    const { role, sent } = this.unconfirmed;
    const session = { id: sent.session, run: sent.run };
    if (found.delivered) {
      if (this.stillHolds(sent) && !heldTo(this.pin, session)) return;
      this.took(sent, session);
    } else {
      const reason = found.reason ?? "opsi did not say why";
      this.refused = { role, reason, text: sent.text };
      if (saysClosed(reason, role)) this.forget(session);
    }
    this.unconfirmed = null;
  }

  // Whether `session` is what the start of button `key` was for.
  isAbout(key, session) {
    const about = this.about[key];
    return Boolean(about) && session.role === about.role && (!about.topic || session.topic === about.topic)
      && (!about.node || session.node === about.node);
  }

  // A session reached another way than by a button's start: notes under the buttons it was
  // for are moot.
  reached(session) {
    if (!session) return;
    for (const key of Object.keys(this.about)) {
      if (!this.isAbout(key, session)) continue;
      if (this.failed[key] !== TOO_OLD) delete this.failed[key];
      delete this.warned[key];
      delete this.notedAt[key];
    }
  }

  // A box still waiting for the session `token` started stops waiting, and keeps its text.
  gaveUp(token, cx) {
    if (!this.pin?.waiting || this.pin.start !== token || this.pin.failed) return;
    this.pin = { ...this.pin, failed: `opsi did not list it within ${OPEN_WAIT_MS / 1000} seconds` };
    cx.notify();
  }

  // The Conversation tab, at its end, with the box ready to type in.
  show(cx) {
    this.choose("conversation");
    this.toEnd();
    this.box.focus();
    this.sync();
    cx.notify();
  }

  // A lesson or placement check: what it is, what to read first, and how to start it.
  lesson(today, focus, t, brief = false) {
    const { title, subject: named } = this.index();
    const subject = subjectOf(focus.node);
    if (focus.kind === "diagnostic") {
      // The same check as its step of the day, so both buttons show one start and its notes.
      const step = this.check(today, focus.node);
      return v_flex().gap(10)
        .child(v_flex().gap(2)
          .child(kicker(`Placement check · ${named(subject)}`, t))
          .child(div().text_size(15).font_semibold().whitespace_normal().child(title(focus.module))))
        .child(line(SAY.placement, t.muted))
        .child(this.work(t, { key: step ? checkKey(step) : `dean:${focus.node}`, id: `dean:${focus.node}`, role: "dean",
          args: step?.start ?? ["dean"], start: "Start placement check", brief, unstarted: true }));
    }
    const reading = brief ? null : this.section(this.reading[focus.node] ?? {}, "Reading", (items) => (items.length
      ? v_flex().gap(2).child(kicker("Read first", t)).children(links(items, t))
      : null), t);
    const step = list(today.agenda).find((s) => s.kind === "lesson" && nodesOf(s)[0] === focus.node);
    const waits = Boolean(step?.daily_limit);
    return v_flex().gap(10)
      .child(v_flex().gap(2)
        .child(kicker(step?.started ? `Lesson · ${named(subject)} · started` : `Lesson · ${named(subject)}`, t))
        .child(div().text_size(15).font_semibold().whitespace_normal().child(title(focus.node))))
      .when(Boolean(reading), (el) => el.child(reading))
      .child(waits
        ? line(`You have started ${plural(today.new_today, "new lesson", "new lessons")} today, your daily limit. This one waits for tomorrow.`, t.muted)
        : this.work(t, { key: `tutor:${subject}`, role: "tutor", topic: subject, node: String(focus.node ?? "").split("/")[1],
          start: step?.started ? "Continue lesson" : "Start lesson", go: "Go to lesson", brief }));
  }

  // The day's placement check for the part `node` is in, which carries how to start it.
  check(today, node) {
    return list(today?.agenda).find((step) => step.kind === "diagnostic" && Array.isArray(step.start) && nodesOf(step)[0] === node) ?? null;
  }

  // What one step of the day's agenda is, in the learner's words.
  describe(step) {
    const { title, subject } = this.index();
    const nodes = nodesOf(step);
    const node = nodes[0];
    const named = step.topic ? subject(step.topic) : "";
    if (step.kind === "reviews") {
      if (step.capstone) {
        const count = nodes.length <= 1 ? "One short question" : `${nodes.length} short questions`;
        return {
          what: named ? `Finish the part · ${named}` : "Finish the part",
          title: "Finish the part",
          detail: [count, named, length(step)].filter(Boolean).join(" · "),
          label: "Start check", go: "Go to the check", say: SAY.partConfirm,
          done: named ? `Confirming the part · ${named}` : "Confirming the part",
        };
      }
      if (step.optional) {
        return {
          what: "Quick check", title: "Quick check", label: "Start quick check", go: "Go to the quick check",
          say: SAY.review, detail: `optional · about ${duration(step.minutes)}`, optional: true, done: "Quick check",
        };
      }
      return {
        what: "Quick check", label: "Start quick check", go: "Go to the quick check", say: SAY.review,
        title: "Quick check", done: "Quick check",
      };
    }
    if (step.kind === "gate" && step.capstone) {
      return {
        what: `Talk through part project · ${named}`, title: title(node),
        detail: `Talk through part project · ${named} · about ${duration(step.minutes)}`,
        label: "Start walkthrough", go: "Go to the walkthrough", say: SAY.capstone,
        done: `Part project walkthrough · ${title(node)}`,
      };
    }
    if (step.kind === "gate") return { what: `Exam · ${named}`, title: title(node), label: "Start exam", go: "Go to the exam", say: SAY.exam };
    if (step.kind === "teach") return { what: `Teach-back · ${named}`, title: title(node), label: "Start teach-back", go: "Go to the teach-back", say: SAY.teach };
    if (step.kind === "diagnostic") {
      return { what: `Placement check · ${named}`, title: title(step.module), label: "Start placement check", say: SAY.placement };
    }
    if (step.recap) {
      const shown = nodes.length > 1 ? joinAnd(nodes.map((n) => title(n))) : title(node);
      return { what: `Recap · ${named}`, title: shown, label: step.started ? "Continue recap" : "Start recap", go: "Go to recap" };
    }
    if (step.capstone) {
      return {
        what: `Build part project · ${named}`, title: title(node),
        label: step.started ? "Continue part project" : "Build part project", go: "Go to part project",
        say: SAY.capstoneBuild, warmup: Number.isFinite(step.absorbed) && step.absorbed > 0,
      };
    }
    return {
      what: `Lesson · ${named}`, title: title(node), label: step.started ? "Continue lesson" : "Start lesson", go: "Go to lesson",
      warmup: Number.isFinite(step.absorbed) && step.absorbed > 0,
    };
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
    if (!Array.isArray(step.start)) {
      return step.optional ? null : line("In the same session as above.", t.dim);
    }
    const [role, topic, third] = step.start;
    const node = role === "tutor" ? (third === "--about" ? null : third) : third;
    const check = step.kind === "diagnostic";
    const key = role === "tutor" ? `step:${step.start.join(" ")}` : check ? checkKey(step) : `step:${role}`;
    return this.work(t, { key, role, topic: role === "tutor" ? topic : undefined, node, args: step.start,
      start: label, short: step.started ? "Continue" : "Start", go, brief, small, unstarted: check });
  }

  // A step as a card: what it is, how long, what to read first, and its button. With `fold`,
  // its first line closes it again.
  stepCard(step, t, brief = false, fold = null, extra = null) {
    const { what, title, say, detail, warmup } = this.describe(step);
    const node = nodesOf(step)[0];
    const reading = brief || step.kind !== "lesson" || step.recap ? null : this.section(this.reading[node] ?? {}, "Reading", (items) => (items.length
      ? v_flex().gap(2).child(kicker("Read first", t)).children(links(items, t, { key: `${step.status}-` }))
      : null), t);
    const head = kicker(detail ?? `${what} · ${length(step)}`, t);
    const ctrl = this.control(step, t, { brief });
    return v_flex().gap(10)
      .child(v_flex().gap(2)
        .child(fold
          ? h_flex().id(`fold-${fold.key}`).gap(8).items_center().cursor_pointer().on_click((_e, cx) => fold.flip(cx))
            .child(div().flex_1().min_w(0).child(head)).when(fold.side, (el) => el.child(chevron(true, t)))
          : head)
        .child(div().text_size(15).font_semibold().whitespace_normal().child(title)))
      .when(Boolean(extra) && !brief, (el) => el.child(line(extra, t.dim)))
      .when(Boolean(warmup) && !brief, (el) => el.child(line("Starts with a short warm-up.", t.muted)))
      .when(Boolean(say) && !brief, (el) => el.child(line(say, t.muted)))
      .when(Boolean(reading), (el) => el.child(reading))
      .when(Boolean(ctrl), (el) => el.child(step.kind === "lesson" && !step.recap && !brief && !step.daily_limit
        ? h_flex().gap(14).items_center().child(ctrl).child(this.holdLink(step.topic, "card", "Not today…", t))
        : ctrl));
  }

  // The card in its frame, with the hold choices under it at the frame's width, so the four
  // fit one line on a narrow panel.
  framed(step, t, fold = null, extra = null) {
    const strip = step.kind === "lesson" && !step.recap && !step.daily_limit ? this.holdChoices(step.topic, "card", t) : null;
    return v_flex().flex_1().min_w(0).gap(6)
      .child(v_flex().p(14).rounded(10).border_1().border_color(t.border).child(this.stepCard(step, t, false, fold, extra)))
      .when(Boolean(strip), (el) => el.child(strip));
  }

  // An open step of the day: a row that opens into its card. The first non-optional step of
  // today starts open; optional steps stay quiet and collapsed unless opened.
  stepItem(step, mark, t, first = false, extra = null) {
    const key = `step:${step.kind}:${nodesOf(step).join(",")}`;
    const quiet = Boolean(step.optional);
    const open = first && !quiet ? !this.open.has(`fold:${key}`) : this.open.has(key);
    const flip = (cx) => this.toggle(first && !quiet ? `fold:${key}` : key, cx);
    const beyond = step.status === "beyond" || Boolean(step.daily_limit) || quiet;
    const resting = Boolean(step.daily_limit);
    const left = beyond
      ? div().id(`open-${key}`).flex_none().w(18).h(18).flex().items_center().cursor_pointer().on_click((_e, cx) => flip(cx)).child(chevron(open, t))
      : div().flex_none().w(18).text_size(12).text_color(first ? t.foreground : t.dim).when(first, (el) => el.font_medium()).child(mark);
    if (open && !mark && !beyond) return this.framed(step, t, { key, flip, side: true }, extra);
    if (open) return h_flex().gap(10).items_start().child(left.mt(beyond ? 14 : 0).when(!beyond, (el) => el.pt(15))).child(this.framed(step, t, { key, flip, side: !beyond }, extra));
    const { what, title, detail } = this.describe(step);
    const shared = !resting && !step.start;
    const ctrl = this.control(step, t, { small: true });
    return h_flex().gap(10).items_start()
      .child(beyond ? left : left.pt(1))
      .child(v_flex().id(`row-${key}`).flex_1().min_w(0).gap(1).cursor_pointer().on_click((_e, cx) => flip(cx))
        .child(h_flex().gap(6).items_center()
          .child(div().flex_1().min_w(0).text_size(12).text_color(t.muted).truncate().child(detail ?? `${what} · ${length(step)}`))
          .when(!beyond, (el) => el.child(chevron(false, t))))
        .child(div().whitespace_normal().when(quiet, (el) => el.text_color(t.muted)).child(title))
        .when(Boolean(extra), (el) => el.child(line(extra, t.dim)))
        .when(shared && Boolean(ctrl), (el) => el.child(ctrl)))
      .when(!shared && !resting && Boolean(ctrl), (el) => el.child(div().flex_none().pt(6).child(ctrl)));
  }

  // One quiet re-entry sitting offered beside the lesson when `reentry` is set, never in its place.
  reentryItem(topics, t) {
    const { subject } = this.index();
    const names = topics.map((name) => subject(name));
    const about = topics.length === 1 ? this.reentryAbout(topics[0]) : [];
    const args = topics.length === 1
      ? (about.length ? ["tutor", topics[0], "--about", ...about] : ["tutor", topics[0]])
      : ["dean"];
    const role = topics.length === 1 ? "tutor" : "dean";
    const topic = topics.length === 1 ? topics[0] : undefined;
    const node = topics.length === 1 ? null : undefined;
    return h_flex().gap(10).items_start()
      .child(div().flex_none().w(18).pt(1).text_size(12).text_color(t.dim).child("·"))
      .child(v_flex().flex_1().min_w(0).gap(1)
        .child(div().text_size(12).text_color(t.muted).truncate().child(`optional · ${joinAnd(names)}`))
        .child(div().whitespace_normal().text_color(t.muted).child("Find what has slipped")))
      .child(div().flex_none().pt(6).child(this.work(t, {
        key: "reentry", id: "reentry", role, topic, node, args,
        start: "Start", short: "Start", go: role === "tutor" ? "Go to the tutor" : "Go to the dean", small: true,
      })));
  }


  // A step done today: one quiet, ticked line, and under it each of its results that did not
  // pass or was appealed.
  doneRow(step, t) {
    const { what, title, done } = this.describe(step);
    const results = this.results(step);
    const several = nodesOf(step).length > 1;
    const allResults = list(this.views.today.value?.results);
    return v_flex()
      .child(h_flex().h(24).gap(10).items_center().text_color(t.dim)
        .child(div().flex_none().w(18).text_size(12).child("✓"))
        .child(div().flex_1().min_w(0).truncate().text_size(12.5).child(done ?? `${what} · ${title}`))
        .child(div().flex_none().text_size(12).child(duration(step.minutes))))
      .when(results.length > 0, (el) => el.child(v_flex().ml(28).pb(4).gap(4)
        .children(results.map((result) => {
          const sameSession = allResults.filter((r) => r.session === result.session && isToday(r.at));
          const cap = result.kind === "gate" ? this.capstonePart(result.node) : null;
          const capNodes = sameSession.filter((r) => r.kind === "gate" && Boolean(this.capstonePart(r.node))).map((r) => r.node);
          const walkthrough = result.kind === "review" && capNodes.some((c) => this.samePart(result.node, c));
          const confirm = !cap && !walkthrough ? this.partConfirmModule(result, sameSession) : null;
          return this.result(result, t, several ? this.index().title(result.node) : null, "done", null, {
            capstone: Boolean(cap),
            walkthrough,
            confirmCheck: Boolean(confirm),
          });
        }))));
  }

  // The contested results a done step took today.
  results(step) {
    const kind = step.kind === "reviews" ? "review" : step.kind;
    return list(this.views.today.value?.results).filter((r) => r.kind === kind && nodesOf(step).includes(r.node) && contested(r) && isToday(r.at));
  }

  // A result: "needs another look" with the way to appeal it, or where its appeal stands.
  result(result, t, label, where, more = null, { capstone = false, allConfirmed = true, walkthrough = false, confirmCheck = false } = {}) {
    const said = result.appeal ? ruling(result.appeal)
      : result.passed && more !== null ? (capstone ? (allConfirmed ? "part confirmed" : "walkthrough passed") : "confirmed") : "needs another look";
    const words = more !== null ? `${label}: ${said}.${more ? ` ${more}` : ""}` : label ? `${label} · ${said}` : capital(said);
    const open = !result.appeal && !result.passed && result.appealable;
    // What came of starting a dean for an appeal shows under the result appealed only.
    const appealed = this.about.appeal?.result === resultKey(result);
    const failed = open && appealed && this.failed.appeal;
    const warnings = appealed ? this.warned.appeal?.lines ?? [] : [];
    return v_flex().gap(4)
      .child(h_flex().flex_wrap().gap(8).items_center()
        .child(div().text_size(12).text_color(t.dim).whitespace_normal().child(words))
        .when(open, (el) => el.child(this.starting.appeal
          ? div().text_size(12).text_color(t.muted).child("Starting the dean…")
          : action(`appeal-${where}-${result.node}-${result.at}`, "Appeal this result", t, (cx) => this.appeal(result, cx, walkthrough, confirmCheck)))))
      .when(Boolean(result.reason), (el) => el.child(line(`The dean: ${result.reason}`, t.dim)))
      .when(Boolean(failed), (el) => el.child(line(`Could not start the dean: ${failed}`, t.blocked)))
      .children(warnings.map((warning) => line(warning, t.blocked)));
  }

  // An appeal is the learner's to write: the box gets a draft addressed to the examiner, or
  // the dean when no examiner is open, and the session files it once the learner sends it.
  // It goes as a message, never as the answer to a question. With no one to take it, a dean
  // starts, and the box sends nothing until that dean is open.
  appeal(result, cx, walkthrough = false, confirmCheck = false) {
    const session = this.live("examiner") ?? this.live("dean");
    if (!this.views.today.value?.channel) {
      if (session) showSession(this.vault, session.id);
      else this.start("appeal", ["dean"], cx, { about: { role: "dean", result: resultKey(result) } });
      return;
    }
    const cap = walkthrough || (result.kind === "gate" && Boolean(this.capstonePart(result.node)));
    const kindWord = cap ? "part project walkthrough" : confirmCheck ? "confirming check" : graded(result.kind);
    const draft = `I want to appeal the result of the ${kindWord} on ${this.index().title(result.node)}: `;
    const already = appealing(this.pin, this.box.value());
    const text = this.attached.length && !already ? null : appealText(this.box.value(), draft, already);
    if (text === null) {
      this.occupied = this.holding(this.to(), "appeal");
      this.choose("conversation");
      this.box.focus();
      this.sync();
      cx.notify();
      return;
    }
    this.box.set_value(text);
    this.box.set_selected_range({ start: text.length, end: text.length });
    this.refused = null;
    this.attachRefused = null;
    this.dropUnconfirmed();
    this.occupied = null;
    // An appeal joins the one in the box, and goes where that one goes.
    if (already) {
      this.pin = { ...this.pin, appeal: [...drafts(this.pin), draft] };
      this.show(cx);
      return;
    }
    // Reaching a session, or starting the dean, is going somewhere: a stay ends.
    if (this.stay.run) this.endStay("press");
    if (session) {
      this.reached(session);
      this.pick = { id: session.id, run: startOf(session), after: this.shownMessages().length };
      this.pin = pinOf({ session }, { appeal: [draft] });
      this.show(cx);
      return;
    }
    this.start("appeal", ["dean"], cx, { hold: { role: "dean", appeal: [draft] }, about: { role: "dean", result: resultKey(result) } });
    this.show(cx);
  }

  // An appeal the dean has not ruled on: what was graded, the learner's objection, who rules.
  appealed(item, t) {
    const { title } = this.index();
    return v_flex().gap(4).p(12).rounded(8).bg(tint(t.raised, "80"))
      .child(kicker(`Under appeal · ${capital(graded(item.kind))} · ${title(item.node)}`, t))
      .when(Boolean(item.objection), (el) => el.child(div().text_size(13).whitespace_normal().child(item.objection)))
      .child(line("The dean rules on it.", t.dim));
  }

  // An appeal ruled today on a result of an earlier day: what was graded, the ruling, why.
  ruled(result, t) {
    const { title } = this.index();
    return v_flex().gap(4).p(12).rounded(8).bg(tint(t.raised, "80"))
      .child(kicker(`Appeal · ${capital(graded(result.kind))} · ${title(result.node)}`, t))
      .child(div().text_size(13).whitespace_normal().child(capital(ruling(result.appeal))))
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
      const began = beginRead();
      try {
        const result = await call(this.vault, ["today", "--minutes", String(minutes), "--json"]);
        if (result.code !== 0) throw new Error(firstLine(result.stderr));
        const value = JSON.parse(result.stdout);
        if (newest(this.views.today, began)) Object.assign(this.views.today, { value, at: Date.now(), error: null, began });
      } catch (e) {
        this.dayFailed = plainError(e);
      } finally {
        this.choosing = null;
        this.sync();
        cx.notify();
        this.refresh(cx);
      }
    });
  }

  // The day as one agenda across subjects: done steps ticked, today's numbered with the first
  // one prominent, and the rest under "If you have more time".
  today(today, t) {
    if (this.views.map.value?.length === 0) {
      return v_flex().gap(8).child(heading("Today", t)).child(v_flex().p(14).rounded(10).border_1().border_color(t.border).child(this.noSubjects(t)));
    }
    const { subject } = this.index();
    const agenda = list(today.agenda);
    const done = agenda.filter((step) => step.status === "done");
    const examined = (step) => ["gate", "reviews", "teach"].includes(step.kind);
    const openSteps = agenda.filter((step) => step.status !== "done" && !step.daily_limit);
    const noteFor = new Map();
    let ownerExaminer = null;
    const keepOpen = [];
    for (const step of openSteps) {
      if (examined(step) && !Array.isArray(step.start)) {
        if (step.kind === "reviews" && step.optional && ownerExaminer) {
          noteFor.set(ownerExaminer, `then, if you like, a quick check, about ${duration(step.minutes)}`);
        }
        continue;
      }
      if (examined(step)) ownerExaminer = step;
      keepOpen.push(step);
    }
    const dueCore = keepOpen.filter((step) => step.status === "today" && !step.optional);
    const dueOptional = keepOpen.filter((step) => step.status === "today" && step.optional);
    const due = [...dueCore, ...dueOptional];
    const reentry = Array.isArray(today.reentry) ? today.reentry.filter((name) => typeof name === "string" && name) : [];
    const waiting = agenda.filter((step) => step.status !== "done" && step.daily_limit);
    const rulings = list(today.results).filter((r) => r.ruled && isToday(r.ruled) && !isToday(r.at));
    const each = (name, draw) => (item, i) => this.shielded(name, () => draw(item, i), t);
    const beyondCore = keepOpen.filter((step) => step.status === "beyond" && !step.optional);
    const beyondOptional = keepOpen.filter((step) => step.status === "beyond" && step.optional);
    const beyond = [...beyondCore, ...beyondOptional];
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
      .children(list(today.appeals).map(each("An appeal", (item) => this.appealed(item, t))))
      .children(rulings.map(each("A ruling", (result) => this.ruled(result, t))))
      .when(done.length > 0, (el) => el.child(v_flex()
        .when(!showDone, (list) => list.children(marked.map(each("A step done today", (step) => this.doneRow(step, t))))
          .when(done.length > marked.length, (l) => l.child(more("done-today", false,
            `${plural(done.length - marked.length, marked.length ? "more step" : "step", marked.length ? "more steps" : "steps")} done today`))))
        .when(showDone, (list) => list.children(done.map(each("A step done today", (step) => this.doneRow(step, t))))
          .when(done.length > 3, (l) => l.child(more("done-today", true, "Fold the steps done today"))))))
      .when(Boolean(finished), (el) => el.child(finished))
      .when(dueCore.length > 0 || reentry.length > 0 || dueOptional.length > 0, (el) => el.child(v_flex().gap(12)
        .children(dueCore.map(each("A step", (step, i) => this.stepItem(step, dueCore.length > 1 ? String(i + 1) : "", t, i === 0, noteFor.get(step) ?? null))))
        .when(reentry.length > 0, (l) => l.child(this.shielded("Re-entry", () => this.reentryItem(reentry, t), t)))
        .children(dueOptional.map(each("A step", (step) => this.stepItem(step, "", t, false, noteFor.get(step) ?? null))))))
      .when(beyond.length > 0, (el) => el.child(v_flex().gap(10).pt(4)
        .child(div().text_size(12).font_medium().text_color(t.muted).child("If you have more time"))
        .children(showBeyond.map(each("A step", (step) => this.stepItem(step, "", t, false, noteFor.get(step) ?? null))))
        .when(beyond.length > 3, (list) => list.child(more("beyond", this.open.has("beyond"),
          this.open.has("beyond") ? "Show fewer" : `Show ${beyond.length - 3} more`)))))
      .when(waiting.length > 0, (el) => el.child(v_flex().gap(10).pt(4)
        .child(v_flex().gap(2)
          .child(div().text_size(12).font_medium().text_color(t.muted).child("Waits for tomorrow"))
          .child(line(`You have started ${plural(today.new_today, "new lesson", "new lessons")} today, your daily limit.`, t.dim)))
        .children(waiting.map(each("A step", (step) => this.stepItem(step, "", t))))))
      .children(list(today.warning_items).filter((w) => plain(w, subject)).map(each("A warning", (w) => line(plain(w, subject), t.muted))))
      .when(list(today.held).length > 0, (el) => el.child(line(`On hold: ${list(today.held).map((h) => (h.until
        ? `${subject(h.topic)} until ${calendarDay(localDay(h.until)).replace(/^Tomorrow/, "tomorrow")}` : subject(h.topic))).join(", ")}.`, t.dim)));
  }

  // Dated capstones/exams (never reviews) and undated `coming_next` look-ahead.
  comingUp(today, t) {
    const dated = list(today.upcoming).filter((item) => item.kind !== "review");
    const next = list(today.coming_next);
    if (!dated.length && !next.length) return null;
    const { title, subject } = this.index();
    const several = (this.views.map.value?.length ?? 0) > 1;
    const open = this.open.has("coming-up");
    const hidden = dated.length - SOON;
    return v_flex().gap(8)
      .child(heading("Coming up", t))
      .when(dated.length > 0, (el) => el.child(v_flex().children((open ? dated : dated.slice(0, SOON)).map((item) => this.shielded("An item coming up", () => {
        const what = `${item.capstone ? "Part project walkthrough" : "Exam"} · ${title(item.node)}`;
        return h_flex().id(`soon-${item.kind}-${item.node}`).h(26).gap(10).items_center().tooltip(what)
          .child(div().flex_none().w(136).text_color(t.muted).child(opensAt(item.opens, item.kind)))
          .child(div().flex_1().min_w(0).truncate().child(what))
          .when(several, (el) => el.child(div().flex_none().max_w(110).truncate().text_size(12).text_color(t.dim)
            .child(subject(subjectOf(item.node)))));
      }, t)))))
      .when(hidden > 0, (el) => el.child(h_flex().id("coming-up").h(24).mx(-6).px(6).gap(8).items_center().rounded(7)
        .cursor_pointer().hover((h) => h.bg(t.hover)).on_click((_e, cx) => this.toggle("coming-up", cx))
        .child(chevron(open, t))
        .child(div().text_size(12.5).text_color(t.muted).child(open ? "Show fewer" : `Show ${hidden} more`))))
      .when(next.length > 0, (el) => el.child(v_flex().children(next.map((item) => this.shielded("An item coming up", () => {
        const name = String(title(item.node) ?? "");
        return h_flex().id(`next-${item.node}`).h(26).gap(10).items_center().tooltip(name)
          .child(div().flex_none().w(136).text_color(t.dim).child(item.capstone ? "Part project" : "Next"))
          .child(div().flex_1().min_w(0).truncate().child(name))
          .when(several, (el) => el.child(div().flex_none().max_w(110).truncate().text_size(12).text_color(t.dim)
            .child(subject(subjectOf(item.node)))));
      }, t)))))
      .when(dated.length > 0, (el) => el.child(line("The earliest each one opens, not a deadline: nothing is lost by coming later.", t.dim)));
  }

  subjects(value, t) {
    const topics = list(value).filter((topic) => typeof topic.name === "string");
    if (!topics.length) return null;
    const ordered = [...topics.filter((topic) => !topic.hold), ...topics.filter((topic) => topic.hold)];
    return v_flex().gap(6)
      .child(h_flex().gap(8).items_baseline()
        .child(heading("Subjects", t))
        .child(div().text_size(11.5).text_color(t.dim).child("worked through or confirmed")))
      .children(ordered.map((topic) => this.shielded("A subject", () => this.subject(topic, t), t)));
  }

  // Puts a subject on hold for today, until a day, or until resumed, with `opsi topic hold`.
  hold(topic, flags, cx) {
    this.change(topic, ["topic", "hold", ...flags, "--json", "--", topic], cx);
  }

  resume(topic, cx) {
    this.change(topic, ["topic", "resume", "--json", "--", topic], cx);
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
        this.pausing = null;
      } catch (e) {
        this.holdFailed[topic] = plainError(e);
      } finally {
        delete this.holdBusy[topic];
        cx.notify();
        this.refresh(cx);
      }
    });
  }

  // A quiet link that opens the hold choices for a subject, here.
  holdLink(topic, where, label, t) {
    const key = `${topic}:${where}`;
    const open = this.pausing?.key === key;
    return div().id(`hold-${key}`).flex_none().text_size(12).text_color(open ? t.foreground : t.dim).cursor_pointer()
      .hover((h) => h.text_color(t.foreground))
      .on_click((_e, cx) => {
        cx.stop_propagation();
        this.pausing = open ? null : { key, topic, picking: false };
        if (!open) delete this.holdFailed[topic];
        cx.notify();
      })
      .child(label);
  }

  // Four choices on one line, and a month to pick a day from.
  holdChoices(topic, where, t) {
    const key = `${topic}:${where}`;
    if (this.pausing?.key !== key) return null;
    const { subject } = this.index();
    const week = dayFromNow(7);
    const chip = (id, label, run) => div().id(`hold-${key}-${id}`).flex_none().h(24).px(7).flex().items_center().rounded(6)
      .bg(id === "pick" && this.pausing.picking ? t.selected : t.raised).text_size(11.5).cursor_pointer().hover((el) => el.bg(t.hover))
      .on_click((_e, cx) => { cx.stop_propagation(); run(cx); })
      .child(label);
    return v_flex().gap(8).px(8).py(10).rounded(8).bg(tint(t.raised, "80"))
      .child(div().text_size(12).text_color(t.muted).child(`Pause ${subject(topic)}`))
      .child(h_flex().flex_wrap().gap(4)
        .child(chip("today", "Not today", (cx) => this.hold(topic, ["--today"], cx)))
        .child(chip("week", "Next week", (cx) => this.hold(topic, ["--until", week], cx)).tooltip(`Back on ${calendarDay(localDay(week))}`))
        .child(chip("pick", "Pick a date…", (cx) => { this.pausing.picking = !this.pausing.picking; cx.notify(); }))
        .child(chip("hold", "On hold", (cx) => this.hold(topic, [], cx))))
      .when(this.pausing.picking, (el) => el.child(this.month(t)))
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
          .on_click((_e, cx) => { cx.stop_propagation(); this.calendar.set_value(day); this.hold(this.pausing.topic, ["--until", day], cx); }))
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
    const focus = list(today?.focus).find((f) => subjectOf(f.node) === topic.name);
    const next = !focus ? "Nothing new open" : focus.kind === "diagnostic" ? `Next: placement check, ${title(focus.module)}` : `Next: ${title(focus.node)}`;
    // The lesson that leads the day is not shown twice.
    const first = list(today?.agenda).find((step) => step.status === "today" && !step.daily_limit);
    const inCard = Boolean(first) && ["lesson", "diagnostic"].includes(first.kind) && first.topic === topic.name;
    const notes = list(today?.resumes).find((r) => r.topic === topic.name)?.lines;
    const resume = (Array.isArray(notes) ? notes : []).filter((text) => typeof text === "string" && text.trim() && !text.startsWith("#"));
    const pale = list(topic.modules).some((module) => list(module.nodes).some((node) => node.provisional));
    const held = topic.hold;
    const allNodes = list(topic.modules).flatMap((module) => list(module.nodes));
    const reached = allNodes.filter((node) => node.level >= 3).length;
    const share = allNodes.length ? Math.round((100 * reached) / allNodes.length) : 0;
    const countLabel = allNodes.length ? `${reached} of ${allNodes.length}` : "no lessons yet";
    return v_flex().rounded(8).border_1().border_color(open ? t.border : t.background)
      .child(v_flex().id(key).px(10).py(8).gap(5).rounded(8).cursor_pointer().hover((el) => el.bg(t.hover))
        .on_click((_e, cx) => this.toggle(key, cx))
        .child(h_flex().gap(8).items_center()
          .child(chevron(open, t))
          .child(div().flex_1().min_w(0).truncate().font_semibold().when(Boolean(held), (el) => el.text_color(t.muted)).child(firstText(topic.title, topic.name)))
          .when(Boolean(held), (el) => el.child(this.holdBusy[topic.name]
            ? div().text_size(12).text_color(t.muted).child("Resuming…")
            : div().id(`resume-${topic.name}`).flex_none().h(22).px(8).flex().items_center().rounded(6).bg(t.raised).text_size(12)
              .cursor_pointer().hover((h) => h.bg(t.hover))
              .on_click((_e, cx) => { cx.stop_propagation(); this.resume(topic.name, cx); }).child("Resume")))
          .child(div().flex_none().text_size(12).text_color(t.muted).child(countLabel)))
        .when(allNodes.length > 0, (el) => el.child(div().ml(20).h(4).rounded(2).bg(t.raised).child(div().h_full().rounded(2).bg(held ? t.dim : t.accent).w(`${share}%`))))
        .child(div().ml(20).text_size(12).text_color(held ? t.dim : t.muted).truncate().child(held ? holdText(held) : next))
        .when(Boolean(held && this.holdFailed[topic.name]), (el) => el.child(div().ml(20).child(line(`Could not resume it: ${this.holdFailed[topic.name]}`, t.blocked)))))
      .when(open, (el) => el.child(v_flex().px(10).pb(10).pt(4).gap(14)
        .when(Boolean(focus) && !inCard && !held, (body) => body.child(v_flex().p(12).rounded(8).bg(tint(t.raised, "80")).child(this.lesson(today, focus, t))))
        .when(pale, (body) => body.child(line(SAY.pale, t.dim)))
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
    const older = new Map(list(this.views.today.value?.results)
      .filter((r) => !r.passed && r.appealable && !r.appeal && !isToday(r.at)).map((r) => [r.node, r]));
    const when = (ts) => (calendarDay(ts) === "Yesterday" ? "yesterday" : `on ${calendarDay(ts)}`);
    return v_flex().gap(10).children(list(topic.modules).map((module) => v_flex()
      .child(h_flex().h(24).gap(8).items_center().text_size(12.5)
        .text_color(list(module.nodes).length ? t.muted : t.dim).font_medium()
        .child(div().flex_none().text_size(11).text_color(t.dim).child(firstText(module.id)))
        .child(div().flex_1().min_w(0).truncate().child(firstText(module.title, module.id))))
      .children(list(module.nodes).map((node) => {
        const key = `${topic.name}/${node.id}`;
        const detailKey = `lesson:${key}`;
        const expanded = this.open.has(detailKey);
        const waits = node.gate_opens && Date.parse(node.gate_opens) > Date.now();
        const result = older.get(key);
        const freshness = node.freshness === "fading" || node.freshness === "faded" ? node.freshness : (node.stale ? "fading" : null);
        const stateParts = [
          node.capstone ? "part project" : null,
          stateWords(node.level),
          node.provisional ? "placed, unconfirmed" : null,
          freshness,
        ].filter(Boolean);
        const annotation = node.capstone && (node.annotation === "gate_ready" || (node.annotation === undefined && node.gate_ready)) ? "capstone_ready" : node.annotation;
        const mark = annotation === "review_due" || annotation === "stale" || annotation === "locked" ? null : own(m, annotation);
        const canGoOver = node.level >= 3;
        return v_flex().mx(-6).px(6).rounded(7)
          .when(node.focus || expanded, (el) => el.bg(t.selected))
          .child(h_flex().id(`lesson-${key}`).min_h(32).py(4).gap(10).items_center()
            .cursor_pointer().hover((el) => el.bg(t.hover))
            .on_click((_e, cx) => this.toggle(detailKey, cx))
            .child(v_flex().flex_1().min_w(0).gap(1)
              .child(div().truncate().text_color(t.foreground).child(firstText(node.title, node.id)))
              .child(div().text_size(11.5).text_color(t.dim).truncate().child(stateParts.join(" · ")))
              .when(waits, (el) => el.child(div().text_size(11.5).text_color(t.dim).truncate()
                .child(`${node.capstone ? "Walkthrough" : "Exam"} ${opensIn(node.gate_opens, "gate")}`)))
              .when(Boolean(result), (el) => el.child(div().pt(3)
                .child(this.result(result, t, `${capital(node.capstone && result.kind === "gate" ? "part project walkthrough" : graded(result?.kind))} ${result ? when(result.at) : ""}`, "subject", null, { capstone: Boolean(node.capstone && result?.kind === "gate") })))))
            .child(tag(mark)))
          .when(expanded && canGoOver, (el) => el.child(div().pb(8).pt(2).child(this.work(t, {
            key: `review:${topic.name}:${node.id}`,
            role: "tutor", topic: topic.name, node: null,
            args: ["tutor", topic.name, "--about", node.id],
            start: "Go over this lesson", short: "Go over this lesson", go: "Go to the tutor", small: true,
          }))));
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
    running = list(running);
    if (!running.length) return null;
    const { title } = this.index();
    const live = new Map(terminals().map((term) => [term.address, term.status]));
    const front = running.filter(speaks);
    const back = running.length - front.length;
    const { subject } = this.index();
    const on = (s) => (s.role === "dean" ? "your whole plan" : s.node ? title(`${s.topic}/${s.node}`) : s.topic ? subject(s.topic) : "");
    return v_flex().gap(2)
      .child(heading("Who is here", t))
      .children(front.map((s) => this.shielded("A session", () => h_flex().h(32).gap(8).items_center()
        .child(sessionStatus(live.get(s.id) ?? s.status, t))
        .child(div().flex_none().font_medium().child(own(ROLES, s.role)))
        .child(div().flex_1().min_w(0).truncate().text_color(t.muted).child(on(s)))
        .child(action(`show-${s.id}`, "Show", t, () => showSession(this.vault, s.id))), t)))
      .when(back > 0, (el) => el.child(line(`${back} preparing material`, t.dim)));
  }

  // Ask the dean, always at the bottom of both tabs.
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
      today.value ? this.shielded("Coming up", () => this.comingUp(today.value, t), t) : null,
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

  // Drawing reads state and changes none of it: what new data or a choice changes is done
  // by `sync`, `tick` and the handlers.
  render() {
    const t = theme();
    const root = () => v_flex().id("opsimath").size_full().min_h(0).bg(t.background).text_color(t.foreground).text_size(13)
      .on_mouse_move((_e, cx) => this.back(cx));
    try {
      const waiting = this.waiting(t);
      if (waiting) return root().child(div().px(16).py(14).child(waiting));
      const channel = Boolean(this.views.today.value?.channel);
      const tab = this.tab();
      const footer = this.shielded("Ask the dean", () => this.footer(t), t);
      return root()
        .when(channel, (el) => el.child(this.tabs(t)))
        .child(tab === "conversation"
          ? this.chatView(t)
          : v_flex().id("opsimath-scroll").flex_1().min_h(0).overflow_y_scrollbar().track_scroll(this.scroll)
            .px(16).py(14).gap(24).children(this.plan(t)))
        .when(Boolean(footer), (el) => el.child(footer));
    } catch (e) {
      return root().child(div().px(16).py(14).child(this.faultLine("The panel", e, t)));
    }
  }
}
