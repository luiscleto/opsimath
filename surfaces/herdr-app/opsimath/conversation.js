// What the Conversation tab shows and the words it uses, apart from drawing, so that node can
// check them: surfaces/herdr-app/conversation.test.mjs.

export const ROLES = { dean: "Dean", tutor: "Tutor", examiner: "Examiner" };
export const MONTHS = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
export const plural = (count, one, many) => `${count} ${count === 1 ? one : many}`;

export function clock(ts) {
  const d = new Date(ts);
  return `${String(d.getHours()).padStart(2, "0")}:${String(d.getMinutes()).padStart(2, "0")}`;
}

export function day(ts) {
  const d = new Date(ts);
  return d.toDateString() === new Date().toDateString() ? "today" : `${d.getDate()} ${MONTHS[d.getMonth()]}`;
}

export const stamp = (ts) => (day(ts) === "today" ? clock(ts) : `${day(ts)} ${clock(ts)}`);

const startOf = (session) => Date.parse(session.run ?? session.started);
const learner = (m) => m.kind === "reply" || m.kind === "tell";

// Messages by run, in the order the runs first spoke: a run is one session id from its start
// to its close, and a terminal id comes back for a later session. A message whose run opsi
// does not give goes by the start of the latest session seen under its id: what was said
// before it belongs to an earlier one. What a struck run said is a group of its own.
// `began` keeps those starts between calls, since a closed session leaves `sessions`.
export function runsOf(messages, sessions, began) {
  for (const s of sessions) began.set(s.id, startOf(s));
  const groups = new Map();
  const struck = new Map();
  for (const message of messages) {
    const run = message.run ? Date.parse(message.run) : null;
    const earlier = !run && Date.parse(message.ts) < began.get(message.session);
    const at = run ? `${message.session}@${run}` : earlier ? `${message.session}:earlier` : message.session;
    const key = !message.struck ? at
      : run ? `${at}:struck` : struck.get(message.session) ?? `${message.session}:struck:${message.id}`;
    struck.set(message.session, message.struck ? key : null);
    if (!groups.has(key)) groups.set(key, { id: message.session, run, first: message, messages: [], struck: Boolean(message.struck), earlier });
    groups.get(key).messages.push(message);
  }
  return [...groups.values()];
}

// A run is live while opsi lists its session under the same start.
export function isLive(group, sessions) {
  return !group.struck && !group.earlier
    && sessions.some((s) => s.id === group.id && (!group.run || group.run === startOf(s)));
}

// A live session's own run, else the latest run of its id. None while it has said nothing.
export function chapterOf(groups, session) {
  const runs = groups.filter((g) => g.id === session.id && !g.struck && !g.earlier);
  return (session.run ? runs.find((g) => g.run === startOf(session)) : runs.at(-1)) ?? null;
}

// What the pane shows, from the top: the closed runs, the other live ones, the run that has
// just ended, and last `bottom`, the conversation of the session the box writes to. `bottom`
// is null while that session has said nothing. With no session to write to, the closed run
// that spoke last is the bottom.
//
// The closed run that spoke last stays open above the bottom, so its last words can be read,
// until the learner writes to anyone or starts the next step: a tutor or examiner that
// begins after its last message. A dean begun then is who the learner turns to next.
export function layout(groups, sessions, target, messages) {
  const order = new Map(messages.map((m, i) => [m, i]));
  const end = (g) => order.get(g.messages.at(-1)) ?? -1;
  const closed = groups.filter((g) => !g.struck && !isLive(g, sessions)).sort((a, b) => end(a) - end(b));
  const latest = closed.at(-1) ?? null;
  const bottom = target ? chapterOf(groups, target) : latest;
  let held = null;
  if (target && latest) {
    const last = Date.parse(latest.messages.at(-1).ts);
    const wrote = messages.slice(end(latest) + 1).some(learner);
    const started = sessions.some((s) => s.role !== "dean" && startOf(s) > last);
    if (!wrote && !started) held = latest;
  }
  const rest = groups.filter((g) => g !== bottom && g !== held);
  return {
    bottom,
    held,
    closed: rest.filter((g) => !isLive(g, sessions)),
    live: rest.filter((g) => isLive(g, sessions)),
  };
}

// What opsi says of each run, by session id and start: when it closed and which run it
// continues. `past` is `opsi sessions --past`, and may be missing.
export function runFacts(sessions, past) {
  const facts = new Map();
  for (const r of past ?? []) facts.set(`${r.id}@${Date.parse(r.run)}`, { closed: r.closed ?? null, follows: r.follows ?? null });
  for (const s of sessions) facts.set(`${s.id}@${startOf(s)}`, { closed: null, follows: s.follows ?? null });
  return facts;
}

// When a run began, and when it ended or null while it is live. A run opsi does not name
// goes by its first and last messages.
export function times(group, facts, live) {
  const known = group.run ? facts.get(`${group.id}@${group.run}`) : undefined;
  const closed = known?.closed ? Date.parse(known.closed) : Date.parse(group.messages.at(-1).ts);
  return { start: group.run ?? Date.parse(group.first.ts), end: live ? null : closed, follows: known?.follows ?? null };
}

// "09:50 to 10:40", "23 Nov 09:50 to 10:40", "09:50 to now": runs of one role on one day
// differ by it.
export function span(start, end) {
  if (end === null) return `${stamp(start)} to now`;
  return `${stamp(start)} to ${day(end) === day(start) ? clock(end) : stamp(end)}`;
}

// The divider over a run: who, when, and whether it ended.
export function head(who, start, end) {
  return [who, span(start, end), end !== null && "ended"].filter(Boolean).join(" · ");
}

// The quiet half of a folded run's row.
export function rowNote(start, end, count) {
  return [span(start, end), end !== null && "ended", plural(count, "message", "messages")].filter(Boolean).join(" · ");
}

export function continues(follows) {
  return follows ? `Continues the conversation from ${stamp(follows.run)}` : null;
}

// The line above the box, after "To" and who: what that session is doing. `looking` is an
// earlier conversation the learner opened and reads, so the line says the box starts a new
// message to the one open now. `closed` replaces the line and the box when nothing can be sent.
export function boxLine(session, { status, sending = false, looking = false } = {}) {
  if (!session) return { closed: "Nobody is open. Ask the dean, or start a lesson from the plan." };
  if (sending) return { doing: "sending, waiting while it works" };
  if (status === "blocked") return { closed: `The ${session.role} needs you in its terminal.` };
  let doing = "waiting for you";
  if (session.question) doing = status === "working" ? "asked you a question, still working" : "asked you a question";
  else if (status === "working") doing = "working; your message waits for it";
  if (!looking) return { doing };
  return { doing: `${doing === "waiting for you" ? "open now" : doing} · a new message, not a reply to the conversation above` };
}
