// Checks what the Conversation tab shows and says, and whom its box writes to.
// Run: node surfaces/herdr-app/conversation.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import {
  runsOf, isRun, isLive, chapterOf, layout, closedAt, follows, whatItWas, who, continues, endLine, struckLine, sameMinute,
  recipient, pinOf, delivery, boxLine, notReply, logged, cannotRun, appealText, webLink, settle,
  enqueue, viewNote, capital, graded, ruling, codeColors, clockWords, INSTALL, startOfRun, afterSend, pinAfterSend,
  examinedTitle, examined, twin, opened, tooOld, TOO_OLD, END, appealing, heldTo, pastAsked, saysClosed, tint,
} from "./opsimath/conversation.js";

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

test("what was typed during a send stays, with whom it was typed for", () => {
  assert.equal(afterSend("my answer", "my answer"), "");
  assert.equal(afterSend("  my answer\n", "my answer"), "");
  assert.equal(afterSend("my answer\nand more", "my answer"), "and more");
  assert.equal(afterSend("my changed answer", "my answer"), null, "an edited text stays whole");
  assert.equal(afterSend("my answers", "my answer"), null);
  const pin = { id: "t1", run: 1, role: "tutor" };
  assert.equal(pinAfterSend("", pin), null);
  assert.equal(pinAfterSend("and more", pin), pin);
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
  assert.equal(whatItWas({ role: "examiner" }, title, title, ["gate", "review", "review"]), "An exam and two reviews");
  assert.equal(whatItWas({ role: "examiner" }, title, title, []), "Exam", "results that name nothing leave Exam");
  assert.equal(examinedTitle(["teach", "gate", "gate", "review"]), "Two exams, a teach-back and a review");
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
  assert.equal(logged([before, reply({ run: undefined })], sent), null, "a message of no run is not this run's");
  assert.deepEqual(logged([reply({})], { ...sent, after: null }), { delivered: false, reason: "closed" });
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
