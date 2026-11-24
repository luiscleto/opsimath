// Checks what the Conversation tab shows and says. Run: node surfaces/herdr-app/conversation.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import { runsOf, layout, runFacts, times, span, head, rowNote, continues, boxLine } from "./opsimath/conversation.js";

// A time today, in local time, as opsi writes it.
const at = (hhmm, daysAgo = 0) => {
  const d = new Date();
  d.setDate(d.getDate() - daysAgo);
  d.setHours(Number(hhmm.slice(0, 2)), Number(hhmm.slice(3, 5)), 0, 0);
  return d.toISOString();
};
const ms = (hhmm, daysAgo) => Date.parse(at(hhmm, daysAgo));

let next = 1;
const say = (session, role, run, ts, extra = {}) =>
  ({ id: `m${next++}`, ts: at(ts), session, role, kind: "say", text: "…", run: at(run), ...extra });
const tell = (session, role, run, ts) => say(session, role, run, ts, { kind: "tell", delivered: true });
const live = (id, role, started, extra = {}) =>
  ({ id, name: role, role, topic: null, node: null, started: at(started), status: "idle", run: at(started), question: null, ...extra });

const dean = live("t1", "dean", "11:00", { follows: { id: "t1", run: at("09:00") } });
const morning = [
  say("t1", "dean", "09:00", "09:01"),
  tell("t1", "dean", "09:00", "09:02"),
  say("t2", "tutor", "09:50", "09:51", { topic: "rust", node: "r1" }),
  say("t2", "tutor", "09:50", "10:40", { topic: "rust", node: "r1" }),
];
const shown = (messages, sessions, target) => {
  const groups = runsOf(messages, sessions, new Map());
  const view = layout(groups, sessions, target, messages);
  const name = (g) => g && `${g.id}@${new Date(g.run).toISOString().slice(11, 16)}`;
  return { bottom: name(view.bottom), held: name(view.held), closed: view.closed.map(name), live: view.live.map(name) };
};

test("with only the dean open, the box's conversation is the dean's, under the lesson that just ended", () => {
  const view = shown(morning, [dean], dean);
  assert.equal(view.bottom, null, "the dean has said nothing in this run");
  assert.equal(view.held, `t2@${at("09:50").slice(11, 16)}`);
  assert.deepEqual(view.closed, [`t1@${at("09:00").slice(11, 16)}`]);
  assert.equal(head("Dean", ms("11:00"), null), "Dean · 11:00 to now");
  assert.equal(continues(dean.follows), "Continues the conversation from 09:00");
});

test("the ended lesson folds once the learner writes to the dean", () => {
  const messages = [...morning, tell("t1", "dean", "11:00", "11:05")];
  const view = shown(messages, [dean], dean);
  assert.equal(view.held, null);
  assert.equal(view.bottom, `t1@${at("11:00").slice(11, 16)}`);
  assert.equal(view.closed.length, 2);
});

test("the ended lesson stays while only the dean speaks", () => {
  const messages = [...morning, say("t1", "dean", "11:00", "11:05")];
  const view = shown(messages, [dean], dean);
  assert.equal(view.held, `t2@${at("09:50").slice(11, 16)}`);
  assert.equal(view.bottom, `t1@${at("11:00").slice(11, 16)}`);
});

test("the ended lesson folds when the next step starts", () => {
  const examiner = live("t3", "examiner", "10:45");
  const view = shown(morning, [dean, examiner], examiner);
  assert.equal(view.held, null);
  assert.equal(view.bottom, null, "the examiner has said nothing yet");
  assert.deepEqual(view.live, [], "the dean has said nothing in its run, so it has no row");
});

test("with nobody open, the last session to speak is the bottom", () => {
  const view = shown(morning, [], null);
  assert.equal(view.bottom, `t2@${at("09:50").slice(11, 16)}`);
  assert.equal(view.held, null);
});

test("an id the host gives to a later session starts a run of its own", () => {
  const again = live("t2", "tutor", "10:50", { topic: "rust", node: "r2" });
  const messages = [...morning, say("t2", "tutor", "10:50", "10:51", { topic: "rust", node: "r2" })];
  const view = shown(messages, [dean, again], again);
  assert.equal(view.bottom, `t2@${at("10:50").slice(11, 16)}`);
  assert.equal(view.held, null);
  assert.ok(view.closed.includes(`t2@${at("09:50").slice(11, 16)}`));
});

test("a struck session is never held or at the bottom", () => {
  const struck = [...morning.slice(0, 2), ...morning.slice(2).map((m) => ({ ...m, struck: true }))];
  const view = shown(struck, [dean], dean);
  assert.equal(view.held, `t1@${at("09:00").slice(11, 16)}`);
  assert.equal(view.closed.length, 1);
});

test("a closed run gives the time opsi saw it close, else its last message", () => {
  const groups = runsOf(morning, [dean], new Map());
  const tutor = groups.find((g) => g.id === "t2");
  const past = [{ id: "t2", run: at("09:50"), closed: at("10:41"), open: false }];
  assert.equal(times(tutor, runFacts([dean], past), false).end, ms("10:41"));
  assert.equal(times(tutor, runFacts([dean], undefined), false).end, ms("10:40"));
  assert.equal(times(tutor, runFacts([dean], past), true).end, null);
  const { start, end } = times(tutor, runFacts([dean], past), false);
  assert.equal(head("Tutor · Ownership", start, end), "Tutor · Ownership · 09:50 to 10:41 · ended");
  assert.equal(rowNote(start, end, 2), "09:50 to 10:41 · ended · 2 messages");
});

test("two runs of one role on one day differ by their times, and other days give the date", () => {
  assert.notEqual(rowNote(ms("09:00"), ms("09:40"), 2), rowNote(ms("11:00"), null, 2));
  assert.equal(rowNote(ms("11:00"), null, 1), "11:00 to now · 1 message");
  const d = new Date(at("09:50", 3));
  const date = `${d.getDate()} ${["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"][d.getMonth()]}`;
  assert.equal(span(ms("09:50", 3), ms("10:40", 3)), `${date} 09:50 to 10:40`);
  assert.equal(span(ms("23:50", 3), ms("00:20", 2)).startsWith(`${date} 23:50 to `), true);
  assert.equal(continues({ id: "t1", run: at("09:00", 3) }), `Continues the conversation from ${date} 09:00`);
  assert.equal(continues(null), null);
});

test("the line above the box says who is open now when an earlier session is in view", () => {
  assert.deepEqual(boxLine(dean, { status: "idle" }), { doing: "waiting for you" });
  assert.deepEqual(boxLine(dean, { status: "idle", looking: true }),
    { doing: "open now · a new message, not a reply to the conversation above" });
  assert.deepEqual(boxLine(dean, { status: "working", looking: true }),
    { doing: "working; your message waits for it · a new message, not a reply to the conversation above" });
  assert.deepEqual(boxLine({ ...dean, question: "m9" }, { status: "idle" }), { doing: "asked you a question" });
  assert.deepEqual(boxLine(dean, { status: "idle", sending: true, looking: true }), { doing: "sending, waiting while it works" });
  assert.deepEqual(boxLine(dean, { status: "blocked" }), { closed: "The dean needs you in its terminal." });
  assert.ok(boxLine(null).closed.startsWith("Nobody is open."));
});
