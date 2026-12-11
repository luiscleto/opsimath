// What the Conversation tab shows, whom its box writes to, and the words it uses, apart from
// drawing, so that node can check them: surfaces/herdr-app/conversation.test.mjs. What
// depends on the day takes `now`, in milliseconds.

export const ROLES = { dean: "Dean", tutor: "Tutor", examiner: "Examiner" };
export const MONTHS = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
export const WEEKDAYS = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
export const plural = (count, one, many) => `${count} ${count === 1 ? one : many}`;

// `table`'s own entry for `key`, so that a name from opsi such as "constructor" finds
// nothing rather than what every object has.
export const own = (table, key) => (typeof key === "string" && Object.hasOwn(table, key) ? table[key] : undefined);

// How close to its end, in pixels, the chat counts as at its end.
export const END = 40;

// A time as opsi writes it, in milliseconds, or NaN when it is missing or not a time.
export const ms = (ts) => (typeof ts === "string" || typeof ts === "number" ? new Date(ts).getTime() : NaN);

const pad = (n) => String(n).padStart(2, "0");

// "09:50", or "09:50:12" to tell apart two runs that began in one minute.
export function clock(ts, seconds = false) {
  const d = new Date(ts);
  const hm = `${pad(d.getHours())}:${pad(d.getMinutes())}`;
  return seconds ? `${hm}:${pad(d.getSeconds())}` : hm;
}

export function sameDay(a, b) {
  return new Date(a).toDateString() === new Date(b).toDateString();
}

// "Mon 23 Nov, 09:50".
export function dated(ts, seconds = false) {
  const d = new Date(ts);
  return `${WEEKDAYS[d.getDay()]} ${d.getDate()} ${MONTHS[d.getMonth()]}, ${clock(ts, seconds)}`;
}

// "19:22" today, "Mon 23 Nov, 19:22" on another day.
export const clockWords = (ts, now) => (sameDay(ts, now) ? clock(ts) : dated(ts));

// The items of a list from opsi that are records. Anything else is left out, so one odd
// item never keeps the rest from showing.
export const records = (value) =>
  (Array.isArray(value) ? value.filter((item) => item !== null && typeof item === "object" && !Array.isArray(item)) : []);

export const startOf = (session) => ms(session?.run ?? session?.started);
const KINDS = new Set(["say", "ask", "reply", "tell", "poke"]);
export const speaks = (session) => Boolean(own(ROLES, session?.role));
export const byLearner = (m) => m.kind === "reply" || m.kind === "tell";

// What was said, by run, as opsi names each message's run. A message opsi gives no run
// belongs to no run: it joins what its session said that day without one. What a struck run
// said is a group of its own. Builders and scouts, kinds this panel does not know and
// messages without a time are left out.
export function runsOf(messages) {
  const groups = [];
  for (const m of records(messages)) {
    const ts = ms(m.ts);
    if (!own(ROLES, m.role) || !KINDS.has(m.kind) || Number.isNaN(ts)) continue;
    const named = ms(m.run);
    const run = Number.isNaN(named) ? null : named;
    const struck = Boolean(m.struck);
    const found = groups.findLast((g) => g.id === m.session && g.run === run && g.struck === struck && g.role === m.role
      && (run !== null || sameDay(g.last, ts)));
    if (found) {
      found.topic ??= m.topic ?? null;
      found.node ??= m.node ?? null;
      found.messages.push(m);
      found.last = ts;
    } else {
      groups.push({ id: m.session, run, role: m.role, topic: m.topic ?? null, node: m.node ?? null, first: ts, last: ts, messages: [m], struck });
    }
  }
  return groups;
}

export const startOfRun = (group) => group.run ?? group.first;

// The run of session `id` that began at `run`, open or closed. A group without a run is
// none.
export function isRun(group, id, run) {
  return group.run !== null && group.id === id && group.run === run;
}

// A run is live while opsi lists its session under the same start.
export function isLive(group, sessions) {
  return !group.struck && records(sessions).some((s) => speaks(s) && isRun(group, s.id, startOf(s)));
}

// What a live session has said in its own run. None while it has said nothing.
export function chapterOf(groups, session) {
  return groups.find((g) => !g.struck && isRun(g, session.id, startOf(session))) ?? null;
}

// The last thing said in a run, leaving out what the learner sent that never arrived.
function spoke(group) {
  const said = group.messages.filter((m) => !(byLearner(m) && m.delivered === false));
  return said.length ? ms(said.at(-1).ts) : -Infinity;
}

// When a closed run ended: when opsi closed it, else its last message.
export function closedAt(group, past) {
  const known = records(past).find((p) => isRun(group, p.id, ms(p.run)));
  const closed = ms(known?.closed);
  return closed >= group.last ? closed : group.last;
}

// The run a run continues, when opsi says so and that run is shown and not struck.
export function follows(group, groups, sessions, past) {
  const said = records([...records(sessions), ...records(past)].filter((s) => isRun(group, s.id, startOf(s))).map((s) => s.follows))
    .find((f) => typeof f.id === "string");
  if (!said) return null;
  return records(groups).find((g) => !g.struck && isRun(g, said.id, ms(said.run))) ?? null;
}

// What the pane shows, from the top. `closed` and `live` are the other runs, each a folded
// row: closed runs, then the rows of open sessions. `tail` is what stands above the box, in
// order: the run that has just ended (`held`), then the box's own (`bottom`). Wherever a run
// and the run it continues are both shown, the earlier sits just above the later. `box` is
// the open run the box writes to, { id, run }; with nobody to write to it is null, and the
// run that has just ended, else the closed run that spoke last, is the bottom.
//
// The run that has just ended stays open while it ended today, nothing has been said since
// and no session has started since; a learner's message that was struck or never arrived
// is not something said. It proposes the next step, `next`, only while no tutor or
// examiner is open.
//
// While the panel stays on a run that ended, `box` is that run with `stay`: it is the
// bottom, alone; the runs in `kept`, live when the stay began, stay rows of their own; and
// the next step is offered under it as `offer` says, as it was when the stay began.
export function layout(groups, sessions, past, box, now) {
  const speakers = records(sessions).filter(speaks);
  const kept = new Set(box?.stay ? box.kept ?? [] : []);
  const live = (g) => isLive(g, speakers) || (!g.struck && g.run !== null && kept.has(`${g.id}@${g.run}`));
  const current = box ? groups.find((g) => !g.struck && isRun(g, box.id, box.run)) ?? null : null;
  const latest = Math.max(-Infinity, ...groups.filter((g) => !g.struck).map(spoke));
  const ended = groups.find((g) => !g.struck && !live(g) && (sameDay(g.last, now) || g.last > now)
    && latest > -Infinity && spoke(g) === latest && !speakers.some((s) => startOf(s) > g.last)) ?? null;
  const closedLast = groups.filter((g) => !g.struck && !live(g)).sort((a, b) => a.last - b.last).at(-1) ?? null;
  const bottom = box ? current : ended ?? closedLast;
  const held = box && !box.stay && ended !== current ? ended : null;
  const studying = speakers.some((s) => s.role === "tutor" || s.role === "examiner");
  const tail = [];
  if (held) tail.push({ group: held, how: "held" });
  if (bottom) tail.push({ group: bottom, how: "bottom" });
  const placed = new Set(tail.map((entry) => entry.group));
  for (const entry of [...tail]) {
    const earlier = follows(entry.group, groups, speakers, past);
    if (earlier && !placed.has(earlier)) {
      tail.splice(tail.indexOf(entry), 0, { group: earlier, how: "folded" });
      placed.add(earlier);
    }
  }
  const rest = groups.filter((g) => !placed.has(g));
  const closed = rest.filter((g) => !live(g));
  const open = rest.filter(live);
  for (const later of [...closed, ...open]) {
    const earlier = follows(later, groups, speakers, past);
    if (!earlier || earlier === later || placed.has(earlier)) continue;
    for (const rows of [closed, open]) if (rows.includes(earlier)) rows.splice(rows.indexOf(earlier), 1);
    const rows = open.includes(later) ? open : closed;
    rows.splice(rows.indexOf(later), 0, earlier);
  }
  return {
    closed,
    live: open,
    tail,
    bottom,
    held,
    next: box?.stay ? (box.offer ? current : null)
      : !studying && ended && (ended === held || (!box && ended === bottom)) ? ended : null,
  };
}

// The stay: the panel staying on a run that ended while the learner read it, as one value
// with one set of rules. `run` is the run stayed on, with the day it began, whether the
// next step was offered then and the runs live then, or null. `watched` is the live run at
// the bottom of the Conversation tab.
//
// It begins at a look that finds the watched run no longer live, with the learner at it on
// the Conversation tab, and that run has words of its own: not struck, and it said
// something, and the learner has not been away. A run the bottom had already left is not
// stayed on. While it holds, nothing
// other sessions do changes it. It ends on a press that reaches or starts a session, five
// minutes or more away, a new day, or a strike of the run, and then watches what is the
// bottom now.
export const NO_STAY = Object.freeze({ run: null, watched: null });

// `event`: { kind: "press" } or { kind: "away" }, after which the next look watches the
// bottom; or a look, { kind: "look", bottom, live, said, struck, here, day, offer, kept,
// away }, where `bottom` is the live run at the bottom now, `live`, `said` and `struck` ask
// about a run, `here` whether the learner is at a run's conversation, `day` today's date,
// `offer` whether the next step would be offered, `kept` the keys of the runs live now, and
// `away` whether the learner has been away five minutes or more.
export function stayAfter(state, event) {
  if (event.kind !== "look") return NO_STAY;
  const { bottom, live, said, struck, here, day, offer, kept = [], away = false } = event;
  const watching = { run: null, watched: bottom ?? null };
  if (state.run) return away || struck(state.run) || state.run.day !== day ? watching : state;
  const read = state.watched;
  if (read && !away && !live(read) && here(read) && said(read) && !struck(read)) return { run: { ...read, day, offer, kept }, watched: null };
  return watching;
}

// What a live examiner sitting is called from `today.agenda`, matching the desktop app.
export function liveExaminerTitle(today) {
  const open = records(today?.agenda).filter((s) => ["gate", "reviews", "teach"].includes(s.kind) && s.status !== "done");
  const hasWalkthrough = open.some((s) => s.kind === "gate" && s.capstone);
  const hasConfirm = open.some((s) => s.kind === "reviews" && s.capstone);
  const hasOther = open.some((s) => (s.kind === "gate" && !s.capstone) || s.kind === "teach");
  const hasQuick = open.some((s) => s.kind === "reviews" && s.optional);
  if (hasWalkthrough && !hasOther) return "Part project walkthrough";
  if (hasConfirm && !hasOther && !hasWalkthrough) return "Finishing the part";
  if (hasQuick && !hasOther && !hasWalkthrough && !hasConfirm) return "Quick check";
  return "Exam";
}

// Structured kind for a closed run's end line.
export function runKindOf(group, kinds = null, isCapstone = () => false) {
  if (group?.role === "tutor") {
    return group.topic && group.node && isCapstone(`${group.topic}/${group.node}`) ? "capstone" : "lesson";
  }
  if (group?.role === "examiner") {
    const list = Array.isArray(kinds) ? kinds : [];
    const capstones = list.filter((k) => k === "capstone").length;
    const confirms = list.filter((k) => k === "part_confirm").length;
    const reviews = list.filter((k) => k === "review").length;
    const gates = list.filter((k) => k === "gate").length;
    const teach = list.filter((k) => k === "teach").length;
    if (capstones > 0 && !gates && !teach && !confirms && !reviews) return "capstone";
    if (confirms > 0 && !capstones && !gates && !teach && !reviews) return "part_confirm";
    if (reviews > 0 && !capstones && !gates && !teach && !confirms) return "review";
    return "exam";
  }
  return group?.role ?? null;
}

// "Lesson: Lifetimes", "Part project: Ownership", "An exam and a quick check", "Planning".
// `kinds`: what an examiner's run graded, when that is known; else `liveExaminer` or "Exam".
export function whatItWas(group, title, subject, kinds = null, isCapstone = () => false, liveExaminer = null) {
  if (group.role === "tutor") {
    if (group.topic && group.node) {
      const key = `${group.topic}/${group.node}`;
      return `${isCapstone(key) ? "Part project" : "Lesson"}: ${title(key)}`;
    }
    return group.topic ? `Lesson: ${subject(group.topic)}` : "Lesson";
  }
  if (group.role === "examiner") return examinedTitle(kinds ?? []) || liveExaminer || "Exam";
  if (group.role === "dean") return "Planning";
  return "Session";
}

// "the tutor · 13:05 · now", "the dean · 09:50 to 14:30 · ended", with the day for a run
// that began on another day. `exact` adds seconds, for two runs that began in one minute.
export function who(role, start, end, now, exact = false) {
  const when = sameDay(start, now) ? clock(start, exact) : dated(start, exact);
  if (end === null) return `the ${role} · ${when} · now`;
  const until = sameDay(end, start) ? clock(end, exact) : dated(end, exact);
  return `the ${role} · ${when} to ${until} · ended`;
}

const NUMBERS = ["no", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten"];

// A lesson's state in the learner's words, matching opsi.
export function stateWords(level) {
  if (!Number.isFinite(level) || level <= 0) return "not started";
  if (level <= 2) return "in progress";
  if (level === 3) return "worked through";
  if (level === 4) return "confirmed";
  return "can teach it";
}

// "Part project walkthrough", "Confirming the part", "Quick check", "Exam and a quick check", from the kinds of result a run gave.
export function examinedTitle(kinds) {
  const capstones = kinds.filter((k) => k === "capstone").length;
  const gates = kinds.filter((k) => k === "gate").length;
  const teach = kinds.filter((k) => k === "teach").length;
  const partConfirms = kinds.filter((k) => k === "part_confirm").length;
  const reviews = kinds.filter((k) => k === "review").length;
  if (!capstones && !gates && !teach && partConfirms > 0 && !reviews) return "Confirming the part";
  if (!capstones && !gates && !teach && !partConfirms && reviews > 0) return "Quick check";
  if (capstones === 1 && !gates && !teach && !partConfirms && !reviews) return "Part project walkthrough";
  const parts = [["capstone", "a part project walkthrough", "part project walkthroughs"], ["gate", "an exam", "exams"], ["teach", "a teach-back", "teach-backs"]]
    .map(([kind, one, many]) => [kinds.filter((k) => k === kind).length, one, many])
    .filter(([count]) => count > 0)
    .map(([count, one, many]) => (count === 1 ? one : `${NUMBERS[count] ?? count} ${many}`));
  if (partConfirms > 0) parts.push("confirming a part");
  if (reviews > 0) parts.push("a quick check");
  return capital(parts.length > 1 ? `${parts.slice(0, -1).join(", ")} and ${parts.at(-1)}` : parts[0] ?? "");
}

// The kinds of result a closed examiner's run gave: as opsi lists them under the run, else
// those of `results`, today's, it gave from its start until its session's next run or its
// close.
export function examined(group, groups, sessions, past, results, isCapstone = () => false, samePartAs = () => false, isPartConfirm = () => false) {
  if (group.role !== "examiner" || group.run === null) return null;
  const filterKinds = (items) => {
    const capNodes = items.filter((r) => r.kind === "gate" && isCapstone(r.node)).map((r) => r.node);
    return items
      .filter((r) => !(r.kind === "review" && capNodes.some((cap) => samePartAs(r.node, cap))))
      .map((r) => (r.kind === "gate" && isCapstone(r.node) ? "capstone"
        : r.kind === "review" && isPartConfirm(r, items) ? "part_confirm" : r.kind));
  };
  const start = startOfRun(group);
  const known = records(past).find((p) => isRun(group, p.id, ms(p.run)));
  if (Array.isArray(known?.results)) return filterKinds(records(known.results));
  const later = [
    ...records(groups).filter((g) => g.id === group.id).map(startOfRun),
    ...[...records(sessions), ...records(past)].filter((s) => s.id === group.id).map(startOf),
    ms(known?.closed),
  ].filter((at) => at > start);
  const end = Math.min(Infinity, ...later);
  return filterKinds(records(results).filter((r) => r.session === group.id && ms(r.at) >= start && ms(r.at) < end));
}

// "continues the conversation from 09:50", or from "Mon 23 Nov, 09:50" when that was on
// another day than `start`, the run that continues it.
export function continues(from, start) {
  if (typeof from !== "number" || Number.isNaN(from)) return null;
  return `continues the conversation from ${sameDay(from, start) ? clock(from) : dated(from)}`;
}

// "The lesson ended at 13:42.", "The part project walkthrough ended at 14:28."
export function endLine(role, closed, kind = null) {
  if (role === "tutor" && kind === "capstone") {
    return `The part project sitting ended at ${clock(closed)}.`;
  }
  if (role === "examiner" && kind === "capstone") {
    return `The part project walkthrough ended at ${clock(closed)}.`;
  }
  if (role === "examiner" && kind === "part_confirm") {
    return `The confirming check ended at ${clock(closed)}.`;
  }
  if (role === "examiner" && kind === "review") {
    return `The quick check ended at ${clock(closed)}.`;
  }
  const what = own({ tutor: "The lesson", examiner: "The exam", dean: "The session with the dean" }, role) ?? "The session";
  return `${what} ended at ${clock(closed)}.`;
}

// "A tutor session today at 18:52 was struck from the record."
export function struckLine(group, now) {
  const start = startOfRun(group);
  const d = new Date(start);
  const when = sameDay(start, now) ? "today" : `on ${WEEKDAYS[d.getDay()]} ${d.getDate()} ${MONTHS[d.getMonth()]}`;
  return `A ${group.role} session ${when} at ${clock(start)} was struck from the record.`;
}

// The runs that began in the same minute as another of `groups`; their heads give seconds.
export function sameMinute(groups) {
  const minute = (g) => Math.floor(startOfRun(g) / 60000);
  const counts = new Map();
  for (const g of groups) counts.set(minute(g), (counts.get(minute(g)) ?? 0) + 1);
  return new Set(groups.filter((g) => counts.get(minute(g)) > 1));
}

// Whether `session` is the run `run`. A session opsi gives no valid start is its id's only
// run, so it is never taken for one that has closed.
const sameRun = (session, run) => (Number.isNaN(run) ? Number.isNaN(startOf(session)) : startOf(session) === run);

// Whom the box writes to: { session }; { closed: role } when the run it was pinned to has
// ended; { waiting: role } while the session it waits for starts; or null with nobody open.
//
// From the first character typed, `pin` holds the box to one run of one session, so another
// session speaking or asking does not take the learner's text. With an empty box, `pick`,
// the session the learner chose, holds while no other session has spoken since; otherwise
// the session whose question waits, else the one that spoke last in its own run, else the
// newest.
export function recipient(sessions, messages, { pick = null, pin = null } = {}) {
  const speakers = records(sessions).filter(speaks);
  if (pin?.waiting) return { waiting: pin.role, failed: pin.failed ?? null };
  if (pin) {
    const session = speakers.find((s) => s.id === pin.id && sameRun(s, pin.run));
    return session ? { session } : { closed: pin.role };
  }
  if (pick && !lapsed(pick, messages)) {
    const session = speakers.find((s) => s.id === pick.id && (pick.run === undefined || sameRun(s, pick.run)));
    if (session) return { session };
  }
  const own = (m, s) => m.session === s.id && !m.struck && ms(m.run) === startOf(s);
  const rank = (s) => [s.question ? 1 : 0, records(messages).findLastIndex((m) => own(m, s)), startOf(s) || 0];
  const best = [...speakers].sort((a, b) => {
    const [x, y] = [rank(a), rank(b)];
    return y[0] - x[0] || y[1] - x[1] || y[2] - x[2];
  })[0];
  return best ? { session: best } : null;
}

// Another session has spoken since the learner picked, so the pick no longer holds.
export function lapsed(pick, messages) {
  return (Array.isArray(messages) ? messages.slice(pick.after) : []).some((m) => m && typeof m === "object"
    && m.session !== pick.id && !m.struck && (m.kind === "say" || m.kind === "ask"));
}

// The pin for a box that now holds text: the run it writes to, and the first words of each
// appeal it holds, if it holds any.
export function pinOf(to, { appeal = null } = {}) {
  const session = to?.session;
  if (!session) return null;
  return { id: session.id, run: startOf(session), role: session.role, appeal };
}

// The box still holds an appeal it was given: the first words of one are still in `text`.
export const appealing = (pin, text) => drafts(pin).some((draft) => String(text).includes(draft.trim()));

// The first words of the appeals the box was given.
export const drafts = (pin) => [pin?.appeal ?? []].flat().filter((draft) => typeof draft === "string");

// The refusal says the session it was sent to has closed, in opsi's words.
export const saysClosed = (reason, role) => reason === `the ${role} has closed` || reason === `the ${role} that asked has closed`;

// The box is held to the run of `session`, as it was when its text was sent there.
export const heldTo = (pin, session) => Boolean(pin) && !pin.waiting && pin.id === session.id && sameRun(session, pin.run);

// The session a box waiting for a start now writes to: the run `opsi start` named, by id
// and start, of the role asked for.
export function opened(pin, sessions) {
  if (!pin?.waiting || !pin.id) return null;
  return records(sessions).find((s) => s.id === pin.id && s.role === pin.role && startOf(s) === pin.run) ?? null;
}

// How many past runs to ask opsi for, when the `asked` it gave may leave out the oldest run
// shown: twice as many. Null when they reach it, or are all opsi has.
export function pastAsked(groups, past, asked) {
  const oldest = Math.min(Infinity, ...records(groups).filter((g) => g.run !== null).map((g) => g.run));
  const runs = records(past).map((p) => ms(p.run)).filter((run) => !Number.isNaN(run));
  if (oldest === Infinity || runs.length < asked || Math.min(...runs) <= oldest) return null;
  return asked * 2;
}

// A run's start exactly as `opsi sessions` prints it in `run`, which `opsi tell --run` takes back.
const runText = (session) => (typeof session.run === "string" && !Number.isNaN(ms(session.run)) ? session.run : null);

// How `text` goes, decided when it is sent: as the answer to the question the session has
// open then, else as a tell to its run. An appeal is always told, while it is one. Null when
// the run cannot be named, as opsi will not tell a session without it.
export function delivery(pin, session, text) {
  const question = !appealing(pin, text) && typeof session.question === "string" ? session.question : null;
  if (question) return { kind: "reply", command: ["reply"], target: question, question };
  const run = runText(session);
  return run ? { kind: "tell", command: ["tell", "--run", run], target: session.id, question: null } : null;
}

// What the box holds once `sent` has arrived: empty, or what the learner added after it
// while it was on its way. Null when they changed the text itself, which then stays.
export function afterSend(current, sent) {
  if (!sent.trim()) return current.trim();
  const text = current.trimStart();
  if (!text.startsWith(sent.trim())) return null;
  const rest = text.slice(sent.trim().length);
  return rest && !/^\s/.test(rest) ? null : rest.trim();
}

// The pin once a send has arrived: none for an empty box, else the one the rest was typed,
// or the `files` left were dropped, for.
export const pinAfterSend = (rest, pin, files = 0) => (rest.trim() || files > 0 ? pin : null);

// The subject to name beside an open session when another open session has its role.
export function twin(session, sessions) {
  if (!session?.topic) return null;
  return records(sessions).some((s) => s !== session && s.id !== session.id && s.role === session.role) ? session.topic : null;
}

// The line above the box: `who` and the one state the box is in, or `closed` alone when
// there is no one to write to. `question`: what is typed answers a question. `fresh`: an
// earlier conversation is in view, so what is typed is a new message. `twin`: the subject,
// when another open session has the same role. `unknown`: why opsi could not say who is open.
export function boxLine(to, { question = false, fresh = false, blocked = false, twin = null, unknown = null } = {}) {
  if (!to) return { closed: unknown ?? "Nobody is open. Ask the dean, or start a lesson from the plan." };
  const role = to.session?.role ?? to.closed ?? to.waiting ?? "session";
  const who = twin ? `the ${role} (${twin})` : `the ${role}`;
  if (to.closed) return { who, note: "closed. Your message stays here: clear the box, or ask the dean." };
  if (to.waiting) {
    return { who, note: to.failed ? `did not open: ${to.failed}. Your message stays here.` : "starting. You can send once it is open." };
  }
  if (blocked) return { who, note: "waiting on a prompt in its own terminal" };
  if (question) return { who, note: fresh ? "open now, answering its question, not the conversation above" : "answering the question above" };
  return { who, note: fresh ? "open now; a new message, not a reply to the conversation above" : null };
}

// The key a run's row is remembered by while it is open.
export const rowKey = (group) => `session:${group.id}:${group.messages[0].id}`;

// Closed runs sit together behind one row, "Earlier sessions", when there are several.
export const folded = (view) => view.closed.length > 1;

// What is typed is a new message rather than a reply to what the learner reads: the view is
// scrolled up, `away` pixels from its end, far enough that what stands above the box's
// conversation reaches the top of the view. `viewport` is the view's height and `below`
// the height of the box's conversation and what follows it. With either unknown, it is not.
export function notReply({ away, viewport, below }) {
  if (![away, viewport, below].every(Number.isFinite)) return false;
  return away >= END && away + viewport - below >= END;
}

// The log names each file by its name as the learner had it: the last part of its path.
function sameFiles(attachments, paths) {
  const names = records(attachments).map((file) => file.name);
  return names.length === paths.length && paths.every((path, i) => path.split(/[\\/]/).at(-1) === names[i]);
}

// Whether `m` belongs to `sent`'s run: a reply to an ask with no run matches a runless
// log line too, while a tell always names its run.
function sameSendRun(m, sent) {
  const run = ms(m.run);
  if (Number.isNaN(sent.run)) return Number.isNaN(run);
  if (sent.kind === "reply" && Number.isNaN(run)) return true;
  return run === sent.run;
}

// The log line of the reply or tell `sent`, pending or settled. Only what came after
// `after`, the newest message read before sending, counts.
export function matchSend(messages, sent) {
  if (!sent) return null;
  const list = records(messages);
  const start = sent.after ? list.findIndex((m) => m.id === sent.after) + 1 : 0;
  if (sent.after && start === 0) return null;
  const want = String(sent.text ?? "").trim();
  const files = sent.files ?? [];
  return list.slice(start).findLast((m) => !m.struck
    && m.kind === sent.kind
    && m.session === sent.session
    && ms(m.ts) >= sent.since
    && sameSendRun(m, sent)
    && (m.answers ?? null) === sent.question
    && String(m.text ?? "").trim() === want
    && sameFiles(m.attachments, files)) ?? null;
}

// The outcome the log holds of the reply or tell `sent`, for a send opsi gave no answer to.
export function logged(messages, sent) {
  const found = matchSend(messages, sent);
  return typeof found?.delivered === "boolean" ? { delivered: found.delivered, reason: found.reason ?? null } : null;
}

// Why a send could not be made at all, when opsi could not be run; null when it ran or
// may have, as after a timeout, so the log decides.
export function cannotRun(error) {
  if (!error || /timed? ?out/i.test(String(error?.message ?? error))) return null;
  const reason = plainError(error);
  return reason === INSTALL ? reason : `opsi could not be run: ${reason}`;
}

// What the box holds after "Appeal this result": the appeal's first words, after an appeal
// already there. Null when it holds a message to someone else, which stays as it is.
export function appealText(typed, draft, appealing) {
  const text = typed.trim();
  if (!text) return draft;
  return appealing ? `${text}\n\n${draft}` : null;
}

// A link the panel may open: a web address with a site and nothing unprintable in it. The
// system's opener would run whatever another scheme or a file names.
export function webLink(url) {
  if (typeof url !== "string" || /[\s\p{Cc}]/u.test(url)) return false;
  const match = /^([a-z][a-z0-9+.-]*):\/\/(.*)$/i.exec(url);
  if (!match || !["http", "https"].includes(match[1].toLowerCase()) || match[2].startsWith("/")) return false;
  return Boolean(match[2].split(/[/?#]/)[0].replace(/^www\./, ""));
}

export const INSTALL = "opsi is not installed. Install it with: cargo install --locked --git https://github.com/luiscleto/opsimath";
export const TOO_OLD = "opsi is too old for this panel, which names the run each message is for. Update it with: cargo install --locked --git https://github.com/luiscleto/opsimath";

// TOO_OLD when opsi refused a send for not knowing the flag that names the run.
export const tooOld = (stderr) => (/unexpected argument '--run'/.test(String(stderr ?? "")) ? TOO_OLD : null);

// A part of the panel that its own code could not draw, in words that do not blame opsi.
export function fault(name, e) {
  const said = String(e?.message ?? e ?? "").trim();
  return `${name} could not be shown: a fault in the panel${said ? ` (${said})` : ""}.`;
}

// A failure in the learner's words, without the host's wrapping such as "Error: `herdr.exec`:".
export function plainError(e) {
  const text = String(e?.message ?? e).replace(/^(\s*(error|uncaught)\s*:\s*|\s*`[^`]+`\s*:\s*)+/i, "").trim();
  if (/program not found/i.test(text)) return INSTALL;
  if (/timed? ?out/i.test(text)) return "opsi did not answer in time.";
  return text || "opsi could not be run.";
}

// Reads are numbered as they begin, so one that began earlier never replaces one that
// began later.
let reads = 0;
export const beginRead = () => ++reads;
export const newest = (view, began) => (view.began ?? 0) <= began;

// Keeps the last good value of a view, so a failed refresh still shows what was there.
// `read` is when the read that gave it began, which a failed read leaves as it was.
export async function settle(view, load, now = Date.now) {
  const began = beginRead();
  try {
    const value = await load();
    if (newest(view, began)) Object.assign(view, { value, at: now(), error: null, began, read: began });
  } catch (e) {
    if (newest(view, began)) Object.assign(view, { error: plainError(e), began });
  }
}

// One run of `work` at a time per queue, and one more if it was asked for meanwhile. A run
// that throws still frees the queue.
export function enqueue(queue, spawn, work) {
  if (queue.busy) {
    queue.again = true;
    return;
  }
  queue.busy = true;
  try {
    spawn(async (cx) => {
      try {
        await work(cx);
      } finally {
        queue.busy = false;
        if (queue.again) {
          queue.again = false;
          enqueue(queue, spawn, work);
        }
      }
    });
  } catch (e) {
    queue.busy = false;
    throw e;
  }
}

// What a view that failed says where its data would have been.
export function viewNote(name, view) {
  if (!view?.error) return null;
  return view.value === undefined ? `${name} could not load: ${view.error}` : `${name} could not refresh: ${view.error}`;
}

// A graded record and where it stands on appeal, in the learner's words. A kind or ruling
// from a newer opsi shows as opsi names it.
const GRADED = { review: "quick check", gate: "exam", teach: "teach-back", capstone: "part project walkthrough" };
const RULINGS = { open: "under appeal", upheld: "appeal upheld", regraded: "Appeal decided: confirmed", "set-aside": "set aside" };
const named = (text, fallback) => (typeof text === "string" && text ? text : fallback);
export const capital = (text) => (text ? String(text)[0].toUpperCase() + String(text).slice(1) : "");
export const graded = (kind) => own(GRADED, kind) ?? named(kind, "result");
export const ruling = (appeal) => own(RULINGS, appeal) ?? named(appeal, "appealed");

// Hex colours as [r, g, b], and back.
const isHex = (color) => /^#[\da-f]{6}$/i.test(color ?? "");
const rgb = (hex) => [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16));
const hex = (c) => `#${c.map((v) => Math.round(v).toString(16).padStart(2, "0")).join("")}`;
const mix = (a, b, share) => a.map((v, i) => v + (b[i] - v) * share);

function contrast(a, b) {
  const lum = (c) => c.map((v) => v / 255).map((v) => (v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4))
    .reduce((sum, v, i) => sum + v * [0.2126, 0.7152, 0.0722][i], 0);
  const [x, y] = [lum(a), lum(b)].sort((p, q) => q - p);
  return (x + 0.05) / (y + 0.05);
}

// A theme colour made `alpha` ("26") as transparent again: "#rrggbb" takes it, "#rrggbbaa"
// keeps its own and multiplies it, "#rgb" is spelled out first. Anything else stays as it is.
export function tint(color, alpha) {
  if (typeof color !== "string") return color;
  const short = /^#([\da-f])([\da-f])([\da-f])$/i.exec(color);
  const full = short ? `#${short[1]}${short[1]}${short[2]}${short[2]}${short[3]}${short[3]}` : color;
  if (/^#[\da-f]{6}$/i.test(full)) return full + alpha;
  if (!/^#[\da-f]{8}$/i.test(full)) return color;
  const both = Math.round((parseInt(full.slice(7), 16) * parseInt(alpha, 16)) / 255);
  return full.slice(0, 7) + both.toString(16).padStart(2, "0");
}

// Code colours by theme, as every code block of every redraw asks for them.
const palettes = new Map();

// Code colours from the theme's terminal colours, each moved toward the text colour until it
// reads on the code background, so light and dark themes both work. Colour only eases
// reading: with a theme colour that is not "#rrggbb", code takes the text colour.
export function codeColors(t) {
  const key = ["raised", "background", "foreground", "muted", "ansi1", "ansi2", "ansi3", "ansi4", "ansi5", "ansi6"].map((name) => t[name]).join(" ");
  if (!palettes.has(key)) {
    if (palettes.size >= 8) palettes.clear();
    palettes.set(key, palette(t));
  }
  return palettes.get(key);
}

function palette(t) {
  const base = isHex(t.raised) && isHex(t.background) ? mix(rgb(t.raised), rgb(t.background), 0.6) : null;
  const readable = (color) => {
    if (!isHex(color) || !base || !isHex(t.foreground)) return t.foreground;
    let c = rgb(color);
    for (let i = 0; i < 6 && contrast(c, base) < 4.5; i++) c = mix(c, rgb(t.foreground), 0.35);
    return hex(c);
  };
  return {
    comment: readable(t.muted), string: readable(t.ansi2), keyword: readable(t.ansi5), type: readable(t.ansi3),
    function: readable(t.ansi4), property: readable(t.ansi4), constant: readable(t.ansi6), attribute: readable(t.muted),
    removed: readable(t.ansi1),
  };
}
