// Drives main.js as Herdr would: clicks, typed text, and opsi answers that come late or
// fail, with stand-ins for the runtime's modules and a fake opsi. The stand-ins accept only
// what the runtime declares in opsimath/gpui-kit.d.ts, fire events with the fields it
// gives, and let time pass timer by timer.
// Run: node surfaces/herdr-app/main.test.mjs
import { test as run, afterEach } from "node:test";
import assert from "node:assert/strict";
import { registerHooks } from "node:module";
import { readFileSync } from "node:fs";
import { OPEN, INSPECT } from "./opsimath/material.js";

// Each test runs with a text box whose set_value and focus fire nothing, and with one whose
// set_value fires "change" and focus fires "focus": the runtime does not say which. Each also
// runs on a panel fresh from opening, and on one already worn in: the hold choices opened,
// their month turned and closed, rows opened and closed, and both tabs shown.
const BOXES = [{ name: "a quiet box", emits: false }, { name: "a box that fires its events", emits: true }];
let box = BOXES[0];
let worn = false;
const test = (name, body) => {
  for (const kind of BOXES) {
    for (const used of [false, true]) {
      run(`${name} [${kind.name}${used ? ", worn in" : ""}]`, () => { box = kind; worn = used; return body(); });
    }
  }
};

// The clock: a fixed afternoon in local time, set again for every panel.
const RealDate = Date;
const START = new RealDate(2026, 10, 24, 15, 0).getTime();
let now = START;
globalThis.Date = class extends RealDate {
  constructor(...args) {
    super(...(args.length ? args : [now]));
  }
  static now() {
    return now;
  }
};
// The app's storage, kept per test run in memory.
const stored = new Map();
Object.defineProperty(globalThis, "localStorage", {
  configurable: true,
  value: { getItem: (key) => stored.get(key) ?? null, setItem: (key, value) => stored.set(key, String(value)) },
});
const at = (hhmm, daysAgo = 0) =>
  new RealDate(2026, 10, 24 - daysAgo, Number(hhmm.slice(0, 2)), Number(hhmm.slice(3, 5))).toISOString();

// The methods of an interface the type file declares, by name, each with its overloads'
// parameters.
// Herdr writes the type file for the runtime installed, so it is not kept with the mod.
const TYPES = (() => {
  try {
    return readFileSync(new URL("./opsimath/gpui-kit.d.ts", import.meta.url), "utf8");
  } catch {
    throw new Error("opsimath/gpui-kit.d.ts is missing: write it with `herdr-app types surfaces/herdr-app/opsimath`");
  }
})();
function declared(name) {
  const start = TYPES.indexOf(`  export interface ${name} `);
  assert.ok(start >= 0, `the type file declares no ${name}`);
  const body = TYPES.slice(start, TYPES.indexOf("\n  }\n", start)).replace(/\/\*[\s\S]*?\*\//g, "").replace(/\/\/.*$/gm, "");
  const split = (params) => {
    const out = [];
    let depth = 0;
    let part = "";
    for (const ch of params) {
      if ("<({[".includes(ch)) depth += 1;
      if (">)}]".includes(ch) && !(ch === ">" && part.endsWith("="))) depth -= 1;
      if (ch === "," && depth === 0) {
        out.push(part);
        part = "";
      } else part += ch;
    }
    return [...out, part].map((p) => p.trim()).filter((p) => p && !p.startsWith("this:"));
  };
  const methods = new Map();
  for (const [, method, params] of body.matchAll(/^ {4}(\w+)(?:<[^(]*?>)?\(([\s\S]*?)\):\s*[^;]*;/gm)) {
    const list = split(params).map((p) => {
      const [, rest, name, optional, type] = /^(\.\.\.)?(\w+)(\?)?:\s*([\s\S]*)$/.exec(p);
      return { name, rest: Boolean(rest), optional: Boolean(optional), type: type.replace(/\s+/g, " ").replace(/,$/, "") };
    });
    methods.set(method, [...(methods.get(method) ?? []), list]);
  }
  return methods;
}
const ELEMENT = declared("NativeElement");
const TEXTAREA = declared("TextareaState");
const CALENDAR = declared("CalendarStateHandle");
const SCROLL = declared("ScrollHandle");
const TEXT_VIEW = new Map([...ELEMENT, ...declared("TextViewElement")]);

const NODE = Symbol("node");
const nodeOf = (el) => (el !== null && (typeof el === "object" || typeof el === "function") ? el[NODE] ?? null : null);
const LENGTH = /^-?\d+(\.\d+)?(px|rem|%)$/;
const ABSOLUTE = /^-?\d+(\.\d+)?(px|rem)$/;
// Whether `value` is what the runtime takes for `type`. Text and numbers are checked, and
// what a child may be; a type this does not know only has to be given.
function fits(value, type) {
  if (type === "unknown") return true;
  if (type.includes("=>")) return typeof value === "function";
  if (type === "string") return typeof value === "string";
  if (type === "number") return Number.isFinite(value);
  if (type === "Length") return Number.isFinite(value) || value === "auto" || LENGTH.test(value);
  if (type === "DefiniteLength") return Number.isFinite(value) || LENGTH.test(value);
  if (type === "AbsoluteLength") return Number.isFinite(value) || ABSOLUTE.test(value);
  if (type === "Color") return typeof value === "string" && /^#[\da-f]{3,8}$/i.test(value);
  if (type === "MouseButton") return ["left", "right", "middle"].includes(value);
  if (type === "Element | Entity | string | number | boolean") return isChild(value);
  if (type.startsWith("Iterable<")) return Boolean(value?.[Symbol.iterator]) && [...value].every(isChild);
  return value !== undefined;
}
const isChild = (value) => nodeOf(value) !== null || typeof value === "string" || typeof value === "boolean" || Number.isFinite(value);
const shown = (value) => (typeof value === "string" ? JSON.stringify(value) : typeof value === "function" ? "function" : String(value));

// A call the type file allows: one of the method's overloads takes these arguments.
function check(where, methods, name, args) {
  const overloads = methods.get(name);
  if (!overloads) throw new TypeError(`${where} has no method ${name}`);
  const takes = (params) => {
    const rest = params.find((p) => p.rest);
    const required = params.filter((p) => !p.optional && !p.rest).length;
    if (args.length < required || (!rest && args.length > params.length)) return false;
    return args.every((arg, i) => {
      const param = params[i] ?? rest;
      return (param.optional && arg === undefined) || fits(arg, param.type);
    });
  };
  const matched = overloads.find(takes);
  if (!matched) {
    throw new TypeError(`${where}.${name}(${args.map(shown).join(", ")}) does not match ${overloads.map((o) => `(${o.map((p) => p.type).join(", ")})`).join(" or ")}`);
  }
  return matched;
}

// An element records what it was given, so a test can read its text and press what has an
// id. Used as a child, it is consumed, and using it again throws, as in the runtime.
function element(kind, arg, methods = ELEMENT) {
  const node = { kind, arg, id: null, children: [], on: {}, button: null, used: false, calls: [] };
  const proxy = new Proxy(node, {
    get(_target, name) {
      if (name === NODE) return node;
      if (typeof name !== "string" || name === "then") return undefined;
      if (!methods.has(name)) throw new TypeError(`an element has no method ${name}`);
      return (...args) => {
        if (node.used) throw new TypeError(`an element used as a child was used again, by ${name}`);
        const params = check("an element", methods, name, args);
        // A style the element takes on hover, press or focus is built now, as the runtime does.
        params.forEach((param, i) => {
          if (!/^\(el: NativeElement\) =>/.test(param.type)) return;
          const styled = args[i](element("style"));
          if (styled !== undefined && !nodeOf(styled)) throw new TypeError(`${name}'s style gave ${shown(styled)}, not an element`);
        });
        const take = (child) => {
          const taken = nodeOf(child);
          if (!taken) return child;
          if (taken.used) throw new TypeError("an element was used as a child twice");
          taken.used = true;
          return child;
        };
        node.calls.push([name, args]);
        if (name === "when") return args[0] ? args[1](proxy) : proxy;
        if (name === "map") return args[0](proxy);
        if (name === "child") node.children.push(take(args[0]));
        if (name === "children") node.children.push(...[...args[0]].map(take));
        if (name === "id") node.id = args[0];
        if (name === "on_mouse_up") node.button = args[0];
        if (name.startsWith("on_")) node.on[name] = args.at(-1);
        return proxy;
      };
    },
  });
  return proxy;
}
function* walk(el) {
  const node = nodeOf(el);
  if (!node) return;
  yield node;
  for (const child of node.children) yield* walk(child);
}
function textOf(el) {
  const node = nodeOf(el);
  if (!node) return typeof el === "string" || typeof el === "number" ? String(el) : "";
  return node.children.map(textOf).filter(Boolean).join(" ");
}
// A stand-in object that has only the methods `methods` declares, each checked.
function declaredOnly(where, methods, impl) {
  return new Proxy(impl, {
    get(target, name) {
      if (typeof name !== "string" || name === "then" || name.startsWith("_")) return target[name];
      if (!methods.has(name)) throw new TypeError(`${where} has no method ${name}`);
      return (...args) => {
        check(where, methods, name, args);
        return target[name](...args);
      };
    },
  });
}

const MODIFIERS = { shift: false, control: false, alt: false, platform: false, function: false };
const NO_TOKENS = [];

// The text box. Typing fires "change" and Enter "submit", with the fields InputEvent has;
// set_value and focus fire theirs only in a box that fires its events, after the call.
function textarea() {
  const state = {
    _text: "",
    _selected: { start: 0, end: 0 },
    _handlers: {},
    value: () => state._text,
    set_value: (next) => {
      state._text = typeof next === "string" ? next : next.text;
      state._selected = { start: state._text.length, end: state._text.length };
      if (box.emits) queueMicrotask(() => state._fire("change", {}));
    },
    on: (event, handler) => {
      assert.ok(["change", "submit", "focus", "blur", "paste_other"].includes(event), event);
      state._handlers[event] = handler;
      return true;
    },
    focus: () => {
      if (box.emits) queueMicrotask(() => state._fire("focus", {}));
    },
    set_selected_range: (range) => {
      assert.ok(Number.isInteger(range?.start) && Number.isInteger(range?.end), "a range of whole offsets");
      assert.ok(range.start >= 0 && range.end <= state._text.length && range.start <= range.end, "a range inside the text");
      state._selected = { ...range };
    },
    selected_range: () => ({ ...state._selected }),
    set_auto_grow: () => {},
    set_rows: () => {},
    set_soft_wrap: () => {},
    content: () => ({ text: state._text, tokens: NO_TOKENS }),
    tokens: () => NO_TOKENS,
    replace: (text) => state._set(text),
    release: () => true,
    _set: (text) => {
      state._text = text;
      state._selected = { start: text.length, end: text.length };
    },
    _fire: (event, payload) => {
      const handler = state._handlers[event];
      if (handler) fire(handler, payload);
    },
  };
  return declaredOnly("a TextareaState", TEXTAREA, state);
}

// A month grid as base gives it: the days of the weeks that hold this month, by day.
function calendar() {
  const day = (d) => `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
  const state = {
    _shown: new RealDate(now),
    _value: null,
    year: () => state._shown.getFullYear(),
    month: () => state._shown.getMonth() + 1,
    today: () => day(new RealDate(now)),
    value: () => state._value,
    set_value: (next) => { state._value = next; },
    next_month: () => { state._shown = new RealDate(state._shown.getFullYear(), state._shown.getMonth() + 1, 1); },
    prev_month: () => { state._shown = new RealDate(state._shown.getFullYear(), state._shown.getMonth() - 1, 1); },
    month_days: () => {
      const first = new RealDate(state._shown.getFullYear(), state._shown.getMonth(), 1);
      const from = new RealDate(first.getFullYear(), first.getMonth(), 1 - ((first.getDay() + 6) % 7));
      const weeks = [];
      for (let w = 0; w < 6; w++) {
        weeks.push(Array.from({ length: 7 }, (_, d) => day(new RealDate(from.getFullYear(), from.getMonth(), from.getDate() + w * 7 + d))));
      }
      return [weeks];
    },
    on: () => true,
    release: () => true,
  };
  return declaredOnly("a CalendarState", CALENDAR, state);
}

// What Herdr gives a mod, for the test that runs now.
let herdr;
let rendering = false;

// A context for one host call: dead once the call returns, as the runtime's is. Spawned
// work and timers get one that lives on.
function context(lasting) {
  let live = true;
  const alive = (what) => {
    if (!live) throw new Error(`${what} on a cx kept past the call that gave it`);
  };
  const cx = {
    notify: () => {
      alive("notify");
      if (rendering) throw new Error("notify while rendering");
      herdr.notified += 1;
    },
    spawn: (body) => {
      alive("spawn");
      Promise.resolve().then(() => body(context(true).cx)).catch((e) => herdr.errors.push(e));
      return {};
    },
    timer: {
      every: (ms, handler) => { alive("timer.every"); return timer(ms, handler, true); },
      after: (ms, handler) => { alive("timer.after"); return timer(ms, handler, false); },
    },
    stop_propagation: () => alive("stop_propagation"),
    propagate: () => alive("propagate"),
  };
  return { cx, end: () => { live = lasting; } };
}
function timer(ms, handler, every) {
  assert.ok(Number.isFinite(ms) && ms >= 0, `a timer of ${ms} ms`);
  const made = { ms, handler, every, live: true, due: now + ms };
  herdr.timers.push(made);
  return { cancel: () => { made.live = false; } };
}
// Runs a handler as the runtime does: in a call of its own, with a cx for that call.
function fire(handler, ...args) {
  const call = context(false);
  try {
    return handler(...args, call.cx);
  } finally {
    call.end();
  }
}

const THEME = Object.fromEntries([
  "background", "surface", "canvas", "chrome", "popover", "raised", "hover", "selected", "border", "input", "foreground",
  "muted", "dim", "accent", "accent_foreground", "solid", "solid_foreground", "selection", "working", "blocked", "done",
  "idle", "unknown", ...Array.from({ length: 16 }, (_, i) => `ansi${i}`),
].map((name, i) => [name, `#${(0x101010 + i * 0x070503).toString(16).slice(-6)}`]));

globalThis.stand = {
  kit: {
    View: class {},
    div: (...args) => { assert.equal(args.length, 0); return element("div"); },
    svg: (path) => { assert.equal(typeof path, "string"); return element("svg", path); },
  },
  base: {
    v_flex: (...args) => { assert.equal(args.length, 0); return element("v_flex"); },
    h_flex: (...args) => { assert.equal(args.length, 0); return element("h_flex"); },
    ScrollHandle: {
      new: () => declaredOnly("a ScrollHandle", SCROLL, { scroll_to_item: () => { herdr.scrolled += 1; }, release: () => true }),
    },
    TextareaState: {
      new: (options) => {
        assert.ok(options === undefined || Object.keys(options).every((k) => ["placeholder", "value", "rows"].includes(k)), "TextareaState options");
        assert.ok(options?.placeholder === undefined || typeof options.placeholder === "string");
        return textarea();
      },
    },
    Textarea: { new: (state) => element("textarea", state) },
    CalendarState: { new: () => calendar() },
    Button: {
      new: (id) => {
        assert.ok(typeof id === "string" || Number.isFinite(id));
        const button = element("button");
        nodeOf(button).id = id;
        return button;
      },
    },
    // Its text is its one child, so a test reads it as it reads any other.
    TextView: {
      markdown: (id, text) => {
        assert.equal(typeof id, "string");
        assert.equal(typeof text, "string");
        const view = element("markdown", text, TEXT_VIEW);
        nodeOf(view).id = id;
        nodeOf(view).children.push(text);
        return view;
      },
    },
  },
  herdr: {
    props: () => ({ vault: herdr.vault ?? "/vault" }),
    exec: (program, args, options) => {
      assert.equal(typeof program, "string");
      assert.ok(Array.isArray(args) && args.every((a) => typeof a === "string"), `exec arguments are text: ${args}`);
      if (options !== undefined) {
        assert.ok(Object.keys(options).every((k) => ["cwd", "on", "timeout"].includes(k)), Object.keys(options).join());
        assert.ok(options.timeout === undefined || (Number.isFinite(options.timeout) && options.timeout <= 600000));
      }
      return herdr.exec(program, args, options);
    },
    watchFolder: (folder) => {
      assert.equal(typeof folder, "string");
      const watch = herdr.folders.has(folder)
        ? new Promise((resolve) => { herdr.watches[folder] = resolve; })
        : Promise.reject(new Error(`no such folder: ${folder}`));
      return Object.assign(watch, { cancel: () => {} });
    },
    terminals: () => herdr.terminals.map((t) => ({ ...t })),
    theme: () => ({ ...(herdr.theme ?? THEME) }),
    settings: () => ({}),
    notify: (note) => {
      assert.equal(typeof note.title, "string");
      assert.ok(note.body === undefined || typeof note.body === "string");
      herdr.notes.push(note);
      return "note";
    },
    home: () => "/home/learner",
    pickFiles: (options) => {
      assert.ok(options === undefined || Object.keys(options).every((k) => ["prompt", "multiple"].includes(k)), "pickFiles options");
      herdr.picks += 1;
      return herdr.pick();
    },
    window: () => ({ platform: herdr.platform, titlebar: "system", buttons: false, maximized: false, fullscreen: false, ...herdr.window }),
  },
};
const named = (from, names) => `data:text/javascript,${names.map((n) => `export const ${n} = globalThis.stand.${from}.${n};`).join("")}`;
const STANDS = {
  "gpui-kit": named("kit", ["View", "div", "svg"]),
  "gpui-base": named("base", ["v_flex", "h_flex", "ScrollHandle", "TextareaState", "Textarea", "CalendarState", "TextView", "Button"]),
  herdr: named("herdr", ["props", "exec", "watchFolder", "terminals", "theme", "settings", "notify", "home", "window", "pickFiles"]),
};
registerHooks({
  resolve: (specifier, context, next) => (STANDS[specifier] ? { url: STANDS[specifier], shortCircuit: true } : next(specifier, context)),
});
const { default: Opsimath } = await import("./opsimath/main.js");

const later = () => new Promise((done) => setImmediate(done));
async function flush() {
  for (let i = 0; i < 20; i++) await later();
}

// An answer opsi has not given yet: the test gives it.
function deferred() {
  let give;
  const promise = new Promise((resolve) => { give = resolve; });
  return { promise, give: (value) => give(value) };
}
const json = (value) => ({ code: 0, stdout: JSON.stringify(value), stderr: "" });
const refused = (stderr) => ({ code: 1, stdout: "", stderr });

const session = (id, role, run, extra = {}) =>
  ({ id, name: `opsi-${role}`, role, topic: null, node: null, started: run, run, status: "idle", question: null, ...extra });
const say = (id, s, ts, extra = {}) =>
  ({ id, ts, session: s.id, role: s.role, kind: "say", text: "…", run: s.run, topic: s.topic, node: s.node, ...extra });
const today = (extra = {}) => ({
  channel: true, agenda: [], focus: [], results: [], titles: {}, topic_titles: {}, upcoming: [], appeals: [],
  budget_minutes: 60, minutes_done: 0, new_today: 0, ...extra,
});
const rustMap = [{ name: "rust", title: "Rust", percent: 20, modules: [{ id: "m1", title: "Basics", nodes: [{ id: "r1", title: "Ownership", level: 2, unlocked: true }] }] }];

// Where an element is, for the bounds a pointer event carries: the chat's view at the top
// of the window, its content placed `away` pixels above the end.
const box2 = (x, y, width, height) => ({ x, y, width, height });

// What `opsi config show` gives by default: the limits on attached files.
const LIMITS = { attachments: { max_files: 8, max_mb: 20 } };

// The machine's own programs, run by the panel through exec: the shell finds what dropped
// paths are, and opens a message's file. `disk` says what is at a dropped path, a file's
// size or "folder", "missing" or "other", a file of 1000 bytes by default; `inspecting`, a
// promise the look at dropped paths waits for. `opening` gives the status the step that
// opens a file ends with, by the file's path, 0 by default, when the opener opens it.
async function machine(program, args) {
  const ok = (stdout) => ({ code: 0, stdout, stderr: "" });
  if (program !== "sh") return ok("");
  assert.equal(args[0], "-c");
  if (args[1] === OPEN) {
    const [vault, id, name, opener] = args.slice(3);
    const path = `${vault}/.opsimath/attachments/${id}/${name}`;
    const code = herdr.opening[path] ?? 0;
    if (code === 0) herdr.runs.push([opener, path]);
    return { code, stdout: "", stderr: "" };
  }
  assert.equal(args[1], INSPECT);
  const paths = args.slice(3);
  const answer = await herdr.inspecting;
  if (answer) return answer;
  return ok(paths.map((path) => {
    const found = herdr.disk[path] ?? 1000;
    return typeof found === "number" ? `file ${found}` : found;
  }).join("\n") + "\n");
}

// A panel on a fake vault. `opsi` holds what each view answers, and `answer` what start,
// tell and reply do, by command. `folders` are the folders that exist.
async function open({ sessions = [], messages = [], past = [], plan = today(), map = rustMap, answer = {},
  folders = ["/vault", "/vault/.opsimath"], active = true, theme = null, vault = null, config = LIMITS, disk = {}, opening = {},
  platform = "linux" } = {}) {
  stored.clear();
  now = START;
  herdr = {
    theme,
    vault,
    calls: [], options: [], watches: {}, folders: new Set(folders), terminals: [], window: { active }, notes: [], scrolled: 0, platform,
    timers: [], notified: 0, errors: [], picks: 0, pick: async () => null, inspecting: null,
    opsi: { today: plan, map, sessions, messages, past, config },
    answer, disk, opening, runs: [],
  };
  herdr.exec = async (program, args, options) => {
    if (program !== "opsi") {
      herdr.runs.push([program, ...args]);
      return machine(program, args);
    }
    const rest = args.slice(2);
    herdr.calls.push(rest);
    herdr.options.push(options);
    const [command] = rest;
    if (answer[command]) return answer[command](rest);
    if (command === "sessions") return json(rest.includes("--past") ? herdr.opsi.past : herdr.opsi.sessions);
    if (command in herdr.opsi) return json(herdr.opsi[command]);
    if (command === "resources") return json([]);
    return refused(`error: no answer for ${command} in this test`);
  };
  const view = new Opsimath();
  panels.push(view);
  const started = context(true);
  view.init({}, started.cx);
  await flush();
  const draw = () => {
    rendering = true;
    try {
      const root = view.render();
      nodeOf(root).used = true;
      return root;
    } finally {
      rendering = false;
    }
  };
  const nodes = () => [...walk(draw())];
  const panel = {
    view, herdr, cx: started.cx,
    render: draw,
    text: () => textOf(draw()),
    find(id) {
      const found = nodes().find((node) => node.id === id || (id instanceof RegExp && id.test(node.id ?? "")));
      assert.ok(found, `nothing with id ${id} is drawn`);
      return found;
    },
    drawn: (id) => nodes().find((node) => node.id === id) ?? null,
    async click(id) {
      fire(panel.find(id).on.on_click, { click_count: 1, modifiers: MODIFIERS });
      await flush();
    },
    // Shows a tab, unless it shows already.
    async show(tab) {
      const drawn = panel.drawn(`tab-${tab}`);
      if (drawn?.on.on_click) fire(drawn.on.on_click, { click_count: 1, modifiers: MODIFIERS });
      await flush();
    },
    // The learner typing: the box's text changes and it fires "change".
    async type(text) {
      view.box._set(text);
      view.box._fire("change", {});
      await flush();
    },
    async enter() {
      view.box._fire("submit", { shift: false });
      await flush();
    },
    // Files dropped from outside the app on whatever takes them.
    async drop(paths) {
      const target = nodes().find((node) => node.on.on_drop);
      assert.ok(target, "something takes dropped files");
      fire(target.on.on_drop, { paths });
      await flush();
    },
    takesDrops: () => nodes().some((node) => node.on.on_drop),
    // The programs other than opsi the panel ran, and the opener's.
    opened: () => herdr.runs.filter(([program]) => ["xdg-open", "open", "explorer"].includes(program)).map(([, path]) => path),
    // What opsi lists now, and the file changes that tell the panel.
    async change(views, files = ["/vault/.opsimath/sessions.json"]) {
      Object.assign(herdr.opsi, views);
      herdr.watches["/vault/.opsimath"]?.(files);
      await flush();
    },
    // A layout that gives `id` this size.
    sized(id, height) {
      const found = panel.drawn(id);
      if (found?.on.on_size_change) fire(found.on.on_size_change, { width: 600, height });
    },
    // The pointer over the chat, scrolled `away` pixels up from the end of content of this
    // height: a wheel turn, then a move, each reaching the content first and the chat after.
    async scroll({ viewport, content, away }) {
      const bounds = { "chat-content": box2(0, viewport + away - content, 600, content), chat: box2(0, 0, 600, viewport) };
      const position = { x: 300, y: viewport / 2 };
      for (const id of ["chat-content", "chat"]) {
        const found = panel.find(id);
        const local = { x: position.x - bounds[id].x, y: position.y - bounds[id].y };
        fire(found.on.on_scroll_wheel, { delta: { x: 0, y: 0 }, touch_phase: "moved", position, local_position: local, bounds: bounds[id], modifiers: MODIFIERS });
      }
      for (const id of ["chat-content", "chat"]) {
        const found = panel.find(id);
        const local = { x: position.x - bounds[id].x, y: position.y - bounds[id].y };
        fire(found.on.on_mouse_move, { position, local_position: local, bounds: bounds[id], modifiers: MODIFIERS });
      }
      await flush();
    },
    // The pointer moving over the panel.
    async point() {
      for (const node of nodes().filter((n) => n.on.on_mouse_move && n.id === "opsimath")) {
        fire(node.on.on_mouse_move, { position: { x: 1, y: 1 }, local_position: { x: 1, y: 1 }, bounds: box2(0, 0, 600, 800), modifiers: MODIFIERS });
      }
      await flush();
    },
    // Lets `ms` pass, running each timer as it falls due, in order.
    async pass(ms) {
      const until = now + ms;
      for (;;) {
        const due = herdr.timers.filter((t) => t.live && t.due <= until).sort((a, b) => a.due - b.due)[0];
        if (!due) break;
        now = due.due;
        if (due.every) due.due += due.ms;
        else due.live = false;
        fire(due.handler);
        await flush();
      }
      now = until;
      await flush();
    },
    ticking: () => herdr.timers.filter((t) => t.live && t.ms <= 1000).length,
    // The machine asleep for `ms`: the clock moves on and every timer waits as long.
    sleep(ms) {
      now += ms;
      for (const t of herdr.timers) t.due += ms;
    },
    told: () => herdr.calls.filter(([command]) => command === "tell" || command === "reply"),
    // Presses `id` if it is drawn; whether it was.
    async press(id) {
      const found = panel.drawn(id);
      if (!found?.on.on_click) return false;
      fire(found.on.on_click, { click_count: 1, modifiers: MODIFIERS });
      await flush();
      return true;
    },
  };
  if (worn) await wearIn(panel);
  return panel;
}

// The panels a test opened, to check after it, and the methods a test stood in for on one.
const panels = [];
const replaced = [];
function replace(view, name, method) {
  replaced.push([view, name]);
  view[name] = method;
}

// Uses the parts of the panel that change only how it looks, and leaves each as it was:
// both tabs, the hold choices of a subject and of a lesson with their month, and the rows
// and lists that open and close.
async function wearIn(p) {
  const tab = p.view.tab();
  await p.show(tab === "plan" ? "conversation" : "plan");
  await p.show("plan");
  if (await p.press("subject:rust")) {
    if (await p.press("hold-rust:subject")) {
      await p.press("hold-rust:subject-pick");
      await p.press("month-next");
      await p.press("month-prev");
      await p.press("hold-rust:subject-pick");
      await p.press("hold-rust:subject");
    }
    await p.press("subject:rust");
  }
  for (const node of [...walk(p.render())].filter((n) => /^hold-[^:]*:card$/.test(n.id ?? ""))) {
    await p.press(node.id);
    await p.press(node.id);
  }
  for (const id of ["coming-up", "done-today", "beyond"]) if (await p.press(id)) await p.press(id);
  await p.show(tab);
}

// A task the panel spawned that threw is a fault, whatever the test checked. So is a
// property that hides one of the panel's methods.
afterEach(() => {
  for (const [view, name] of replaced.splice(0)) delete view[name];
  const hiding = panels.splice(0).flatMap((view) => Object.keys(view).filter((key) => typeof Opsimath.prototype[key] === "function"));
  const errors = herdr?.errors.splice(0) ?? [];
  assert.deepEqual(errors, []);
  assert.deepEqual(hiding, [], "properties hide methods");
});

// The names a class's source sets on `this`: by assignment, by Object.assign of an object
// written there, and by Object.assign of a method's parameter, from the objects written at
// that method's calls. Spread objects are followed when they are written in the same method.
// A name it cannot work out is "?", so a new way of setting one cannot slip by.
function propertiesSet(source) {
  const set = new Set([...source.matchAll(/\bthis\.(\w+)\s*(?:=(?!=)|\?\?=|\|\|=|&&=|\+=|-=|\+\+|--)/g)].map((m) => m[1]));
  // The keys of the object written at the start of `text`, at its own level only; null when
  // no object is written there. A spread adds nothing; an entry it cannot read is "?".
  const keys = (text) => {
    const start = text.search(/\S/);
    if (text[start] !== "{") return null;
    const found = [];
    const entry = (token) => {
      const written = token.trim();
      if (!written || written.startsWith("...")) return;
      found.push(/^(\w+)\s*(:|$)/.exec(written)?.[1] ?? "?");
    };
    let depth = 0;
    let token = "";
    for (const ch of text.slice(start)) {
      if ("{[(".includes(ch)) {
        depth += 1;
        if (depth === 1) continue;
      }
      if ("}])".includes(ch)) {
        depth -= 1;
        if (depth === 0) {
          entry(token);
          return found;
        }
      }
      if (depth !== 1) continue;
      if (ch === ",") {
        entry(token);
        token = "";
      } else token += ch;
    }
    return null;
  };
  const methodAt = (index) => [...source.slice(0, index).matchAll(/^ {2}(?:async )?(\w+)\(([^)]*)\)\s*\{/gm)].at(-1);
  for (const match of source.matchAll(/Object\.assign\(this,\s*([^;]*)\);/g)) {
    const given = match[1].trim();
    if (given.startsWith("{")) {
      (keys(given) ?? ["?"]).forEach((key) => set.add(key));
      continue;
    }
    const method = methodAt(match.index);
    const params = method?.[2].split(",").map((p) => p.trim().split(/\s*=/)[0]) ?? [];
    if (!method || !params.includes(given)) {
      set.add("?");
      continue;
    }
    const position = params.indexOf(given);
    const calls = [...source.matchAll(new RegExp(`this\\.${method[1]}\\(([^;]*)`, "g"))];
    if (!calls.length) set.add("?");
    for (const [, args] of calls) {
      const literal = position === 0 ? keys(args) : null;
      (literal ?? ["?"]).forEach((key) => set.add(key));
    }
  }
  return set;
}

test("the scan for properties finds them however they are set", () => {
  const source = `class A {
  m(sizes, cx) {
    Object.assign(this, sizes);
  }
  n(cx) {
    this.m({ away: 1, viewport }, cx);
    this.plain = 1;
    this.left ??= 2;
    Object.assign(this, { below: 3, shown });
    this.m({ ...rest, view: 4 }, cx);
    this.m({ below: { key, height: { px: 1 } }, after: 5 }, cx);
  }
  o(other) {
    Object.assign(this, made);
  }
}`;
  assert.deepEqual([...propertiesSet(source)].sort(), ["?", "after", "away", "below", "left", "plain", "shown", "view", "viewport"]);
});

test("no name is both a method of the panel and a property it sets", () => {
  const source = readFileSync(new URL("./opsimath/main.js", import.meta.url), "utf8");
  const methods = new Set(Object.getOwnPropertyNames(Opsimath.prototype));
  const set = propertiesSet(source);
  assert.ok(set.size > 20, "the scan finds the panel's properties");
  assert.ok(["away", "viewport", "below"].every((name) => set.has(name)), "including those set through Object.assign");
  assert.ok(!set.has("?"), "every property set can be named");
  assert.deepEqual([...set].filter((name) => methods.has(name)), []);
});

test("no method of the panel is defined twice, so none hides another", () => {
  const source = readFileSync(new URL("./opsimath/main.js", import.meta.url), "utf8");
  const names = [...source.matchAll(/^ {2}(?:async )?(\w+)\([^)]*\)\s*\{/gm)].map((m) => m[1]);
  assert.ok(names.length > 50, "the scan finds the panel's methods");
  assert.deepEqual(names.filter((name, i) => names.indexOf(name) !== i), []);
});

test("the element stand-in builds hover and the like, so what they do is checked", () => {
  assert.throws(() => globalThis.stand.kit.div().hover((el) => el.no_such_method()), /no method no_such_method/);
  assert.throws(() => globalThis.stand.kit.div().hover((el) => el.bg("rgb(0,0,0)")), /does not match/);
  assert.throws(() => globalThis.stand.kit.div().hover(() => "red"), /not an element/);
});

const dean = session("t1", "dean", at("14:00"));
const tutor = session("t2", "tutor", at("14:10"), { topic: "rust", node: "r1" });
const opened = (id, role, hhmm) => json({ id, role, started: true, run: at(hhmm) });

// A tell names its run.

test("a tell carries the run the box is held to", async () => {
  const p = await open({ sessions: [dean], answer: { tell: () => json({ delivered: true, reason: null }) } });
  await p.show("conversation");
  await p.type("hello");
  await p.enter();
  const [args] = p.told();
  assert.deepEqual(args.slice(0, 3), ["tell", "--run", dean.run]);
  assert.deepEqual(args.slice(-3), ["--", "t1", "hello"]);
});

test("a send waits for opsi past its --wait and the 18 s opsi takes beyond it", async () => {
  const p = await open({ sessions: [tutor], answer: { tell: () => json({ delivered: true }) } });
  await p.type("hello");
  await p.enter();
  const at = p.herdr.calls.findIndex(([command]) => command === "tell");
  const args = p.herdr.calls[at];
  const wait = Number(args[args.indexOf("--wait") + 1]);
  assert.ok(p.herdr.options[at].timeout > (wait + 18) * 1000, `${p.herdr.options[at].timeout} ms for --wait ${wait}`);
});

test("an opsi that does not know --run is reported as too old, and nothing goes without it", async () => {
  const p = await open({ sessions: [dean], answer: { tell: () => refused("error: unexpected argument '--run' found") } });
  await p.show("conversation");
  await p.type("hello");
  await p.enter();
  assert.equal(p.told().length, 1);
  assert.match(p.text(), /opsi is too old for this panel/);
  assert.equal(p.view.box.value(), "hello");
});

test("a tell opsi refuses because its run has ended keeps the text, says why, and the box closes", async () => {
  const p = await open({ sessions: [tutor], messages: [say("m1", tutor, at("14:20"))],
    answer: { tell: () => {
      p.herdr.opsi.sessions = [];
      return { code: 1, stdout: JSON.stringify({ delivered: false, reason: "the tutor has closed" }), stderr: "" };
    } } });
  await p.type("still there?");
  await p.enter();
  assert.match(p.text(), /Not delivered to the tutor: the tutor has closed\. Your message is still in the box\./);
  assert.equal(p.view.box.value(), "still there?");
  assert.match(p.text(), /To the tutor · closed/, "who is open is read again");
});

test("sessions are read again when opsi writes who is open", async () => {
  const p = await open({ sessions: [dean] });
  const before = p.herdr.calls.length;
  await p.change({ sessions: [dean, tutor] });
  assert.ok(p.herdr.calls.slice(before).some(([command, flag]) => command === "sessions" && flag !== "--past"));
  assert.ok(p.view.speakers().some((s) => s.id === "t2"));
});

test("a change to who is open reads past runs again, also when messages changed with it", async () => {
  const p = await open({ sessions: [tutor] });
  const before = p.herdr.calls.length;
  await p.change({ sessions: [], past: [{ id: "t2", role: "tutor", run: tutor.run, closed: at("14:50") }] },
    ["/vault/.opsimath/messages.jsonl", "/vault/.opsimath/sessions.json"]);
  assert.ok(p.herdr.calls.slice(before).some(([command, flag]) => command === "sessions" && flag === "--past"));
});

// Nothing but the learner moves typed text.

const lessonDay = (nodes = ["rust/r1"]) => today({
  agenda: [{ kind: "gate", nodes, topic: "rust", status: "done", minutes: 20 }],
  results: nodes.map((node) => ({ kind: "gate", node, at: at("13:00"), passed: false, appealable: true, session: "t3" })),
  titles: { "rust/r1": "Ownership", "rust/r2": "Borrowing" }, topic_titles: { rust: "Rust" },
});

test("a dean that opens after Ask the dean leaves text typed meanwhile with whom it was typed for", async () => {
  const start = deferred();
  const p = await open({ sessions: [tutor], answer: { start: () => start.promise, tell: () => json({ delivered: true }) } });
  await p.click("start-ask-dean");
  await p.type("my answer to the tutor");
  p.herdr.opsi.sessions = [tutor, session("t1", "dean", at("15:00"))];
  start.give(opened("t1", "dean", "15:00"));
  await flush();
  assert.equal(p.view.box.value(), "my answer to the tutor");
  assert.equal(p.view.failed["ask-dean"], undefined, "the start worked");
  await p.enter();
  assert.deepEqual(p.told()[0].slice(-3), ["--", "t2", "my answer to the tutor"]);
});

test("a dean that opens for an appeal the learner has since cleared does not take what they type next", async () => {
  const start = deferred();
  const p = await open({ sessions: [tutor], plan: lessonDay(), answer: { start: () => start.promise, tell: () => json({ delivered: true }) } });
  await p.show("plan");
  await p.click(/^appeal-done-/);
  assert.match(p.view.box.value(), /^I want to appeal/);
  await p.type("");
  await p.type("back to the lesson");
  p.herdr.opsi.sessions = [tutor, session("t1", "dean", at("15:00"))];
  start.give(opened("t1", "dean", "15:00"));
  await flush();
  assert.equal(p.view.failed.appeal, undefined, "the start worked");
  await p.enter();
  assert.deepEqual(p.told()[0].slice(-3), ["--", "t2", "back to the lesson"]);
});

test("a button that goes to an open session leaves text written for another where it was", async () => {
  const p = await open({ sessions: [dean, tutor], messages: [say("m1", tutor, at("14:20"))], answer: { tell: () => json({ delivered: true }) } });
  await p.type("for the tutor");
  await p.click("go-ask-dean");
  assert.equal(p.view.box.value(), "for the tutor");
  assert.match(p.text(), /Your message to the tutor is still in the box\. Send it or clear it/);
  await p.enter();
  assert.deepEqual(p.told()[0].slice(-3), ["--", "t2", "for the tutor"]);
});

test("Ask the dean takes text out of a closed box to the dean that is open", async () => {
  const p = await open({ sessions: [dean, tutor], messages: [say("m1", tutor, at("14:20"))], answer: { tell: () => json({ delivered: true }) } });
  await p.type("one more thing");
  await p.change({ sessions: [dean] });
  assert.match(p.text(), /To the tutor · closed\. Your message stays here: clear the box, or ask the dean\./);
  await p.click("go-ask-dean");
  assert.equal(p.view.box.value(), "one more thing");
  assert.doesNotMatch(p.text(), /Send it/);
  await p.enter();
  assert.deepEqual(p.told()[0].slice(-3), ["--", "t1", "one more thing"]);
});

test("Ask the dean takes text out of a closed box to the dean it starts", async () => {
  const start = deferred();
  const p = await open({ sessions: [tutor], messages: [say("m1", tutor, at("14:20"))],
    answer: { start: () => start.promise, tell: () => json({ delivered: true }) } });
  await p.type("one more thing");
  await p.change({ sessions: [] });
  await p.click("start-ask-dean");
  assert.match(p.text(), /To the dean · starting/);
  p.herdr.opsi.sessions = [session("t1", "dean", at("15:00"))];
  start.give(opened("t1", "dean", "15:00"));
  await flush();
  await p.enter();
  assert.deepEqual(p.told()[0].slice(-3), ["--", "t1", "one more thing"]);
});

test("the words under a box whose session closed never ask to send it there", async () => {
  const examiner = session("t3", "examiner", at("14:30"), { topic: "rust" });
  const p = await open({ sessions: [examiner, tutor], plan: lessonDay(), messages: [say("m1", tutor, at("14:40"))] });
  await p.type("for the tutor");
  await p.change({ sessions: [examiner] });
  await p.show("plan");
  await p.click(/^appeal-done-/);
  const said = p.text().match(/Your message to the tutor[^]*?(?=Lost, or|$)/)?.[0] ?? "";
  assert.match(said, /Clear it, or ask the dean/);
  assert.doesNotMatch(said, /Send it/);
});

// After a send.

test("words added while a send is on its way stay in the box, held to the same session", async () => {
  const tell = deferred();
  const p = await open({ sessions: [tutor], answer: { tell: () => tell.promise } });
  await p.type("first");
  await p.enter();
  await p.type("first\nand a second thought");
  tell.give(json({ delivered: true, reason: null }));
  await flush();
  assert.equal(p.view.box.value(), "and a second thought");
  assert.equal(p.view.pin?.id, "t2");
});

test("a recipient chosen while a send is on its way stays", async () => {
  const tell = deferred();
  const p = await open({ sessions: [dean, tutor], messages: [say("m1", tutor, at("14:20"))], answer: { tell: () => tell.promise } });
  await p.type("to the tutor");
  await p.enter();
  await p.type("");
  await p.click("to-t1");
  await p.type("to the dean");
  tell.give(json({ delivered: true, reason: null }));
  await flush();
  assert.equal(p.view.box.value(), "to the dean");
  assert.equal(p.view.pin?.id, "t1");
});

test("a finished send leaves text held to another session, though it begins with the same words", async () => {
  const tell = deferred();
  const p = await open({ sessions: [dean, tutor], messages: [say("m1", tutor, at("14:20"))], answer: { tell: () => tell.promise } });
  await p.type("yes");
  await p.enter();
  await p.type("");
  await p.click("to-t1");
  await p.type("yes please, and the plan too");
  tell.give(json({ delivered: true, reason: null }));
  await flush();
  assert.equal(p.view.box.value(), "yes please, and the plan too");
  assert.equal(p.view.pin?.id, "t1");
});

test("text the learner moves to another session while it is being sent stays", async () => {
  const tell = deferred();
  const p = await open({ sessions: [dean, tutor], messages: [say("m1", tutor, at("14:20"))], answer: { tell: () => tell.promise } });
  await p.type("hello");
  await p.enter();
  await p.click("to-t1");
  tell.give(json({ delivered: true, reason: null }));
  await flush();
  assert.equal(p.view.box.value(), "hello");
  assert.equal(p.view.pin?.id, "t1");
});

test("a refusal is shown against the message and session it refused", async () => {
  const tell = deferred();
  const p = await open({ sessions: [dean, tutor], messages: [say("m1", tutor, at("14:20"))], answer: { tell: () => tell.promise } });
  await p.type("to the tutor");
  await p.enter();
  assert.match(p.text(), /Sending to the tutor/);
  await p.type("");
  await p.click("to-t1");
  await p.type("to the dean");
  tell.give(json({ delivered: false, reason: "the tutor is still working" }));
  await flush();
  assert.match(p.text(), /Not delivered to the tutor: the tutor is still working/);
  assert.equal(p.view.box.value(), "to the dean");
});

// Starting a session.

test("a start from an opsi too old says so under its button, and does not go to the conversation", async () => {
  const plan = today({ agenda: [{ kind: "lesson", nodes: ["rust/r2"], topic: "rust", status: "today", minutes: 30, start: ["tutor", "rust", "r2"] }] });
  const p = await open({ plan, answer: { start: () => json({ id: "t2", role: "tutor", started: true }) } });
  await p.click("start-step:tutor rust r2");
  assert.match(p.text(), /Could not start: opsi is too old for this panel/);
  assert.equal(p.view.pick, null, "the box was not turned to it");
  assert.notEqual(p.view.chosen?.tab, "conversation");
  p.herdr.opsi.sessions = [session("t2", "tutor", at("15:00"), { topic: "rust", node: "r2" })];
  p.view.refresh(p.cx);
  await flush();
  await p.show("plan");
  assert.match(p.text(), /Could not start: opsi is too old for this panel/, "also once the session is listed");
});

// A box waiting for a session to open.

test("a box waiting for a dean is held only by the run opsi start gave, and stops waiting", async () => {
  const start = deferred();
  const p = await open({ plan: lessonDay(), answer: { start: () => start.promise, tell: () => json({ delivered: true }) } });
  await p.click(/^appeal-done-/);
  p.herdr.opsi.sessions = [session("t1", "tutor", at("15:00"))];
  start.give(opened("t1", "dean", "15:00"));
  await flush();
  await p.change({});
  assert.match(p.text(), /To the dean/);
  await p.enter();
  assert.equal(p.told().length, 0, "the tutor that has the id is not the dean");
  await p.pass(29000);
  assert.match(p.text(), /To the dean · starting/, "still waiting before its time is up");
  await p.pass(1000);
  assert.match(p.text(), /To the dean · did not open/);
  assert.match(p.view.box.value(), /^I want to appeal/);
});

test("a box waiting for a dean writes to it once opsi lists the run opsi start gave", async () => {
  const start = deferred();
  const p = await open({ plan: lessonDay(), answer: { start: () => start.promise, tell: () => json({ delivered: true }) } });
  await p.click(/^appeal-done-/);
  const opening = session("t1", "dean", "2026-11-24T15:00:00+00:00");
  p.herdr.opsi.sessions = [opening];
  start.give(json({ id: "t1", role: "dean", started: true, run: opening.run }));
  await flush();
  await p.enter();
  assert.deepEqual(p.told()[0].slice(0, 3), ["tell", "--run", opening.run]);
});

test("an opsi start that gives no run is too old, and the box stops waiting", async () => {
  const p = await open({ plan: lessonDay(), answer: { start: () => json({ id: "t1", role: "dean", started: true }) } });
  p.herdr.opsi.sessions = [session("t1", "dean", at("15:00"))];
  await p.click(/^appeal-done-/);
  assert.match(p.text(), /To the dean · did not open: opsi is too old for this panel/);
  await p.enter();
  assert.equal(p.told().length, 0);
});

test("a start that fails stops the wait and keeps the text", async () => {
  const p = await open({ plan: lessonDay(), answer: { start: () => refused("error: no agent is installed") } });
  await p.click(/^appeal-done-/);
  assert.match(p.text(), /did not open: no agent is installed/i);
  assert.match(p.view.box.value(), /^I want to appeal/);
  await p.enter();
  assert.equal(p.told().length, 0);
});

// The way of sending.

test("text goes as the answer to the question open when it is sent, and the line says so first", async () => {
  const p = await open({ sessions: [tutor], messages: [say("m1", tutor, at("14:20"))], answer: { reply: () => json({ delivered: true }) } });
  await p.type("x");
  assert.doesNotMatch(p.text(), /answering/);
  const asking = { ...tutor, question: "q1" };
  await p.change({ sessions: [asking], messages: [say("m1", tutor, at("14:20")), say("q1", tutor, at("14:30"), { kind: "ask", state: "open" })] },
    ["/vault/.opsimath/messages.jsonl"]);
  assert.match(p.text(), /answering the question above/);
  await p.enter();
  assert.deepEqual(p.told()[0].slice(0, 2), ["reply", "--wait"]);
  assert.deepEqual(p.told()[0].slice(-3), ["--", "q1", "x"]);
});

test("a question answered elsewhere while the learner types makes the text a tell", async () => {
  const asking = { ...tutor, question: "q1" };
  const p = await open({ sessions: [asking], messages: [say("q1", tutor, at("14:30"), { kind: "ask", state: "open" })],
    answer: { tell: () => json({ delivered: true }) } });
  await p.type("x");
  assert.match(p.text(), /answering the question above/);
  await p.change({ sessions: [tutor] });
  assert.doesNotMatch(p.text(), /answering/);
  await p.enter();
  assert.equal(p.told()[0][0], "tell");
});

const examining = () => session("t3", "examiner", at("14:30"), { question: "q5", topic: "rust" });

test("an appeal goes as a tell to the examiner, though it has a question open", async () => {
  const examiner = examining();
  const p = await open({ sessions: [examiner], plan: lessonDay(), messages: [say("q5", examiner, at("14:40"), { kind: "ask", state: "open" })],
    answer: { tell: () => json({ delivered: true }) } });
  await p.show("plan");
  await p.click(/^appeal-done-/);
  assert.doesNotMatch(p.text(), /answering/);
  await p.enter();
  assert.deepEqual(p.told()[0].slice(0, 3), ["tell", "--run", examiner.run]);
  assert.equal(p.told()[0].at(-2), "t3");
});

test("an appeal the learner writes over with an answer goes as the answer", async () => {
  const examiner = examining();
  const p = await open({ sessions: [examiner], plan: lessonDay(), messages: [say("q5", examiner, at("14:40"), { kind: "ask", state: "open" })],
    answer: { reply: () => json({ delivered: true }) } });
  await p.show("plan");
  await p.click(/^appeal-done-/);
  await p.type("B, the second arm");
  assert.match(p.text(), /answering the question above/);
  await p.enter();
  assert.deepEqual(p.told()[0].slice(-3), ["--", "q5", "B, the second arm"]);
});

// What the pane shows.

test("the Next card shows when the box holds text for a session that has ended", async () => {
  const p = await open({ sessions: [tutor], messages: [say("m1", tutor, at("14:20"))],
    plan: today({ agenda: [{ kind: "lesson", nodes: ["rust/r2"], topic: "rust", status: "today", minutes: 30, start: ["tutor", "rust", "r2"] }] }) });
  await p.type("one last thing");
  Object.assign(p.herdr.opsi, { sessions: [], past: [{ id: "t2", role: "tutor", run: tutor.run, closed: at("14:50") }] });
  p.view.refresh(p.cx);
  await flush();
  assert.match(p.text(), /To the tutor · closed/);
  assert.match(p.text(), /Open the plan/);
});

test("an opened closed row shows how it ended", async () => {
  const closed = session("t2", "tutor", at("13:00"), { topic: "rust", node: "r1" });
  const p = await open({ sessions: [dean], past: [{ id: "t2", role: "tutor", run: closed.run, closed: at("13:40") }],
    messages: [say("m1", closed, at("13:10")), say("m2", dean, at("14:20"))] });
  await p.show("conversation");
  await p.click("session:t2:m1");
  assert.match(p.text(), /The lesson ended at 13:40\./);
});

test("two open sessions of one role are told apart by subject in their chips", async () => {
  const rust = session("t2", "tutor", at("14:10"), { topic: "rust", node: "r1" });
  const go = session("t4", "tutor", at("14:20"), { topic: "go", node: "r1" });
  const p = await open({ sessions: [rust, go], messages: [say("m1", rust, at("14:30"))], map: [],
    plan: today({ titles: { "rust/r1": "Basics", "go/r1": "Basics" }, topic_titles: { rust: "Rust", go: "Go" } }) });
  const chip = (id) => textOf({ [NODE]: p.find(id) });
  assert.equal(chip("to-t2"), "Tutor · Rust · Basics");
  assert.equal(chip("to-t4"), "Tutor · Go · Basics");
});

test("a session opsi gives no valid start is not read as closed", async () => {
  const p = await open({ sessions: [{ ...dean, run: null, started: null }], answer: { tell: () => json({ delivered: true }) } });
  await p.show("conversation");
  await p.type("hello");
  assert.doesNotMatch(p.text(), /closed/);
});

test("the dot beside the line shows for a question the box answers, as for a prompt", async () => {
  const p = await open({ sessions: [{ ...tutor, question: "q1" }], messages: [say("q1", tutor, at("14:30"), { kind: "ask", state: "open" })] });
  assert.ok(p.drawn("to-dot"), "a question waits");
  await p.change({ sessions: [tutor] });
  assert.equal(p.drawn("to-dot"), null);
  await p.change({ sessions: [{ ...tutor, status: "blocked" }] });
  assert.ok(p.drawn("to-dot"), "a prompt waits");
});

test("past runs are asked for back to the oldest run shown", async () => {
  const old = session("t9", "tutor", at("09:00", 6), { topic: "rust" });
  const recent = Array.from({ length: 30 }, (_, i) => ({ id: `t${i + 20}`, role: "builder", run: at("14:00", i / 10) }));
  const p = await open({ sessions: [tutor], messages: [say("m1", old, at("09:10", 6)), say("m2", tutor, at("14:20"))],
    answer: { sessions: (rest) => {
      const n = Number(rest[rest.indexOf("-n") + 1]);
      return json(rest.includes("--past") ? [...recent, { id: "t9", role: "tutor", run: old.run, closed: at("09:30", 6) }].slice(0, n) : [tutor]);
    } } });
  const asked = p.herdr.calls.filter(([c, flag]) => c === "sessions" && flag === "--past").map((args) => args[args.indexOf("-n") + 1]);
  assert.deepEqual(asked, ["20", "40"]);
  await p.show("conversation");
  await p.click("session:t9:m1");
  assert.match(p.text(), /The lesson ended at 09:30\./);
});

// The not-a-reply line.

const longLesson = () => {
  const earlier = session("t9", "dean", at("09:00"));
  return {
    sessions: [dean, tutor], past: [{ id: "t9", role: "dean", run: earlier.run, closed: at("09:30") }],
    messages: [say("m1", earlier, at("09:10")), ...Array.from({ length: 30 }, (_, i) => say(`m${i + 2}`, tutor, at(`14:${String(20 + i).padStart(2, "0")}`)))],
  };
};

test("the not-a-reply line shows only while another conversation is at the top of the view", async () => {
  const p = await open(longLesson());
  await p.click("session:t9:m1");
  p.sized("chat", 400);
  p.sized("box-chapter", 2000);
  await p.scroll({ viewport: 400, content: 2600, away: 300 });
  assert.doesNotMatch(p.text(), /not a reply/, "the tutor's own conversation fills the view");
  const scrolls = p.herdr.scrolled;
  await p.type("x");
  assert.equal(p.herdr.scrolled, scrolls, "typing keeps the learner where they read");
  await p.type("");
  await p.scroll({ viewport: 400, content: 2600, away: 2100 });
  assert.match(p.text(), /not a reply to the conversation above/);
  await p.type("y");
  assert.ok(p.herdr.scrolled > scrolls, "typing brings the view to the box's conversation");
});

test("without the size of the box's conversation the not-a-reply line does not show", async () => {
  const p = await open(longLesson());
  await p.click("session:t9:m1");
  p.sized("chat", 400);
  await p.scroll({ viewport: 400, content: 2600, away: 2100 });
  assert.doesNotMatch(p.text(), /not a reply/);
});

test("sizes measured for one conversation are not used for another", async () => {
  const p = await open(longLesson());
  p.sized("chat", 400);
  p.sized("box-chapter", 100);
  await p.click("to-t1");
  await p.scroll({ viewport: 400, content: 2600, away: 300 });
  assert.doesNotMatch(p.text(), /not a reply/, "the tutor's height says nothing of the dean's");
  p.sized("box-chapter", 100);
  await p.scroll({ viewport: 400, content: 2600, away: 300 });
  assert.match(p.text(), /not a reply/, "once the dean's is measured");
});

// Unexpected data.

const fullDay = () => ({
  plan: today({
    agenda: [
      { kind: "lesson", nodes: ["rust/r2"], topic: "rust", status: "today", minutes: 30, start: ["tutor", "rust", "r2"] },
      { kind: "review", nodes: ["rust/r3"], topic: "rust", status: "today", minutes: 10, start: ["examiner", "rust"] },
      { kind: "lesson", nodes: ["rust/r4"], topic: "rust", status: "beyond", minutes: 30, start: ["tutor", "rust", "r4"] },
      { kind: "gate", nodes: ["rust/r1"], topic: "rust", status: "done", minutes: 20 },
    ],
    focus: [{ kind: "continue", node: "rust/r2" }],
    results: [{ kind: "gate", node: "rust/r1", at: at("13:00"), passed: false, appealable: true, session: "t3" },
      { kind: "review", node: "rust/r1", at: at("13:00", 3), passed: false, appealable: true, session: "t3" }],
    upcoming: Array.from({ length: 7 }, (_, i) => ({ kind: "gate", capstone: true, node: "rust/r1", opens: at("10:00", -2 - i) })),
    coming_next: [{ node: "rust/r2" }],
    reentry: ["rust"],
    appeals: [{ kind: "gate", node: "rust/r1", objection: "I said Copy." }],
    warning_items: [{ kind: "other", text: "A warning." }],
    held: [{ topic: "go" }],
    resumes: [{ topic: "rust", lines: ["note"] }],
    titles: { "rust/r1": "Ownership", "rust/r2": "Borrowing" }, topic_titles: { rust: "Rust" },
  }),
  map: [{ name: "rust", title: "Rust", percent: 20, modules: [{ id: "m1", title: "Basics", nodes: [{ id: "r1", title: "Ownership", level: 2, unlocked: true }] }] },
    { name: "go", title: "Go", percent: 0, hold: { until: null }, modules: [] }],
  sessions: [dean, tutor],
  past: [{ id: "t3", role: "examiner", run: at("12:50"), closed: at("13:05") }, { id: "t8", role: "tutor", run: at("11:00"), closed: at("11:30") }],
  messages: [say("m1", tutor, at("14:20")), say("m2", dean, at("14:25")),
    say("m3", session("t3", "examiner", at("12:50")), at("12:55")), say("m4", session("t8", "tutor", at("11:00")), at("11:10"))],
});

// Opens every part of the panel that starts closed: rows, cards, folded lists, the hold
// choices and their month.
const OPENS = /^(subject:|session:|sessions:closed$|row-step|open-step|notes:|coming-up$|beyond$|done-today$|hold-[^:]*:(card|subject)$|hold-.*-pick$)/;
async function openAll(p) {
  const pressed = new Set();
  for (let round = 0; round < 6; round++) {
    for (const tab of ["conversation", "plan"]) {
      await p.show(tab);
      for (;;) {
        const next = [...walk(p.render())].find((node) => OPENS.test(node.id ?? "") && !pressed.has(`${tab}:${node.id}`) && node.on.on_click);
        if (!next) break;
        pressed.add(`${tab}:${next.id}`);
        fire(next.on.on_click, { click_count: 1, modifiers: MODIFIERS });
        await flush();
      }
    }
  }
  return pressed;
}

// The parts a guard may replace when one item of opsi's views is odd: that item alone.
const ITEMS = new Set(["A message", "A conversation", "A step", "A step done today", "An appeal", "A ruling", "A warning",
  "An item coming up", "A subject", "A session"]);

test("no item of any opsi view, null included, throws outside a section's guard, with every part open", async () => {
  const lists = [
    ["plan", "agenda"], ["plan", "focus"], ["plan", "results"], ["plan", "upcoming"], ["plan", "coming_next"], ["plan", "reentry"], ["plan", "appeals"],
    ["plan", "warning_items"], ["plan", "held"], ["plan", "resumes"], ["plan", "resumes", 0, "lines"], ["map"], ["map", 0, "modules"],
    ["map", 0, "modules", 0, "nodes"], ["sessions"], ["past"], ["messages"],
  ];
  const first = await open(fullDay());
  const pressed = await openAll(first);
  for (const part of ["subject:rust", "subject:go", "sessions:closed", "coming-up", "notes:rust", "hold-rust:subject", "hold-rust:subject-pick"]) {
    assert.ok([...pressed].some((key) => key.endsWith(`:${part}`)), `${part} was opened`);
  }
  for (const path of lists) {
    for (const odd of [null, 7, "text", [], { kind: null, node: null, id: null, run: null, ts: null, text: null }]) {
      const p = await open(fullDay());
      await openAll(p);
      const views = structuredClone(fullDay());
      let target = views;
      for (const key of path) target = target[key];
      target.push(odd);
      Object.assign(p.herdr.opsi, { today: views.plan, map: views.map, sessions: views.sessions, past: views.past, messages: views.messages });
      p.view.refresh(p.cx);
      await flush();
      const what = `${path.join(".")} holding ${JSON.stringify(odd)}`;
      for (const tab of ["conversation", "plan"]) {
        await p.show(tab);
        const text = p.text();
        const parts = [...text.matchAll(/([A-Z][\w ]*?) could not be shown/g)].map((m) => m[1]);
        assert.deepEqual(parts.filter((part) => !ITEMS.has(part)), [], `${what}: only an item is ever replaced`);
        assert.match(text, /Lost, or want to change the plan\?/, what);
        if (tab === "plan") for (const heading of ["Today", "Coming up", "Subjects", "Who is here"]) assert.match(text, new RegExp(heading), what);
      }
      await p.type("x");
      await p.type("");
      assert.deepEqual(p.herdr.errors, [], what);
    }
  }
});

test("a guard replaces the smallest part it can", async () => {
  const views = fullDay();
  views.messages.splice(1, 0, null);
  views.plan.agenda.push(null);
  const p = await open(views);
  replace(p.view, "message", function (m, ...rest) {
    if (m.id === "m2") throw new TypeError("a message the panel cannot draw");
    return Object.getPrototypeOf(this).message.call(this, m, ...rest);
  });
  const error = console.error;
  console.error = () => {};
  try {
    await p.show("conversation");
    const text = p.text();
    assert.match(text, /A message could not be shown/);
    assert.match(text, /Planning · the dean/, "the dean's conversation still shows its head");
    assert.match(text, /Lesson: Ownership/, "and the others still show");
    await p.show("plan");
    assert.match(p.text(), /Borrowing/, "the other steps of the day still show");
  } finally {
    console.error = error;
  }
});

test("a fault in the panel's own code is not worded as an opsi failure, and goes to the console", async () => {
  const p = await open(fullDay());
  await p.show("plan");
  replace(p.view, "comingUp", () => { throw new TypeError("waiting timed out"); });
  const logged = [];
  const error = console.error;
  console.error = (...args) => logged.push(args);
  try {
    const text = p.text();
    const said = text.match(/Coming up could not be shown[^.]*\./)?.[0];
    assert.ok(said, text);
    assert.doesNotMatch(said, /opsi/);
  } finally {
    console.error = error;
  }
  assert.ok(logged.some((args) => args.some((a) => a instanceof Error && a.stack)));
});

// Polling.

test("terminals of other work cause no reload or redraw", async () => {
  const p = await open({ sessions: [dean] });
  p.herdr.terminals = [{ address: "t1", status: "idle" }];
  await p.pass(1000);
  const calls = p.herdr.calls.length;
  const notified = p.herdr.notified;
  p.herdr.terminals = [{ address: "t1", status: "idle" }, { address: "x9", status: "working" }];
  await p.pass(1000);
  p.herdr.terminals = [{ address: "t1", status: "idle" }];
  await p.pass(1000);
  assert.equal(p.herdr.calls.length, calls, "no opsi call");
  assert.equal(p.herdr.notified, notified, "no redraw");
  p.herdr.terminals = [{ address: "t1", status: "working" }];
  await p.pass(1000);
  assert.ok(p.herdr.notified > notified, "the dean starting work redraws");
  p.herdr.terminals = [];
  await p.pass(1000);
  assert.ok(p.herdr.calls.length > calls, "the dean's terminal closing reloads");
});

test("a terminal gone or busy at the first look after who is open was read is noticed", async () => {
  const p = await open({ sessions: [dean] });
  const calls = p.herdr.calls.length;
  await p.pass(1000);
  assert.ok(p.herdr.calls.length > calls, "the dean's terminal was already gone");
  const after = p.herdr.calls.length;
  await p.pass(3000);
  assert.equal(p.herdr.calls.length, after, "read once for that, not every second");
  const q = await open({ sessions: [dean] });
  q.herdr.terminals = [{ address: "t1", status: "working" }];
  const notified = q.herdr.notified;
  await q.pass(1000);
  assert.ok(q.herdr.notified > notified, "already working");
});

test("a reload runs sync once", async () => {
  const p = await open(fullDay());
  let syncs = 0;
  const sync = p.view.sync.bind(p.view);
  replace(p.view, "sync", () => { syncs += 1; sync(); });
  p.view.refresh(p.cx);
  await flush();
  assert.equal(syncs, 1);
});

test("nothing runs every second while there is nothing to watch", async () => {
  const p = await open({});
  assert.equal(p.ticking(), 0);
});

test("nothing ticks while the window is in the background", async () => {
  const p = await open({ sessions: [dean] });
  p.herdr.terminals = [{ address: "t1", status: "idle" }];
  assert.equal(p.ticking(), 1);
  p.herdr.window.active = false;
  await p.pass(1000);
  assert.equal(p.ticking(), 0);
  const calls = p.herdr.calls.length;
  await p.pass(120000);
  assert.equal(p.herdr.calls.length, calls, "no opsi while away");
  assert.equal(p.ticking(), 0);
  p.herdr.window.active = true;
  await p.point();
  assert.equal(p.ticking(), 1, "back at the panel, it looks again");
  assert.ok(p.herdr.calls.length > calls, "and reads what came due");
});

test("a refresh missed while the window was in the background runs on coming back, with nothing watched", async () => {
  const p = await open({});
  p.herdr.window.active = false;
  const calls = p.herdr.calls.length;
  await p.pass(60000);
  assert.equal(p.herdr.calls.length, calls);
  p.herdr.window.active = true;
  await p.point();
  assert.ok(p.herdr.calls.length > calls);
});

test("a vault whose .opsimath folder appears later is watched once it does", async () => {
  const p = await open({ sessions: [dean], folders: ["/vault"] });
  assert.equal(p.herdr.watches["/vault/.opsimath"], undefined);
  p.herdr.folders.add("/vault/.opsimath");
  p.view.refresh(p.cx);
  await flush();
  const calls = p.herdr.calls.length;
  await p.change({ messages: [say("m1", dean, at("14:20"))] }, ["/vault/.opsimath/messages.jsonl"]);
  assert.ok(p.herdr.calls.slice(calls).some(([command]) => command === "messages"));
});

// Work that throws.

test("a start whose work throws still frees its button", async () => {
  const plan = today({ agenda: [{ kind: "lesson", nodes: ["rust/r2"], topic: "rust", status: "today", minutes: 30, start: ["tutor", "rust", "r2"] }] });
  const p = await open({ plan, answer: { start: () => opened("t2", "tutor", "15:00") } });
  replace(p.view, "reach", () => { throw new Error("thrown inside the start"); });
  await p.click("start-step:tutor rust r2");
  assert.deepEqual(p.herdr.errors.splice(0).map((e) => e.message), ["thrown inside the start"]);
  assert.doesNotMatch(p.text(), /Starting…/);
  assert.ok(p.drawn("start-step:tutor rust r2"), "the button is back");
});

test("a send whose work throws still frees the box", async () => {
  const p = await open({ sessions: [tutor], answer: { tell: () => json({ delivered: true }) } });
  await p.type("hello");
  replace(p.view, "toEnd", () => { throw new Error("thrown inside the send"); });
  await p.enter();
  assert.deepEqual(p.herdr.errors.splice(0).map((e) => e.message), ["thrown inside the send"]);
  assert.equal(p.view.sending, null);
  assert.doesNotMatch(p.text(), /Sending to/);
});

test("a start opsi answers with a reason says why under its button", async () => {
  for (const channel of [true, false]) {
    const plan = today({ channel, agenda: [{ kind: "lesson", nodes: ["rust/r2"], topic: "rust", status: "today", minutes: 30, start: ["tutor", "rust", "r2"] }] });
    const p = await open({ plan, answer: { start: () => json({ id: "t2", role: "tutor", started: false, run: at("14:00"), reason: "the tutor has just closed; start it again" }) } });
    await p.show("plan");
    await p.click("start-step:tutor rust r2");
    assert.match(p.text(), /Could not start: the tutor has just closed; start it again/, `channel ${channel}`);
    assert.equal(p.view.pick, null, `channel ${channel}: the box was not turned to it`);
  }
});

test("a watch batch that names the .opsimath folder itself reads everything again", async () => {
  const p = await open({ sessions: [dean] });
  const before = p.herdr.calls.length;
  await p.change({}, ["/vault/.opsimath"]);
  assert.ok(p.herdr.calls.slice(before).some(([command]) => command === "today"));
});

test("a refusal saying the session has closed closes the box, though who is open cannot be read", async () => {
  const p = await open({ sessions: [tutor], messages: [say("m1", tutor, at("14:20"))],
    answer: {
      tell: () => {
        herdr.down = true;
        return { code: 1, stdout: JSON.stringify({ delivered: false, reason: "the tutor has closed" }), stderr: "" };
      },
      sessions: (rest) => (herdr.down ? refused("error: hc did not answer") : json(rest.includes("--past") ? [] : [tutor])),
    } });
  await p.type("still there?");
  await p.enter();
  assert.match(p.text(), /To the tutor · closed/);
  await p.enter();
  assert.equal(p.told().length, 1, "nothing more goes to the closed run");
});

test("a theme whose colours carry alpha still draws", async () => {
  const theme = Object.fromEntries(Object.entries(THEME).map(([name, color]) => [name, `${color}cc`]));
  const p = await open({ ...fullDay(), theme });
  await openAll(p);
  for (const tab of ["conversation", "plan"]) {
    await p.show(tab);
    assert.doesNotMatch(p.text(), /could not be shown/, tab);
  }
});

test("an event without bounds leaves what was measured as it was", async () => {
  const p = await open(longLesson());
  await p.click("session:t9:m1");
  p.sized("chat", 400);
  p.sized("box-chapter", 2000);
  await p.scroll({ viewport: 400, content: 2600, away: 2100 });
  assert.match(p.text(), /not a reply/);
  const position = { x: 300, y: 200 };
  fire(p.find("chat-content").on.on_scroll_wheel, { delta: { x: 0, y: 0 }, touch_phase: "moved", position, modifiers: MODIFIERS });
  fire(p.find("chat").on.on_scroll_wheel, { delta: { x: 0, y: 0 }, touch_phase: "moved", position, local_position: position,
    bounds: box2(0, 0, 600, 400), modifiers: MODIFIERS });
  fire(p.find("chat").on.on_mouse_up, { button: "left", click_count: 1, position, modifiers: MODIFIERS });
  await flush();
  assert.equal(p.view.away, 2100);
  assert.match(p.text(), /not a reply/);
});

test("a second appeal stays an appeal as a whole, with whom the first was for", async () => {
  const asking = { ...dean, question: "q9" };
  const p = await open({ sessions: [asking], plan: lessonDay(["rust/r1", "rust/r2"]), messages: [say("q9", dean, at("14:40"), { kind: "ask", state: "open" })],
    answer: { tell: () => json({ delivered: true }), reply: () => json({ delivered: true }) } });
  await p.show("plan");
  await p.click(/^appeal-done-rust\/r1-/);
  await p.change({ sessions: [asking, session("t3", "examiner", at("14:50"), { topic: "rust" })] });
  await p.show("plan");
  await p.click(/^appeal-done-rust\/r2-/);
  assert.match(p.view.box.value(), /Ownership[^]*Borrowing/);
  assert.equal(p.view.pin?.id, "t1", "still with the dean");
  const first = p.view.box.value().split("\n\n")[0];
  await p.type(`${first}I said Copy.`);
  assert.doesNotMatch(p.text(), /answering/);
  await p.enter();
  assert.deepEqual(p.told()[0].slice(0, 3), ["tell", "--run", dean.run]);
  assert.equal(p.told()[0].at(-2), "t1");
});

test("a start that worked with warnings shows them under its button, and goes on as a start", async () => {
  const plan = today({ agenda: [{ kind: "lesson", nodes: ["rust/r2"], topic: "rust", status: "today", minutes: 30, start: ["tutor", "rust", "r2"] }] });
  const warning = "the tutor for rust/r1 could not be closed: hc kill failed";
  const p = await open({ plan, answer: { start: () => {
    herdr.opsi.sessions = [session("t2", "tutor", at("15:00"), { topic: "rust", node: "r2" })];
    return json({ id: "t2", role: "tutor", started: true, run: at("15:00"), reason: null, warnings: [warning, 7] });
  } } });
  await p.click("start-step:tutor rust r2");
  assert.equal(p.view.failed["step:tutor rust r2"], undefined, "not a failure");
  assert.equal(p.view.pick?.id, "t2", "the box turned to what started");
  await p.show("plan");
  assert.match(p.text(), new RegExp(warning));
  assert.doesNotMatch(p.text(), /Could not start/);
});

test("a send opsi turns away while busy with another session keeps the text, and the box open", async () => {
  const busy = "opsi is busy with another session; send your message again shortly";
  const p = await open({ sessions: [tutor], answer: { tell: () => ({ code: 1, stdout: JSON.stringify({ delivered: false, reason: busy }), stderr: "" }) } });
  await p.type("hello");
  await p.enter();
  assert.match(p.text(), /Not delivered to the tutor: opsi is busy with another session; send your message again shortly\. Your message is still in the box\./);
  assert.doesNotMatch(p.text(), /closed/);
  assert.equal(p.view.box.value(), "hello");
});

// What a handler sets goes once what it was about is over.

const lessonPlan = () => today({ agenda: [{ kind: "lesson", nodes: ["rust/r2"], topic: "rust", status: "today", minutes: 30, start: ["tutor", "rust", "r2"] }] });

test("a terminal that goes away is noticed again when a later session under its id goes away", async () => {
  const p = await open({ sessions: [tutor] });
  p.herdr.terminals = [{ address: "t2", status: "idle" }];
  await p.pass(1000);
  p.herdr.terminals = [];
  p.herdr.opsi.sessions = [];
  await p.pass(1000);
  await p.pass(1000);
  p.herdr.opsi.sessions = [session("t2", "tutor", at("15:00"), { topic: "rust", node: "r2" })];
  p.herdr.terminals = [{ address: "t2", status: "idle" }];
  p.view.refresh(p.cx);
  await flush();
  await p.pass(1000);
  const before = p.herdr.calls.length;
  p.herdr.terminals = [];
  await p.pass(1000);
  assert.ok(p.herdr.calls.slice(before).some(([command]) => command === "sessions"), "the second one going away is read");
});

test("a run dropped on a closed refusal is not brought back by a read that began before it, while a later one is out", async () => {
  const early = deferred();
  const p = await open({ sessions: [tutor], messages: [say("m1", tutor, at("14:20"))],
    answer: {
      sessions: (rest) => (rest.includes("--past") ? json([]) : herdr.late ? herdr.late.promise : herdr.down ? new Promise(() => {}) : json([tutor])),
      tell: () => ({ code: 1, stdout: JSON.stringify({ delivered: false, reason: "the tutor has closed" }), stderr: "" }),
    } });
  p.herdr.late = early;
  p.view.who(p.cx);
  await flush();
  p.herdr.late = null;
  p.herdr.down = true;
  await p.type("still there?");
  await p.enter();
  assert.match(p.text(), /To the tutor · closed/);
  early.give(json([tutor]));
  await flush();
  assert.match(p.text(), /To the tutor · closed/, "the older read does not reopen it");
});

test("a placement check keeps its Start while the dean is open, and Start takes the learner to the dean", async () => {
  const check = (node) => ({ kind: "diagnostic", nodes: [node], topic: "rust", module: "rust/m1", status: "today", minutes: 15, start: ["dean"] });
  const plan = today({ agenda: [check("rust/r1"), check("rust/r2")] });
  const p = await open({ sessions: [dean], plan, answer: { start: () => json({ id: "t1", role: "dean", started: false, run: at("14:00"), reason: null, warnings: [] }) } });
  await p.show("plan");
  assert.doesNotMatch(p.text(), /with you in the Conversation tab|Go to/);
  assert.ok(p.drawn("start-step:dean rust/r1"), "the open card has its Start");
  await p.click("start-step:dean rust/r2");
  assert.deepEqual(p.herdr.calls.find(([command]) => command === "start"), ["start", "--json", "--", "dean"]);
  assert.equal(p.view.tab(), "conversation", "the learner is with the dean");
  await p.show("plan");
  assert.ok(p.drawn("start-step:dean rust/r2"), "and the check is still to start");
});

test("a placement check started from its subject's row names its lesson to opsi", async () => {
  const plan = today({
    agenda: [{ kind: "reviews", nodes: ["rust/r1"], status: "today", minutes: 10, start: ["examiner"] },
      { kind: "diagnostic", nodes: ["rust/r2"], topic: "rust", module: "rust/m1", status: "today", minutes: 15, start: ["dean", "rust", "r2"] }],
    focus: [{ kind: "diagnostic", node: "rust/r2", module: "rust/m1" }],
  });
  const p = await open({ sessions: [dean], plan, answer: { start: () => json({ id: "t1", role: "dean", started: false, run: at("14:00"), reason: null, warnings: [] }) } });
  await p.show("plan");
  if (!p.drawn("start-dean:rust/r2")) await p.click("subject:rust");
  await p.click("start-dean:rust/r2");
  assert.deepEqual(p.herdr.calls.find(([command]) => command === "start"), ["start", "--json", "--", "dean", "rust", "r2"]);
});

test("a placement check's two buttons show one start", async () => {
  const plan = today({
    agenda: [{ kind: "reviews", nodes: ["rust/r1"], status: "today", minutes: 10, start: ["examiner"] },
      { kind: "diagnostic", nodes: ["rust/r2"], topic: "rust", module: "rust/m1", status: "today", minutes: 15, start: ["dean", "rust", "r2"] }],
    focus: [{ kind: "diagnostic", node: "rust/r2", module: "rust/m1" }],
  });
  const starting = deferred();
  const p = await open({ sessions: [dean], plan, answer: { start: () => starting.promise } });
  await p.show("plan");
  if (!p.drawn("start-dean:rust/r2")) await p.click("subject:rust");
  assert.ok(p.drawn("start-step:dean rust/r2"), "the step of the day has its Start too");
  await p.click("start-dean:rust/r2");
  assert.equal(p.drawn("start-step:dean rust/r2"), null, "the step of the day is starting as well");
  starting.give(refused("error: opsi is busy with another session; press Start again shortly"));
  await flush();
  assert.equal(p.text().match(/Could not start: opsi is busy/g)?.length, 2, "and both say why it did not");
});

test("a placement check the dean did not get the request for says so where Start was pressed", async () => {
  const check = (node) => ({ kind: "diagnostic", nodes: [node], topic: "rust", module: "rust/m1", status: "today", minutes: 15, start: ["dean", "rust", node.split("/")[1]] });
  const warning = "the dean did not get your request to start the placement check for Basics in Rust: the dean was still working after 15 s; press Start again shortly";
  const p = await open({ sessions: [dean], plan: today({ agenda: [check("rust/r1")] }),
    answer: { start: () => json({ id: "t1", role: "dean", started: false, run: at("14:00"), reason: null, warnings: [warning] }) } });
  await p.show("plan");
  await p.click("start-step:dean rust/r1");
  assert.equal(p.view.tab(), "plan", "the learner stays by the button");
  assert.match(p.text(), /the dean was still working after 15 s; press Start again shortly/);
});

test("why a placement check did not start stays under its button while the dean is open", async () => {
  const check = (node) => ({ kind: "diagnostic", nodes: [node], topic: "rust", module: "rust/m1", status: "today", minutes: 15, start: ["dean", "rust", node.split("/")[1]] });
  const plan = today({ agenda: [check("rust/r1"), check("rust/r2")] });
  const p = await open({ sessions: [dean], plan, answer: { start: () => refused("error: opsi is busy with another session; press Start again shortly") } });
  await p.show("plan");
  await p.click("start-step:dean rust/r2");
  await p.view.refresh(p.cx);
  await flush();
  await p.show("plan");
  assert.match(p.text(), /Could not start: opsi is busy with another session/);
  await p.click("go-ask-dean");
  await p.show("plan");
  assert.match(p.text(), /Could not start: opsi is busy with another session/, "going to the dean does not start the check");
});

test("a start's failure under its button goes once that session is open", async () => {
  const p = await open({ answer: { start: () => refused("error: no agent is installed") } });
  await p.click("start-ask-dean");
  assert.match(p.text(), /Could not start: no agent is installed/);
  await p.change({ sessions: [dean] });
  assert.doesNotMatch(p.text(), /Could not start/);
});

test("a start's warnings go once its session is reached another way, or has closed", async () => {
  const warning = "the dean in t9 could not be closed";
  const p = await open({ answer: { start: () => {
    herdr.opsi.sessions = [dean];
    return json({ id: "t1", role: "dean", started: true, run: dean.run, warnings: [warning] });
  } } });
  await p.click("start-ask-dean");
  assert.match(p.text(), new RegExp(warning));
  await p.click("go-ask-dean");
  assert.doesNotMatch(p.text(), new RegExp(warning), "reached again");
  const q = await open({ answer: { start: () => {
    herdr.opsi.sessions = [dean];
    return json({ id: "t1", role: "dean", started: true, run: dean.run, warnings: [warning] });
  } } });
  await q.click("start-ask-dean");
  await q.change({ sessions: [] });
  assert.doesNotMatch(q.text(), new RegExp(warning), "closed");
});

test("a failed appeal start shows only under the result appealed, and goes once a dean is open", async () => {
  const p = await open({ plan: lessonDay(["rust/r1", "rust/r2"]), answer: { start: () => refused("error: no agent is installed") } });
  await p.click(/^appeal-done-rust\/r1-/);
  await p.show("plan");
  const lines = p.text().match(/Could not start the dean/g) ?? [];
  assert.equal(lines.length, 1);
  await p.change({ sessions: [dean] });
  await p.show("plan");
  assert.doesNotMatch(p.text(), /Could not start the dean/);
});

test("an appeal's start warnings are shown under the result appealed", async () => {
  const warning = "the dean in t9 could not be closed";
  const p = await open({ plan: lessonDay(), answer: { start: () => {
    herdr.opsi.sessions = [dean];
    return json({ id: "t1", role: "dean", started: true, run: dean.run, warnings: [warning] });
  } } });
  await p.click(/^appeal-done-/);
  await p.show("plan");
  assert.match(p.text(), new RegExp(warning));
});

test("a start that throws while the box waits for it stops the wait and keeps the text", async () => {
  const p = await open({ plan: lessonDay(), answer: { start: () => opened("t1", "dean", "15:00") } });
  replace(p.view, "launch", async () => { throw new Error("thrown inside the start"); });
  await p.click(/^appeal-done-/);
  assert.deepEqual(p.herdr.errors.splice(0).map((e) => e.message), ["thrown inside the start"]);
  assert.match(p.text(), /To the dean · did not open/);
  assert.match(p.view.box.value(), /^I want to appeal/);
  assert.doesNotMatch(p.text(), /Starting/);
});

test("a failed hold clears when its choices are opened again, or a later one works", async () => {
  const p = await open({ answer: { topic: (rest) => (herdr.holds ? json({}) : refused("error: the vault is read-only")) } });
  await p.show("plan");
  await p.press("subject:rust");
  await p.press("hold-rust:subject");
  await p.press("hold-rust:subject-today");
  assert.match(p.text(), /Could not pause it: the vault is read-only/);
  await p.press("hold-rust:subject");
  await p.press("hold-rust:subject");
  assert.doesNotMatch(p.text(), /Could not pause it/, "opened again");
});

test("a failed change of the day's time clears when a later change works", async () => {
  const p = await open({ answer: { today: (rest) => (rest.includes("--minutes") && !herdr.works ? refused("error: the vault is read-only") : json(herdr.opsi.today)) } });
  await p.show("plan");
  await p.press("day-30");
  assert.match(p.text(), /Could not change today's time: the vault is read-only/);
  p.herdr.works = true;
  await p.press("day-45");
  assert.doesNotMatch(p.text(), /Could not change today's time/);
});

test("the note that the box holds text for someone else goes once that text is sent", async () => {
  const p = await open({ sessions: [dean, tutor], messages: [say("m1", tutor, at("14:20"))], answer: { tell: () => json({ delivered: true }) } });
  await p.type("for the tutor");
  await p.click("go-ask-dean");
  assert.match(p.text(), /still in the box/);
  await p.enter();
  assert.equal(p.view.box.value(), "");
  assert.doesNotMatch(p.text(), /still in the box/);
});

test("could-not-confirm goes once the log shows what came of the send", async () => {
  const p = await open({ sessions: [tutor], messages: [say("m1", tutor, at("14:20"))], answer: { tell: () => json({}) } });
  await p.type("hello");
  await p.enter();
  assert.match(p.text(), /Could not confirm that the tutor got this/);
  const arrived = { id: "m2", ts: at("15:00"), session: "t2", role: "tutor", kind: "tell", text: "hello", run: tutor.run, delivered: true };
  await p.change({ messages: [say("m1", tutor, at("14:20")), arrived] }, ["/vault/.opsimath/messages.jsonl"]);
  assert.doesNotMatch(p.text(), /Could not confirm/);
  assert.equal(p.view.box.value(), "", "what was sent leaves the box, as after any send");
  assert.equal(p.view.pin, null);
});

test("could-not-confirm stays while the sent text is still in the box for someone else", async () => {
  const p = await open({ sessions: [dean, tutor], messages: [say("m1", tutor, at("14:20"))], answer: { tell: () => json({}) } });
  await p.type("hello");
  await p.enter();
  await p.click("to-t1");
  const arrived = { id: "m2", ts: at("15:00"), session: "t2", role: "tutor", kind: "tell", text: "hello", run: tutor.run, delivered: true };
  await p.change({ messages: [say("m1", tutor, at("14:20")), arrived] }, ["/vault/.opsimath/messages.jsonl"]);
  assert.equal(p.view.box.value(), "hello");
  assert.match(p.text(), /Could not confirm that the tutor got this/);
});

test("a closed refusal found in the log closes the box at once", async () => {
  const p = await open({ sessions: [tutor], messages: [say("m1", tutor, at("14:20"))],
    answer: { tell: () => json({}), sessions: (rest) => (rest.includes("--past") ? json([]) : herdr.down ? refused("error: hc did not answer") : json([tutor])) } });
  await p.type("hello");
  await p.enter();
  herdr.down = true;
  const refusal = { id: "m2", ts: at("15:00"), session: "t2", role: "tutor", kind: "tell", text: "hello", run: tutor.run, delivered: false, reason: "the tutor has closed" };
  await p.change({ messages: [say("m1", tutor, at("14:20")), refusal] }, ["/vault/.opsimath/messages.jsonl"]);
  assert.match(p.text(), /Not delivered to the tutor: the tutor has closed/);
  assert.match(p.text(), /To the tutor · closed/);
  assert.doesNotMatch(p.text(), /Could not confirm/);
});

test("a vault given with a trailing slash is watched like any other", async () => {
  const p = await open({ sessions: [dean], vault: "/vault/" });
  assert.ok(p.herdr.watches["/vault/.opsimath"], "its .opsimath folder is watched");
  const before = p.herdr.calls.length;
  await p.change({}, ["/vault/.opsimath"]);
  assert.ok(p.herdr.calls.slice(before).some(([command]) => command === "today"), "a batch naming the folder reads everything");
});

test("an appeal's start failure shows under the result appealed with the channel off too", async () => {
  const plan = { ...lessonDay(["rust/r1", "rust/r2"]), channel: false };
  const p = await open({ plan, answer: { start: () => refused("error: no agent is installed") } });
  await p.click(/^appeal-done-rust\/r1-/);
  assert.equal((p.text().match(/Could not start the dean: no agent is installed/g) ?? []).length, 1);
});

test("a start's warnings stay through a read of who is open that failed", async () => {
  const warning = "the dean in t9 could not be closed";
  const p = await open({ answer: {
    start: () => json({ id: "t1", role: "dean", started: true, run: dean.run, warnings: [warning] }),
    sessions: (rest) => (rest.includes("--past") ? json([]) : herdr.down ? refused("error: hc did not answer") : json(herdr.opsi.sessions)),
  } });
  herdr.down = true;
  await p.click("start-ask-dean");
  p.view.refresh(p.cx);
  await flush();
  assert.match(p.text(), new RegExp(warning));
});

test("a start's failure is not cleared by a read of who is open that began before it, while a later one is out", async () => {
  const early = deferred();
  const p = await open({ answer: {
    start: () => refused("error: the dean has just closed; start it again"),
    sessions: (rest) => (rest.includes("--past") ? json([]) : herdr.late ? herdr.late.promise : herdr.hang ? new Promise(() => {}) : json([])),
  } });
  herdr.late = early;
  p.view.who(p.cx);
  await flush();
  herdr.late = null;
  herdr.hang = true;
  await p.click("start-ask-dean");
  assert.match(p.text(), /Could not start: the dean has just closed/);
  early.give(json([dean]));
  await flush();
  herdr.opsi.sessions = [];
  assert.equal(p.view.failed["ask-dean"], "the dean has just closed; start it again");
});

test("an examiner's start failure goes once an examiner is open, whatever its subject", async () => {
  const plan = today({ agenda: [{ kind: "review", nodes: ["rust/r3"], topic: "rust", status: "today", minutes: 10, start: ["examiner", "rust"] }] });
  const p = await open({ plan, answer: { start: () => refused("error: no agent is installed") } });
  await p.click("start-step:examiner");
  assert.ok(p.view.failed["step:examiner"]);
  await p.change({ sessions: [session("t3", "examiner", at("15:00"))] });
  assert.equal(p.view.failed["step:examiner"], undefined);
});

// A message's blocks, its files, and files dropped on the box.

const png = (name, message, extra = {}) =>
  ({ name, path: `.opsimath/attachments/${message}/${name}`, size: 12000, type: "image/png", sha256: "0", ...extra });
const said = (node) => node.children.map(textOf).filter(Boolean).join(" ");
const markdowns = (p) => [...walk(p.render())].filter((node) => node.kind === "markdown");
// The rows of files whose text names `name`.
const rows = (p, name) => [...walk(p.render())].filter((node) => /^file-/.test(node.id ?? "") && said(node).includes(name));
const row = (p, name) => {
  const [found] = rows(p, name);
  assert.ok(found, `a row for ${name}`);
  return found;
};
const clickRow = async (p, name) => {
  fire(row(p, name).on.on_click, { click_count: 1, modifiers: MODIFIERS });
  await flush();
};
// What is drawn just after the row for `name`, in its column.
const underRow = (p, name) => {
  const parent = [...walk(p.render())].find((node) => node.children.some((child) => nodeOf(child) && said(nodeOf(child)).includes(name) && /^file-/.test(nodeOf(child).id ?? "")));
  return parent ? said(parent) : "";
};
const conversation = async (messages, extra = {}) => {
  const p = await open({ sessions: [tutor], messages, ...extra });
  await p.show("conversation");
  return p;
};
const hint = (text) => ({ kind: "code", info: "hint", text, source: `\`\`\`hint\n${text}\n\`\`\`\n` });
const mine = (id, extra = {}) => ({ id, ts: at("14:21"), session: "t2", role: "tutor", kind: "tell", delivered: true, run: tutor.run, text: "", ...extra });

test("a session's message is drawn from its blocks, a file at its place with its caption", async () => {
  const m = say("m1", tutor, at("14:20"), {
    text: "Look:\n\n```rust\nfn main() {}\n```\n![The plot](plot.png)\n",
    attachments: [png("plot.png", "m1")],
    blocks: [
      { kind: "prose", text: "Look:", source: "Look:\n\n" },
      { kind: "code", info: "rust", text: "fn main() {}", source: "```rust\nfn main() {}\n```\n" },
      { kind: "file", file: 0, caption: "The plot", source: "![The plot](plot.png)\n" },
      { kind: "diagram", source: "graph TD; a-->b" },
    ],
  });
  const p = await conversation([m]);
  assert.deepEqual(markdowns(p).map((node) => node.arg), ["Look:", "graph TD; a-->b"], "prose, and a block of an unknown kind as its source");
  assert.match(said(p.find(/^code-m1-1/)), /fn\s+main\s*\(\)\s*\{\}/);
  assert.match(said(row(p, "plot.png")), /PNG image · 12 kB/);
  const text = p.text();
  assert.ok(text.indexOf("fn main") < text.indexOf("plot.png") && text.indexOf("plot.png") < text.indexOf("The plot"), "the caption under the file, after the code");
});

test("from an opsi that gives no blocks, a message's text is one prose block and its files follow", async () => {
  const m = say("m1", tutor, at("14:20"), { text: "Try:\n\n```rust\nlet x = 1;\n```\n\n> [!note]\n> kept as a quote", attachments: [png("a.png", "m1")] });
  const p = await conversation([m]);
  assert.deepEqual(markdowns(p).map((node) => node.arg), ["Try:\n\n```rust\nlet x = 1;\n```\n\n> [!note]\n> kept as a quote"]);
  assert.equal(p.drawn(/^code-/), null, "the panel splits no text of its own");
  assert.equal(p.drawn(/^callout-/), null, "nor reads it for callouts");
  assert.ok(p.text().indexOf("let x") < p.text().indexOf("a.png"));
});

test("prose shows HTML as text, opens only web addresses, and no picture syntax draws a picture", async () => {
  const m = say("m1", tutor, at("14:20"), { text: "See ![a cat](https://example.com/cat.png) and [this](file:///etc/passwd) and `![x](y)` <img src=\"https://e.com/a.png\">." });
  const p = await conversation([m]);
  const [prose] = markdowns(p);
  assert.equal(prose.arg, "See !\\[a cat](https://example.com/cat.png) and [this](file:///etc/passwd) and `![x](y)` <img src=\"https://e.com/a.png\">.");
  assert.ok(prose.calls.some(([name, args]) => name === "raw_html" && args[0] === false), "raw HTML is off");
  fire(prose.on.on_link_click, "file:///etc/passwd");
  fire(prose.on.on_link_click, "https://example.com/cat.png");
  await flush();
  assert.deepEqual(p.opened(), ["https://example.com/cat.png"]);
});

test("every text view of a session's words shows HTML as text", async () => {
  const m = say("m1", tutor, at("14:20"), { text: "…", blocks: [
    { kind: "prose", text: "a\n\n> [!note]\n> b", source: "…" }, hint("c"),
  ] });
  const p = await conversation([m]);
  await p.click(/^hint-m1-1/);
  const views = markdowns(p);
  assert.equal(views.length, 3);
  for (const view of views) assert.ok(view.calls.some(([name, args]) => name === "raw_html" && args[0] === false), view.arg);
});

test("a hint shows closed, opens in place in a box of its own, and stays open while the panel is open", async () => {
  const m = say("m1", tutor, at("14:20"), { text: "…", blocks: [{ kind: "prose", text: "Try it.", source: "Try it.\n" }, hint("Borrow it."), hint("Use `&x`.\n\n> [!tip]\n> Look at the type.")] });
  const one = say("m2", tutor, at("14:21"), { text: "…", blocks: [hint("Only one.")] });
  const p = await conversation([m, one]);
  assert.match(p.text(), /Show hint 1/);
  assert.match(p.text(), /Show hint 2/);
  assert.match(said(p.find(/^hint-m2-0/)), /^Show hint$/);
  assert.doesNotMatch(p.text(), /Borrow it|Only one/);
  await p.click(/^hint-m1-1/);
  assert.match(said(p.find("hint-m1-1-open")), /^Hint 1 Borrow it\.$/, "framed, with its title over its words");
  assert.doesNotMatch(p.text(), /Show hint 1/);
  await p.click(/^hint-m1-2/);
  assert.match(said(p.find("hint-m1-2-open")), /Tip Look at the type\./, "a callout in a hint is a callout");
  await p.show("plan");
  await p.show("conversation");
  assert.ok(p.drawn("hint-m1-1-open"), "it stays open");
  assert.ok(![...stored.values()].some((value) => value.includes("hint")), "nothing is stored past the panel's life");
});

test("a callout shows as a box naming its kind, without the marker", async () => {
  const m = say("m1", tutor, at("14:20"), { text: "…", blocks: [
    { kind: "prose", text: "Before.\n\n> [!tip]\n> Use a borrow.\n\n> [!CAUTION]\n> Mains\n> can kill.\n\n> [!important]\n> Read this.\n\n> plain quote\n> [!note]\n> not a callout", source: "…" },
  ] });
  const p = await conversation([m]);
  const texts = markdowns(p).map((node) => node.arg);
  assert.deepEqual(texts, ["Before.", "Use a borrow.", "Mains\ncan kill.", "Read this.", "> plain quote\n> [!note]\n> not a callout"]);
  assert.match(said(p.find("callout-m1-0-1")), /^Tip Use a borrow\.$/);
  assert.match(said(p.find("callout-m1-0-2")), /^Warning Mains/);
  assert.match(said(p.find("callout-m1-0-3")), /^Note Read this\.$/);
});

test("a formula shows its source as a code figure labelled Formula, and $…$ in prose stays as written", async () => {
  const m = say("m1", tutor, at("14:20"), { text: "…", blocks: [
    { kind: "prose", text: "Where $V = IR$:", source: "…" },
    { kind: "code", info: "math", text: "\\frac{a}{b}", source: "…" },
  ] });
  const p = await conversation([m]);
  assert.equal(markdowns(p)[0].arg, "Where $V = IR$:");
  assert.match(said(p.find("formula-m1-1")), /^Formula \\frac\{a\}\{b\}$/);
});

test("names from a message or a plan that every object has draw as any other name", async () => {
  const odd = ["constructor", "toString", "__proto__"];
  const messages = [
    say("m1", tutor, at("14:20"), { text: "…", attachments: [png("a.png", "m1", { type: "toString" })],
      blocks: odd.map((info) => ({ kind: "code", info, text: `x ${info}` })) }),
    { ...say("m2", tutor, at("14:21")), role: "constructor" },
  ];
  const map = [{ name: "constructor", title: "Odd", percent: 0, modules: [{ id: "m", title: "M", nodes: [{ id: "toString", title: "T", level: 1, unlocked: true, annotation: "toString" }] }] }];
  const plan = today({ agenda: [{ kind: "lesson", status: "today", nodes: ["constructor/toString"], minutes: 20, topic: "constructor" }] });
  const p = await open({ sessions: [tutor], messages, map, plan });
  for (const tab of ["conversation", "plan"]) {
    await p.show(tab);
    assert.doesNotMatch(p.text(), /could not be shown|Pausing/, tab);
  }
  await p.show("conversation");
  for (const info of odd) assert.ok(p.text().includes(`x ${info}`), info);
  assert.match(said(row(p, "a.png")), /toString/);
});

test("a file placed twice is two rows, each with an id of its own", async () => {
  const m = say("m1", tutor, at("14:20"), { text: "…", attachments: [png("a.png", "m1")],
    blocks: [{ kind: "file", file: 0, caption: "one" }, { kind: "prose", text: "and" }, { kind: "file", file: 0, caption: "two" }] });
  const p = await conversation([m]);
  const ids = rows(p, "a.png").map((node) => node.id);
  assert.equal(ids.length, 2);
  assert.notEqual(ids[0], ids[1]);
});

test("the learner's files show under their words and open with the system's opener", async () => {
  const p = await conversation([say("m1", tutor, at("14:20")),
    mine("m2", { attachments: [{ name: "notes.txt", path: ".opsimath/attachments/m2/notes.txt", size: 1500000, type: "text/plain", sha256: "0" }] })]);
  assert.match(said(row(p, "notes.txt")), /notes\.txt text · 1\.5 MB/);
  await clickRow(p, "notes.txt");
  assert.deepEqual(p.opened(), ["/vault/.opsimath/attachments/m2/notes.txt"]);
});

test("a file not in its own message's folder opens nothing and says why", async () => {
  const file = (name, path) => ({ name, path, size: 10, type: "application/pdf", sha256: "0" });
  const m = say("m1", tutor, at("14:20"), { text: "…", attachments: [
    file("a.pdf", ".opsimath/attachments/m9/a.pdf"),
    file("b.pdf", ".opsimath/attachments/m1/../m9/b.pdf"),
    file("c.pdf", "/etc/c.pdf"),
    file("d.pdf", ".opsimath/attachments/m1/d.pdf"),
    { name: "e.pdf", size: 10, type: "application/pdf", sha256: "0" },
  ] });
  const p = await conversation([m], { opening: { "/vault/.opsimath/attachments/m1/d.pdf": 64 } });
  for (const name of ["a.pdf", "b.pdf", "c.pdf", "e.pdf"]) {
    assert.equal(row(p, name).on.on_click, undefined, `${name} opens nothing`);
    assert.match(underRow(p, name), /Opens nothing: it is not in its message's folder in the vault\./, name);
  }
  await clickRow(p, "d.pdf");
  assert.deepEqual(p.opened(), [], "a link that leads out opens nothing");
  assert.match(underRow(p, "d.pdf"), /Not opened: it is not a file in its message's folder of the vault\./);
});

test("a session's file opens only as one of opsi's types, and the row says why not", async () => {
  const file = (name, type) => ({ name, path: `.opsimath/attachments/m1/${name}`, size: 10, type, sha256: "0" });
  const m = say("m1", tutor, at("14:20"), { text: "…", attachments: [
    file("a.mp3", "audio/mpeg"), file("b.mp4", "video/mp4"), file("c.pdf", "application/pdf"), file("d.svg", "image/svg+xml"),
    file("e.zip", "application/zip"), file("f.sh", "audio/x-evil"), file("g.png", "image/png"), file("h.png", "image/png"), file("i.png", "image/png"),
  ] });
  const p = await conversation([m], { opening: { "/vault/.opsimath/attachments/m1/g.png": 65, "/vault/.opsimath/attachments/m1/h.png": 67,
    "/vault/.opsimath/attachments/m1/i.png": 68 } });
  for (const name of ["a.mp3", "b.mp4", "c.pdf", "g.png", "h.png", "i.png"]) await clickRow(p, name);
  assert.deepEqual(p.opened(), ["a.mp3", "b.mp4", "c.pdf"].map((name) => `/vault/.opsimath/attachments/m1/${name}`));
  assert.match(underRow(p, "d.svg"), /Opens nothing: a picture of that kind is not shown\./);
  assert.equal(row(p, "d.svg").on.on_click, undefined, "a session's SVG never goes to the opener");
  assert.match(underRow(p, "e.zip"), /Opens nothing: application\/zip is not a type a session may send\./);
  assert.equal(row(p, "f.sh").on.on_click, undefined);
  assert.match(underRow(p, "g.png"), /Not opened: its bytes or its name say it is not a PNG\./);
  assert.match(underRow(p, "h.png"), /Not opened: it could not be checked/);
  assert.match(underRow(p, "i.png"), /Not opened: the system would not open it as a PNG\./);
  const args = p.herdr.runs.find(([program, flag, script, , , , name]) => program === "sh" && script === OPEN && name === "c.pdf");
  assert.deepEqual(args.slice(7), ["xdg-open", "application/pdf", "application/pdf application/x-pdf application/acrobat application/nappdf image/pdf", "pdf"],
    "the step is told the type and its names, to read its bytes and ask the opener's classifier");
});

test("without a POSIX shell no file opens and the box takes none", async () => {
  const p = await conversation([mine("m2", { attachments: [{ name: "n.txt", path: ".opsimath/attachments/m2/n.txt", size: 1, type: "text/plain", sha256: "0" }] })],
    { platform: "windows" });
  assert.equal(row(p, "n.txt").on.on_click, undefined);
  assert.match(underRow(p, "n.txt"), /POSIX shell/);
  assert.ok(!p.takesDrops());
  assert.equal(p.drawn("attach-files"), null);
});

test("dropped files wait above the box and go with --attach=, once per file", async () => {
  const p = await conversation([], { answer: { tell: () => json({ delivered: true }) } });
  await p.drop(["/home/learner/plot.png", "/home/learner/-n.txt"]);
  assert.match(said(p.find("attached-0")), /plot\.png 1 kB/);
  assert.match(said(p.find("attached-1")), /-n\.txt/);
  await p.type("see these");
  await p.enter();
  const [args] = p.told();
  assert.deepEqual(args.slice(args.indexOf("--json") + 1), ["--attach=/home/learner/plot.png", "--attach=/home/learner/-n.txt", "--", "t2", "see these"]);
  assert.equal(p.drawn("attached-0"), null, "a delivered message takes its files");
});

test("a message may be files alone", async () => {
  const p = await conversation([], { answer: { tell: () => json({ delivered: true }) } });
  await p.drop(["/home/learner/plot.png"]);
  await p.click("send");
  assert.deepEqual(p.told()[0].slice(-4), ["--attach=/home/learner/plot.png", "--", "t2", ""]);
});

test("a file over opsi's limits is refused at once in opsi's words", async () => {
  const p = await conversation([], { config: { attachments: { max_files: 2, max_mb: 1 } },
    disk: { "/home/learner/big.mp4": 1040000, "/home/learner/dir": "folder" } });
  await p.drop(["/home/learner/big.mp4"]);
  assert.match(p.text(), /big\.mp4 is 1\.04 MB, over the limit of 1 MB a file; send a smaller file, or raise max_attachment_mb under \[learner\] in opsimath\.toml/);
  assert.equal(p.drawn("attached-0"), null);
  await p.drop(["/home/learner/dir"]);
  assert.match(p.text(), /\/home\/learner\/dir is a folder; attach the files in it one by one, or as one archive/);
  await p.drop(["/home/learner/a.png", "/home/learner/b.png", "/home/learner/c.png"]);
  assert.match(p.text(), /a message takes at most 2 attached files and this one has 3; send the rest in another message, or raise max_attachments under \[learner\] in opsimath\.toml/);
  assert.ok(p.drawn("attached-1") && !p.drawn("attached-2"), "the files that fit go in");
  await p.drop(["/home/learner/a.png"]);
  assert.equal(p.drawn("attached-2"), null, "a file already there is not added again");
});

test("files that could not be checked are not attached", async () => {
  const p = await conversation([]);
  p.herdr.inspecting = Promise.resolve({ code: 1, stdout: "", stderr: "sh: wc: not found" });
  await p.drop(["/home/learner/plot.png"]);
  assert.equal(p.drawn("attached-0"), null);
  assert.match(p.text(), /Not attached: \/home\/learner\/plot\.png could not be checked \(sh: wc: not found\); attach it again\./);
  assert.equal(p.view.pin, null);
});

test("why files were not attached goes once the learner goes on", async () => {
  const p = await conversation([], { sessions: [dean, tutor], disk: { "/home/learner/dir": "folder" }, answer: { tell: () => json({ delivered: true }) } });
  for (const goOn of [() => p.type("x"), () => p.click("to-t1"), () => p.show("plan"), async () => { await p.type("y"); await p.enter(); }]) {
    await p.show("conversation");
    await p.drop(["/home/learner/dir"]);
    assert.match(p.text(), /Not attached/);
    await goOn();
    await p.show("conversation");
    assert.doesNotMatch(p.text(), /Not attached/);
    await p.type("");
  }
});

test("what opsi refuses on sending shows as its other refusals do, and the files stay with the text", async () => {
  const p = await conversation([], { answer: { tell: () => ({ code: 1, stdout: JSON.stringify({ delivered: false, reason: "plot.png changed while it was being attached; attach it again" }), stderr: "" }) } });
  await p.drop(["/home/learner/plot.png"]);
  await p.type("look");
  await p.enter();
  assert.match(p.text(), /Not delivered to the tutor: plot\.png changed while it was being attached; attach it again\. Your message is still in the box\./);
  assert.ok(p.drawn("attached-0"));
  assert.equal(p.view.box.value(), "look");
});

test("taking a file off an otherwise empty box lets the box follow again, and clears what was said about it", async () => {
  const p = await conversation([], { sessions: [dean, tutor] });
  await p.drop(["/home/learner/plot.png"]);
  assert.equal(p.view.pin?.id, "t2", "a file in an empty box holds it as text does");
  await p.click("go-ask-dean");
  assert.match(p.text(), /still in the box/);
  await p.click("attached-off-0");
  assert.equal(p.drawn("attached-0"), null);
  assert.equal(p.view.pin, null);
  assert.doesNotMatch(p.text(), /still in the box/);
});

test("files go with the box's draft when the recipient or the tab changes", async () => {
  const p = await conversation([], { sessions: [dean, tutor], answer: { tell: () => json({ delivered: true }) } });
  await p.drop(["/home/learner/plot.png"]);
  await p.click("to-t1");
  await p.show("plan");
  await p.show("conversation");
  assert.ok(p.drawn("attached-0"));
  await p.click("send");
  assert.deepEqual(p.told()[0].slice(-4), ["--attach=/home/learner/plot.png", "--", "t1", ""]);
});

test("a drop belongs to whom the box wrote to when the files were dropped", async () => {
  const p = await conversation([], { sessions: [dean, tutor] });
  const gate = deferred();
  p.herdr.inspecting = gate.promise;
  await p.drop(["/home/learner/plot.png"]);
  await p.change({ messages: [say("m1", dean, at("14:30"))] }, ["/vault/.opsimath/messages.jsonl"]);
  assert.equal(p.view.to().session.id, "t1", "the dean spoke meanwhile");
  gate.give(null);
  await flush();
  assert.ok(p.drawn("attached-0"));
  assert.equal(p.view.pin?.id, "t2", "the files stay the tutor's");
});

test("a drop whose session closed while its files were checked attaches nothing, and says so", async () => {
  const p = await conversation([], { sessions: [dean, tutor] });
  const gate = deferred();
  p.herdr.inspecting = gate.promise;
  await p.drop(["/home/learner/plot.png"]);
  await p.change({ sessions: [dean] });
  gate.give(null);
  await flush();
  assert.equal(p.view.attached.length, 0);
  assert.match(p.text(), /Not attached: the tutor has closed\./);
  await p.change({ sessions: [dean, session("t3", "tutor", at("14:40"))] });
  assert.equal(p.drawn("attached-0"), null, "nothing turns up for a later session");
});

test("a send confirmed from the log takes its files and lets an empty box follow again", async () => {
  const p = await conversation([], { sessions: [dean, tutor], answer: { tell: () => ({ code: 0, stdout: "", stderr: "" }) } });
  await p.drop(["/home/learner/plot.png"]);
  await p.click("send");
  assert.match(p.text(), /Could not confirm that the tutor got this/);
  const sent = { id: "m1", ts: new Date(now).toISOString(), session: "t2", role: "tutor", kind: "tell", run: tutor.run, text: "", delivered: true,
    attachments: [{ name: "plot.png", path: ".opsimath/attachments/m1/plot.png", size: 1000, type: "image/png", sha256: "0" }] };
  await p.change({ messages: [sent] }, ["/vault/.opsimath/messages.jsonl"]);
  assert.doesNotMatch(p.text(), /Could not confirm/);
  assert.equal(p.drawn("attached-0"), null, "the files it carried are gone");
  assert.equal(p.view.pin, null);
});

test("could-not-confirm for files alone goes once the learner takes them off", async () => {
  const p = await conversation([], { answer: { tell: () => ({ code: 0, stdout: "", stderr: "" }) } });
  await p.drop(["/home/learner/plot.png"]);
  await p.click("send");
  assert.match(p.text(), /Could not confirm/);
  await p.click("attached-off-0");
  assert.doesNotMatch(p.text(), /Could not confirm/);
});

test("an appeal does not take a box that holds only files for another session", async () => {
  const p = await open({ sessions: [tutor], plan: lessonDay() });
  await p.show("conversation");
  await p.drop(["/home/learner/plot.png"]);
  await p.show("plan");
  await p.click(/^appeal-done-/);
  assert.match(p.text(), /Your message to the tutor is still in the box/);
  assert.equal(p.view.box.value(), "");
  assert.equal(p.view.pin?.id, "t2");
});

test("a button beside the box attaches files the system's picker gives", async () => {
  const p = await conversation([], { answer: { tell: () => json({ delivered: true }) } });
  const button = p.find("attach-files");
  assert.equal(button.kind, "button");
  assert.ok(button.calls.some(([name, args]) => name === "accessibility_label" && args[0] === "Attach files"));
  assert.ok(button.calls.some(([name]) => name === "tab_index"), "Tab reaches it");
  p.herdr.pick = async () => null;
  await p.click("attach-files");
  assert.equal(p.drawn("attached-0"), null, "a cancelled picker attaches nothing");
  p.herdr.pick = async () => ["/home/learner/a.png", "/home/learner/b.pdf"];
  await p.click("attach-files");
  assert.ok(p.drawn("attached-1"));
  assert.equal(p.view.pin?.id, "t2");
  assert.doesNotMatch(p.text(), /Files can be dropped here/, "the button says it");
});

test("with an opsi that gives no limits the box offers no files", async () => {
  for (const config of [{}, { attachments: null }]) {
    const old = await conversation([], { config });
    assert.ok(!old.takesDrops(), "no box takes dropped files");
    assert.equal(old.drawn("attach-files"), null);
  }
});

// Files given while a dean starts, or while the box's session goes.

const appealWaiting = async (extra = {}) => {
  const start = deferred();
  const p = await open({ sessions: [], plan: lessonDay(), answer: { start: () => start.promise, tell: () => json({ delivered: true }) }, ...extra });
  await p.show("plan");
  await p.click(/^appeal-done-/);
  assert.match(p.text(), /To the dean · starting/);
  return { p, start };
};

test("files given while a dean starts belong to that dean, and attach when it opens", async () => {
  for (const early of [false, true]) {
    const { p, start } = await appealWaiting();
    const gate = deferred();
    p.herdr.inspecting = gate.promise;
    await p.drop(["/home/learner/plot.png"]);
    if (early) {
      gate.give(null);
      await flush();
      assert.ok(p.drawn("attached-0"), "they wait with the box for the dean");
    }
    p.herdr.opsi.sessions = [session("t1", "dean", at("15:00"))];
    start.give(opened("t1", "dean", "15:00"));
    await flush();
    gate.give(null);
    await flush();
    assert.ok(p.drawn("attached-0"), `attached (${early ? "before" : "after"} the dean opened)`);
    assert.doesNotMatch(p.text(), /Not attached/);
    await p.enter();
    assert.deepEqual(p.told()[0].slice(-3).slice(0, 2), ["--", "t1"]);
    assert.ok(p.told()[0].includes("--attach=/home/learner/plot.png"));
  }
});

test("files given while a dean starts are not attached if the start fails, and the box says why", async () => {
  const { p, start } = await appealWaiting();
  const gate = deferred();
  p.herdr.inspecting = gate.promise;
  await p.drop(["/home/learner/plot.png"]);
  start.give(refused("error: no agent is set up"));
  await flush();
  gate.give(null);
  await flush();
  assert.equal(p.drawn("attached-0"), null);
  assert.match(p.text(), /Not attached: the dean did not open\./);
});

test("files given while a dean starts never bring back a wait the learner ended", async () => {
  const { p, start } = await appealWaiting();
  const gate = deferred();
  p.herdr.pick = () => gate.promise;
  await p.click("attach-files");
  await p.type("");
  assert.equal(p.view.pin, null);
  gate.give(["/home/learner/plot.png"]);
  await flush();
  assert.equal(p.view.pin, null, "the wait stays ended");
  assert.equal(p.view.attached.length, 0);
  assert.match(p.text(), /Not attached: the box no longer waits for the dean\./);
  start.give(refused("error: cancelled"));
  await flush();
});

test("why files were not attached shows when the last session closes, until the learner does something, and not again", async () => {
  const p = await conversation([]);
  const gate = deferred();
  p.herdr.inspecting = gate.promise;
  await p.drop(["/home/learner/plot.png"]);
  await p.change({ sessions: [] });
  gate.give(null);
  await flush();
  assert.match(p.text(), /Nobody is open/, "a session that said nothing is not stayed on");
  assert.match(p.text(), /Not attached: the tutor has closed\./);
  const examiner = session("t3", "examiner", at("14:40"));
  await p.change({ sessions: [examiner] });
  assert.match(p.text(), /Not attached: the tutor has closed\./, "a session opening does not take it away");
  await p.type("x");
  await p.type("");
  assert.doesNotMatch(p.text(), /Not attached/);
  await p.change({ sessions: [] });
  assert.doesNotMatch(p.text(), /Not attached/, "it does not come back");
  assert.equal(p.drawn("attached-0"), null);
});

test("why files were not attached while a dean starts stays when the dean opens", async () => {
  const { p, start } = await appealWaiting({ disk: { "/home/learner/dir": "folder" } });
  await p.show("conversation");
  await p.drop(["/home/learner/dir"]);
  assert.match(p.text(), /Not attached: \/home\/learner\/dir is a folder/);
  p.herdr.opsi.sessions = [session("t1", "dean", at("15:00"))];
  start.give(opened("t1", "dean", "15:00"));
  await flush();
  assert.match(p.text(), /To the dean/);
  assert.match(p.text(), /Not attached: \/home\/learner\/dir is a folder/);
});

test("a file picked while a dean starts does not attach if that dean has closed when the pick ends", async () => {
  const { p, start } = await appealWaiting();
  const gate = deferred();
  p.herdr.pick = () => gate.promise;
  await p.click("attach-files");
  p.herdr.opsi.sessions = [session("t1", "dean", at("15:00"))];
  start.give(opened("t1", "dean", "15:00"));
  await flush();
  await p.change({ sessions: [] });
  gate.give(["/home/learner/plot.png"]);
  await flush();
  assert.equal(p.view.attached.length, 0);
  assert.match(p.text(), /Not attached: the dean has closed\./);
});

test("files picked for a session whose start is not a time attach to it", async () => {
  const odd = session("t2", "tutor", "not a time", { started: "not a time" });
  const p = await open({ sessions: [odd] });
  await p.show("conversation");
  const gate = deferred();
  p.herdr.pick = () => gate.promise;
  await p.click("attach-files");
  await p.type("look");
  gate.give(["/home/learner/plot.png"]);
  await flush();
  assert.ok(p.drawn("attached-0"));
  assert.doesNotMatch(p.text(), /Not attached/);
});

test("could-not-confirm for files alone stays while words typed during the send are added to them", async () => {
  const answer = deferred();
  const p = await conversation([], { sessions: [dean, tutor], answer: { tell: () => answer.promise } });
  await p.drop(["/home/learner/plot.png"]);
  await p.click("send");
  await p.type("and more");
  answer.give({ code: 0, stdout: "", stderr: "" });
  await flush();
  assert.match(p.text(), /Could not confirm/);
  await p.click("to-t1");
  assert.match(p.text(), /Could not confirm/);
});

// A session that ends while the learner reads it.

const examiner = session("t5", "examiner", at("14:30"), { topic: "rust" });
const lastWords = say("m1", examiner, at("14:40"), { text: "Your objection is filed. The dean rules on it next." });
const deanWrites = say("m2", dean, at("14:50"), { text: "I have the appeal." });
const examinerGone = (results = []) => ({ id: "t5", role: "examiner", run: examiner.run, closed: at("14:45"), results });
const BOTH = ["/vault/.opsimath/messages.jsonl", "/vault/.opsimath/sessions.json"];

test("a session that ends while the learner reads it stays in view, and the box offers to go to who is next", async () => {
  const p = await open({ sessions: [dean, examiner], messages: [lastWords] });
  await p.show("conversation");
  assert.equal(p.view.to().session.id, "t5", "the box writes to the examiner");
  const scrolled = p.herdr.scrolled;
  await p.change({ sessions: [dean], past: [examinerGone()], messages: [lastWords, deanWrites] }, BOTH);
  const text = p.text();
  assert.equal(p.herdr.scrolled, scrolled, "nothing scrolls by itself");
  assert.ok(text.lastIndexOf("Your objection is filed") > text.indexOf("Planning"), "the examiner's words stay at the bottom, the dean's run folded above");
  assert.doesNotMatch(text, /I have the appeal/, "the dean's words are not opened for the learner");
  assert.equal(p.drawn("answer"), null, "the box does not quietly write to the dean");
  assert.match(text, /The examiner has closed\. The dean is open and has written\./);
  assert.match(said(p.find("go-next")), /^Go to the dean$/);
  await p.click("go-next");
  assert.ok(p.drawn("answer"));
  assert.match(p.text(), /To the dean/);
  assert.ok(p.herdr.scrolled > scrolled, "going there brings its newest words into view");
  assert.ok(p.text().lastIndexOf("I have the appeal") > p.text().lastIndexOf("Your objection is filed"));
});

test("a session that ends with nobody next says so, and offers what the panel offers with nobody open", async () => {
  const p = await open({ sessions: [examiner], messages: [lastWords] });
  await p.show("conversation");
  await p.change({ sessions: [], past: [examinerGone()] }, BOTH);
  assert.match(p.text(), /The examiner has closed\. Nobody else is open\. Ask the dean, or start a lesson from the plan\./);
  assert.equal(p.drawn("go-next"), null);
  await p.change({ sessions: [tutor] });
  assert.match(p.text(), /The examiner has closed\. The tutor is open\./);
  assert.equal(p.drawn("answer"), null, "a session that opens later does not take the box either");
  assert.match(said(p.find("go-next")), /^Go to the tutor$/);
});

test("words waiting for a session that ends keep their rule, and clearing them offers who is next", async () => {
  const p = await open({ sessions: [dean, examiner], messages: [lastWords] });
  await p.show("conversation");
  await p.type("one more thing");
  await p.change({ sessions: [dean], past: [examinerGone()], messages: [lastWords, deanWrites] }, BOTH);
  assert.match(p.text(), /To the examiner · closed\. Your message stays here: clear the box, or ask the dean\./);
  assert.ok(p.text().lastIndexOf("Your objection is filed") > p.text().indexOf("Planning"));
  await p.type("");
  assert.equal(p.drawn("answer"), null);
  assert.match(p.text(), /The examiner has closed\. The dean is open and has written\./);
});

test("a learner on the Plan tab is not moved when the session ends", async () => {
  const p = await open({ sessions: [dean, examiner], messages: [lastWords] });
  await p.show("plan");
  await p.change({ sessions: [dean], past: [examinerGone()], messages: [lastWords, deanWrites] }, BOTH);
  assert.equal(p.view.tab(), "plan");
  await p.show("conversation");
  assert.match(p.text(), /To the dean/);
  assert.doesNotMatch(p.text(), /has closed\./);
});

test("a learner reading another conversation is not moved when the box's session ends", async () => {
  const p = await open({ sessions: [dean, examiner], messages: [say("m0", dean, at("14:05")), lastWords] });
  await p.show("conversation");
  p.sized("chat", 400);
  p.sized("box-chapter", 200);
  await p.scroll({ viewport: 400, content: 1600, away: 900 });
  const scrolled = p.herdr.scrolled;
  await p.change({ sessions: [dean], past: [examinerGone()], messages: [say("m0", dean, at("14:05")), lastWords, deanWrites] }, BOTH);
  assert.equal(p.herdr.scrolled, scrolled);
});

test("an examiner's ended run says for each lesson whether it passed and how its level moved", async () => {
  const opens = new Date(2026, 10, 27, 9, 0).toISOString();
  const results = [
    { kind: "gate", node: "rust/r1", passed: true, at: at("14:35"), session: "t5", appeal: null, appealable: false, level_before: 3, level_after: 4,
      next: { after: "date", kind: "review", opens } },
    { kind: "review", node: "rust/r2", passed: false, at: at("14:38"), session: "t5", appeal: null, appealable: true, level_before: 3, level_after: 2,
      next: { after: "level", kind: "review", level: 3 } },
    { kind: "teach", node: "rust/r3", passed: true, at: at("14:39"), session: "t5", appeal: null, appealable: false, level_before: 5, level_after: 5, next: null },
  ];
  const plan = today({ results: results.slice(1, 2), titles: { "rust/r1": "Ownership", "rust/r2": "Borrowing", "rust/r3": "Lifetimes" } });
  const p = await open({ sessions: [examiner], messages: [lastWords], plan });
  await p.show("conversation");
  await p.change({ sessions: [], past: [examinerGone(results)] }, BOTH);
  const text = p.text();
  assert.match(text, /Exam on Ownership: confirmed\. Now: confirmed\./);
  assert.doesNotMatch(text, /Level went up|Level went down|Level stayed|Next: a review/);
  assert.match(text, /Quick check on Borrowing: needs another look\./);
  assert.match(text, /Teach-back on Lifetimes: confirmed\./);
  assert.match(said(p.find(/^appeal-end-rust\/r2-/)), /Appeal this result/, "a result that did not pass can still be appealed");
});

// A reason files were not attached goes when the learner presses something that reaches a
// session, and only then.

const refusedFor = async (p, change) => {
  const gate = deferred();
  p.herdr.inspecting = gate.promise;
  await p.drop(["/home/learner/plot.png"]);
  await change();
  gate.give(null);
  await flush();
  assert.match(p.text(), /Not attached: the tutor has closed\./);
};

test("Ask the dean with a dean open takes the reason away along with the stranded words", async () => {
  const p = await open({ sessions: [dean, tutor] });
  await p.show("conversation");
  await p.type("for the tutor");
  await refusedFor(p, () => p.change({ sessions: [dean] }));
  await p.click("go-ask-dean");
  assert.match(p.text(), /To the dean/);
  assert.doesNotMatch(p.text(), /Not attached/);
});

test("Ask the dean starting a dean for stranded words takes the reason away", async () => {
  const p = await open({ sessions: [tutor], answer: { start: () => new Promise(() => {}) } });
  await p.show("conversation");
  await p.type("for the tutor");
  await refusedFor(p, () => p.change({ sessions: [] }));
  await p.click("start-ask-dean");
  assert.match(p.text(), /To the dean · starting/);
  assert.doesNotMatch(p.text(), /Not attached/);
});

test("Ask the dean after a dean did not open takes the reason away", async () => {
  const { p, start } = await appealWaiting();
  await p.show("conversation");
  const gate = deferred();
  p.herdr.inspecting = gate.promise;
  await p.drop(["/home/learner/plot.png"]);
  start.give(refused("error: no agent is set up"));
  await flush();
  gate.give(null);
  await flush();
  assert.match(p.text(), /Not attached: the dean did not open\./);
  await p.click("start-ask-dean");
  assert.doesNotMatch(p.text(), /Not attached/);
});

test("Ask the dean from an empty box takes the reason away", async () => {
  const p = await open({ sessions: [tutor], answer: { start: () => new Promise(() => {}) } });
  await p.show("conversation");
  await refusedFor(p, () => p.change({ sessions: [] }));
  await p.click("start-ask-dean");
  assert.doesNotMatch(p.text(), /Not attached/);
});

test("Start in the Next card after a session ended takes the reason away", async () => {
  const plan = today({ agenda: [{ kind: "lesson", nodes: ["rust/r2"], topic: "rust", status: "today", minutes: 30, start: ["tutor", "rust", "r2"] }] });
  const p = await open({ sessions: [tutor], messages: [say("m1", tutor, at("14:20"))], plan, answer: { start: () => new Promise(() => {}) },
    disk: { "/home/learner/dir": "folder" } });
  await p.show("conversation");
  await p.drop(["/home/learner/dir"]);
  await p.change({ sessions: [], past: [{ id: "t2", role: "tutor", run: tutor.run, closed: at("14:50") }] }, BOTH);
  assert.match(p.text(), /The tutor has closed\./);
  assert.match(p.text(), /Not attached: \/home\/learner\/dir is a folder/);
  await p.click(/^start-(?!ask-dean)/);
  assert.doesNotMatch(p.text(), /Not attached/);
});

test("a drop refused while a send is on its way stays when the send arrives, whatever the box fires", async () => {
  const answer = deferred();
  const p = await conversation([], { disk: { "/home/learner/dir": "folder" }, answer: { tell: () => answer.promise } });
  await p.type("hello");
  await p.enter();
  await p.drop(["/home/learner/dir"]);
  assert.match(p.text(), /Not attached: \/home\/learner\/dir is a folder/);
  answer.give(json({ delivered: true }));
  await flush();
  assert.equal(p.view.box.value(), "");
  assert.match(p.text(), /Not attached: \/home\/learner\/dir is a folder/);
});

// The stay's six faults of the fifth review, and its smaller items.

const stayOnExaminer = async (others, extra = {}) => {
  const p = await open({ sessions: [examiner, ...others], messages: [lastWords], ...extra });
  await p.show("conversation");
  assert.equal(p.view.to().session.id, "t5");
  return p;
};
const awayFor = async (p, minutes) => {
  p.herdr.window.active = false;
  await p.pass(minutes * 60000);
  p.herdr.window.active = true;
  await p.point();
};

test("five minutes away ends the stay, whatever hand-off or tab it was left in", async () => {
  const tutorNext = session("t2", "tutor", at("14:45"), { topic: "rust", node: "r1" });
  const asking = { ...dean, question: "q1" };
  const cases = [
    ["an examiner hands off to a tutor", [], { sessions: [tutorNext] }, /To the tutor/],
    ["the dean has a question open", [dean], { sessions: [asking] }, /To the dean/],
    ["only the dean was open", [], { sessions: [] }, /Nobody is open/],
  ];
  for (const [what, others, after, box] of cases) {
    const p = await stayOnExaminer(others);
    await p.change({ ...after, past: [examinerGone()] }, BOTH);
    assert.match(p.text(), /The examiner has closed\./, what);
    await awayFor(p, 6);
    await p.show("conversation");
    assert.doesNotMatch(p.text(), /has closed\./, what);
    assert.match(p.text(), box, what);
  }
  const p = await stayOnExaminer([dean]);
  await p.change({ sessions: [dean], past: [examinerGone()], messages: [lastWords, deanWrites] }, BOTH);
  await p.show("plan");
  await p.show("conversation");
  assert.match(p.text(), /The examiner has closed\./, "a look at the plan does not end it");
  await p.show("plan");
  await awayFor(p, 6);
  await p.show("conversation");
  assert.doesNotMatch(p.text(), /has closed\./, "away from the plan tab ends it too");
});

test("a new day ends the stay", async () => {
  const p = await stayOnExaminer([dean]);
  await p.change({ sessions: [dean], past: [examinerGone()], messages: [lastWords, deanWrites] }, BOTH);
  assert.match(p.text(), /The examiner has closed\./);
  now += 24 * 3600000;
  p.view.refresh(p.cx);
  await flush();
  assert.doesNotMatch(p.text(), /has closed\./);
  assert.match(p.text(), /To the dean/);
});

test("scrolled up into another conversation, the box's session ending does not stay; scrolled back down, it does", async () => {
  const older = say("m0", dean, at("14:05"));
  for (const back of [null, "scroll", "button"]) {
    const p = await open({ sessions: [dean, examiner], messages: [older, lastWords] });
    await p.show("conversation");
    p.sized("chat", 400);
    p.sized("box-chapter", 200);
    await p.scroll({ viewport: 400, content: 1600, away: 900 });
    if (back) {
      await p.change({ messages: [older, lastWords, say("m3", examiner, at("14:42"))] }, ["/vault/.opsimath/messages.jsonl"]);
      if (back === "scroll") await p.scroll({ viewport: 400, content: 1600, away: 0 });
      else await p.click("new-messages");
    }
    await p.change({ sessions: [dean], past: [examinerGone()] }, BOTH);
    if (back) {
      assert.match(p.text(), /The examiner has closed\./, `back by ${back}`);
    } else {
      assert.equal(p.view.stay.run, null);
      assert.ok(p.drawn("answer"), "the box writes to whom it would");
      assert.match(p.text(), /To the dean/);
    }
  }
});

test("while staying, a next session that closes too, or two that close at once, stay folded above", async () => {
  for (const together of [false, true]) {
    const p = await stayOnExaminer([dean]);
    if (!together) await p.change({ sessions: [dean], past: [examinerGone()], messages: [lastWords, deanWrites] }, BOTH);
    await p.change({ sessions: [], past: [examinerGone(), { id: "t1", role: "dean", run: dean.run, closed: at("14:55") }],
      messages: [lastWords, deanWrites] }, BOTH);
    const text = p.text();
    assert.match(text, /The examiner has closed\. Nobody else is open/, `together: ${together}`);
    assert.doesNotMatch(text, /I have the appeal/, "the dean's words stay folded");
    assert.doesNotMatch(text, /The session with the dean ended/);
    assert.ok(text.lastIndexOf("Your objection is filed") > text.indexOf("Planning"));
  }
});

test("a run struck, or one that said nothing, is not stayed on", async () => {
  const p = await stayOnExaminer([dean]);
  await p.change({ sessions: [dean], past: [examinerGone()], messages: [{ ...lastWords, struck: true }, deanWrites] }, BOTH);
  assert.equal(p.view.stay.run, null);
  assert.ok(p.drawn("answer"));
  const quiet = await open({ sessions: [dean, examiner], messages: [] });
  await quiet.show("conversation");
  await quiet.change({ sessions: [dean], past: [examinerGone()] }, BOTH);
  assert.equal(quiet.view.stay.run, null);
  assert.match(quiet.text(), /To the dean/);
});

test("a stay ends when its run is struck", async () => {
  const p = await stayOnExaminer([dean]);
  await p.change({ sessions: [dean], past: [examinerGone()], messages: [lastWords, deanWrites] }, BOTH);
  assert.match(p.text(), /The examiner has closed\./);
  await p.change({ messages: [{ ...lastWords, struck: true }, deanWrites] }, ["/vault/.opsimath/messages.jsonl"]);
  assert.equal(p.view.stay.run, null);
  assert.match(p.text(), /To the dean/);
});

test("files given for another session that arrive while staying wait as a draft for the run stayed on, with no Send that does nothing", async () => {
  const p = await open({ sessions: [dean, examiner], messages: [lastWords] });
  await p.show("conversation");
  await p.click("to-t1");
  const gate = deferred();
  p.herdr.inspecting = gate.promise;
  await p.drop(["/home/learner/plot.png"]);
  await p.click("to-t5");
  await p.change({ sessions: [dean], past: [examinerGone()], messages: [lastWords, deanWrites] }, BOTH);
  gate.give(null);
  await flush();
  assert.ok(p.drawn("attached-0"));
  assert.match(p.text(), /To the examiner · closed\. Your message stays here/);
  assert.equal(p.drawn("send"), null, "no Send is offered");
  assert.ok(p.text().lastIndexOf("Your objection is filed") > p.text().indexOf("Planning"));
});

test("a next step whose time has come reads as open now, and a regrade reads plainly", async () => {
  const past = new Date(2026, 10, 23, 15, 0).toISOString();
  const results = [
    { kind: "teach", node: "rust/r1", passed: false, at: at("14:35"), session: "t5", appeal: null, appealable: false, level_before: 4, level_after: 4,
      next: { after: "date", kind: "teach", opens: past } },
    { kind: "gate", node: "rust/r2", passed: false, at: at("14:36"), session: "t5", appeal: "regraded", appealable: false, level_before: 3, level_after: 4,
      next: null },
  ];
  const plan = today({ titles: { "rust/r1": "Ownership", "rust/r2": "Borrowing" } });
  const p = await open({ sessions: [examiner], messages: [lastWords], plan });
  await p.show("conversation");
  await p.change({ sessions: [], past: [examinerGone(results)] }, BOTH);
  assert.match(p.text(), /Teach-back on Ownership: needs another look\. Next: a teach-back, open now\./);
  assert.match(p.text(), /Exam on Borrowing: Appeal decided: confirmed\. Now: confirmed\./);
  assert.doesNotMatch(p.text(), /Level stayed|Level went|on Yesterday|: regraded:|regraded as/);
});

test("two sessions of one role are told apart in the line by their subject", async () => {
  const goTutor = session("t7", "tutor", at("14:20"), { topic: "go" });
  const rustTutor = session("t2", "tutor", at("14:10"), { topic: "rust", node: "r1" });
  const p = await open({ sessions: [rustTutor, goTutor], messages: [say("m1", rustTutor, at("14:30"))],
    plan: today({ topic_titles: { rust: "Rust", go: "Go" } }) });
  await p.show("conversation");
  await p.change({ sessions: [goTutor], past: [{ id: "t2", role: "tutor", run: rustTutor.run, closed: at("14:45") }] }, BOTH);
  assert.match(p.text(), /The tutor for Rust has closed\. The tutor for Go is open\./);
  assert.match(said(p.find("go-next")), /^Go to the tutor for Go$/);
});

test("no stay on a run the bottom already left, whatever the learner is doing", async () => {
  const cases = [
    ["typing to the session that spoke", async (p) => { await p.type("my answer"); }, /To the dean/],
    ["talking with it", async (p) => {
      await p.change({ messages: [lastWords, deanWrites, { id: "m3", ts: at("14:51"), session: "t1", role: "dean", kind: "tell", delivered: true, run: dean.run, text: "ok" },
        say("m4", dean, at("14:52"))] }, ["/vault/.opsimath/messages.jsonl"]);
    }, /To the dean/],
    ["on the Plan tab", async (p) => { await p.show("plan"); }, /To the dean/],
    ["scrolled up", async (p) => {
      p.sized("chat", 400);
      p.sized("box-chapter", 200);
      await p.scroll({ viewport: 400, content: 1600, away: 900 });
    }, /To the dean/],
  ];
  for (const [what, doing, box] of cases) {
    const p = await stayOnExaminer([dean]);
    await p.change({ messages: [lastWords, deanWrites] }, ["/vault/.opsimath/messages.jsonl"]);
    assert.equal(p.view.to().session.id, "t1", "the dean took the bottom by speaking");
    await doing(p);
    await p.change({ sessions: [dean], past: [examinerGone()] }, BOTH);
    await p.show("conversation");
    assert.equal(p.view.stay.run, null, what);
    assert.doesNotMatch(p.text(), /has closed\./, what);
    assert.match(p.text(), box, what);
  }
});

test("a dean being started is named as opening, while staying and after Ask the dean", async () => {
  const plan = today({ agenda: [{ kind: "placement", nodes: ["rust/r2"], topic: "rust", status: "today", minutes: 10, start: ["dean", "rust", "r2"] }] });
  const p = await stayOnExaminer([], { plan, answer: { start: () => new Promise(() => {}) } });
  await p.change({ sessions: [], past: [examinerGone()] }, BOTH);
  assert.match(p.text(), /The examiner has closed\. Nobody else is open/);
  await p.click(/^start-step:dean/);
  assert.match(p.text(), /The dean is opening\./, "a placement check starting names the dean");
  assert.doesNotMatch(p.text(), /Nobody is open/);
  const ask = await stayOnExaminer([], { answer: { start: () => new Promise(() => {}) } });
  await ask.change({ sessions: [], past: [examinerGone()] }, BOTH);
  await ask.click("start-ask-dean");
  assert.match(ask.text(), /The dean is opening\./);
  assert.doesNotMatch(ask.text(), /Nobody is open/);
});

test("while staying, the Next card does not say to write below", async () => {
  const p = await stayOnExaminer([dean], { map: [] });
  await p.change({ sessions: [dean], past: [examinerGone()] }, BOTH);
  assert.match(p.text(), /The examiner has closed\. The dean is open\./);
  assert.match(p.text(), /Next/, "the card offers the next step");
  assert.doesNotMatch(p.text(), /Write to the dean below/);
});

// Away by the clock, and the stay's smaller items.

test("away is measured by the clock: five and a half minutes, a sleep, a night", async () => {
  const away = [
    ["five and a half minutes with nobody open", [], { sessions: [] }, async (p) => awayFor(p, 5.5)],
    ["five and a half minutes after a look at the plan", [], { sessions: [] }, async (p) => { await p.show("plan"); await p.show("conversation"); await awayFor(p, 5.5); }],
    ["a sleep of twenty minutes with the window in front", [dean], { sessions: [dean] }, async (p) => { now += 20 * 60000; await p.point(); }],
    ["a sleep overnight", [dean], { sessions: [dean] }, async (p) => { now += 14 * 3600000; await p.point(); }],
  ];
  for (const [what, others, after, gone] of away) {
    const p = await stayOnExaminer(others);
    await p.change({ ...after, past: [examinerGone()] }, BOTH);
    assert.match(p.text(), /The examiner has closed\./, what);
    await gone(p);
    await p.show("conversation");
    assert.equal(p.view.stay.run, null, what);
    assert.doesNotMatch(p.text(), /has closed\./, what);
  }
  const p = await stayOnExaminer([dean]);
  await p.change({ sessions: [dean], past: [examinerGone()] }, BOTH);
  now += 4 * 60000;
  await p.point();
  assert.match(p.text(), /The examiner has closed\./, "four minutes is not away");
});

test("a stay that ends by itself leaves the panel watching the new bottom, and at its newest words", async () => {
  const p = await stayOnExaminer([dean, tutor]);
  await p.click("to-t1");
  await p.click("to-t5");
  await p.change({ sessions: [dean, tutor], past: [examinerGone()], messages: [lastWords, deanWrites] }, BOTH);
  assert.match(p.text(), /The examiner has closed\./);
  const scrolled = p.herdr.scrolled;
  await p.change({ messages: [{ ...lastWords, struck: true }, deanWrites] }, ["/vault/.opsimath/messages.jsonl"]);
  assert.equal(p.view.stay.run, null);
  assert.ok(p.herdr.scrolled > scrolled, "it lands at the newest words of the bottom");
  const bottom = p.view.to().session.id;
  await p.change({ sessions: [bottom === "t1" ? tutor : dean], past: [examinerGone(), { id: bottom, role: bottom === "t1" ? "dean" : "tutor", run: bottom === "t1" ? dean.run : tutor.run, closed: at("14:58") }] }, BOTH);
  assert.equal(p.view.stay.run?.id, bottom, "the next close is seen");
});

test("while staying, a box holding a draft for the closed run takes no new files", async () => {
  const p = await stayOnExaminer([dean]);
  await p.type("for the examiner");
  await p.change({ sessions: [dean], past: [examinerGone()], messages: [lastWords, deanWrites] }, BOTH);
  assert.match(p.text(), /To the examiner · closed/);
  assert.equal(p.drawn("attach-files"), null, "no button to attach");
  assert.ok(!p.takesDrops(), "and nothing takes a drop");
});

test("a second appeal during a stay joins the one waiting, and the stay holds", async () => {
  const twoFails = today({ agenda: [{ kind: "gate", nodes: ["rust/r1", "rust/r2"], topic: "rust", status: "done", minutes: 20 }],
    results: ["rust/r1", "rust/r2"].map((node) => ({ kind: "gate", node, at: at("14:35"), passed: false, appealable: true, session: "t5" })),
    titles: { "rust/r1": "Ownership", "rust/r2": "Borrowing" } });
  const p = await open({ sessions: [examiner], messages: [lastWords], plan: twoFails });
  await p.show("conversation");
  await p.show("plan");
  await p.click(/^appeal-done-rust\/r1-/);
  await p.change({ sessions: [], past: [examinerGone()] }, BOTH);
  await p.show("conversation");
  assert.equal(p.view.stay.run?.id, "t5");
  await p.show("plan");
  await p.click(/^appeal-done-rust\/r2-/);
  assert.equal(p.view.stay.run?.id, "t5", "the stay holds");
  assert.match(p.view.box.value(), /Ownership[\s\S]*Borrowing/);
  assert.match(p.text(), /To the examiner · closed/);
});

test("the closed role is named with its subject only when another of its role is open", async () => {
  const goTutor = session("t7", "tutor", at("14:20"), { topic: "go" });
  const rustTutor = session("t2", "tutor", at("14:10"), { topic: "rust", node: "r1" });
  const p = await stayOnExaminer([goTutor, rustTutor], { plan: today({ topic_titles: { rust: "Rust", go: "Go" } }) });
  await p.change({ sessions: [goTutor, rustTutor], past: [examinerGone()] }, BOTH);
  assert.match(p.text(), /The examiner has closed\. The tutor for (Go|Rust) is open\./);
});

test("a start that finishes during a stay does not move the stayed conversation", async () => {
  const start = deferred();
  const plan = today({ agenda: [{ kind: "lesson", nodes: ["rust/r2"], topic: "rust", status: "today", minutes: 30, start: ["tutor", "rust", "r2"] }] });
  const p = await stayOnExaminer([], { plan, answer: { start: () => start.promise } });
  await p.show("plan");
  await p.click(/^start-step/);
  await p.show("conversation");
  await p.change({ sessions: [], past: [examinerGone()] }, BOTH);
  assert.match(p.text(), /The examiner has closed\./);
  const scrolled = p.herdr.scrolled;
  p.herdr.opsi.sessions = [session("t9", "tutor", at("15:00"), { topic: "rust", node: "r2" })];
  start.give(opened("t9", "tutor", "15:00"));
  await flush();
  assert.equal(p.herdr.scrolled, scrolled);
  assert.equal(p.view.stay.run?.id, "t5");
  assert.match(p.text(), /The examiner has closed\. The tutor is open\./);
});

test("\"has written\" only when the next session itself has said something", async () => {
  const p = await stayOnExaminer([dean]);
  const told = { id: "m3", ts: at("14:45"), session: "t1", role: "dean", kind: "tell", delivered: true, run: dean.run, text: "hello dean" };
  await p.change({ sessions: [dean], past: [examinerGone()], messages: [lastWords, told] }, BOTH);
  assert.match(p.text(), /The examiner has closed\. The dean is open\./);
  assert.doesNotMatch(p.text(), /has written/);
});

// Follow-ups: a look after the box changes hands, away while a stay would begin, and a
// learner known to be there by everything they do.

test("whatever changes whom the box writes to is followed by a look at once", async () => {
  const draftThenDeanSpeaks = async () => {
    const p = await stayOnExaminer([dean]);
    await p.type("for the examiner");
    await p.change({ messages: [lastWords, deanWrites] }, ["/vault/.opsimath/messages.jsonl"]);
    assert.equal(p.view.to().session.id, "t5", "the draft holds the box to the examiner");
    return p;
  };
  // Cleared, then typing to the dean that spoke: the examiner closing does not stay.
  let p = await draftThenDeanSpeaks();
  await p.type("");
  await p.type("to the dean");
  await p.change({ sessions: [dean], past: [examinerGone()] }, BOTH);
  assert.equal(p.view.stay.run, null, "typing to the dean");
  assert.match(p.text(), /To the dean/);
  // Cleared and reading the dean: the examiner closing does not stay.
  p = await draftThenDeanSpeaks();
  await p.type("");
  await p.change({ sessions: [dean], past: [examinerGone()] }, BOTH);
  assert.equal(p.view.stay.run, null, "reading the dean");
  // Cleared and reading the dean: the dean closing stays on the dean.
  p = await draftThenDeanSpeaks();
  await p.type("");
  await p.change({ sessions: [examiner], past: [{ id: "t1", role: "dean", run: dean.run, closed: at("14:55") }] }, BOTH);
  assert.equal(p.view.stay.run?.id, "t1", "the dean now read");
  // A stranded draft cleared: the session it reveals closing stays.
  p = await stayOnExaminer([dean]);
  await p.type("for the examiner");
  await p.show("plan");
  await p.change({ sessions: [dean], past: [examinerGone()], messages: [lastWords, deanWrites] }, BOTH);
  await p.show("conversation");
  await p.type("");
  await p.change({ sessions: [], past: [examinerGone(), { id: "t1", role: "dean", run: dean.run, closed: at("14:55") }] }, BOTH);
  assert.equal(p.view.stay.run?.id, "t1", "after a stranded draft");
  // The last file taken off: the dean now read stays when it closes.
  p = await stayOnExaminer([dean]);
  await p.drop(["/home/learner/plot.png"]);
  await p.change({ messages: [lastWords, deanWrites] }, ["/vault/.opsimath/messages.jsonl"]);
  await p.click("attached-off-0");
  await p.change({ sessions: [examiner], past: [{ id: "t1", role: "dean", run: dean.run, closed: at("14:55") }] }, BOTH);
  assert.equal(p.view.stay.run?.id, "t1", "after taking the file off");
  // A drop for the examiner landing after the dean spoke: the dean closing does not stay.
  p = await stayOnExaminer([dean]);
  const gate = deferred();
  p.herdr.inspecting = gate.promise;
  await p.drop(["/home/learner/plot.png"]);
  await p.change({ messages: [lastWords, deanWrites] }, ["/vault/.opsimath/messages.jsonl"]);
  gate.give(null);
  await flush();
  assert.equal(p.view.to().session.id, "t5");
  await p.change({ sessions: [examiner], past: [{ id: "t1", role: "dean", run: dean.run, closed: at("14:55") }] }, BOTH);
  assert.equal(p.view.stay.run, null, "a drop landing");
  assert.match(p.text(), /To the examiner/);
});

test("a session that closes while the learner is away is simply closed when they come back", async () => {
  let p = await stayOnExaminer([dean]);
  p.herdr.window.active = false;
  await p.pass(10 * 60000);
  await p.change({ sessions: [dean], past: [examinerGone()] });
  assert.equal(p.view.stay.run, null, "behind the window");
  p.herdr.window.active = true;
  await p.point();
  assert.doesNotMatch(p.text(), /has closed\./);
  p = await stayOnExaminer([dean]);
  now += 20 * 60000;
  await p.change({ sessions: [dean], past: [examinerGone()] });
  assert.equal(p.view.stay.run, null, "during a sleep");
});

test("a stay holding when a laptop sleeps ends at the first look after waking, without the pointer", async () => {
  const p = await stayOnExaminer([dean]);
  await p.change({ sessions: [dean], past: [examinerGone()], messages: [lastWords, deanWrites] }, BOTH);
  assert.match(p.text(), /The examiner has closed\./);
  p.herdr.terminals = [{ address: "t1", status: "idle" }];
  await p.pass(1500);
  const refreshes = p.herdr.calls.length;
  p.sleep(20 * 60000);
  await p.pass(1500);
  assert.equal(p.herdr.calls.length, refreshes, "nothing was read again: the tick alone saw the gap");
  assert.equal(p.view.stay.run, null);
  assert.doesNotMatch(p.text(), /has closed\./);
});

test("five minutes away is five minutes: what the learner does and the tick keep the time", async () => {
  for (const [what, before, gone] of [["a quiet read, then 4 min 15 s away", 50000, 255000], ["a pause, then 4 min 59 s away", 2000, 299000]]) {
    const p = await stayOnExaminer([dean]);
    await p.change({ sessions: [dean], past: [examinerGone()], messages: [lastWords, deanWrites] }, BOTH);
    await p.point();
    await p.pass(before);
    p.herdr.window.active = false;
    await p.pass(gone);
    p.herdr.window.active = true;
    await p.point();
    assert.match(p.text(), /The examiner has closed\./, what);
  }
  const p = await stayOnExaminer([dean]);
  await p.change({ sessions: [dean], past: [examinerGone()], messages: [lastWords, deanWrites] }, BOTH);
  await p.point();
  p.view.seenAt -= 4 * 60000;
  await p.scroll({ viewport: 400, content: 1600, away: 0 });
  now += 2 * 60000;
  await p.point();
  assert.match(p.text(), /The examiner has closed\./, "scrolling counts as being there");
});

test("a clock that jumps back five minutes or more counts as away; a small step does not", async () => {
  const p = await stayOnExaminer([dean]);
  await p.change({ sessions: [dean], past: [examinerGone()], messages: [lastWords, deanWrites] }, BOTH);
  now -= 2000;
  await p.point();
  assert.match(p.text(), /The examiner has closed\./);
  now -= 10 * 60000;
  await p.point();
  assert.equal(p.view.stay.run, null);
});

test("nothing ticks for a held conversation alone", async () => {
  const quiet = session("t5", "examiner", at("14:30"));
  const p = await open({ sessions: [quiet] });
  await p.show("conversation");
  await p.change({ sessions: [], past: [examinerGone()] }, BOTH);
  assert.equal(p.view.stay.run, null);
  assert.ok(p.view.chosen?.held, "the conversation is held");
  await p.pass(3000);
  assert.equal(p.ticking(), 0);
});

test("the closed role gets its subject only when the one open next shares its role", async () => {
  const goTutor = session("t7", "tutor", at("14:20"), { topic: "go" });
  const rustTutor = session("t2", "tutor", at("14:10"), { topic: "rust", node: "r1" });
  const p = await open({ sessions: [rustTutor, goTutor, dean], messages: [say("m1", rustTutor, at("14:30"))],
    plan: today({ topic_titles: { rust: "Rust", go: "Go" } }) });
  await p.show("conversation");
  await p.change({ sessions: [goTutor, dean], past: [{ id: "t2", role: "tutor", run: rustTutor.run, closed: at("14:45") }],
    messages: [say("m1", rustTutor, at("14:30")), say("m2", dean, at("14:50"))] }, BOTH);
  assert.match(p.text(), /The tutor has closed\. The dean is open and has written\./);
});

test("a pending reply logged while sending does not show as unconfirmed before delivery settles", async () => {
  const asking = session("t5", "examiner", at("14:30"), { topic: "rust", question: "m1" });
  const question = say("m1", asking, at("14:40"), { kind: "ask", state: "open", text: "Start those now, or stop for today?" });
  const pending = { id: "m2", ts: at("15:00"), session: "t5", role: "examiner", kind: "reply", answers: "m1", text: "Stop for today", run: asking.run, delivered: null };
  const answer = deferred();
  const p = await open({ sessions: [asking], messages: [question], answer: { reply: () => answer.promise } });
  await p.type("Stop for today");
  await p.enter();
  assert.match(p.text(), /Sending to the examiner/);
  await p.change({ messages: [question, pending] }, ["/vault/.opsimath/messages.jsonl"]);
  assert.doesNotMatch(p.text(), /Stop for today/);
  assert.doesNotMatch(p.text(), /Could not confirm that it arrived/);
  assert.equal(p.view.box.value(), "Stop for today");
  const arrived = { ...pending, delivered: true };
  await p.change({ messages: [question, arrived], sessions: [{ ...asking, question: null }] }, BOTH);
  // While the send is still settling, the delivered line stays out of the conversation so
  // text does not appear both in the conversation and in the locked box.
  assert.doesNotMatch(p.text(), /Stop for today/);
  assert.match(p.text(), /Sending to the examiner/);
  assert.equal(p.view.box.value(), "Stop for today");
  answer.give(json({ delivered: true }));
  await flush();
  assert.equal((p.text().match(/Stop for today/g) ?? []).length, 1);
  assert.doesNotMatch(p.text(), /Could not confirm/);
  assert.equal(p.view.box.value(), "");
});

test("a refused reply logged before delivery settles does not show both in the conversation and under Sending", async () => {
  const asking = session("t5", "examiner", at("14:30"), { topic: "rust", question: "m1" });
  const question = say("m1", asking, at("14:40"), { kind: "ask", state: "open", text: "Start those now, or stop for today?" });
  const refused = { id: "m2", ts: at("15:00"), session: "t5", role: "examiner", kind: "reply", answers: "m1", text: "Stop for today", run: asking.run, delivered: false, reason: "the examiner is still working" };
  const answer = deferred();
  const p = await open({ sessions: [asking], messages: [question], answer: { reply: () => answer.promise } });
  await p.type("Stop for today");
  await p.enter();
  await p.change({ messages: [question, refused] }, ["/vault/.opsimath/messages.jsonl"]);
  assert.doesNotMatch(p.text(), /Stop for today/);
  assert.doesNotMatch(p.text(), /Not delivered/);
  assert.match(p.text(), /Sending to the examiner/);
  answer.give(json({ delivered: false, reason: "the examiner is still working" }));
  await flush();
  assert.match(p.text(), /Not delivered to the examiner/);
  assert.equal(p.view.box.value(), "Stop for today");
});

test("an external tell landing before an in-app tell stays visible while only the in-app tell is hidden", async () => {
  const hello = say("m1", dean, at("14:40"), { text: "Hello" });
  const outside = { id: "m2", ts: at("15:00"), session: "t1", role: "dean", kind: "tell", text: "First tell outside", run: dean.run, delivered: true };
  const pending = { id: "m3", ts: at("15:00"), session: "t1", role: "dean", kind: "tell", text: "Second tell from app", run: dean.run, delivered: null };
  const answer = deferred();
  const p = await open({ sessions: [dean], messages: [hello], answer: { tell: () => answer.promise } });
  await p.show("conversation");
  await p.type("Second tell from app");
  await p.enter();
  await p.change({ messages: [hello, outside] }, ["/vault/.opsimath/messages.jsonl"]);
  assert.match(p.text(), /First tell outside/);
  assert.doesNotMatch(p.text(), /Second tell from app/);
  await p.change({ messages: [hello, outside, pending] }, ["/vault/.opsimath/messages.jsonl"]);
  assert.match(p.text(), /First tell outside/);
  assert.doesNotMatch(p.text(), /Second tell from app/);
  assert.doesNotMatch(p.text(), /Could not confirm/);
  const settled = { ...pending, delivered: true };
  await p.change({ messages: [hello, outside, settled] }, ["/vault/.opsimath/messages.jsonl"]);
  assert.doesNotMatch(p.text(), /Second tell from app/);
  answer.give(json({ delivered: true }));
  await flush();
  assert.match(p.text(), /First tell outside/);
  assert.equal((p.text().match(/Second tell from app/g) ?? []).length, 1);
  assert.equal(p.view.box.value(), "");
});

test("a pending line left behind once sending ends still shows as unconfirmed", async () => {
  const asking = session("t5", "examiner", at("14:30"), { topic: "rust", question: "m1" });
  const question = say("m1", asking, at("14:40"), { kind: "ask", state: "open", text: "Start those now, or stop for today?" });
  const pending = { id: "m2", ts: at("15:00"), session: "t5", role: "examiner", kind: "reply", answers: "m1", text: "Stop for today", run: asking.run, delivered: null };
  const answer = deferred();
  const p = await open({ sessions: [asking], messages: [question], answer: { reply: () => answer.promise } });
  await p.type("Stop for today");
  await p.enter();
  await p.change({ messages: [question, pending] }, ["/vault/.opsimath/messages.jsonl"]);
  assert.doesNotMatch(p.text(), /Could not confirm that it arrived/);
  answer.give({ code: 0, stdout: "", stderr: "" });
  await flush();
  assert.match(p.text(), /Could not confirm that it arrived/);
});

test("subjects show plain states, fading/faded hints, capstone rows, and Go over this lesson on level 3+", async () => {
  const topics = [{
    name: "rust", title: "Rust", hold: null, percent: 60,
    modules: [{
      id: "r1", title: "Ownership", started: true,
      nodes: [
        { id: "r1.1", title: "Moves", level: 4, provisional: false, review_due: true, stale: true, freshness: "fading", unlocked: true, focus: false, appeal_open: false, annotation: "review_due" },
        { id: "r1.2", title: "Borrowing", level: 3, provisional: false, review_due: false, stale: true, freshness: "faded", unlocked: true, focus: false, appeal_open: false, annotation: "stale" },
        { id: "r1.3", title: "Slices", level: 1, provisional: false, review_due: false, stale: false, unlocked: true, focus: true, appeal_open: false, annotation: "focus" },
        { id: "r1.4", title: "Ownership capstone", capstone: true, level: 0, provisional: false, review_due: false, stale: false, gate_ready: true, unlocked: true, focus: false, appeal_open: false, annotation: "gate_ready" },
      ],
    }],
  }];
  const start = deferred();
  const p = await open({
    map: topics,
    plan: today({ topic_titles: { rust: "Rust" }, titles: { "rust/r1.1": "Moves", "rust/r1.2": "Borrowing", "rust/r1.3": "Slices", "rust/r1.4": "Ownership capstone" } }),
    answer: { start: () => start.promise },
  });
  await p.show("plan");
  assert.match(p.text(), /2 of 4/);
  assert.doesNotMatch(p.text(), /60%/);
  await p.click("subject:rust");
  const text = p.text();
  assert.doesNotMatch(text, /Bars show how well|review due/i);
  assert.match(text, /confirmed · fading/);
  assert.match(text, /worked through · faded/);
  assert.match(text, /in progress/);
  assert.match(text, /walkthrough ready/);
  assert.doesNotMatch(text, /\blocked\b/i);
  // Open detail of in-progress lesson: no Go over this lesson button.
  await p.click("lesson-rust/r1.3");
  assert.doesNotMatch(p.text(), /Go over this lesson/);
  // Open detail of confirmed lesson: Go over this lesson runs tutor --about.
  await p.click("lesson-rust/r1.1");
  assert.match(p.text(), /Go over this lesson/);
  await p.click("start-review:rust:r1.1");
  assert.match(p.text(), /Starting…/);
  assert.deepEqual(p.herdr.calls.at(-1), ["start", "--json", "--about=r1.1", "--", "tutor", "rust"]);
  start.give({ code: 1, stdout: "", stderr: "error: rust is on hold" });
  await flush();
  assert.match(p.text(), /Could not start: rust is on hold/);
  // When a subject-scoped tutor is already open and blocked, Go over shows blocked state.
  const reviewTutor = session("t9", "tutor", at("14:50"), { topic: "rust", node: null, status: "blocked" });
  p.herdr.terminals = [{ address: "t9", status: "blocked" }];
  await p.change({ sessions: [reviewTutor] }, ["/vault/.opsimath/sessions.json"]);
  await p.show("plan");
  assert.match(p.text(), /Go to the tutor/);
  assert.match(p.text(), /Needs you in its terminal/);
});

test("the day orders capstone/lesson first, shows warm-up, recap, quiet Quick check, re-entry, and coming_next without reviews", async () => {
  const opens = new Date(2026, 10, 27, 9, 0).toISOString();
  const plan = today({
    topic_titles: { rust: "Rust" },
    titles: {
      "rust/r1.1": "Moves", "rust/r1.2": "Borrowing", "rust/r1.3": "Slices", "rust/r1.4": "Ownership part project", "rust/r2.1": "Structs",
    },
    reentry: ["rust"],
    upcoming: [
      { node: "rust/r1.4", kind: "gate", opens, capstone: true },
      { node: "rust/r1.1", kind: "review", opens },
    ],
    coming_next: [
      { node: "rust/r2.1" },
      { node: "rust/r1.4", capstone: true },
    ],
    agenda: [
      { kind: "gate", status: "today", minutes: 15, nodes: ["rust/r1.4"], topic: "rust", start: ["examiner"], started: false, daily_limit: false, capstone: true, takes: { reviews: 2, fading: 1, faded: 1, gates: 1, teach_checks: 0 } },
      { kind: "lesson", status: "today", minutes: 30, nodes: ["rust/r1.3"], topic: "rust", start: ["tutor", "rust", "r1.3"], started: false, daily_limit: false, absorbed: 2 },
      { kind: "lesson", status: "today", minutes: 15, nodes: ["rust/r1.1", "rust/r1.2"], topic: "rust", start: ["tutor", "rust", "--about", "r1.1", "r1.2"], started: false, daily_limit: false, recap: true },
      { kind: "reviews", status: "today", minutes: 4, nodes: ["rust/r1.1", "rust/r1.2"], topic: null, start: null, started: false, daily_limit: false, optional: true },
    ],
  });
  const p = await open({ plan });
  await p.show("plan");
  const text = p.text();
  assert.match(text, /Talk through part project · Rust · about 15 min/);
  assert.match(text, /Start walkthrough/);
  assert.match(text, /then, if you like, a quick check, about 4 min/);
  assert.match(text, /Recap · Rust/);
  assert.match(text, /Find what has slipped/);
  assert.match(text, /optional · Rust/);
  assert.doesNotMatch(text, /about 20 min|about 10 min|2 lessons in Rust|Review · Moves/);
  assert.match(text, /Part project walkthrough · Ownership part project/);
  assert.match(text, /Structs/);
  assert.doesNotMatch(text, /Next lesson · Structs|Part project · Ownership part project/);
  // Open lesson step to see warm-up without a number.
  await p.click("row-step:lesson:rust/r1.3");
  assert.match(p.text(), /Starts with a short warm-up\./);
  assert.doesNotMatch(p.text(), /2 foundations/);
  // Start re-entry sitting runs subject-scoped tutor.
  await p.click("start-reentry");
  assert.ok(p.herdr.calls.some((args) => JSON.stringify(args) === JSON.stringify(["start", "--json", "--", "tutor", "rust"])));
});

test("a passed capstone result reads as the part being confirmed with the lessons it confirmed", async () => {
  const topics = [{
    name: "rust", title: "Rust", hold: null,
    modules: [{
      id: "r1", title: "Ownership", started: true,
      nodes: [
        { id: "r1.1", title: "Moves", level: 4, provisional: false, review_due: false, stale: false, unlocked: true, focus: false, appeal_open: false },
        { id: "r1.2", title: "Borrowing", level: 4, provisional: false, review_due: false, stale: false, unlocked: true, focus: false, appeal_open: false },
        { id: "r1.3", title: "Ownership part project", capstone: true, level: 4, provisional: false, review_due: false, stale: false, unlocked: true, focus: false, appeal_open: false },
      ],
    }],
  }];
  const opens = new Date(2026, 10, 27, 9, 0).toISOString();
  const results = [{
    kind: "gate", node: "rust/r1.3", passed: true, at: at("14:35"), session: "t5",
    appeal: null, appealable: false, level_before: 0, level_after: 4,
    next: { after: "date", kind: "review", opens },
  }];
  const plan = today({ titles: { "rust/r1.3": "Ownership part project" } });
  const p = await open({ sessions: [examiner], messages: [lastWords], plan, map: topics });
  await p.show("conversation");
  await p.change({ sessions: [], past: [examinerGone(results)] }, BOTH);
  const text = p.text();
  assert.match(text, /Part project walkthrough on Ownership part project: part confirmed\. Part “Ownership” confirmed: Moves and Borrowing\./);
  assert.match(text, /The part project walkthrough ended at 14:45\./);
  assert.doesNotMatch(text, /Next: a review|Level went up|The exam ended/);
});

test("part project build, partial walkthrough with one idea missed, quick check continuation, and active re-entry with --about", async () => {
  const topics = [{
    name: "rust", title: "Rust", hold: null,
    modules: [
      {
        id: "r1", title: "Basics", started: true,
        nodes: [
          { id: "r1.1", title: "Variables", level: 4, freshness: "faded", provisional: false, review_due: true, stale: true, unlocked: true, focus: false, appeal_open: false },
          { id: "r1.2", title: "Basics part project", capstone: true, level: 4, freshness: "faded", provisional: false, review_due: true, stale: true, unlocked: true, focus: false, appeal_open: false },
        ],
      },
      {
        id: "r2", title: "Ownership", started: true,
        nodes: [
          { id: "r2.1", title: "Moves", level: 4, freshness: "faded", provisional: false, review_due: true, stale: true, unlocked: true, focus: false, appeal_open: false },
          { id: "r2.2", title: "Borrowing", level: 3, freshness: "faded", provisional: false, review_due: true, stale: true, unlocked: true, focus: false, appeal_open: false },
          { id: "r2.3", title: "Ownership part project", capstone: true, level: 4, provisional: false, review_due: false, stale: false, unlocked: true, focus: false, appeal_open: false },
        ],
      },
      {
        id: "r3", title: "Errors", started: true,
        nodes: [
          { id: "r3.1", title: "Result", level: 3, provisional: false, review_due: false, stale: false, unlocked: true, focus: false, appeal_open: false },
          { id: "r3.2", title: "Errors part project", capstone: true, level: 1, provisional: false, review_due: false, stale: false, unlocked: true, focus: true, appeal_open: false },
          { id: "r3.3", title: "Later", level: 0, provisional: false, review_due: false, stale: false, unlocked: false, annotation: "locked", focus: false, appeal_open: false },
        ],
      },
    ],
  }];
  const plan = today({
    topic_titles: { rust: "Rust" },
    titles: { "rust/r2.1": "Moves", "rust/r2.2": "Borrowing", "rust/r2.3": "Ownership part project", "rust/r3.2": "Errors part project", "rust/r1.1": "Variables" },
    reentry: ["rust"],
    agenda: [
      { kind: "reviews", status: "done", minutes: 2, nodes: ["rust/r1.1"], topic: null, start: null, started: false, daily_limit: false },
      { kind: "lesson", status: "today", minutes: 40, nodes: ["rust/r3.2"], topic: "rust", start: ["tutor", "rust", "r3.2"], started: true, daily_limit: false, capstone: true },
      { kind: "reviews", status: "today", minutes: 4, nodes: ["rust/r2.1"], topic: null, start: ["examiner"], started: false, daily_limit: false, optional: true },
    ],
  });
  const p = await open({ plan, map: topics });
  await p.show("plan");
  const text = p.text();
  assert.match(text, /Build part project · Rust/);
  assert.match(text, /Continue part project/);
  assert.match(text, /Find what has slipped/);
  assert.match(text, /Quick check/);
  assert.match(text, /optional · about 4 min/);
  // Re-entry skips the unfinished partial-walkthrough part (r2 has r2.2 at level 3) and picks the latest finished faded part (r1).
  await p.click("start-reentry");
  assert.ok(p.herdr.calls.some((args) => JSON.stringify(args) === JSON.stringify(["start", "--json", "--about=r1.1", "--about=r1.2", "--", "tutor", "rust"])));
  // Subjects heading explains what "2 of 6" counts; unreached lesson shows no "locked" label.
  assert.match(text, /worked through or confirmed/);
  await p.click("subject:rust");
  assert.doesNotMatch(p.text(), /\blocked\b/i);

  // Partial walkthrough result: one idea missed leaves Borrowing worked through for a short recap while Moves is confirmed.
  const results = [
    { kind: "review", node: "rust/r2.2", passed: false, at: at("14:33"), session: "t5", appeal: null, appealable: true, level_before: 3, level_after: 3 },
    { kind: "gate", node: "rust/r2.3", passed: true, at: at("14:35"), session: "t5", appeal: null, appealable: false, level_before: 3, level_after: 4 },
  ];
  const p2 = await open({ sessions: [examiner], messages: [lastWords], plan, map: topics });
  await p2.show("conversation");
  await p2.change({ sessions: [], past: [examinerGone(results)] }, BOTH);
  const conv = p2.text();
  assert.match(conv, /Part project walkthrough · the examiner/);
  assert.match(conv, /The part project walkthrough ended at 14:45\./);
  assert.match(conv, /Part project walkthrough on Borrowing: needs another look\. Still worked through; a short recap is on your plan\./);
  assert.match(conv, /Part project walkthrough on Ownership part project: walkthrough passed\. Confirmed: Moves\. Still worked through for a short recap: Borrowing\./);
  assert.doesNotMatch(conv, /Part project walkthrough and a quick check/);
});

test("a part-confirming check shows as finishing the part (never an optional quick check or exam) and confirms the part when passed", async () => {
  const topics = [{
    name: "rust", title: "Rust", hold: null,
    modules: [{
      id: "r2", title: "Ownership", started: true,
      nodes: [
        { id: "r2.1", title: "Moves", level: 4, provisional: false, review_due: false, stale: false, unlocked: true, focus: false, appeal_open: false },
        { id: "r2.2", title: "Borrowing", level: 3, provisional: false, review_due: false, stale: false, unlocked: true, focus: false, appeal_open: false },
        { id: "r2.3", title: "Ownership part project", capstone: true, level: 4, provisional: false, review_due: false, stale: false, unlocked: true, focus: false, appeal_open: false },
      ],
    }, {
      id: "r3", title: "Errors", started: true,
      nodes: [
        { id: "r3.2", title: "Errors part project", capstone: true, level: 3, gate_ready: true, freshness: "faded", annotation: "stale", provisional: false, review_due: false, stale: true, unlocked: true, focus: false, appeal_open: false },
      ],
    }],
  }];
  const plan = today({
    topic_titles: { rust: "Rust" },
    titles: { "rust/r2.1": "Moves", "rust/r2.2": "Borrowing", "rust/r2.3": "Ownership part project" },
    agenda: [
      { kind: "reviews", status: "today", minutes: 2, nodes: ["rust/r2.2"], topic: "rust", start: ["examiner"], started: false, daily_limit: false, capstone: true },
    ],
  });
  const p = await open({ plan, map: topics });
  await p.show("plan");
  const text = p.text();
  assert.match(text, /Finish the part/);
  assert.match(text, /One short question · Rust · 2 min/);
  assert.match(text, /One short question on the lesson left unconfirmed after your walkthrough, to finish the part\./);
  assert.match(text, /Start check/);
  assert.doesNotMatch(text, /Quick check|optional|Exam|Borrowing/);
  // Walkthrough ready is hidden while annotation suppresses gate_ready during recap.
  await p.click("subject:rust");
  assert.doesNotMatch(p.text(), /walkthrough ready/);

  // Once the confirming check passes, the run reads as confirming the part and confirms the part.
  topics[0].modules[0].nodes[1].level = 4;
  const results = [{
    kind: "review", node: "rust/r2.2", passed: true, at: at("14:35"), session: "t5",
    appeal: null, appealable: false, level_before: 3, level_after: 4,
  }];
  const p2 = await open({ sessions: [examiner], messages: [lastWords], plan, map: topics });
  await p2.show("conversation");
  await p2.change({ sessions: [], past: [examinerGone(results)] }, BOTH);
  const conv = p2.text();
  assert.match(conv, /Confirming the part · the examiner/);
  assert.match(conv, /The confirming check ended at 14:45\./);
  assert.match(conv, /Confirming check on Borrowing: part confirmed\. Part “Ownership” confirmed\./);
  assert.doesNotMatch(conv, /Quick check|The exam ended/);
});

test("live examiner headings use room kind, done-row appeals name walkthrough/confirming check, and partial walkthroughs stay partial after later confirmation", async () => {
  const topics = [{
    name: "rust", title: "Rust", hold: null,
    modules: [{
      id: "r2", title: "Ownership", started: true,
      nodes: [
        { id: "r2.1", title: "Moves", level: 4, provisional: false, review_due: false, stale: false, unlocked: true, focus: false, appeal_open: false },
        { id: "r2.2", title: "Borrowing", level: 4, provisional: false, review_due: false, stale: false, unlocked: true, focus: false, appeal_open: false },
        { id: "r2.3", title: "Ownership part project", capstone: true, level: 4, provisional: false, review_due: false, stale: false, unlocked: true, focus: false, appeal_open: false },
      ],
    }],
  }];
  // Live walkthrough examiner says "Part project walkthrough", never "Exam".
  const livePlan = today({
    topic_titles: { rust: "Rust" },
    titles: { "rust/r2.3": "Ownership part project" },
    agenda: [{ kind: "gate", status: "today", minutes: 7, nodes: ["rust/r2.3"], topic: "rust", start: ["examiner"], started: false, daily_limit: false, capstone: true }],
  });
  const livePanel = await open({ sessions: [examiner], messages: [], plan: livePlan, map: topics });
  await livePanel.show("conversation");
  assert.match(livePanel.text(), /Part project walkthrough · the examiner/);
  assert.doesNotMatch(livePanel.text(), /Exam · the examiner/);

  // Partial walkthrough stays "walkthrough passed" even after r2.2 reaches level 4 in the live map,
  // and appealing from Today's done row drafts "part project walkthrough".
  const partialResults = [
    { kind: "review", node: "rust/r2.2", passed: false, at: at("14:33"), session: "t5", appeal: null, appealable: true, level_before: 3, level_after: 3 },
    { kind: "gate", node: "rust/r2.3", passed: true, at: at("14:35"), session: "t5", appeal: null, appealable: false, level_before: 3, level_after: 4 },
  ];
  const donePlan = today({
    topic_titles: { rust: "Rust" },
    titles: { "rust/r2.1": "Moves", "rust/r2.2": "Borrowing", "rust/r2.3": "Ownership part project" },
    results: partialResults,
    agenda: [
      { kind: "reviews", status: "done", minutes: 2, nodes: ["rust/r2.2"], topic: null, start: null, started: false, daily_limit: false },
      { kind: "gate", status: "done", minutes: 8, nodes: ["rust/r2.3"], topic: "rust", start: null, started: false, daily_limit: false, capstone: true },
    ],
  });
  const p = await open({ sessions: [dean], messages: [lastWords], past: [examinerGone(partialResults)], plan: donePlan, map: topics });
  await p.show("conversation");
  assert.match(p.text(), /Part project walkthrough on Ownership part project: walkthrough passed\. Confirmed: Moves\. Still worked through for a short recap: Borrowing\./);
  await p.show("plan");
  await p.click(/^appeal-done-rust\/r2\.2-/);
  assert.match(p.view.box.value(), /I want to appeal the result of the part project walkthrough on Borrowing: /);
});
