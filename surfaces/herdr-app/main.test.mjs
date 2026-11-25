// Drives main.js as Herdr would: clicks, typed text, and opsi answers that come late or
// fail, with stand-ins for the runtime's modules and a fake opsi. The stand-ins accept only
// what the runtime declares in opsimath/gpui-kit.d.ts, fire events with the fields it
// gives, and let time pass timer by timer.
// Run: node surfaces/herdr-app/main.test.mjs
import { test as run, afterEach } from "node:test";
import assert from "node:assert/strict";
import { registerHooks } from "node:module";
import { readFileSync } from "node:fs";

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
function element(kind, arg) {
  const node = { kind, arg, id: null, children: [], on: {}, button: null, used: false };
  const proxy = new Proxy(node, {
    get(_target, name) {
      if (name === NODE) return node;
      if (typeof name !== "string" || name === "then") return undefined;
      if (!ELEMENT.has(name)) throw new TypeError(`an element has no method ${name}`);
      return (...args) => {
        if (node.used) throw new TypeError(`an element used as a child was used again, by ${name}`);
        const params = check("an element", ELEMENT, name, args);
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
    window: () => ({ platform: "linux", titlebar: "system", buttons: false, maximized: false, fullscreen: false, ...herdr.window }),
  },
};
const named = (from, names) => `data:text/javascript,${names.map((n) => `export const ${n} = globalThis.stand.${from}.${n};`).join("")}`;
const STANDS = {
  "gpui-kit": named("kit", ["View", "div", "svg"]),
  "gpui-base": named("base", ["v_flex", "h_flex", "ScrollHandle", "TextareaState", "Textarea", "CalendarState"]),
  herdr: named("herdr", ["props", "exec", "watchFolder", "terminals", "theme", "settings", "notify", "home", "window"]),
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

// A panel on a fake vault. `opsi` holds what each view answers, and `answer` what start,
// tell and reply do, by command. `folders` are the folders that exist.
async function open({ sessions = [], messages = [], past = [], plan = today(), map = rustMap, answer = {},
  folders = ["/vault", "/vault/.opsimath"], active = true, theme = null, vault = null } = {}) {
  stored.clear();
  now = START;
  herdr = {
    theme,
    vault,
    calls: [], options: [], watches: {}, folders: new Set(folders), terminals: [], window: { active }, notes: [], scrolled: 0,
    timers: [], notified: 0, errors: [],
    opsi: { today: plan, map, sessions, messages, past },
    answer,
  };
  herdr.exec = async (program, args, options) => {
    assert.equal(program, "opsi");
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
    upcoming: Array.from({ length: 7 }, (_, i) => ({ kind: "review", node: "rust/r1", opens: at("10:00", -2 - i) })),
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
    ["plan", "agenda"], ["plan", "focus"], ["plan", "results"], ["plan", "upcoming"], ["plan", "appeals"],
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
