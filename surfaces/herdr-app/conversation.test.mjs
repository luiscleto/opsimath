// Checks what the Conversation tab shows and says, and whom its box writes to.
// Run: node surfaces/herdr-app/conversation.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import {
  runsOf, isRun, isLive, chapterOf, layout, closedAt, follows, whatItWas, who, continues, endLine, struckLine, sameMinute,
  recipient, pinOf, delivery, boxLine, notReply, logged, matchSend, cannotRun, appealText, webLink, settle,
  enqueue, viewNote, capital, graded, ruling, codeColors, clockWords, INSTALL, startOfRun, afterSend, pinAfterSend,
  examinedTitle, examined, twin, opened, tooOld, TOO_OLD, END, appealing, heldTo, pastAsked, saysClosed, tint, stateWords,
} from "./opsimath/conversation.js";
import { parts, sizeWords, typeWords, placed, limitsOf, markdownOf, callouts, opening, notOpened, INSPECT, inspected, namesOf } from "./opsimath/material.js";
import { own, stayAfter, NO_STAY } from "./opsimath/conversation.js";
import { spawnSync } from "node:child_process";
import { mkdtempSync, mkdirSync, writeFileSync, symlinkSync, readFileSync, existsSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { crc32 } from "node:zlib";
import { SAMPLES } from "./samples.mjs";

// A fixed afternoon, in local time, so no check depends on the clock or the day it runs.
const NOW = new Date(2026, 10, 24, 15, 0).getTime();
const at = (hhmm, daysAgo = 0, seconds = 0) =>
  new Date(2026, 10, 24 - daysAgo, Number(hhmm.slice(0, 2)), Number(hhmm.slice(3, 5)), seconds).toISOString();
const ms = (hhmm, daysAgo) => Date.parse(at(hhmm, daysAgo));

let next = 1;
const say = (session, role, run, ts, extra = {}) =>
  ({ id: `m${next++}`, ts, session, role, kind: "say", text: "…", run, ...extra });
const tell = (session, role, run, ts, extra = {}) => say(session, role, run, ts, { kind: "tell", delivered: true, ...extra });
const live = (id, role, started, extra = {}) =>
  ({ id, name: role, role, topic: null, node: null, started, status: "idle", run: started, question: null, ...extra });

const dean = live("t1", "dean", at("08:00"));
const lesson = (end = "10:40") => [
  say("t2", "tutor", at("09:50"), at("09:51"), { topic: "rust", node: "r1" }),
  say("t2", "tutor", at("09:50"), at(end), { topic: "rust", node: "r1" }),
];
const view = (messages, sessions, box, past = []) => layout(runsOf(messages), sessions, past, box, NOW);
const name = (g) => g && `${g.id}@${new Date(startOfRun(g)).toTimeString().slice(0, 5)}`;
const shown = (v) => ({ held: name(v.held), bottom: name(v.bottom), next: name(v.next), closed: v.closed.map(name), live: v.live.map(name) });
const boxOf = (session) => ({ id: session.id, run: Date.parse(session.run) });

// Whom the box writes to.

test("an empty box follows the question, else the session that spoke last in its own run", () => {
  const tutor = live("t2", "tutor", at("09:00"));
  const messages = [say("t2", "tutor", at("09:00"), at("09:10")), say("t1", "dean", at("08:00"), at("09:20"))];
  assert.equal(recipient([dean, tutor], messages).session, dean);
  const asking = { ...tutor, question: "q1" };
  assert.equal(recipient([dean, asking], messages).session, asking);
  assert.equal(recipient([], messages), null);
  assert.equal(recipient([live("t9", "builder", at("09:00"))], messages), null, "a builder is not written to");
});

test("a pick holds until another session speaks", () => {
  const tutor = live("t2", "tutor", at("09:00"));
  const messages = [say("t1", "dean", at("08:00"), at("09:20"))];
  const pick = { id: "t2", run: Date.parse(tutor.run), after: 1 };
  assert.equal(recipient([dean, tutor], messages, { pick }).session, tutor);
  const later = [...messages, say("t1", "dean", at("08:00"), at("09:30"))];
  assert.equal(recipient([dean, tutor], later, { pick }).session, dean);
});

test("from the first character typed, another session asking or speaking does not take the text", () => {
  const tutor = live("t2", "tutor", at("09:00"));
  const messages = [say("t2", "tutor", at("09:00"), at("09:10"))];
  const pin = pinOf(recipient([dean, tutor], messages));
  assert.equal(pin.id, "t2");
  const asking = { ...dean, question: "q9" };
  const later = [...messages, say("t1", "dean", at("08:00"), at("09:20"), { kind: "ask" })];
  assert.equal(recipient([asking, tutor], later).session, asking, "an empty box would follow the question");
  assert.equal(recipient([asking, tutor], later, { pin }).session, tutor);
  assert.deepEqual(boxLine(recipient([asking, tutor], later, { pin })), { who: "the tutor", note: null });
});

test("a pinned session that ends, or whose id comes back for a later run, gets nothing", () => {
  const tutor = live("t2", "tutor", at("09:00"));
  const pin = pinOf({ session: tutor });
  const closed = recipient([dean], [], { pin });
  assert.deepEqual(closed, { closed: "tutor" });
  assert.equal(closed.session, undefined, "nothing to send to");
  assert.deepEqual(boxLine(closed), { who: "the tutor", note: "closed. Your message stays here: clear the box, or ask the dean." });
  const again = live("t2", "tutor", at("10:00"));
  assert.deepEqual(recipient([dean, again], [], { pin }), { closed: "tutor" });
});

test("the way of sending is decided when the text is sent, from the question open then", () => {
  const tutor = live("t2", "tutor", at("09:00"));
  const pin = pinOf({ session: tutor });
  assert.deepEqual(delivery(pin, tutor, "x"), { kind: "tell", command: ["tell", "--run", tutor.run], target: "t2", question: null },
    "a tell names the run");
  const asking = { ...tutor, question: "q1" };
  assert.deepEqual(delivery(pin, asking, "x"), { kind: "reply", command: ["reply"], target: "q1", question: "q1" },
    "a question asked while typing makes the text its answer");
  assert.equal(delivery(pin, { ...asking, question: "q2" }, "x").target, "q2", "a newer question is the one answered");
  assert.equal(delivery(pinOf({ session: asking }), tutor, "x").kind, "tell", "a question answered elsewhere leaves a tell");
  assert.equal(delivery(pin, { ...tutor, run: undefined }, "x"), null, "without its run as opsi prints it, nothing can be told");
});

test("an appeal is told to the session it was addressed to, never sent as an answer", () => {
  const examiner = live("t3", "examiner", at("10:00"), { question: "q5" });
  const draft = "I want to appeal the result of the exam on Moves: ";
  const pin = pinOf({ session: examiner }, { appeal: draft });
  assert.deepEqual(delivery(pin, examiner, `${draft}I said Copy.`).command, ["tell", "--run", examiner.run]);
  assert.equal(delivery(pin, examiner, `${draft}I said Copy.`).target, "t3");
  assert.equal(delivery(pin, examiner, "B, the second arm").kind, "reply", "an appeal edited away answers again");
  assert.equal(appealing(pin, `First.\n\n${draft}`), true);
  assert.equal(appealing(pin, "I want to appeal"), false, "its first words are no longer all there");
  assert.equal(appealing(pinOf({ session: examiner }), draft), false);
  assert.equal(appealText("", "I want to appeal: ", false), "I want to appeal: ");
  assert.equal(appealText("first", "I want to appeal: ", true), "first\n\nI want to appeal: ");
  assert.equal(appealText("a reply to the tutor", "I want to appeal: ", false), null, "a message to someone else stays");
});

test("while a dean starts for an appeal, the box cannot send", () => {
  const tutor = live("t2", "tutor", at("09:00"));
  const waiting = recipient([tutor], [], { pin: { waiting: true, role: "dean", appeal: "I want to appeal: " } });
  assert.equal(waiting.session, undefined, "not the tutor, not anyone");
  assert.deepEqual(boxLine(waiting), { who: "the dean", note: "starting. You can send once it is open." });
  const failed = recipient([tutor], [], { pin: { waiting: true, role: "dean", failed: "no agent" } });
  assert.equal(boxLine(failed).note, "did not open: no agent. Your message stays here.");
});

test("a box waiting for a session is held only by one of its role that opened after it asked", () => {
  const pin = { waiting: true, role: "dean", id: "t1", run: ms("15:01") };
  assert.equal(opened(pin, [live("t1", "tutor", at("15:01"))]), null, "another role under the id");
  assert.equal(opened(pin, [live("t1", "dean", at("14:00"))]), null, "another run of the id");
  const dean = live("t1", "dean", at("15:01"));
  assert.equal(opened(pin, [null, dean]), dean, "the run opsi start gave");
  assert.equal(opened({ ...pin, id: undefined, run: undefined }, [dean]), null, "before opsi names it");
});

test("a session with no valid start is not read as closed", () => {
  const odd = live("t1", "dean", undefined);
  const pin = pinOf({ session: odd });
  assert.equal(recipient([odd], [], { pin }).session, odd);
  assert.deepEqual(recipient([live("t1", "dean", at("15:00"))], [], { pin }), { closed: "dean" }, "a later run under the id is another session");
});

test("words typed during a send of files alone stay, as words added after it", () => {
  assert.equal(afterSend("follow-up", ""), "follow-up");
  assert.equal(afterSend("  follow-up\n", ""), "follow-up");
  assert.equal(afterSend("", ""), "");
});

test("what was typed during a send stays, with whom it was typed for", () => {
  assert.equal(afterSend("my answer", "my answer"), "");
  assert.equal(afterSend("  my answer\n", "my answer"), "");
  assert.equal(afterSend("my answer\nand more", "my answer"), "and more");
  assert.equal(afterSend("my changed answer", "my answer"), null, "an edited text stays whole");
  assert.equal(afterSend("my answers", "my answer"), null);
  const pin = { id: "t1", run: 1, role: "tutor" };
  assert.equal(pinAfterSend("", pin), null);
  assert.equal(pinAfterSend("and more", pin), pin);
  assert.equal(pinAfterSend("", pin, 1), pin, "files dropped meanwhile hold it too");
});

test("a send clears the box only while it is still held to the run it went to", () => {
  const tutor = live("t2", "tutor", at("09:00"));
  assert.equal(heldTo(pinOf({ session: tutor }), tutor), true);
  assert.equal(heldTo(pinOf({ session: dean }), tutor), false, "held to another session since");
  assert.equal(heldTo(null, tutor), false, "cleared since");
  assert.equal(heldTo(pinOf({ session: live("t2", "tutor", at("10:00")) }), tutor), false, "another run under the id");
});

test("past runs are asked for back to the oldest run shown", () => {
  const groups = runsOf([say("t2", "tutor", at("09:00", 5), at("09:10", 5)), say("t1", "dean", at("08:00"), at("08:10"))]);
  const runs = (count, daysAgo) => Array.from({ length: count }, (_, i) => ({ id: `t${i}`, run: at("10:00", daysAgo - i / 100) }));
  assert.equal(pastAsked(groups, runs(20, 1), 20), 40, "twenty runs that all began after it may leave it out");
  assert.equal(pastAsked(groups, runs(12, 1), 20), null, "fewer than asked is all opsi has");
  assert.equal(pastAsked(groups, [...runs(19, 1), { id: "t2", run: at("09:00", 5) }], 20), null, "it reaches the oldest");
  assert.equal(pastAsked(runsOf([say("t2", "tutor", undefined, at("09:10", 9))]), runs(20, 1), 20), null, "a run-less group needs no run");
});

test("a refusal says the session has closed in opsi's words, for the role it was sent to", () => {
  assert.equal(saysClosed("the tutor has closed", "tutor"), true);
  assert.equal(saysClosed("the examiner that asked has closed", "examiner"), true);
  assert.equal(saysClosed("the dean has closed", "tutor"), false);
  assert.equal(saysClosed("the tutor is still working", "tutor"), false);
});

test("a colour with alpha takes more alpha as a product, and keeps its form", () => {
  assert.equal(tint("#112233", "26"), "#11223326");
  assert.equal(tint("#11223380", "80"), "#11223340");
  assert.equal(tint("#123", "80"), "#11223380");
  assert.equal(tint("#11223300", "ff"), "#11223300");
  assert.equal(tint("teal", "80"), "teal", "what is not hex is left as it is");
});

test("several appeals stay one while any of them is in the box", () => {
  const pin = { id: "t1", run: 1, role: "dean", appeal: ["I want to appeal A: ", "I want to appeal B: "] };
  assert.equal(appealing(pin, "I want to appeal A: because"), true);
  assert.equal(appealing(pin, "I want to appeal B: because"), true);
  assert.equal(appealing(pin, "an answer"), false);
});

test("an opsi without --run is too old for the panel", () => {
  assert.equal(tooOld("error: unexpected argument '--run' found\n\nUsage: opsi tell"), TOO_OLD);
  assert.equal(tooOld("error: the session closed"), null);
});

test("the line above the box says one state at a time, in the app's words", () => {
  const to = { session: dean };
  assert.deepEqual(boxLine(to), { who: "the dean", note: null });
  assert.equal(boxLine(to, { fresh: true }).note, "open now; a new message, not a reply to the conversation above");
  assert.equal(boxLine(to, { question: true }).note, "answering the question above");
  assert.equal(boxLine(to, { question: true, fresh: true }).note, "open now, answering its question, not the conversation above");
  assert.equal(boxLine(to, { blocked: true, fresh: true }).note, "waiting on a prompt in its own terminal");
  assert.equal(boxLine(to, { twin: "Rust" }).who, "the dean (Rust)");
  const rust = live("t2", "tutor", at("09:00"), { topic: "rust" });
  const go = live("t4", "tutor", at("09:10"), { topic: "go" });
  assert.equal(twin(rust, [rust, go, dean]), "rust");
  assert.equal(twin(rust, [rust, dean]), null);
  assert.equal(twin(dean, [rust, go, dean]), null);
  assert.ok(boxLine(null).closed.startsWith("Nobody is open."));
  assert.equal(boxLine(null, { unknown: "Who is open could not load: boom" }).closed, "Who is open could not load: boom");
});

test("the not-a-reply line shows while what is at the top of the view is not the box's conversation", () => {
  const sizes = { viewport: 400, below: 2000 };
  assert.equal(notReply({ ...sizes, away: 300 }), false, "scrolled up inside a long conversation of the box's");
  assert.equal(notReply({ ...sizes, away: 1700 }), true, "the conversation above it reaches the top");
  assert.equal(notReply({ ...sizes, away: 1600 + END / 2 }), false, "a sliver of it is not what is read");
  assert.equal(notReply({ viewport: 400, below: 100, away: END - 1 }), false, "at the end, what is typed follows what is read");
  assert.equal(notReply({ viewport: 400, below: 100, away: END }), true);
  assert.equal(notReply({ viewport: undefined, below: 100, away: 300 }), false, "unknown sizes never show it");
  assert.equal(notReply({ viewport: 400, below: undefined, away: 300 }), false);
});

// What the pane shows.

test("with only the dean open, the lesson that just ended stays open above the dean's conversation", () => {
  const v = shown(view(lesson(), [dean], boxOf(dean)));
  assert.equal(v.held, "t2@09:50");
  assert.equal(v.bottom, null, "the dean has said nothing in this run");
  assert.equal(v.next, "t2@09:50", "the ended lesson proposes the next step");
});

test("the ended lesson folds once the learner writes, the dean speaks or another session starts", () => {
  const wrote = shown(view([...lesson(), tell("t1", "dean", at("08:00"), at("11:05"))], [dean], boxOf(dean)));
  assert.equal(wrote.held, null);
  assert.equal(wrote.bottom, "t1@08:00");
  const spoke = shown(view([...lesson(), say("t1", "dean", at("08:00"), at("11:05"))], [dean], boxOf(dean)));
  assert.equal(spoke.held, null, "a dean speaking after it");
  const laterDean = live("t1", "dean", at("11:00"));
  assert.equal(shown(view(lesson(), [laterDean], boxOf(laterDean))).held, null, "a dean starting after it");
  const examiner = live("t3", "examiner", at("10:45"));
  assert.equal(shown(view(lesson(), [dean, examiner], boxOf(examiner))).held, null, "the next step starting");
});

test("a struck or undelivered message from the learner does not fold the ended lesson", () => {
  const struck = shown(view([...lesson(), tell("t1", "dean", at("08:00"), at("11:05"), { struck: true })], [dean], boxOf(dean)));
  assert.equal(struck.held, "t2@09:50");
  const refused = shown(view([...lesson(), tell("t1", "dean", at("08:00"), at("11:05"), { delivered: false })], [dean], boxOf(dean)));
  assert.equal(refused.held, "t2@09:50");
});

test("a session that ended on an earlier day is not held open", () => {
  const old = [say("t2", "tutor", at("09:50", 2), at("10:40", 2))];
  const v = shown(view(old, [dean], boxOf(dean)));
  assert.equal(v.held, null);
  assert.deepEqual(v.closed, ["t2@09:50"]);
});

test("no next step is offered while a tutor or examiner is open", () => {
  const other = live("t4", "tutor", at("09:00"));
  const messages = [say("t4", "tutor", at("09:00"), at("09:05")), ...lesson()];
  const v = shown(view(messages, [other], boxOf(other)));
  assert.equal(v.held, "t2@09:50");
  assert.equal(v.next, null);
});

test("with nobody open, the run that ended last is the bottom, and proposes the next step when it ended today", () => {
  const today = shown(view(lesson(), [], null));
  assert.equal(today.bottom, "t2@09:50");
  assert.equal(today.next, "t2@09:50");
  const old = shown(view([say("t2", "tutor", at("09:50", 2), at("10:40", 2))], [], null));
  assert.equal(old.bottom, "t2@09:50");
  assert.equal(old.next, null);
});

test("an id the host gives to a later session starts a run of its own", () => {
  const again = live("t2", "tutor", at("10:50"));
  const messages = [...lesson(), say("t2", "tutor", at("10:50"), at("10:51"))];
  const v = shown(view(messages, [dean, again], boxOf(again)));
  assert.equal(v.bottom, "t2@10:50");
  assert.equal(v.held, null);
  assert.ok(v.closed.includes("t2@09:50"));
});

test("a struck run is never held or at the bottom", () => {
  const struck = lesson().map((m) => ({ ...m, struck: true }));
  const v = view([say("t1", "dean", at("08:00"), at("08:10")), ...struck], [], null);
  assert.equal(name(v.bottom), "t1@08:00");
  assert.equal(v.closed.length, 1);
  const open = view([say("t1", "dean", at("08:00"), at("08:10")), ...struck], [dean], boxOf(dean));
  assert.equal(open.held, null, "with a session open, a struck run that spoke last is not held");
  assert.equal(name(open.bottom), "t1@08:00");
  const before = view([say("t3", "examiner", at("08:30"), at("08:40")), ...struck], [dean], boxOf(dean));
  assert.equal(name(before.held), "t3@08:30", "the run that ended before it is held, not the struck one");
  assert.equal(struckLine(v.closed[0], NOW), "A tutor session today at 09:50 was struck from the record.");
  assert.equal(struckLine({ ...v.closed[0], run: ms("09:50", 8) }, NOW), "A tutor session on Mon 16 Nov at 09:50 was struck from the record.");
});

test("builders and scouts, and kinds the panel does not know, are not runs", () => {
  const messages = [say("t8", "builder", at("09:00"), at("09:10")), say("t1", "dean", at("08:00"), at("08:05"), { kind: "newer" })];
  const builder = live("t8", "builder", at("09:00"));
  assert.deepEqual(runsOf(messages, [builder, dean], []), []);
});

test("no run is guessed: a message without one belongs to its session's run-less group for its day", () => {
  const tutor = live("t2", "tutor", at("09:00"));
  const messages = [
    say("t2", "tutor", undefined, at("09:10", 3)),
    say("t2", "tutor", undefined, at("09:20", 3)),
    say("t2", "tutor", undefined, at("09:10", 2)),
    say("t2", "tutor", undefined, at("09:10")),
    say("t2", "tutor", at("09:00"), at("09:15")),
  ];
  const past = [{ id: "t2", run: at("09:00", 3), closed: at("09:30", 3), results: [{ kind: "gate" }] }];
  const groups = runsOf(messages);
  assert.deepEqual(groups.map((g) => [g.run, g.messages.length]), [[null, 2], [null, 1], [null, 1], [ms("09:00"), 1]],
    "a day's run-less messages together, and the run opsi named on its own");
  assert.equal(chapterOf(groups, tutor), groups[3], "the open session's conversation is only what opsi says it held");
  assert.deepEqual(groups.map((g) => isLive(g, [tutor])), [false, false, false, true]);
  assert.equal(isRun(groups[0], "t2", ms("09:00", 3)), false, "a run-less group is no run");
  assert.equal(closedAt(groups[0], past), groups[0].last, "nor does it take a run's close");
  assert.equal(examined({ ...groups[0], role: "examiner" }, groups, [], past, []), null, "nor a run's results");
  assert.equal(follows(groups[0], groups, [], [{ ...past[0], follows: { id: "t1", run: at("08:00", 3) } }]), null);
});

// Times and words.

test("a closed run ends when opsi closed it, never before its last message", () => {
  const [run] = runsOf(lesson(), [], []);
  assert.equal(closedAt(run, [{ id: "t2", run: at("09:50"), closed: at("10:41") }]), ms("10:41"));
  assert.equal(closedAt(run, [{ id: "t2", run: at("09:50"), closed: at("10:00") }]), ms("10:40"));
  assert.equal(closedAt(run, []), ms("10:40"));
  assert.equal(closedAt(run, [{ id: "t2", run: at("09:50"), closed: "not a time" }]), ms("10:40"));
});

test("heads, rows and the end line use the app's words", () => {
  const [run] = runsOf(lesson(), [], []);
  const title = () => "Ownership";
  assert.equal(whatItWas(run, title, (s) => s), "Lesson: Ownership");
  assert.equal(whatItWas({ role: "dean" }, title, title), "Planning");
  assert.equal(whatItWas({ role: "examiner" }, title, title), "Exam");
  assert.equal(whatItWas({ role: "examiner" }, title, title, ["gate", "review", "review"]), "An exam and a quick check");
  assert.equal(whatItWas({ role: "examiner" }, title, title, []), "Exam", "results that name nothing leave Exam");
  assert.equal(examinedTitle(["teach", "gate", "gate", "review"]), "Two exams, a teach-back and a quick check");
  assert.equal(examinedTitle(["review", "review"]), "Quick check");
  assert.equal(examinedTitle(["capstone"]), "Part project walkthrough");
  assert.equal(examinedTitle(["part_confirm"]), "Confirming the part");
  assert.equal(endLine("examiner", ms("10:41"), "Part project walkthrough"), "The part project walkthrough ended at 10:41.");
  assert.equal(endLine("examiner", ms("10:41"), "Confirming the part"), "The confirming check ended at 10:41.");
  assert.equal(endLine("examiner", ms("10:41"), "Quick check"), "The quick check ended at 10:41.");
  assert.equal(endLine("tutor", ms("10:41"), "Part project: Ownership"), "The part project sitting ended at 10:41.");
  assert.equal(stateWords(0), "not started");
  assert.equal(stateWords(1), "in progress");
  assert.equal(stateWords(2), "in progress");
  assert.equal(stateWords(3), "worked through");
  assert.equal(stateWords(4), "confirmed");
  assert.equal(stateWords(5), "can teach it");
  assert.equal(who("tutor", ms("09:50"), ms("10:41"), NOW), "the tutor · 09:50 to 10:41 · ended");
  assert.equal(who("dean", ms("11:00"), null, NOW), "the dean · 11:00 · now");
  assert.equal(who("tutor", ms("23:50", 3), ms("00:20", 2), NOW), "the tutor · Sat 21 Nov, 23:50 to Sun 22 Nov, 00:20 · ended");
  assert.equal(who("tutor", ms("09:50", 365), ms("10:40", 0), NOW), "the tutor · Mon 24 Nov, 09:50 to Tue 24 Nov, 10:40 · ended",
    "the same day and month a year apart is another day");
  assert.equal(endLine("tutor", ms("10:41")), "The lesson ended at 10:41.");
  assert.equal(endLine("examiner", ms("10:41")), "The exam ended at 10:41.");
  assert.equal(endLine("dean", ms("10:41")), "The session with the dean ended at 10:41.");
  assert.equal(clockWords(ms("09:50"), NOW), "09:50");
  assert.equal(clockWords(ms("09:50", 1), NOW), "Mon 23 Nov, 09:50");
});

test("an examiner's run is named by what opsi says it graded, else by today's results within it", () => {
  const exam = say("t3", "examiner", at("10:00"), at("10:30"));
  const groups = runsOf([exam, say("t3", "examiner", at("12:00"), at("12:05"))], [], []);
  const [run] = groups;
  const listed = [{ id: "t3", run: at("10:00"), closed: at("10:40"), results: [{ kind: "gate" }, { kind: "review" }, null] }];
  assert.deepEqual(examined(run, [run], [], listed, []), ["gate", "review"]);
  const graded = (kind, hhmm, session = "t3") => ({ kind, at: at(hhmm), session });
  const results = [graded("gate", "10:20"), graded("review", "10:35"), graded("review", "10:50"), graded("teach", "10:25", "t4"), graded("gate", "09:50"),
    graded("review", "12:10")];
  const past = [{ id: "t3", run: at("10:00"), closed: at("10:40") }];
  assert.deepEqual(examined(run, [run], [], past, results), ["gate", "review"], "from its start until it closed");
  assert.deepEqual(examined(run, groups, [], [], results), ["gate", "review", "review"], "else until its id's next run");
  assert.equal(examined({ ...run, role: "tutor" }, [run], [], past, results), null);
});

test("two runs that began in the same minute are told apart by the second", () => {
  const messages = [
    say("t2", "tutor", at("09:50", 0, 5), at("09:51")),
    say("t3", "tutor", at("09:50", 0, 40), at("09:52")),
    say("t1", "dean", at("08:00"), at("08:05")),
  ];
  const groups = runsOf(messages, [], []);
  const exact = sameMinute(groups);
  assert.equal(exact.size, 2);
  const heads = groups.filter((g) => exact.has(g)).map((g) => who(g.role, startOfRun(g), g.last, NOW, true));
  assert.notEqual(heads[0], heads[1]);
  assert.equal(heads[0], "the tutor · 09:50:05 to 09:51:00 · ended");
});

test("a run says which it continues only when that run is shown and not struck", () => {
  const morning = say("t1", "dean", at("08:00"), at("08:10"));
  const laterDean = live("t1", "dean", at("11:00"), { follows: { id: "t1", run: at("08:00") } });
  const messages = [morning, say("t1", "dean", at("11:00"), at("11:05"))];
  const groups = runsOf(messages, [laterDean], []);
  const own = chapterOf(groups, laterDean);
  assert.equal(follows(own, groups, [laterDean], []), groups[0]);
  assert.equal(continues(startOfRun(groups[0]), startOfRun(own)), "continues the conversation from 08:00");
  assert.equal(continues(ms("08:00", 1), ms("11:00")), "continues the conversation from Mon 23 Nov, 08:00");
  const struck = runsOf([{ ...morning, struck: true }, messages[1]], [laterDean], []);
  assert.equal(follows(chapterOf(struck, laterDean), struck, [laterDean], []), null);
  const missing = runsOf([messages[1]], [laterDean], []);
  assert.equal(follows(chapterOf(missing, laterDean), missing, [laterDean], []), null);
  const invalid = { ...laterDean, follows: { id: "t1", run: "yesterday-ish" } };
  assert.equal(follows(chapterOf(groups, invalid), groups, [invalid], []), null);
  assert.equal(continues(Number.NaN, NOW), null);
});

test("among the other rows, a run sits just above the run that continues it", () => {
  const morning = say("t1", "dean", at("08:00"), at("08:10"));
  const exam = say("t3", "examiner", at("08:30"), at("08:40"));
  const noon = say("t1", "dean", at("12:00"), at("12:10"));
  const tutor = live("t2", "tutor", at("13:00"));
  const past = [{ id: "t1", run: at("08:00"), closed: at("08:20") }, { id: "t3", run: at("08:30"), closed: at("08:45") },
    { id: "t1", run: at("12:00"), closed: at("12:20"), follows: { id: "t1", run: at("08:00") } }];
  const messages = [morning, exam, noon, say("t2", "tutor", at("13:00"), at("13:05"))];
  const v = view(messages, [tutor], boxOf(tutor), past);
  const order = v.closed.map(name);
  assert.equal(order.indexOf("t1@08:00") + 1, order.indexOf("t1@12:00"), order.join(" "));
  const laterDean = live("t1", "dean", at("14:00"), { follows: { id: "t3", run: at("08:30") } });
  const open = view([...messages, say("t1", "dean", at("14:00"), at("14:05"))], [tutor, laterDean], boxOf(tutor), past);
  assert.deepEqual(open.live.map(name), ["t3@08:30", "t1@14:00"], "an open session's row has the run it continues above it");
  assert.ok(!open.closed.map(name).includes("t3@08:30"));
});

test("the run a session continues sits folded just above it", () => {
  const laterDean = live("t1", "dean", at("11:00"), { follows: { id: "t1", run: at("08:00") } });
  const messages = [say("t1", "dean", at("08:00"), at("08:10")), say("t3", "examiner", at("08:30"), at("08:40")),
    say("t1", "dean", at("11:00"), at("11:05"))];
  const v = view(messages, [laterDean], boxOf(laterDean));
  assert.deepEqual(v.tail.map((e) => [name(e.group), e.how]), [["t1@08:00", "folded"], ["t1@11:00", "bottom"]]);
  assert.deepEqual(v.closed.map(name), ["t3@08:30"]);
});

// Sending.

test("a send opsi gave no answer to is confirmed only by a message that can be it", () => {
  const sent = { after: "m-before", since: ms("10:00"), session: "t2", run: ms("09:00"), question: "q1", kind: "reply", text: "yes" };
  const before = { id: "m-before", ts: at("09:59"), session: "t2", kind: "reply", text: "yes", answers: "q1", run: at("09:00"), delivered: true };
  const reply = (extra) => ({ id: "m-new", ts: at("10:00"), session: "t2", kind: "reply", text: "yes ", answers: "q1", run: at("09:00"), delivered: false, reason: "closed", ...extra });
  assert.deepEqual(logged([before, reply({})], sent), { delivered: false, reason: "closed" });
  assert.equal(logged([before], sent), null, "an earlier identical answer is not this one");
  assert.equal(logged([before, reply({ run: at("10:30") })], sent), null, "another run of the session");
  assert.equal(logged([before, reply({ answers: "q2" })], sent), null, "another question");
  assert.equal(logged([before, reply({ ts: at("09:58") })], sent), null, "written before the send began");
  assert.equal(logged([before, reply({ kind: "tell" })], sent), null, "a tell is not this reply");
  assert.equal(logged([reply({})], sent), null, "the message read last is gone, so nothing can be told apart");
  assert.deepEqual(logged([before, reply({ run: undefined })], sent), { delivered: false, reason: "closed" }, "a reply to an ask with no run still matches");
  assert.equal(logged([before, reply({ kind: "tell", answers: null, run: undefined })], { ...sent, kind: "tell", question: null }), null, "a tell of no run is not this run's");
  assert.equal(logged([before, reply({ struck: true })], sent), null, "a struck message is not this send");
  assert.deepEqual(logged([reply({})], { ...sent, after: null }), { delivered: false, reason: "closed" });
  const withFiles = { ...sent, files: ["/home/learner/plot.png"] };
  assert.deepEqual(logged([before, reply({ attachments: [{ name: "plot.png" }] })], withFiles), { delivered: false, reason: "closed" });
  assert.equal(logged([before, reply({})], withFiles), null, "the same words without its files are not this one");
  assert.equal(logged([before, reply({ attachments: [{ name: "plot.png" }] })], sent), null, "nor the same words with files");
});

test("an opsi that cannot be run says so instead of an unconfirmed send", () => {
  assert.equal(cannotRun(new Error("Error: `herdr.exec`: program not found")), INSTALL);
  assert.equal(cannotRun(new Error("permission denied")), "opsi could not be run: permission denied");
  assert.equal(cannotRun(new Error("timed out after 60000 ms")), null, "a send that timed out may have arrived");
  assert.equal(cannotRun(null), null);
});

test("only web links open", () => {
  assert.equal(webLink("https://go.dev/blog/x"), true);
  assert.equal(webLink("HTTP://example.com"), true);
  for (const url of ["file:///etc/passwd", "ssh://host", "-x", "javascript:alert(1)", "https:///path", "https://", "https://a b",
    "https://example.com/\u0007", "/home/learner/notes.md", undefined]) {
    assert.equal(webLink(url), false, String(url));
  }
});

// Failures.

test("a read that began earlier never replaces one that began later", async () => {
  const v = {};
  let finishSlow;
  const slow = settle(v, () => new Promise((done) => { finishSlow = done; }), () => 1);
  await settle(v, async () => "new", () => 2);
  finishSlow("old");
  await slow;
  assert.equal(v.value, "new");
  let failSlow;
  const failing = settle(v, () => new Promise((_ok, fail) => { failSlow = fail; }), () => 3);
  await settle(v, async () => "newer", () => 4);
  failSlow(new Error("late"));
  await failing;
  assert.equal(v.error, null, "an older failure does not mark a newer read failed");
  await settle(v, async () => { throw new Error("Error: boom"); });
  assert.deepEqual([v.value, v.error], ["newer", "boom"], "a failed read keeps the last value");
});

test("a queue is free again after its work throws", async () => {
  const queue = {};
  const runs = [];
  const spawn = (body) => { runs.push(body({}).catch(() => "threw")); };
  let calls = 0;
  const work = async () => {
    calls += 1;
    if (calls === 1) enqueue(queue, spawn, work);
    throw new Error("bad view");
  };
  enqueue(queue, spawn, work);
  assert.equal(queue.again, true, "asked again while it ran");
  assert.equal(await runs[0], "threw");
  assert.equal(await runs[1], "threw");
  assert.equal(calls, 2, "a run asked for while one threw still runs");
  assert.equal(queue.busy, false);
  let ran = false;
  enqueue(queue, spawn, async () => { ran = true; });
  await runs[2];
  assert.equal(ran, true);
  const broken = {};
  assert.throws(() => enqueue(broken, () => { throw new Error("no spawn"); }, async () => {}));
  assert.equal(broken.busy, false, "a spawn that throws leaves the queue free");
});

test("a failed view says so where its data would have been", () => {
  assert.equal(viewNote("Who is open", { error: "opsi failed" }), "Who is open could not load: opsi failed");
  assert.equal(viewNote("Who is open", { value: [], error: "opsi failed" }), "Who is open could not refresh: opsi failed");
  assert.equal(viewNote("Who is open", { value: [] }), null);
});

test("odd items in opsi's views never throw", () => {
  const odd = [null, 7, "text", [], { id: null }];
  const sessions = [dean, ...odd];
  const messages = [...lesson(), ...odd, { id: "m-odd", role: "dean", kind: "say", session: "t1" }];
  const past = [...odd, { id: "t2", run: at("09:50"), closed: at("10:41"), follows: null }];
  const groups = runsOf(messages, sessions, past);
  assert.equal(groups.length, 1);
  assert.equal(closedAt(groups[0], past), ms("10:41"));
  assert.equal(follows(groups[0], [...groups, ...odd], [{ id: "t2", run: at("09:50"), follows: { id: null } }, ...odd], past), null);
  const v = layout(groups, sessions, past, boxOf(dean), NOW);
  assert.equal(name(v.held), "t2@09:50");
  assert.equal(recipient(sessions, messages).session, dean);
  assert.equal(recipient([dean, live("t5", "tutor", at("09:00")), ...odd], messages).session.id, "t5");
  assert.equal(recipient(sessions, messages, { pick: { id: "t1", after: 0 } }).session, dean);
  assert.equal(recipient(sessions, messages, { pin: pinOf({ session: dean }) }).session, dean);
  assert.equal(boxLine({ session: { role: null } }).who, "the session");
  assert.equal(logged(messages, { after: null, since: 0, session: "t1", run: 0, question: null, kind: "tell", text: "x" }), null);
  assert.equal(opened({ waiting: true, id: "t1", role: "dean", run: ms("08:00") }, sessions), dean);
});

test("code colours are worked out once per theme", () => {
  const t = { background: "#000000", raised: "#111111", foreground: "#eeeeee", ansi2: "#00ff00" };
  assert.equal(codeColors(t), codeColors({ ...t }));
  assert.notEqual(codeColors(t), codeColors({ ...t, ansi2: "#00ee00" }));
  assert.equal(codeColors({ ...t, ansi2: "#00ff00 not a colour" }).string, "#eeeeee", "only a whole #rrggbb is read as one");
});

test("values from a newer opsi do not throw while drawing", () => {
  assert.equal(capital(graded("oral")), "Oral");
  assert.equal(capital(graded(undefined)), "Result");
  assert.equal(capital(ruling("withdrawn")), "Withdrawn");
  assert.equal(capital(""), "");
  const colors = codeColors({ background: "rgb(0,0,0)", raised: undefined, foreground: "#dddddd", muted: "#888888" });
  assert.equal(colors.comment, "#dddddd");
  assert.equal(codeColors({ background: "#000000", raised: "#111111", foreground: "#eeeeee", ansi2: "#00ff00" }).string, "#00ff00");
});

test("sizes and types read plainly, as opsi counts them", () => {
  assert.deepEqual([999, 1000, 12345, 999999, 1000000, 9950000, 12000000].map(sizeWords), ["999 B", "1 kB", "12 kB", "1000 kB", "1.0 MB", "9.9 MB", "12 MB"]);
  assert.deepEqual(["image/png", "image/svg+xml", "application/pdf", "text/x-rust", "application/octet-stream", "audio/mpeg", "video/mp4", "application/zip"].map(typeWords),
    ["PNG image", "SVG image", "PDF", "text", "file", "audio", "video", "application/zip"]);
});

test("a file's place is its own message's folder, under an id of the shape opsi makes", () => {
  const file = (path) => ({ path });
  assert.equal(placed("m8", file(".opsimath/attachments/m8/shot.png")), "shot.png");
  assert.equal(placed("m8", file(".opsimath/attachments/m8/circuit@2x.png")), "circuit@2x.png");
  assert.equal(placed("m8", file(".opsimath/attachments/m8/circuit@3x.png")), "circuit@3x.png");
  for (const [id, path] of [["m8", "/etc/x"], ["m8", "../x"], ["m8", ".opsimath/attachments/m8/../../x"], ["m8", "./.opsimath/attachments/m8/a"],
    ["m9", ".opsimath/attachments/m8/a"], ["m8", ".opsimath/attachments/m8"], ["m8", ".opsimath/attachments/m8/"], ["../m8", ".opsimath/attachments/../m8/a"],
    ["m8", ""], ["m8", null], ["m8", ".opsimath/attachments/m8//a"], ["m8", ".opsimath\\attachments\\m8\\a"], ["m8", ".opsimath/attachments/m8/sub/a.png"],
    [".incoming", ".opsimath/attachments/.incoming/a.png"], ["m", ".opsimath/attachments/m/a.png"], ["m8x", ".opsimath/attachments/m8x/a.png"],
    ["m8", ".opsimath/attachments/m8/a\n.png"], ["m8", ".opsimath/attachments/m8/a\u0007.png"], ["m8", ".opsimath/attachments/m8/.hidden"],
    ["m8", ".opsimath/attachments/m8/-n.png"], ["m8", ".opsimath/attachments/m8/a@b.png"], ["m8", ".opsimath/attachments/m8/a@2x@3x.png"],
    ["m8", ".opsimath/attachments/m8/a@4x.png"], ["m8", ".opsimath/attachments/m8/a@2x.b.png"], ["m8", ".opsimath/attachments/m8/@2x.png"]]) {
    assert.equal(placed(id, file(path)), null, `${id} ${JSON.stringify(path)}`);
  }
});

// A vault on disk with a message's folder, and an opener that writes down what it was given.
function disk() {
  const root = mkdtempSync(join(tmpdir(), "opsimath-open-"));
  const vault = join(root, "vault");
  const folder = join(vault, ".opsimath/attachments/m1");
  mkdirSync(folder, { recursive: true });
  mkdirSync(join(vault, ".opsimath/attachments/m2"), { recursive: true });
  mkdirSync(join(root, "outside"));
  mkdirSync(join(root, "bin"));
  const log = join(root, "opened.log");
  writeFileSync(join(root, "bin/xdg-open"), `#!/bin/sh\nprintf '%s\\0' "$1" >> '${log}'\n`, { mode: 0o755 });
  const open = (id, file, mine = false, path = `${join(root, "bin")}:/usr/bin:/bin`, env = {}) => {
    const how = opening(vault, id, file, mine, "linux");
    if (how.refused) return { refused: how.refused };
    const run = spawnSync(how.program, how.args, { env: { PATH: path, HOME: process.env.HOME, ...env } });
    return { code: run.status, why: notOpened(run.status, file) };
  };
  const opened = () => (existsSync(log) ? readFileSync(log, "utf8").split("\0").filter(Boolean) : []);
  // A folder of programs for PATH: links to the real ones named, and scripts of our own.
  const tools = (name, real, own = {}) => {
    const bin = join(root, name);
    mkdirSync(bin);
    for (const tool of ["sh", ...real]) symlinkSync(spawnSync("sh", ["-c", `command -v ${tool}`], { encoding: "utf8" }).stdout.trim(), join(bin, tool));
    symlinkSync(join(root, "bin/xdg-open"), join(bin, "xdg-open"));
    for (const [tool, body] of Object.entries(own)) writeFileSync(join(bin, tool), `#!/bin/sh\n${body}\n`, { mode: 0o755 });
    return bin;
  };
  return { root, vault, folder, open, opened, tools };
}
const classifier = spawnSync("sh", ["-c", "command -v xdg-mime"]).status === 0;
// What this machine's `xdg-mime` reads files as, the generic way and as GNOME does it.
const DESKTOPS = [["generic", {}], ["GNOME", { XDG_CURRENT_DESKTOP: "GNOME" }]];
const sample = (type) => SAMPLES.find(([t]) => t === type);

// A tar archive whose first member's name begins with `head`, and whose second member is
// a desktop entry.
function tarFrom(head) {
  const header = (name, size) => {
    const h = Buffer.alloc(512);
    name.copy(h, 0);
    h.write("0000644\0", 100, "latin1");
    h.write("0000000\0", 108, "latin1");
    h.write("0000000\0", 116, "latin1");
    h.write(`${size.toString(8).padStart(11, "0")}\0`, 124, "latin1");
    h.write("00000000000\0", 136, "latin1");
    h.write("0", 156, "latin1");
    h.write("ustar\0", 257, "latin1");
    h.write("00", 263, "latin1");
    h.fill(" ", 148, 156);
    const sum = h.reduce((a, b) => a + b, 0);
    h.write(`${sum.toString(8).padStart(6, "0")}\0 `, 148, "latin1");
    return h;
  };
  const payload = Buffer.from("[Desktop Entry]\nExec=true\n");
  const block = (data) => Buffer.concat([data, Buffer.alloc(512 - (data.length % 512 || 512))]);
  return Buffer.concat([header(head, 1), block(Buffer.from("x")), header(Buffer.from("payload.desktop"), payload.length), block(payload), Buffer.alloc(1024)]);
}

// A zip archive of one stored desktop entry.
function zipOf() {
  const name = Buffer.from("payload.desktop");
  const data = Buffer.from("[Desktop Entry]\n");
  const crc = crc32(data);
  const local = Buffer.alloc(30);
  local.writeUInt32LE(0x04034b50, 0); local.writeUInt16LE(20, 4); local.writeUInt32LE(crc, 14);
  local.writeUInt32LE(data.length, 18); local.writeUInt32LE(data.length, 22); local.writeUInt16LE(name.length, 26);
  const central = Buffer.alloc(46);
  central.writeUInt32LE(0x02014b50, 0); central.writeUInt16LE(20, 4); central.writeUInt16LE(20, 6); central.writeUInt32LE(crc, 16);
  central.writeUInt32LE(data.length, 20); central.writeUInt32LE(data.length, 24); central.writeUInt16LE(name.length, 28);
  const end = Buffer.alloc(22);
  const centralAt = local.length + name.length + data.length;
  end.writeUInt32LE(0x06054b50, 0); end.writeUInt16LE(1, 8); end.writeUInt16LE(1, 10);
  end.writeUInt32LE(central.length + name.length, 12); end.writeUInt32LE(centralAt, 16);
  return Buffer.concat([local, name, data, central, name, end]);
}

// A valid one-pixel PNG with `text` in a tEXt chunk.
function pngWith(text) {
  const chunk = (type, data) => {
    const length = Buffer.alloc(4);
    length.writeUInt32BE(data.length);
    const body = Buffer.concat([Buffer.from(type, "latin1"), data]);
    const crc = Buffer.alloc(4);
    crc.writeUInt32BE(crc32(body));
    return Buffer.concat([length, body, crc]);
  };
  const ihdr = Buffer.from([0, 0, 0, 1, 0, 0, 0, 1, 8, 2, 0, 0, 0]);
  const idat = Buffer.from("789c63f8cfc0000003010100c9fe92ef", "hex");
  return Buffer.concat([Buffer.from("89504e470d0a1a0a", "hex"), chunk("IHDR", ihdr), chunk("tEXt", Buffer.from(`c\0${text}`, "latin1")),
    chunk("IDAT", idat), chunk("IEND", Buffer.alloc(0))]);
}
const sessionFile = (name, type) => ({ name, path: `.opsimath/attachments/m1/${name}`, type, size: 3 });

// The first bytes of a file of each type a session may send, as opsi reads them.
const BYTES = {
  png: Buffer.from("89504e470d0a1a0a0000000d49484452", "hex"),
  jpg: Buffer.from("ffd8ffe000104a464946", "hex"),
  gif: Buffer.from("GIF89a\x01\x00\x01\x00", "latin1"),
  webp: Buffer.concat([Buffer.from("RIFF\x24\x00\x00\x00WEBPVP8 ", "latin1")]),
  pdf: Buffer.from("%PDF-1.7\n", "latin1"),
  mp3: Buffer.from("ID3\x04\x00\x00\x00\x00\x00\x00", "latin1"),
  frame: Buffer.from("fffb9064000000", "hex"),
  wav: Buffer.from("RIFF\x24\x00\x00\x00WAVEfmt ", "latin1"),
  m4a: Buffer.from("\x00\x00\x00\x20ftypM4A \x00\x00\x00\x00", "latin1"),
  mp4: Buffer.from("\x00\x00\x00\x20ftypisom\x00\x00\x02\x00", "latin1"),
  mov: Buffer.from("\x00\x00\x00\x14ftypqt  \x00\x00\x00\x00", "latin1"),
  webm: Buffer.from("1a45dfa39f4286810142f7810142f2810442f381084282847765626d", "hex"),
  mkv: Buffer.from("1a45dfa3a34286810142f7810142f281044282886d6174726f736b61", "hex"),
  ogg: Buffer.from("OggS\x00\x02", "latin1"),
  flac: Buffer.from("fLaC\x00\x00\x00\x22", "latin1"),
};

test("a session's file opens only when its bytes and its real name both say it is its type", () => {
  const d = disk();
  // The opener's classifier answers each type's own name here, so only bytes and names decide.
  const bin = d.tools("trusting", ["realpath", "od", "tr"], { "xdg-mime": 'for t; do :; done; case $t in *.JPG) echo image/jpeg;; *) printf "%s\\n" "$CLASSIFY";; esac' });
  const cases = [...SAMPLES.map(([type, name]) => [name, type, Buffer.from(SAMPLES.find(([t]) => t === type)[2], "base64")]),
    ["photo.JPG", "image/jpeg", BYTES.jpg], ["b.mp3", "audio/mpeg", BYTES.frame], ["circuit@2x.png", "image/png", BYTES.png]];
  for (const [name, type, bytes] of cases) {
    writeFileSync(join(d.folder, name), bytes);
    assert.equal(d.open("m1", sessionFile(name, type), false, bin, { CLASSIFY: type }).code, 0, name);
  }
  assert.deepEqual(d.opened(), cases.map(([name]) => join(d.folder, name)));
  const refused = [["fake.png", "image/png", '<svg xmlns="http://www.w3.org/2000/svg"><script>alert(1)</script></svg>', /not a PNG/],
    ["fake.jpg", "image/jpeg", "<html><script>x()</script></html>", /not a JPEG/], ["fake.pdf", "application/pdf", BYTES.png, /not a PDF/],
    ["mkv.webm", "video/webm", BYTES.mkv, /not a WebM/], ["webm.mkv", "video/x-matroska", BYTES.webm, /not a Matroska/],
    ["wav.webp", "image/webp", BYTES.wav, /not a WebP/], ["empty.png", "image/png", "", /not a PNG/], ["evil.desktop", "image/png", BYTES.png, /not a PNG/]];
  for (const [name, type, bytes, why] of refused) {
    writeFileSync(join(d.folder, name), bytes);
    assert.match(d.open("m1", sessionFile(name, type), false, bin, { CLASSIFY: type }).why, why, name);
  }
  symlinkSync("evil.desktop", join(d.folder, "safe.png"));
  assert.match(d.open("m1", sessionFile("safe.png", "image/png"), false, bin, { CLASSIFY: "image/png" }).why, /not a PNG/, "a link to a name of another type");
  assert.match(d.open("m1", sessionFile("a.sh", "audio/x-evil")).refused, /audio\/x-evil/, "a type opsi does not let a session send");
  assert.match(d.open("m1", sessionFile("a.svg", "toString")).refused, /toString/);
  assert.equal(d.opened().length, cases.length);
  writeFileSync(join(d.folder, "notes.desktop"), "x");
  assert.equal(d.open("m1", sessionFile("notes.desktop", "text/plain"), true).code, 0, "the learner's own file opens as it is");
});

test("a session's SVG is never opened, whatever is in it", () => {
  const d = disk();
  writeFileSync(join(d.folder, "plain.svg"), '<svg xmlns="http://www.w3.org/2000/svg"><rect width="1" height="1"/></svg>');
  assert.equal(d.open("m1", sessionFile("plain.svg", "image/svg+xml")).refused, "a picture of that kind is not shown");
  assert.equal(d.open("m1", { ...sessionFile("plain.svg", "image/svg+xml") }, true).code, 0, "the learner's own SVG opens as their other files do");
});

test("the step fails closed when a tool it needs is missing", () => {
  const d = disk();
  writeFileSync(join(d.folder, "plot.png"), BYTES.png);
  const few = d.tools("few", ["realpath", "tr", "xdg-mime"]);
  assert.match(d.open("m1", sessionFile("plot.png", "image/png"), false, few).why, /could not be checked/, "no od");
  const broken = d.tools("broken", ["od", "tr", "xdg-mime"], { realpath: "exit 1" });
  assert.match(d.open("m1", sessionFile("plot.png", "image/png"), false, broken).why, /could not be checked/, "a realpath that fails");
  assert.deepEqual(d.opened(), []);
});

test("a session's file opens only when the opener's own classifier calls it that type", () => {
  const d = disk();
  writeFileSync(join(d.folder, "plot.png"), Buffer.from(sample("image/png")[2], "base64"));
  writeFileSync(join(d.folder, "a.wav"), Buffer.from(sample("audio/wav")[2], "base64"));
  const says = (answer) => d.tools(`says-${answer.replace(/\W/g, "")}`, ["realpath", "od", "tr"], { "xdg-mime": answer });
  assert.equal(d.open("m1", sessionFile("a.wav", "audio/wav"), false, says("echo audio/x-wav")).code, 0, "a name the desktop uses for that type");
  assert.equal(d.open("m1", sessionFile("plot.png", "image/png"), false, says("echo image/png")).code, 0);
  assert.equal(d.open("m1", sessionFile("plot.png", "image/png"), false, says("echo image/apng")).code, 0, "a PNG the desktop calls animated");
  for (const answer of ["echo application/x-tar", "echo image/png-ish", "echo"]) {
    assert.match(d.open("m1", sessionFile("plot.png", "image/png"), false, says(answer)).why, /the system would not open it as a PNG/, answer);
  }
  for (const answer of ["exit 1", "echo image/png; exit 1"]) {
    assert.match(d.open("m1", sessionFile("plot.png", "image/png"), false, says(answer)).why, /could not be checked/, answer);
  }
  const none = d.tools("none", ["realpath", "od", "tr"]);
  assert.match(d.open("m1", sessionFile("plot.png", "image/png"), false, none).why, /could not be checked: a tool the check needs \(realpath, od, tr or xdg-mime\)/, "no xdg-mime");
  assert.deepEqual(d.opened(), [join(d.folder, "a.wav"), join(d.folder, "plot.png"), join(d.folder, "plot.png")]);
  assert.equal(opening(d.vault, "m1", sessionFile("plot.png", "image/png"), false, "macos").args.includes("open"), true, "macOS's open goes by the name");
});

test("a real file of each type opens under this machine's classifier, the generic way and as GNOME", { skip: !classifier && "no xdg-mime here" }, () => {
  const d = disk();
  for (const [type, name, bytes] of SAMPLES) writeFileSync(join(d.folder, name), Buffer.from(bytes, "base64"));
  for (const [desktop, env] of DESKTOPS) {
    for (const [type, name] of SAMPLES) assert.equal(d.open("m1", sessionFile(name, type), false, undefined, env).code, 0, `${name} (${desktop})`);
  }
});

test("a file that is also an archive, or reads as an SVG, does not open where the opener would take it so", { skip: !classifier && "no xdg-mime here" }, () => {
  const d = disk();
  for (const [type, name, bytes] of SAMPLES) {
    writeFileSync(join(d.folder, `tar-${name}`), tarFrom(Buffer.from(bytes, "base64").subarray(0, 64)));
    assert.match(d.open("m1", sessionFile(`tar-${name}`, type)).why, /the system would not open it as/, `a tar that starts as ${type}`);
  }
  writeFileSync(join(d.folder, "zip.png"), Buffer.concat([Buffer.from("89504e470d0a1a0a", "hex"), zipOf()]));
  assert.match(d.open("m1", sessionFile("zip.png", "image/png")).why, /the system would not open it as a PNG/);
  writeFileSync(join(d.folder, "svg.png"), pngWith("<!DOCTYPE svg>"));
  assert.match(d.open("m1", sessionFile("svg.png", "image/png"), false, undefined, DESKTOPS[1][1]).why, /the system would not open it as a PNG/, "as GNOME reads it");
  const files = [["zip.png", "image/png"], ["svg.png", "image/png"], ...SAMPLES.map(([type, n]) => [`tar-${n}`, type])];
  let opened = 0;
  for (const [desktop, env] of DESKTOPS) {
    for (const [name, type] of files) {
      const { code } = d.open("m1", sessionFile(name, type), false, undefined, env);
      const said = spawnSync("xdg-mime", ["query", "filetype", join(d.folder, name)],
        { encoding: "utf8", env: { PATH: `${join(d.root, "bin")}:/usr/bin:/bin`, HOME: process.env.HOME, ...env } }).stdout.trim();
      assert.equal(code === 0, namesOf(type).includes(said), `${name} (${desktop}) read as ${said}, step ended ${code}`);
      if (code === 0) opened += 1;
    }
  }
  assert.ok(opened > 0 && opened < files.length * DESKTOPS.length, "some open, as the desktop reads them, and some do not");
});

test("a link in a message's folder to a name that opsi never makes opens nothing", () => {
  const d = disk();
  for (const name of [".png", "-dash.png", "a@b.png", "x@2x@3x.png", "@2x.png"]) {
    writeFileSync(join(d.folder, name), BYTES.png);
    symlinkSync(name, join(d.folder, `to${name.replace(/[^a-z]/g, "")}.png`));
    assert.match(d.open("m1", sessionFile(`to${name.replace(/[^a-z]/g, "")}.png`, "image/png")).why, /not a file in its message's folder/, name);
  }
  assert.deepEqual(d.opened(), []);
});

test("a file opens only from directly in its own message's folder of the vault, links followed", () => {
  const d = disk();
  writeFileSync(join(d.root, "outside/evil.png"), "png");
  writeFileSync(join(d.vault, ".opsimath/attachments/m2/other.png"), "png");
  symlinkSync(join(d.root, "outside/evil.png"), join(d.folder, "out.png"));
  symlinkSync("../m2/other.png", join(d.folder, "next.png"));
  mkdirSync(join(d.folder, "sub"));
  writeFileSync(join(d.folder, "sub/deep.png"), "png");
  symlinkSync("sub/deep.png", join(d.folder, "deep.png"));
  mkdirSync(join(d.folder, "dir.png"));
  for (const name of ["out.png", "next.png", "deep.png", "dir.png", "gone.png"]) {
    assert.match(d.open("m1", sessionFile(name, "image/png")).why, /not a file in its message's folder/, name);
  }
  assert.deepEqual(d.opened(), []);
});

test("a missing file, message folder or link target is not a file of the message, wherever realpath fails on it", () => {
  const d = disk();
  symlinkSync(join(d.root, "nowhere/x.png"), join(d.folder, "broken.png"));
  const strict = d.tools("strict", ["od", "tr", "xdg-mime"], {
    realpath: `for a; do p=$a; done; [ -e "$p" ] || exit 1; exec ${spawnSync("sh", ["-c", "command -v realpath"], { encoding: "utf8" }).stdout.trim()} "$@"`,
  });
  for (const path of [undefined, strict]) {
    assert.match(d.open("m1", sessionFile("gone.png", "image/png"), false, path).why, /not a file in its message's folder/, "a missing file");
    assert.match(d.open("m1", sessionFile("broken.png", "image/png"), false, path).why, /not a file in its message's folder/, "a broken link");
    assert.match(d.open("m999", { ...sessionFile("x.png", "image/png"), path: ".opsimath/attachments/m999/x.png" }, false, path).why,
      /not a file in its message's folder/, "a missing message folder");
  }
  const how = opening(join(d.root, "no-vault"), "m1", sessionFile("plot.png", "image/png"), false, "linux");
  assert.equal(notOpened(spawnSync(how.program, how.args).status, sessionFile("plot.png", "image/png")), "it is not a file in its message's folder of the vault", "a vault that is not there");
  assert.deepEqual(d.opened(), []);
});

test("a message folder that leads out of the vault opens nothing", () => {
  const d = disk();
  mkdirSync(join(d.root, "outside/m3"));
  writeFileSync(join(d.root, "outside/m3/a.png"), "png");
  symlinkSync(join(d.root, "outside/m3"), join(d.vault, ".opsimath/attachments/m3"));
  assert.match(d.open("m3", { ...sessionFile("a.png", "image/png"), path: ".opsimath/attachments/m3/a.png" }).why, /not a file in its message's folder/);
  assert.deepEqual(d.opened(), []);
});

test("a name or a link with a line break in it is never a file of the message", () => {
  const d = disk();
  writeFileSync(join(d.root, "outside/evil.desktop"), "x");
  symlinkSync(join(d.root, "outside/evil.desktop"), join(d.folder, "a"));
  writeFileSync(join(d.folder, "a\n.png"), "png");
  symlinkSync("a\n.png", join(d.folder, "link.png"));
  writeFileSync(join(d.folder, "b.png\n"), "png");
  symlinkSync("b.png\n", join(d.folder, "trail.png"));
  assert.ok(d.open("m1", sessionFile("a\n.png", "image/png")).refused);
  assert.match(d.open("m1", sessionFile("link.png", "image/png")).why, /not a file in its message's folder/);
  assert.match(d.open("m1", sessionFile("trail.png", "image/png")).why, /not a file in its message's folder/);
  assert.deepEqual(d.opened(), []);
});

test("opening needs a POSIX shell, and says so where there is none", () => {
  assert.match(opening("/v", "m1", sessionFile("a.png", "image/png"), false, "windows").refused, /POSIX shell/);
});

test("dropped paths are checked on disk, and any that cannot be checked are turned away", () => {
  const d = disk();
  writeFileSync(join(d.root, "a.png"), "12345");
  const paths = [join(d.root, "a.png"), join(d.root, "outside"), join(d.root, "gone.png"), join(d.root, "x\ny.png")];
  const run = spawnSync("sh", ["-c", INSPECT, "sh", ...paths], { encoding: "utf8" });
  const found = inspected(paths, { code: run.status, stdout: run.stdout, stderr: run.stderr });
  assert.deepEqual(found[0], { path: paths[0], name: "a.png", size: 5 });
  assert.match(found[1].refused, /is a folder/);
  assert.match(found[2].refused, /there is no file at/);
  assert.match(found[3].refused, /there is no file at/);
  for (const answer of [null, { code: 1, stdout: "file 5\n", stderr: "boom" }, { code: 0, stdout: "file 5\n", stderr: "" }, { code: 0, stdout: "file 5\nweird\nfile 3\nfile 1\n", stderr: "" }]) {
    const all = inspected(paths, answer);
    assert.ok(all.slice(answer?.stdout?.includes("weird") ? 1 : 0).every((f) => f.refused), JSON.stringify(answer));
  }
});

test("limits are read only as opsi gives them", () => {
  assert.deepEqual(limitsOf({ attachments: { max_files: 8, max_mb: 20 } }), { max_files: 8, max_mb: 20 });
  for (const config of [undefined, null, {}, { attachments: null }, { attachments: { max_files: "8", max_mb: 20 } }, { attachments: { max_files: 0, max_mb: 20 } }]) {
    assert.equal(limitsOf(config), null);
  }
});

test("odd blocks and files never throw, and a block is never shown as nothing", () => {
  const odd = [null, 7, "text", [], {}, { kind: "file", file: 3, source: "![x](gone.png)" }, { kind: "code" }, { kind: "prose" }, { kind: "file", file: "0", source: "" }];
  const shown = parts({ id: "m1", kind: "say", text: "t", blocks: odd, attachments: [null, { name: 5 }] });
  assert.deepEqual(shown.filter((part) => part.kind === "prose").map((part) => part.text), ["![x](gone.png)"]);
  assert.deepEqual(parts({ id: "m1", kind: "say", text: "Hi", attachments: [{ name: "a.png" }] }).map((part) => part.kind), ["prose", "file"]);
  assert.deepEqual(parts({ id: "m1", kind: "say", text: "Hi", blocks: "nope" }).map((part) => part.text), ["Hi"]);
});

test("picture syntax in prose reads as the text it is, and code is never touched", () => {
  assert.equal(markdownOf("See ![a cat](https://e.com/c.png)."), "See !\\[a cat](https://e.com/c.png).");
  assert.equal(markdownOf("![a [b]](u) and ![r][1] and ![s][]\n\n[1]: https://e.com/x.png"), "!\\[a [b]](u) and !\\[r][1] and !\\[s][]\n\n[1]: https://e.com/x.png");
  assert.equal(markdownOf("Write `![caption](plot.png)` on its own line."), "Write `![caption](plot.png)` on its own line.");
  assert.equal(markdownOf("Two ``a ` ![x](y)`` here, one ` open ![z](w)"), "Two ``a ` ![x](y)`` here, one ` open !\\[z](w)");
  assert.equal(markdownOf("Before\n\n```md\n![x](y)\n```\n\n~~~\n![p](q)\n~~~\nafter ![r](s)"), "Before\n\n```md\n![x](y)\n```\n\n~~~\n![p](q)\n~~~\nafter !\\[r](s)");
  assert.equal(markdownOf("Text\n\n    ![code](here)\n\n- item\n\n    ![para](in list)"), "Text\n\n    ![code](here)\n\n- item\n\n    !\\[para](in list)");
  assert.equal(markdownOf('<img src="https://e.com/x.png">'), '<img src="https://e.com/x.png">', "raw HTML stays text in the view");
  assert.equal(markdownOf("\\`![a](u)`"), "\\`!\\[a](u)`", "a backslash before a backtick opens no span");
  assert.equal(markdownOf("\\\\`![a](u)`"), "\\\\`![a](u)`", "an escaped backslash leaves the backtick a span's");
  for (const [shape, then] of [["`\n# ![a](u)\n`", "`\n# !\\[a](u)\n`"], ["`\n---\n![a](u)\n`", "`\n---\n!\\[a](u)\n`"],
    ["> `\n![a](u)\n`", "> `\n!\\[a](u)\n`"], ["- `\n- ![a](u)\n- `", "- `\n- !\\[a](u)\n- `"]]) {
    assert.equal(markdownOf(shape), then, `no code span across a block's edge: ${JSON.stringify(shape)}`);
  }
  assert.equal(markdownOf("Text\n\n  \t![a](u)\n\n\t![b](v)"), "Text\n\n  \t![a](u)\n\n\t![b](v)", "a tab indents code");
  assert.equal(markdownOf("# Heading\n    ![a](u)\n\n---\n    ![b](v)"), "# Heading\n    ![a](u)\n\n---\n    ![b](v)", "indented code after a heading or a rule");
});

test("a callout's marker counts only alone on the first line of a quote, outside code", () => {
  const kinds = (text) => callouts(text).map((part) => part.kind === "callout" ? `${part.tone}:${part.text}` : part.text);
  assert.deepEqual(kinds("> [!tip]\n> Borrow it."), ["tip:Borrow it."]);
  assert.deepEqual(kinds("> A quote\n> [!note]\n> goes on."), ["> A quote\n> [!note]\n> goes on."]);
  assert.deepEqual(kinds("> [!note] Title\n> body"), ["> [!note] Title\n> body"]);
  assert.deepEqual(kinds("```md\n> [!note]\n> in code\n```"), ["```md\n> [!note]\n> in code\n```"]);
  assert.deepEqual(parts({ id: "m1", kind: "say", text: "> [!note]\n> old opsi" }).map((part) => part.kind), ["prose"], "text with no blocks is not scanned");
});

test("no lookup by a string from a message reaches what every object has", () => {
  for (const name of ["constructor", "toString", "__proto__", "hasOwnProperty", "valueOf"]) {
    assert.deepEqual(parts({ id: "m1", kind: "say", text: "", blocks: [{ kind: "code", info: name, text: "x" }] }).map((p) => p.kind), ["code"], name);
    assert.equal(typeWords(name), name);
    assert.equal(graded(name), name);
    assert.equal(ruling(name), name);
    assert.equal(own({ a: 1 }, name), undefined);
    assert.deepEqual(runsOf([say("t1", name, at("09:00"), at("09:01"))]), [], `a message of role ${name}`);
    assert.equal(endLine(name, ms("10:00")), "The session ended at 10:00.");
  }
});

test("a file placed twice is two parts, each at its own place", () => {
  const shown = parts({ id: "m1", kind: "say", text: "", attachments: [{ name: "a.png" }],
    blocks: [{ kind: "file", file: 0, caption: "one" }, { kind: "prose", text: "and" }, { kind: "file", file: 0, caption: "two" }] });
  assert.deepEqual(shown.filter((p) => p.kind === "file").map((p) => p.at), [0, 2]);
});

// The stay, as a table of states and events.

const runOf = (id, role, hhmm, topic = null) => ({ id, run: ms(hhmm), role, topic });
const EXAMINER = runOf("t5", "examiner", "14:30", "rust");
const DEAN = runOf("t1", "dean", "14:00");
const TUTOR = runOf("t2", "tutor", "14:10", "rust");
const same = (a, b) => a.id === b.id && Object.is(a.run, b.run);
// A look at how things stand: who is live, what each run has said, where the learner is.
const look = ({ bottom = null, live = [], said = [EXAMINER, DEAN, TUTOR], struck = [], here = true, day = "Tue Nov 24 2026", offer = true, away = false } = {}) =>
  ({ kind: "look", bottom, live: (r) => live.some((l) => same(l, r)), said: (r) => said.some((l) => same(l, r)),
    struck: (r) => struck.some((l) => same(l, r)), here: () => here, day, offer, away });
const staying = (run = EXAMINER) => ({ run: { ...run, day: "Tue Nov 24 2026", offer: true }, watched: null });

test("the stay begins when the run the learner reads at the bottom ends, and only then", () => {
  const watching = stayAfter(NO_STAY, look({ bottom: EXAMINER, live: [EXAMINER, DEAN] }));
  assert.deepEqual(watching.watched, EXAMINER);
  assert.equal(watching.run, null);
  const rows = [
    ["ends while read", look({ bottom: DEAN, live: [DEAN] }), EXAMINER],
    ["ends while the learner is elsewhere", look({ bottom: DEAN, live: [DEAN], here: false }), null],
    ["ends having said nothing", look({ bottom: DEAN, live: [DEAN], said: [DEAN] }), null],
    ["ends struck", look({ bottom: DEAN, live: [DEAN], struck: [EXAMINER] }), null],
    ["ends with nobody open", look({ bottom: null, live: [] }), EXAMINER],
    ["still live", look({ bottom: EXAMINER, live: [EXAMINER, DEAN] }), null],
    ["ends while the learner is away", look({ bottom: DEAN, live: [DEAN], away: true }), null],
  ];
  const left = stayAfter(watching, look({ bottom: DEAN, live: [EXAMINER, DEAN] }));
  assert.equal(stayAfter(left, look({ bottom: DEAN, live: [DEAN] })).run, null, "a run the bottom already left is not stayed on when it ends");
  for (const [what, event, stayed] of rows) {
    const after = stayAfter(watching, event);
    assert.deepEqual(after.run && { id: after.run.id, run: after.run.run }, stayed && { id: stayed.id, run: stayed.run }, what);
  }
});

test("while the stay holds, nothing other sessions do changes it", () => {
  const held = staying();
  for (const [what, event] of [["another opens", look({ bottom: TUTOR, live: [DEAN, TUTOR] })], ["the next closes too", look({ bottom: null, live: [] })],
    ["another asks", look({ bottom: DEAN, live: [DEAN] })], ["the learner scrolls away", look({ bottom: DEAN, live: [DEAN], here: false })]]) {
    assert.deepEqual(stayAfter(held, event), held, what);
  }
});

test("the stay ends on a press, five minutes away, a new day or a strike, and then watches the bottom", () => {
  for (const [what, event] of [["a press", { kind: "press" }], ["away", { kind: "away" }]]) {
    assert.deepEqual(stayAfter(staying(), event), NO_STAY, what);
  }
  for (const [what, event] of [["away at a look", look({ bottom: DEAN, live: [DEAN], away: true })],
    ["a new day", look({ bottom: DEAN, live: [DEAN], day: "Wed Nov 25 2026" })], ["struck", look({ bottom: DEAN, live: [DEAN], struck: [EXAMINER] })]]) {
    assert.deepEqual(stayAfter(staying(), event), { run: null, watched: DEAN }, what);
  }
  const after = stayAfter(stayAfter(staying(), { kind: "press" }), look({ bottom: DEAN, live: [DEAN] }));
  assert.equal(after.run, null, "it does not begin again from what it left");
});

test("while staying, the stayed run is the bottom in full, and nothing else opens or folds", () => {
  const examiner = say("t5", "examiner", at("14:30"), at("14:40"));
  const deanSaid = say("t1", "dean", at("14:00"), at("14:50"));
  const closedTutor = say("t2", "tutor", at("13:00"), at("13:10"));
  const groups = runsOf([closedTutor, examiner, deanSaid]);
  const box = { id: "t5", run: ms("14:30"), stay: true, offer: false, kept: [`t1@${ms("14:00")}`] };
  const v = layout(groups, [], [], box, NOW);
  assert.deepEqual(v.tail.map((e) => [e.group.id, e.how]), [["t5", "bottom"]], "the dean that closed too does not open above it");
  assert.equal(v.held, null);
  assert.equal(v.next, null);
  assert.deepEqual(v.live.map((g) => g.id), ["t1"], "a run live when the stay began stays a row of its own");
  assert.deepEqual(v.closed.map((g) => g.id), ["t2"]);
  assert.equal(layout(groups, [], [], { ...box, offer: true }, NOW).next?.id, "t5", "the next step is offered as it was when the stay began");
});

test("a run kept as a row during a stay folds with the closed runs once struck", () => {
  const examiner = say("t5", "examiner", at("14:30"), at("14:40"));
  const struckDean = say("t1", "dean", at("14:00"), at("14:20"), { struck: true });
  const v = layout(runsOf([struckDean, examiner]), [], [], { id: "t5", run: ms("14:30"), stay: true, offer: false, kept: [`t1@${ms("14:00")}`] }, NOW);
  assert.deepEqual(v.live.map((g) => g.id), []);
  assert.deepEqual(v.closed.map((g) => g.id), ["t1"]);
});

test("matchSend finds only this send's line after the cursor, even if another tell lands first", () => {
  const run = at("14:30");
  const sayLine = { id: "m1", ts: at("14:40"), session: "t1", role: "dean", kind: "say", text: "Hello", run };
  const outside = { id: "m2", ts: at("14:42"), session: "t1", role: "dean", kind: "tell", text: "First tell outside", run, delivered: true };
  const pending = { id: "m3", ts: at("14:42", 0, 1), session: "t1", role: "dean", kind: "tell", text: "Second tell from app", run, delivered: null };
  const sent = { after: "m1", since: ms("14:42") - 1000, session: "t1", run: ms("14:30"), question: null, kind: "tell", text: "Second tell from app", files: [] };

  assert.equal(matchSend([sayLine, outside], sent), null, "an earlier tell with other words does not match");
  assert.equal(matchSend([sayLine, outside, pending], sent)?.id, "m3", "only the in-flight tell matches");
  assert.equal(matchSend([sayLine, { ...outside, text: "Second tell from app" }, pending], sent)?.id, "m3", "reverse scan picks the newest when text matches");
  assert.equal(matchSend([sayLine, outside, { ...pending, delivered: true }], sent)?.id, "m3", "matches after delivery settles too");
  assert.equal(matchSend([sayLine, outside, { ...pending, delivered: false }], sent)?.id, "m3", "matches after refusal too");
  assert.equal(matchSend([sayLine, outside, { ...pending, struck: true }], sent), null, "a struck line does not match");
  assert.equal(matchSend([sayLine, outside, pending], null), null);

  // Files-only sends are distinguished by attachment names.
  const filesSent = { after: "m1", since: ms("14:42") - 1000, session: "t1", run: ms("14:30"), question: null, kind: "tell", text: "", files: ["/tmp/b.png"] };
  const firstFiles = { id: "m4", ts: at("14:42"), session: "t1", role: "dean", kind: "tell", text: "", attachments: [{ name: "a.png" }], run, delivered: true };
  const secondFiles = { id: "m5", ts: at("14:42", 0, 1), session: "t1", role: "dean", kind: "tell", text: "", attachments: [{ name: "b.png" }], run, delivered: null };
  assert.equal(matchSend([sayLine, firstFiles], filesSent), null);
  assert.equal(matchSend([sayLine, firstFiles, secondFiles], filesSent)?.id, "m5");

  // Replies match a runless ask's log line; tells do not.
  const replySent = { after: "m1", since: ms("14:42") - 1000, session: "t5", run: ms("14:30"), question: "m1", kind: "reply", text: "Yes", files: [] };
  const runlessReply = { id: "m6", ts: at("14:42"), session: "t5", role: "examiner", kind: "reply", answers: "m1", text: "Yes", delivered: null };
  assert.equal(matchSend([sayLine, runlessReply], replySent)?.id, "m6");
  const runlessTell = { id: "m7", ts: at("14:42"), session: "t1", role: "dean", kind: "tell", text: "Second tell from app", delivered: null };
  assert.equal(matchSend([sayLine, runlessTell], sent), null);
});
