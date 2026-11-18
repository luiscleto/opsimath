import { View, div, svg } from "gpui-kit";
import { v_flex, h_flex, ScrollHandle, TextareaState, Textarea } from "gpui-base";
import { props, exec, watchFolder, terminals, theme, settings, notify, home, window } from "herdr";

const INSTALL = "opsi is not installed. Install it with: cargo install --git https://github.com/luiscleto/opsimath";
const REFRESH_MS = 60000;
// opsi writes its own bookkeeping under .opsimath on every read, so changes there must not trigger one.
const BOOKKEEPING = /[\\/]\.opsimath([\\/]|$)/;
const MESSAGES = /[\\/]messages\.jsonl$/;
const SHOWN_MESSAGES = 100;
const REPLY_WAIT_SECONDS = 30;
// exec stops a program after its timeout, 30 s unless given. opsi bounds a send by --wait
// itself, so the panel waits well past that and opsi always answers first.
const SEND_TIMEOUT_MS = (REPLY_WAIT_SECONDS + 30) * 1000;
const START_TIMEOUT_MS = 60000;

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
  };
}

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

function plain(warning) {
  const busy = /^(\d+) modules are in progress/.exec(warning);
  return busy ? `You have ${busy[1]} parts of your courses open at once. Finishing one before starting another works better.` : warning;
}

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

function textLines(text) {
  return text.split("\n").map((row) => div().whitespace_normal().child(row || "\u00a0"));
}

// A line with backtick spans wraps word by word, and a span keeps the punctuation it touches.
function proseLine(row, t) {
  if (!/`[^`]+`/.test(row)) return div().whitespace_normal().child(row || "\u00a0");
  const words = [[]];
  row.split(/(`[^`]+`)/).forEach((piece, i) => {
    if (i % 2) {
      words.at(-1).push(div().min_w(0).whitespace_normal().px(4).rounded(4).bg(t.raised).font_family(mono()).text_size(12)
        .child(piece.slice(1, -1)));
      return;
    }
    piece.split(" ").forEach((word, j) => {
      if (j > 0) words.push([]);
      if (word) words.at(-1).push(div().child(word));
    });
  });
  return h_flex().flex_wrap().gap_x(3.5).children(words.filter((parts) => parts.length).map((parts) => h_flex().items_end().max_w_full().children(parts)));
}

// Fenced blocks and blocks indented by four spaces after a blank line are code, as in Markdown.
// Only session text is read this way: the learner's replies show as typed.
function blocks(text) {
  const found = [];
  const add = (kind, rows) => {
    const body = rows.join("\n").replace(/^\n+|\n+$/g, "");
    if (body) found.push({ kind, body });
  };
  text.split(/^```.*$/m).forEach((part, i) => {
    if (i % 2) return add("code", [part]);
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

function messageText(message, t) {
  return v_flex().gap(8).children(blocks(message.text).map(({ kind, body }) => kind === "prose"
    ? v_flex().children(body.replace(/\n{3,}/g, "\n\n").split("\n").map((row) => proseLine(row, t)))
    : v_flex().px(10).py(8).rounded(6).bg(t.raised).font_family(mono()).text_size(12).children(textLines(body))));
}

function divider(message, title, t) {
  const work = message.node ? title(`${message.topic}/${message.node}`) : message.topic;
  const place = [ROLES[message.role] ?? message.role, work].filter(Boolean).join(" · ");
  return h_flex().gap(8).items_center()
    .child(div().flex_1().h(1).bg(t.border))
    .child(div().flex_none().max_w("70%").truncate().text_size(11).text_color(t.dim).child(place))
    .child(div().flex_1().h(1).bg(t.border));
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

function links(items, t) {
  return items.map((item, i) => v_flex().id(`source-${item.url ?? item.text}-${i}`).mx(-8).px(8).py(4).gap(2).rounded(7)
    .when(Boolean(item.url), (el) => el.cursor_pointer().hover((s) => s.bg(t.hover)).tooltip(item.url)
      .on_click(() => openUrl(item.url)))
    .child(div().whitespace_normal().text_color(item.url ? t.accent : t.foreground).child(item.text))
    .when(Boolean(item.note), (el) => el.child(div().text_size(11.5).text_color(t.dim).whitespace_normal().child(item.note))));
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
    this.box = TextareaState.new({ placeholder: "Write here" });
    this.box.set_auto_grow(3, 10);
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
        const lessons = today.focus.filter((focus) => focus.kind === "continue").map((focus) => focus.node);
        return Promise.all([
          ...lessons.map((node) => load((this.reading[node] ??= {}), () => sources(vault, node))),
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
          .findLast((m) => (m.kind === "reply" || m.kind === "tell") && m.session === session.id && m.text === text);
        answer = typeof logged?.delivered === "boolean" ? logged : null;
      }
      if (answer?.delivered) this.box.set_value("");
      else if (answer) this.refused = answer.reason;
      else this.unconfirmed = session.role;
      this.sending = null;
      cx.notify();
      this.follow(cx);
    });
  }

  // The live sessions the learner can write to.
  speakers() {
    return (this.views.sessions.value ?? []).filter((s) => ROLES[s.role]);
  }

  // The session the box writes to: the one the learner picked while it lives, else the one
  // with an open question, else the one that spoke last, else the newest.
  target() {
    const sessions = this.speakers();
    const picked = sessions.find((s) => s.id === this.to);
    if (picked) return picked;
    const messages = this.views.messages.value ?? [];
    const spoke = new Map(messages.map((message, i) => [message.session, i]));
    const rank = (s) => [s.question ? 1 : 0, spoke.get(s.id) ?? -1, s.started];
    return [...sessions].sort((a, b) => {
      const [x, y] = [rank(a), rank(b)];
      return y[0] - x[0] || y[1] - x[1] || String(y[2]).localeCompare(String(x[2]));
    })[0] ?? null;
  }

  // Points the box at a session and brings the box into view.
  write(id, cx) {
    this.to = id;
    this.refused = null;
    this.unconfirmed = null;
    this.scroll.scroll_to_item(1);
    this.box.focus();
    cx.notify();
  }

  conversation(messages, t, titled = true) {
    const shown = messages.slice(-SHOWN_MESSAGES);
    const hidden = messages.length - shown.length;
    const { title } = this.index();
    return v_flex().gap(12)
      .when(titled, (el) => el.child(heading("Conversation", t)))
      .when(hidden > 0, (el) => el.child(line(`${hidden} earlier messages are in \`opsi messages\`.`, t.dim)))
      .when(!messages.length, (el) => el.child(line(titled && this.target()
        ? `Nothing said yet. Write to the ${this.target().role} below; it answers here.`
        : "No messages yet.", t.dim)))
      .children(shown.flatMap((message, i) => [
        message.session !== shown[i - 1]?.session ? divider(message, title, t) : null,
        this.message(message, t),
      ].filter(Boolean)));
  }

  message(message, t) {
    if (message.kind === "poke") return line(`You asked the ${message.role} how it is going.`, t.dim);
    if (message.kind === "reply" || message.kind === "tell") {
      return v_flex().gap(4).ml(24).px(10).py(8).rounded(8).bg(t.raised)
        .text_color(message.delivered ? t.foreground : t.muted)
        .child(v_flex().children(textLines(message.text.replace(/\n{3,}/g, "\n\n"))))
        .when(message.delivered === false, (el) => el.child(line(`Not delivered: ${message.reason}`, t.dim)))
        .when(message.delivered === null, (el) => el.child(line("Could not confirm that it arrived.", t.dim)));
    }
    if (message.kind === "ask") {
      const note = { superseded: "Replaced by a later question.", closed: "Closed: the session ended." }[message.state];
      return v_flex().gap(4).pl(10).border_l(2).border_color(message.state === "open" ? t.accent : t.border)
        .child(messageText(message, t))
        .when(Boolean(note), (el) => el.child(line(note, t.dim)));
    }
    return messageText(message, t);
  }

  // Who the box writes to, that session's state, and the box.
  answer(t) {
    const { title } = this.index();
    const session = this.target();
    const sessions = this.speakers();
    const status = session && (new Map(terminals().map((term) => [term.address, term.status])).get(session.id) ?? session.status);
    const stateLine = (...children) => h_flex().min_h(24).gap(8).items_center().text_size(12).text_color(t.muted).children(children);
    const text = (value) => div().flex_1().min_w(0).whitespace_normal().child(value);
    const who = session && `the ${session.role}`;
    let state;
    let closed = null;
    if (!session) {
      state = stateLine(text("No tutor, examiner or dean is open."));
      closed = "There is nobody to write to.";
    } else if (this.sending) {
      state = stateLine(sessionStatus("working", t), text(`Sending to the ${this.sending}; waiting up to ${REPLY_WAIT_SECONDS} s while it works.`));
    } else if (status === "blocked") {
      state = stateLine(sessionStatus("blocked", t), text("in its terminal"),
        action("show-terminal", "Show terminal", t, () => showSession(this.vault, session.id)));
      closed = `The ${session.role} is waiting on a prompt in its terminal.`;
    } else if (session.question) {
      state = stateLine(...(status === "working" ? [sessionStatus("working", t)] : []),
        text(`The ${session.role} asked you a question${status === "working" ? " and is still working" : ""}.`));
    } else if (status === "working") {
      state = stateLine(sessionStatus("working", t), text(`The ${session.role} is working. What you write waits for it.`));
    } else {
      state = stateLine(sessionStatus(status, t), text(`The ${session.role} is waiting for you.`));
    }
    const label = (s) => s.role === "dean" ? "Dean" : [ROLES[s.role], s.node ? title(`${s.topic}/${s.node}`) : s.topic].filter(Boolean).join(" · ");
    const frame = div().id("answer").min_h(68).px(10).py(8).rounded(8).border_1();
    const chip = (s) => div().id(`to-${s.id}`).flex_none().max_w_full().h(24).px(10).flex().items_center().rounded(12).text_size(12).truncate()
      .when(s.id === session?.id, (el) => el.bg(t.selected).text_color(t.foreground).font_medium())
      .when(s.id !== session?.id, (el) => el.text_color(t.muted).border_1().border_color(t.border).cursor_pointer()
        .hover((h) => h.bg(t.hover)).on_click((_e, cx) => this.write(s.id, cx)))
      .child(s.question && s.id !== session?.id ? `${label(s)} · asked you` : label(s));
    return v_flex().gap(8)
      .child(state)
      .when(sessions.length > 1, (el) => el.child(h_flex().flex_wrap().gap(6).items_center()
        .child(div().flex_none().text_size(12).text_color(t.muted).child("To"))
        .children(sessions.map(chip))))
      .when(sessions.length === 1, (el) => el.child(div().text_size(12).font_medium().child(`To ${who}`)))
      .child(closed
        ? frame.border_color(t.border).text_size(12.5).text_color(t.dim).child(closed)
        : frame.border_color(this.typing ? t.accent : t.border).cursor_text()
          .when(Boolean(this.sending), (el) => el.text_color(t.muted))
          .child(Textarea.new(this.box).w_full().text_size(13).text_color(t.foreground)))
      .when(!closed && !this.sending, (el) => el.child(div().text_size(11.5).text_color(t.dim).child("Enter sends. Shift+Enter starts a new line.")))
      .when(Boolean(this.refused) && !closed, (el) => el.child(line(`Not delivered: ${this.refused}`, t.blocked)))
      .when(Boolean(this.unconfirmed) && !this.sending, (el) => el.child(line(
        `Could not confirm that the ${this.unconfirmed} got this. Check the conversation above before sending it again.`, t.blocked)));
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

  // Titles of lessons and course parts by "subject/id", and each lesson's level.
  index() {
    const titles = new Map(Object.entries(this.views.today.value?.titles ?? {}));
    const levels = new Map();
    for (const topic of this.views.map.value ?? []) {
      for (const module of topic.modules) {
        titles.set(`${topic.name}/${module.id}`, module.title);
        for (const node of module.nodes) {
          titles.set(`${topic.name}/${node.id}`, node.title);
          levels.set(`${topic.name}/${node.id}`, node.level);
        }
      }
    }
    return { title: (key) => titles.get(key) ?? key, level: (key) => levels.get(key) };
  }

  live(role, topic) {
    return (this.views.sessions.value ?? []).find((s) => s.role === role && (role === "dean" || s.topic === topic)) ?? null;
  }

  // Starts a session with `opsi start`, or reaches the one already doing this work: with the
  // channel on the box writes to it, otherwise its terminal comes forward.
  work(t, { key, role, topic, node, start, go, always = false }) {
    const session = this.live(role, topic);
    const channel = Boolean(this.views.today.value?.channel);
    if (session && !always && channel && this.target()?.id === session.id) {
      return line(`Your ${role} is with you in the conversation above.`, t.muted);
    }
    const failed = !session && this.failed[key];
    const control = session
      ? button(`go-${key}`, go, t, (cx) => (channel ? this.write(session.id, cx) : showSession(this.vault, session.id)))
      : this.starting[key]
        ? busy("Starting…", t)
        : button(`start-${key}`, start, t, (cx) => this.start(key, [role, topic, node].filter(Boolean), cx));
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
  lesson(today, focus, t) {
    const { title, level } = this.index();
    const subject = subjectOf(focus.node);
    if (focus.kind === "diagnostic") {
      return v_flex().gap(10)
        .child(v_flex().gap(2)
          .child(kicker(`Placement check · ${subject}`, t))
          .child(div().text_size(15).font_semibold().whitespace_normal().child(title(focus.module))))
        .child(line(SAY.placement, t.muted))
        .child(this.work(t, { key: "dean", role: "dean", start: "Start placement check", go: "Go to the dean" }));
    }
    const reading = this.section(this.reading[focus.node] ?? {}, "Reading", (items) => (items.length
      ? v_flex().gap(2).child(kicker("Read first", t)).children(links(items, t))
      : null), t);
    const waits = level(focus.node) === 0 && today.new_today >= today.new_per_day;
    return v_flex().gap(10)
      .child(v_flex().gap(2)
        .child(kicker(`Lesson · ${subject}`, t))
        .child(div().text_size(15).font_semibold().whitespace_normal().child(title(focus.node))))
      .when(Boolean(reading), (el) => el.child(reading))
      .child(waits
        ? line(`You have started ${plural(today.new_today, "new lesson", "new lessons")} today, your daily limit. This one waits for tomorrow.`, t.muted)
        : this.work(t, { key: `tutor:${subject}`, role: "tutor", topic: subject, node: focus.node.split("/")[1], start: "Start lesson", go: "Go to lesson" }));
  }

  review(today, t) {
    const counts = new Map();
    today.reviews.forEach((r) => counts.set(subjectOf(r.node), (counts.get(subjectOf(r.node)) ?? 0) + 1));
    const [first] = counts.keys();
    const minutes = today.review_minutes ? ` · about ${today.review_minutes} minutes` : "";
    return v_flex().gap(10)
      .child(v_flex().gap(2)
        .child(kicker(`Review · ${[...counts.keys()].join(", ")}`, t))
        .child(div().text_size(15).font_semibold().child("Review session")))
      .child(v_flex().gap(2)
        .child(line(`${plural(today.reviews.length, "lesson", "lessons")} to look at again${minutes}`, t.foreground))
        .child(line(SAY.review, t.muted))
        .when(counts.size > 1, (el) => el.child(line(
          `${[...counts].map(([subject, count]) => `${count} in ${subject}`).join(", ")}. This one starts with ${first}.`, t.muted)))
        .when(today.reviews_left > 0, (el) => el.child(line(`${today.reviews_left} more can wait for another day.`, t.dim))))
      .child(this.work(t, { key: `examiner:${first}`, role: "examiner", topic: first, start: "Start review", go: "Go to review" }));
  }

  // The one thing to do now.
  next(today, t) {
    const empty = this.views.map.value?.length === 0;
    let card;
    if (today.reviews.length) card = this.review(today, t);
    else if (today.focus.length) card = this.lesson(today, today.focus[0], t);
    else if (empty) {
      card = v_flex().gap(10)
        .child(div().text_size(15).font_semibold().child("No subjects yet"))
        .child(line("The dean plans your education with you: what you want to learn, and why. Start there.", t.muted))
        .child(this.work(t, { key: "dean", role: "dean", start: "Ask the dean", go: "Go to the dean" }));
    } else {
      const exams = today.gates.length + today.teach_checks.length;
      card = v_flex().gap(4)
        .child(div().text_size(15).font_semibold().child("No new lesson right now"))
        .child(line(exams ? "Take the exams below first." : "Ask the dean if you want more to learn.", t.muted));
    }
    return v_flex().gap(8)
      .child(heading("Next", t))
      .child(v_flex().p(14).rounded(10).border_1().border_color(t.border).child(card))
      .when(!empty, (el) => el.child(line(`About ${today.budget_minutes} minutes planned today.`, t.dim)))
      .children(today.warnings.map((w) => line(plain(w), t.muted)));
  }

  // Exams and teach-backs, with one examiner button per subject.
  ready(today, t) {
    const { title } = this.index();
    const m = marks(t);
    const items = [...today.gates.map((node) => [node, m.gate_ready]), ...today.teach_checks.map((node) => [node, m.teach])];
    if (!items.length) return null;
    const subjects = [...new Set(items.map(([node]) => subjectOf(node)))];
    const label = today.gates.length && today.teach_checks.length ? "Start the examiner" : today.gates.length ? "Start exam" : "Start teach-back";
    return v_flex().gap(8)
      .child(heading("Also ready", t))
      .child(v_flex().children(items.map(([node, mark]) => h_flex().min_h(26).gap(8).items_center()
        .child(div().flex_1().min_w(0).whitespace_normal().child(title(node)))
        .child(tag(mark)))))
      .child(v_flex().gap(2)
        .when(today.gates.length > 0, (el) => el.child(line(SAY.exam, t.muted)))
        .when(today.teach_checks.length > 0, (el) => el.child(line(SAY.teach, t.muted))))
      .child(h_flex().flex_wrap().gap(8).children(subjects.map((subject) => this.work(t, {
        key: `examiner:${subject}`, role: "examiner", topic: subject,
        start: subjects.length > 1 ? `${label} · ${subject}` : label,
        go: subjects.length > 1 ? `Go to the examiner · ${subject}` : "Go to the examiner",
      }))));
  }

  subjects(topics, t) {
    if (!topics.length) return null;
    return v_flex().gap(6)
      .child(heading("Subjects", t))
      .children(topics.map((topic) => this.subject(topic, t)));
  }

  subject(topic, t) {
    const today = this.views.today.value;
    const { title } = this.index();
    const key = `subject:${topic.name}`;
    const open = this.open.has(key);
    const focus = today?.focus.find((f) => subjectOf(f.node) === topic.name);
    const next = !focus ? "Nothing new open" : focus.kind === "diagnostic" ? `Next: placement check, ${title(focus.module)}` : `Next: ${title(focus.node)}`;
    // The lesson in the Next card is not shown twice.
    const inCard = today && !today.reviews.length && today.focus[0] === focus;
    const resume = today?.resume?.topic === topic.name ? today.resume.lines.filter((text) => text.trim() && !text.startsWith("#")) : [];
    const pale = topic.modules.some((module) => module.nodes.some((node) => node.provisional));
    return v_flex().rounded(8).border_1().border_color(open ? t.border : t.background)
      .child(v_flex().id(key).px(10).py(8).gap(5).rounded(8).cursor_pointer().hover((el) => el.bg(t.hover))
        .on_click((_e, cx) => this.toggle(key, cx))
        .child(h_flex().gap(8).items_center()
          .child(chevron(open, t))
          .child(div().flex_1().min_w(0).truncate().font_semibold().child(topic.name))
          .child(div().flex_none().text_size(12).text_color(t.muted).child(`${topic.percent}%`)))
        .child(div().ml(20).h(4).rounded(2).bg(t.raised).child(div().h_full().rounded(2).bg(t.accent).w(`${topic.percent}%`)))
        .child(div().ml(20).text_size(12).text_color(t.muted).truncate().child(next)))
      .when(open, (el) => el.child(v_flex().px(10).pb(10).pt(4).gap(14)
        .when(Boolean(focus) && !inCard, (body) => body.child(v_flex().p(12).rounded(8).bg(t.raised + "80").child(this.lesson(today, focus, t))))
        .child(v_flex().gap(4)
          .child(line(SAY.levels, t.dim))
          .when(pale, (body) => body.child(line(SAY.pale, t.dim))))
        .child(this.curriculum(topic, t))
        .when(resume.length > 0, (body) => body.child(this.notes(topic.name, resume, t)))));
  }

  curriculum(topic, t) {
    const m = marks(t);
    return v_flex().gap(10).children(topic.modules.map((module) => v_flex()
      .child(h_flex().h(24).gap(8).items_center().text_size(12.5)
        .text_color(module.nodes.length ? t.muted : t.dim).font_medium()
        .child(div().flex_none().text_size(11).text_color(t.dim).child(module.id))
        .child(div().flex_1().min_w(0).truncate().child(module.title)))
      .children(module.nodes.map((node) => h_flex().h(28).mx(-6).px(6).gap(10).items_center().rounded(7)
        .when(node.focus, (el) => el.bg(t.selected))
        .child(levelBar(node, t))
        .child(div().flex_1().min_w(0).truncate().text_color(node.unlocked ? t.foreground : t.dim).child(node.title))
        .child(tag(m[node.annotation]))))));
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
    const on = (s) => (s.role === "dean" ? "your whole plan" : s.node ? title(`${s.topic}/${s.node}`) : s.topic ?? "");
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
  history(messages, t) {
    if (!messages.length) return null;
    const open = this.open.has("history");
    return v_flex().gap(12)
      .child(h_flex().id("history").h(28).mx(-6).px(6).gap(8).items_center().rounded(7).cursor_pointer().hover((el) => el.bg(t.hover))
        .on_click((_e, cx) => this.toggle("history", cx))
        .child(chevron(open, t))
        .child(div().flex_1().text_size(12.5).text_color(t.muted).child("Earlier conversation"))
        .child(div().flex_none().text_size(11.5).text_color(t.dim).child(plural(messages.length, "message", "messages"))))
      .when(open, (el) => el.child(this.conversation(messages, t, false)));
  }

  footer(t) {
    if (!this.views.today.value) return null;
    return v_flex().flex_none().px(16).py(10).gap(6).border_t_1().border_color(t.border).bg(t.background)
      .child(h_flex().gap(10).items_center()
        .child(div().flex_1().min_w(0).whitespace_normal().text_size(12.5).text_color(t.muted).child("Lost, or want to change the plan?"))
        .child(this.work(t, { key: "ask-dean", role: "dean", start: "Ask the dean", go: "Ask the dean", always: true })));
  }

  body(t) {
    if (!this.vault) return [line("No vault. Open this panel with props.vault set to a vault folder.", t.dim)];
    const views = Object.values(this.views);
    if (views.every((view) => view.value === undefined)) {
      const error = views.find((view) => view.error)?.error;
      return [line(error ?? "Loading…", t.dim)];
    }
    const { today, map, sessions, messages } = this.views;
    const channel = Boolean(today.value?.channel);
    const talking = channel && this.target();
    return [
      talking ? this.section(messages, "The conversation", (value) => this.conversation(value, t), t) : null,
      talking ? this.answer(t) : null,
      this.section(today, "The plan", (value) => this.next(value, t), t),
      today.value ? this.ready(today.value, t) : null,
      this.section(map, "Subjects", (value) => this.subjects(value, t), t),
      this.section(sessions, "Who is here", (value) => this.people(value, t), t),
      channel && !talking ? this.section(messages, "The conversation", (value) => this.history(value, t), t) : null,
    ].filter(Boolean);
  }

  render(cx) {
    const addresses = terminals().map((term) => term.address).join(" ");
    if (this.vault && addresses !== this.addresses) {
      this.addresses = addresses;
      this.refresh(cx);
    }
    const t = theme();
    const body = this.body(t);
    const footer = this.footer(t);
    // The newest message and the box stay in view as messages arrive.
    const count = this.views.messages.value?.length;
    if (this.views.today.value?.channel && this.target() && count !== this.shownCount) {
      this.shownCount = count;
      this.scroll.scroll_to_item(1);
    }
    return v_flex().id("opsimath").size_full().min_h(0).bg(t.background).text_color(t.foreground).text_size(13)
      .child(v_flex().id("opsimath-scroll").flex_1().min_h(0).overflow_y_scrollbar().track_scroll(this.scroll)
        .px(16).py(14).gap(24).children(body))
      .when(Boolean(footer), (el) => el.child(footer));
  }
}
