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

async function call(vault, args) {
  try {
    return await exec("opsi", ["--vault", vault, ...args]);
  } catch (e) {
    throw new Error(String(e).includes("program not found") ? INSTALL : String(e));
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
    view.error = e.message;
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
  exec(opener, [url]).catch((e) => notify({ title: "Could not open the link", body: String(e), level: "error" }));
}

// `sessions focus` exits 1 when it cannot show the session, and still prints why on stdout.
async function showSession(vault, id) {
  try {
    const result = await call(vault, ["sessions", "focus", id, "--json"]);
    if (!result.stdout.trim()) throw new Error(firstLine(result.stderr));
    const answer = JSON.parse(result.stdout);
    if (!answer.shown) notify({ title: `Could not show ${answer.name ?? id}`, body: answer.reason, level: "warning" });
  } catch (e) {
    notify({ title: "Could not show the session", body: e.message, level: "error" });
  }
}

function marks(t) {
  return {
    focus: { label: "focus", color: t.accent, pill: true },
    gate_ready: { label: "gate ready", color: t.done, pill: true },
    review_due: { label: "review due", color: t.blocked, pill: true },
    teach: { label: "teach back", color: t.working, pill: true },
    stale: { label: "stale", color: t.blocked },
    provisional: { label: "provisional", color: t.dim },
    locked: { label: "locked", color: t.dim },
  };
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

function divider(message, t) {
  const place = [message.role, [message.topic, message.node].filter(Boolean).join("/")].filter(Boolean).join(" · ");
  return h_flex().gap(8).items_center()
    .child(div().flex_1().h(1).bg(t.border))
    .child(div().flex_none().text_size(11).text_color(t.dim).child(place))
    .child(div().flex_1().h(1).bg(t.border));
}

function action(id, label, t, onClick) {
  return div().id(id).flex_none().h(24).px(10).flex().items_center().rounded(6).bg(t.raised).text_size(12)
    .cursor_pointer().hover((el) => el.bg(t.hover)).on_click((_e, cx) => onClick(cx)).child(label);
}

export default class Opsimath extends View {
  init(_props, cx) {
    this.vault = props()?.vault?.replace(/^~(?=$|[\\/])/, home()) ?? null;
    this.views = { today: {}, map: {}, sessions: {}, reading: {}, messages: {} };
    this.queues = {};
    this.scroll = ScrollHandle.new();
    this.box = TextareaState.new({ placeholder: "Your answer" });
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
        if (!views.today.value) return;
        const focus = views.today.value.focus[0]?.node;
        return Promise.all([
          load(views.reading, async () => (focus ? sources(vault, focus) : [])),
          views.today.value.channel && load(views.messages, () => opsi(vault, ["messages"])),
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

  send(cx) {
    const session = this.talking();
    const text = this.box.value();
    if (this.sending || !session?.question || !text.trim()) return;
    this.sending = session.role;
    this.refused = null;
    cx.notify();
    cx.spawn(async (cx) => {
      try {
        const args = ["reply", session.question, "--wait", String(REPLY_WAIT_SECONDS), "--json", "--", text];
        const result = await call(this.vault, args);
        const answer = result.stdout.trim() ? JSON.parse(result.stdout) : { reason: firstLine(result.stderr) };
        if (answer.delivered) this.box.set_value("");
        else this.refused = answer.reason;
      } catch (e) {
        this.refused = e.message;
      }
      this.sending = null;
      cx.notify();
      this.follow(cx);
    });
  }

  poke(session, cx) {
    cx.spawn(async () => {
      const result = await call(this.vault, ["poke", session.id]).catch((e) => ({ code: 1, stderr: e.message }));
      if (result.code !== 0) notify({ title: `Could not poke the ${session.role}`, body: firstLine(result.stderr), level: "warning" });
    });
  }

  // The live session the learner is talking to: the one with an open question, else the one
  // that spoke last, else the newest.
  talking() {
    const sessions = this.views.sessions.value ?? [];
    const messages = this.views.messages.value ?? [];
    const spoke = new Map(messages.map((message, i) => [message.session, i]));
    const rank = (s) => [s.question ? 1 : 0, spoke.get(s.id) ?? -1, s.started];
    return [...sessions].sort((a, b) => {
      const [x, y] = [rank(a), rank(b)];
      return y[0] - x[0] || y[1] - x[1] || String(y[2]).localeCompare(String(x[2]));
    })[0] ?? null;
  }

  conversation(messages, t) {
    const shown = messages.slice(-SHOWN_MESSAGES);
    const hidden = messages.length - shown.length;
    return v_flex().gap(12)
      .child(heading("Conversation", t))
      .when(hidden > 0, (el) => el.child(line(`${hidden} earlier messages are in \`opsi messages\`.`, t.dim)))
      .when(!messages.length, (el) => el.child(line("No messages yet.", t.dim)))
      .children(shown.flatMap((message, i) => [
        message.session !== shown[i - 1]?.session ? divider(message, t) : null,
        this.message(message, t),
      ].filter(Boolean)));
  }

  message(message, t) {
    if (message.kind === "poke") return line(`Poked the ${message.role} to report through say or ask.`, t.dim);
    if (message.kind === "reply") {
      return v_flex().gap(4).ml(24).px(10).py(8).rounded(8).bg(t.raised)
        .text_color(message.delivered ? t.foreground : t.muted)
        .child(v_flex().children(textLines(message.text.replace(/\n{3,}/g, "\n\n"))))
        .when(message.delivered === false, (el) => el.child(line(`Not delivered: ${message.reason}`, t.dim)));
    }
    if (message.kind === "ask") {
      const note = { superseded: "Replaced by a later question.", closed: "Closed: the session ended." }[message.state];
      return v_flex().gap(4).pl(10).border_l(2).border_color(message.state === "open" ? t.accent : t.border)
        .child(messageText(message, t))
        .when(Boolean(note), (el) => el.child(line(note, t.dim)));
    }
    return messageText(message, t);
  }

  // The state of the session the learner is talking to, and the box to answer it.
  answer(t) {
    const session = this.talking();
    const status = session && (new Map(terminals().map((term) => [term.address, term.status])).get(session.id) ?? session.status);
    const stateLine = (...children) => h_flex().min_h(24).gap(8).items_center().text_size(12).text_color(t.muted).children(children);
    const text = (value) => div().flex_1().min_w(0).whitespace_normal().child(value);
    let state;
    let closed = null;
    if (!session) {
      state = stateLine(text("No live session."));
      closed = "There is no session to answer.";
    } else if (this.sending) {
      state = stateLine(sessionStatus("working", t), text(`Sending to the ${this.sending}; waiting up to ${REPLY_WAIT_SECONDS} s while it works.`));
    } else if (status === "blocked") {
      state = stateLine(sessionStatus("blocked", t), text("in its terminal"),
        action("show-terminal", "Show terminal", t, () => showSession(this.vault, session.id)));
      closed = `The ${session.role} is waiting on a prompt in its terminal.`;
    } else if (session.question && status === "working") {
      state = stateLine(sessionStatus("working", t), text(`The ${session.role} asked you a question and is still working.`));
    } else if (session.question) {
      state = stateLine(text(`The ${session.role} asked you a question.`));
    } else if (status === "working") {
      state = stateLine(sessionStatus("working", t), text(`The ${session.role} is working.`));
      closed = `The ${session.role} has not asked anything yet.`;
    } else {
      state = stateLine(sessionStatus(status, t), text(`The ${session.role} is quiet.`), action("poke", "Poke", t, (cx) => this.poke(session, cx)));
      closed = `The ${session.role} has no open question. Poke it to ask it to report.`;
    }
    const frame = div().id("answer").min_h(68).px(10).py(8).rounded(8).border_1();
    return v_flex().gap(8)
      .child(state)
      .child(closed
        ? frame.border_color(t.border).text_size(12.5).text_color(t.dim).child(closed)
        : frame.border_color(this.typing ? t.accent : t.border).cursor_text()
          .when(Boolean(this.sending), (el) => el.text_color(t.muted))
          .child(Textarea.new(this.box).w_full().text_size(13).text_color(t.foreground)))
      .when(!closed && !this.sending, (el) => el.child(div().text_size(11.5).text_color(t.dim).child("Enter sends. Shift+Enter starts a new line.")))
      .when(Boolean(this.refused) && !closed, (el) => el.child(line(`Not delivered: ${this.refused}`, t.blocked)));
  }

  // A section that has never loaded says so in one line; one that failed to refresh keeps its last result.
  section(view, name, draw, t) {
    if (view.value === undefined) return view.error ? line(`${name} could not load: ${view.error}`, t.dim) : null;
    const drawn = draw(view.value);
    if (!view.error) return drawn;
    const stale = line(`${name} could not refresh: ${view.error}. Showing the result from ${age(Date.now() - view.at)} ago.`, t.blocked);
    return drawn ? v_flex().gap(6).child(stale).child(drawn) : stale;
  }

  now(today, t) {
    const m = marks(t);
    const title = (node) => today.titles[node] ?? node;
    const focus = today.focus.length
      ? today.focus.map((f) => v_flex().gap(2).p(12).rounded(8).border_1().border_color(t.border)
        .child(div().text_size(11.5).text_color(t.dim).child(f.kind === "diagnostic" ? `Diagnostic for module ${f.module} · ${f.node}` : `Focus · ${f.node}`))
        .child(div().text_size(15).font_semibold().whitespace_normal().child(title(f.node))))
      : [line("Nothing unlocked below the target level.", t.dim)];
    const stat = (count, label, color) => v_flex().flex_1().min_w(0).px(12).py(8).rounded(8).bg(t.raised)
      .child(div().text_size(18).font_semibold().text_color(count ? color : t.muted).child(String(count)))
      .child(div().text_size(11.5).text_color(t.dim).truncate().child(label));
    const todo = new Map();
    const add = (node, mark, more = 0) => {
      const row = todo.get(node) ?? { marks: [], more: 0 };
      todo.set(node, { marks: [...row.marks, mark], more: row.more + more });
    };
    today.reviews.forEach((r) => add(r.node, m.review_due, r.covers_due));
    today.gates.forEach((node) => add(node, m.gate_ready));
    today.teach_checks.forEach((node) => add(node, m.teach));
    const resume = today.resume?.lines.filter((text) => text.trim() && !text.startsWith("#")) ?? [];
    return v_flex().gap(10)
      .child(heading("Now", t, `${today.budget_minutes} min today`))
      .children(focus)
      .when(today.new_today >= today.new_per_day, (el) => el.child(line(
        `${today.new_today} new ${today.new_today === 1 ? "subskill" : "subskills"} started today, the daily limit. Spend the rest on labs or project work.`, t.muted)))
      .child(h_flex().gap(8)
        .child(stat(today.reviews.length, today.review_minutes ? `reviews · ${today.review_minutes} min` : "reviews", t.blocked))
        .child(stat(today.gates.length, "gates ready", t.done))
        .when(today.teach_checks.length > 0, (el) => el.child(stat(today.teach_checks.length, "teach checks", t.working))))
      .when(todo.size > 0 || today.reviews_left > 0, (el) => el.child(v_flex()
        .children([...todo].map(([node, { marks, more }]) => h_flex().h(26).gap(8).items_center()
          .child(div().flex_1().min_w(0).truncate().child(title(node)))
          .when(more > 0, (row) => row.child(div().flex_none().text_size(11).text_color(t.dim).child(`covers ${more} more`)))
          .child(h_flex().flex_none().gap(4).children(marks.map(tag)))))
        .when(today.reviews_left > 0, (list) => list.child(div().h(26).flex().items_center().text_size(12).text_color(t.dim)
          .child(`${today.reviews_left} more ${today.reviews_left === 1 ? "review" : "reviews"} left for another day`)))))
      .children(today.warnings.map((w) => line(w, t.blocked)))
      .when(resume.length > 0, (el) => el.child(v_flex().gap(4).pl(10).border_l(2).border_color(t.border)
        .text_size(12.5).text_color(t.muted)
        .children(resume.map((text) => div().whitespace_normal().child(text)))));
  }

  reading(items, t) {
    if (!items.length) return null;
    return v_flex().gap(4)
      .child(heading("Reading", t))
      .children(items.map((item, i) => v_flex().id(`source-${i}`).mx(-8).px(8).py(6).gap(2).rounded(7)
        .when(Boolean(item.url), (el) => el.cursor_pointer().hover((s) => s.bg(t.hover)).tooltip(item.url)
          .on_click(() => openUrl(item.url)))
        .child(div().whitespace_normal().text_color(item.url ? t.accent : t.foreground).child(item.text))
        .when(Boolean(item.note), (el) => el.child(div().text_size(11.5).text_color(t.dim).child(item.note)))));
  }

  map(topics, t) {
    if (!topics.length) return line("No topics yet.", t.dim);
    const m = marks(t);
    return v_flex().gap(22).children(topics.map((topic) => v_flex().gap(8)
      .child(heading(topic.name, t, `${topic.percent}%`))
      .child(div().h(3).rounded(2).bg(t.raised).child(div().h_full().rounded(2).bg(t.accent).w(`${topic.percent}%`)))
      .children(topic.modules.map((module) => v_flex()
        .child(h_flex().h(26).gap(8).items_center().text_size(12.5)
          .text_color(module.nodes.length ? t.muted : t.dim).font_medium()
          .child(div().flex_none().text_color(t.dim).child(module.id))
          .child(div().flex_1().min_w(0).truncate().child(module.title)))
        .children(module.nodes.map((node) => h_flex().h(28).mx(-8).px(8).gap(10).items_center().rounded(7)
          .when(node.focus, (el) => el.bg(t.selected))
          .child(levelBar(node, t))
          .child(div().flex_1().min_w(0).truncate().text_color(node.unlocked ? t.foreground : t.dim).child(node.title))
          .child(tag(m[node.annotation]))))))));
  }

  sessions(running, t) {
    if (!running.length) return null;
    const live = new Map(terminals().map((term) => [term.address, term.status]));
    return v_flex().gap(2)
      .child(heading("Sessions", t))
      .children(running.map((s) => h_flex().id(`session-${s.id}`).h(28).mx(-8).px(8).gap(8).items_center()
        .rounded(7).cursor_pointer().hover((el) => el.bg(t.hover)).on_click(() => showSession(this.vault, s.id))
        .child(sessionStatus(live.get(s.id) ?? s.status, t))
        .child(div().flex_none().font_medium().child(s.role))
        .child(div().flex_1().min_w(0).truncate().text_color(t.muted).child([s.topic, s.node].filter(Boolean).join(" / ")))
        .child(div().flex_none().text_size(11.5).text_color(t.dim).child(s.name))));
  }

  body(t) {
    if (!this.vault) return [line("No vault. Open this panel with props.vault set to a vault folder.", t.dim)];
    const views = Object.values(this.views);
    if (views.every((view) => view.value === undefined)) {
      const error = views.find((view) => view.error)?.error;
      return [line(error ?? "Loading…", t.dim)];
    }
    const { today, map, sessions, reading, messages } = this.views;
    const empty = map.value?.length === 0;
    const channel = Boolean(today.value?.channel);
    return [
      channel ? this.section(messages, "The conversation", (value) => this.conversation(value, t), t) : null,
      channel ? this.answer(t) : null,
      empty ? null : this.section(today, "The plan", (value) => this.now(value, t), t),
      empty ? null : this.section(reading, "Reading", (value) => this.reading(value, t), t),
      this.section(map, "The map", (value) => this.map(value, t), t),
      this.section(sessions, "Sessions", (value) => this.sessions(value, t), t),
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
    // The newest message and the box stay in view as messages arrive.
    const count = this.views.messages.value?.length;
    if (this.views.today.value?.channel && count !== this.shownCount) {
      this.shownCount = count;
      this.scroll.scroll_to_item(1);
    }
    return v_flex().id("opsimath").size_full().min_h(0).bg(t.background).text_color(t.foreground).text_size(13)
      .child(v_flex().id("opsimath-scroll").flex_1().min_h(0).overflow_y_scrollbar().track_scroll(this.scroll)
        .px(16).py(14).gap(22).children(body));
  }
}
