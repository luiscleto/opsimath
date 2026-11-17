import { View, div, svg } from "gpui-kit";
import { v_flex, h_flex } from "gpui-base";
import { props, exec, watchFolder, terminals, theme, notify, home, window } from "herdr";

const INSTALL = "opsi is not installed. Install it with: cargo install --git https://github.com/luiscleto/opsimath";
const REFRESH_MS = 60000;
// opsi writes its own bookkeeping under .opsimath on every read, so changes there must not trigger one.
const BOOKKEEPING = /[\\/]\.opsimath([\\/]|$)/;

async function call(vault, args) {
  try {
    return await exec("opsi", ["--vault", vault, ...args, "--json"]);
  } catch (e) {
    throw new Error(String(e).includes("program not found") ? INSTALL : String(e));
  }
}

const firstLine = (text) => text.trim().split("\n")[0].replace(/^error: /i, "");

async function opsi(vault, args) {
  const result = await call(vault, args);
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
    const result = await call(vault, ["sessions", "focus", id]);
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
    gate: { label: "gate ready", color: t.done, pill: true },
    review: { label: "review due", color: t.blocked, pill: true },
    teach: { label: "teach back", color: t.working, pill: true },
    stale: { label: "stale", color: t.blocked },
    provisional: { label: "provisional", color: t.dim },
    locked: { label: "locked", color: t.dim },
  };
}

// The same order `opsi map` uses for its one annotation per node.
function annotation(node, m) {
  if (node.focus) return m.focus;
  if (node.gate_ready) return m.gate;
  if (node.review_due) return m.review;
  if (node.stale) return m.stale;
  if (node.provisional) return m.provisional;
  if (!node.unlocked) return m.locked;
  return null;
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

export default class Opsimath extends View {
  init(_props, cx) {
    this.vault = props()?.vault?.replace(/^~(?=$|[\\/])/, home()) ?? null;
    this.views = { today: {}, map: {}, sessions: {}, reading: {} };
    if (!this.vault) return;
    this.watch(cx);
    cx.timer.every(REFRESH_MS, (cx) => this.refresh(cx));
  }

  watch(cx) {
    const vault = this.vault;
    cx.spawn(async (cx) => {
      try {
        for (;;) {
          const paths = await watchFolder(vault);
          if (paths.some((path) => !BOOKKEEPING.test(path))) this.refresh(cx);
        }
      } catch {
        // Too large to watch: the timer still refreshes.
      }
    });
  }

  refresh(cx) {
    if (this.loading) {
      this.again = true;
      return;
    }
    this.loading = true;
    const { vault, views } = this;
    cx.spawn(async (cx) => {
      const load = (view, read) => settle(view, read).then(() => cx.notify());
      await Promise.all([
        load(views.today, () => opsi(vault, ["today"])).then(() => {
          if (!views.today.value) return;
          const focus = views.today.value.focus[0]?.node;
          return load(views.reading, async () => (focus ? sources(vault, focus) : []));
        }),
        load(views.map, () => opsi(vault, ["map"])),
        load(views.sessions, () => opsi(vault, ["sessions"])),
      ]);
      this.loading = false;
      if (this.again) {
        this.again = false;
        this.refresh(cx);
      }
    });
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
    today.reviews.forEach((r) => add(r.node, m.review, r.covers_due));
    today.gates.forEach((node) => add(node, m.gate));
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
          .child(tag(annotation(node, m)))))))));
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
    const { today, map, sessions, reading } = this.views;
    const empty = map.value?.length === 0;
    return [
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
    return v_flex().id("opsimath").size_full().min_h(0).bg(t.background).text_color(t.foreground).text_size(13)
      .child(v_flex().id("opsimath-scroll").flex_1().min_h(0).overflow_y_scrollbar().px(16).py(14).gap(22)
        .children(this.body(t)));
  }
}
