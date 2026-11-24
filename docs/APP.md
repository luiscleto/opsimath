# The opsimath app

The opsimath app is a desktop window for studying with opsimath. The learner
installs it, says what they want to learn, and studies. They never open a
terminal of their own, type an `opsi` command or manage a session.

*The app is being built in [`app/`](../app/). The thread, the day column, the
exam room for open questions, results, Subjects and History exist. The lab
drawer, the terminal view, first setup, closed questions and installers do
not. This document is the design of the whole.*

It is for someone who wants to learn a subject properly without running agent
CLIs by hand. `opsi` still owns the record and decides what it adds up to.

## Where it sits

The app is one more surface in the [layers](DESIGN.md#layers). It talks only
to `opsi`, with `[learner] channel` on: it reads the `--json` views, shows
what sessions say and ask, and sends the learner's words with `opsi reply`,
`opsi tell` and `opsi poke`. It holds no rules. The one other thing it does
is draw a terminal [when one is needed](#when-a-terminal-appears).

It starts no agents. `opsi` starts sessions through the session host
interface, and they run under the session host, as they do for the
[herdr-app panel](../surfaces/herdr-app/). So the app works with any agent
the host can run and holds no code for a particular agent. Which agent runs
stays a setting. What the app knows about a session reaches it through
`opsi`: which sessions are open, and whether each is working, waiting or
blocked.

Sessions outlive the app: closing the window ends no session. Whether a
session survives a restart of the host or the machine is up to the host. The
app runs on any system that has a session host. It can run beside the
herdr-app panel, over the same host and the same vault.

## The window

![A lesson: the day column on the left, the thread with the tutor's code, the compiler output and an open question, and the reply box addressed to the tutor](img/app/lesson.png)

*Design drawing: a lesson in a wide window. The day column lists the steps,
the thread carries the lesson, and the reply box sends to the tutor.*

**One thread.** Every conversation runs in one thread: the dean, the tutor,
the examiner's handoff and results, and rulings on appeals. When one session
hands off to another, the thread shows a single line, such as "The examiner
takes it from here", and opens no new tab. A short thread starts at the top
of the window. A full one keeps its newest turn above the reply box and holds
its place when the learner scrolls up. Older days live in History, and the
thread opens on today. Before a session starts, the thread shows a "Where you
left off" card with the notes from the last session and the next step's Start
button, and the reply box sends to the dean, starting the dean if none is
open.

Messages sit in a column of about 70 characters. Code and compiler output
share one block, which grows past the text column when its lines are long.
Past its widest, it scrolls sideways in its own box. It never wraps. The
learner can select and copy any text, and copied code stays plain text.

**The day column.** In a wide window a column on the left shows the day: the
time picked for today, the steps in order, "If you have more time", the dates
coming up, and the subjects. It starts no step: the one Start button is in
the thread. Dates are openings, and the column says so: nothing is lost by
coming later. In a window narrower than about 1000 pixels, the column folds
into a button in the top bar, such as "Today · 45 min".

![The exam room: a dark background, a question card with a code snippet and four options, option B picked with a "Send B as your answer?" row, and below the card a short exchange asking the examiner about the question](img/app/exam.png)

*Design drawing: the exam room with a closed question. Picking an option
does not send it. Asking the examiner about the question sits under the card.*

**The exam room.** The examiner's work, which is reviews, exams and
teach-backs, leaves the thread for a room that fills the window. Its
background is dark in the light theme and the dark theme alike, and a bar
across the top reads "Exam · no hints · feedback at the end". It shows no day
column, no lesson name and no reading, so the learner always knows they are
being examined. Each question sits on a raised card. Questions are numbered
without a total, since the examiner decides how many to ask. An open question
takes a plain text field. A closed question shows its options in a grid.
Picking an option does not send it: a row under the grid asks, for example,
"Send B as your answer?", and picking another option changes the choice.
Under the card the learner can ask the examiner what the question means. That
is not an answer, and the question stays open. "Stop for now" returns to the
thread, and what has not been examined stays due. There is no timer.

![The results card in the thread: two reviews passed, one exam did not pass with the examiner's reason and an appeal button, a Next row with Start lesson, and the reply box addressed to the examiner under it](img/app/results.png)

*Design drawing: results as a card in the thread, with the reply box to the
examiner open under it.*

**Results.** When the exam ends, the window returns to the thread, and the
examiner's last turn is a card. Each entry names the lesson, says whether it
passed and gives its level now. A pass gives the date the lesson next opens.
A result that did not pass gives the examiner's reason and what brings the
exam back. It is not red, and it carries "Think this grade is wrong? Appeal
it and the dean will rule on it." beside an "Appeal this result" button. The
card ends with the next step and its Start button. The reply box under the
card sends to the examiner, so the learner can ask about any result with the
card still in view.

![A lesson with its lab: the thread on the left and a drawer on the right with the lab task, buttons to open the lab folder and run the check, the checker's verdict per test, the reading and a worked example](img/app/lab.png)

*Design drawing: the lab drawer open beside a lesson. The day column has
folded into the "Today · 45 min" button.*

**The lab drawer.** A lesson with a lab has a "Lab and reading" button in the
top bar. It opens a drawer on the right with the lab task, "Open the lab
folder", "Run the check", the checker's verdict for each test, the reading
and a worked example. The drawer is closed when a lesson starts. While it is
open, the day column folds into its button, so the thread keeps its width. In
a narrow window the drawer opens as a sheet over the thread. A lesson without
a lab shows only its reading link.

**Subjects.** Subjects opens as a sheet over the thread, with the day column
still in view. It lists each subject's lessons by part, with each lesson's
level, what is due and when its next review or exam opens. Opening a lesson
shows its level and the evidence that earned it, such as "Exam passed Thu 5
Nov, graded by the examiner", and its recall. A lesson with low recall is
marked "fading" in the list. A lesson at the target level says "At your
target. Reviews keep it there."

**Rules that hold everywhere.**

- One action per moment. The app proposes the next step and shows one Start
  button for it: on the "Where you left off" card, or in the Next row of a
  results card. Outside an exam, "Ask the dean" stays in reach to change the
  plan.
- The learner can always write to whoever they are with: the dean before a
  session starts, the tutor in a lesson, the examiner during an exam (under
  the question card) and after it (under the results). The reply box names
  who it sends to.
- The day's steps do not name what an exam covers. The day lists "Exam and
  two reviews", and the exam room shows no lesson name. The names come with
  the results.
- Messages arrive whole. While a session works, the thread shows one quiet
  row, such as "The tutor is writing". Nothing streams in.
- One signal gets the accent colour and may notify: a question is waiting
  for the learner. Everything else waits on screen.
- When `opsi` refuses to deliver a message, the app says why and what happens
  next in plain words, and names a session by its role.

## When a terminal appears

Two moments need a terminal. The app shows it in a view inside the window,
with one plain line saying why it is there, so the learner never has to find
a terminal elsewhere.

One is a session blocked on a prompt of its own, such as a permission
question or a login. The app attaches to that session's terminal through the
host.

The other is first setup, when the app looks for a session host and an agent
and finds one missing. The app does not install them itself. It opens a
terminal of its own on the install and login steps. After setup, the first
run hands over to the dean, and the day column becomes a "Getting started"
list that ends with the first day.

## Technology

The app is written in Rust with GPUI and Longbridge's
[gpui-kit](https://github.com/longbridge/gpui-kit), and draws its own window
on each platform, with no web view. It lives in this repository as its own
package, because a desktop app needs async code and the engine has none.

Four things are not yet proven on this stack. Each is tested before the app
is built on it:

- a long conversation of rich text and code that scrolls smoothly;
- text input through an input method;
- a screen reader reaching a message and the reply box;
- a terminal view attached to a running session.

The first release does not have to work with a screen reader, but the stack
must not rule one out. A gap in the component library can be closed later. A
gap in the platform layer cannot.

The app is built in this order. First it runs on sessions as they are today,
with the thread, the day column, the exam room, results, Subjects and the lab
drawer. Then come the terminal view for blocked sessions and the first run.
Then closed questions and asking the examiner about a question. Installers,
signing and updates come last.

## What the engine gives it

- `opsi today --json` gives each result the grader's note, the lesson's level
  before and after it, and what brings it back or opens next (`next`). The
  agenda counts what one examiner session takes (`takes`), so the day can
  list "Exam and two reviews" without reading lesson names. Each resume note
  says which role wrote it and when.
- `opsi map --json` gives the target level, and for each lesson the lessons
  it requires and those it still waits for.
- `opsi lab <topic> <node> --json` gives a lesson's task, worked example,
  folder and last check with the checker's output. `opsi check` runs it.
- `opsi sessions --past --json` gives each run's results, for History.

## What the engine will provide

None of these exists yet. Each serves the panel too.

1. Notes for the "Where you left off" card that do not name what an exam
   covers. The notes are the sessions' own words.
2. A mark in the record of the moment an examiner moves from asking to its
   results, so the exam room closes on it rather than on the plan.
3. A way to ask the examiner about a question without answering it, which
   leaves the question open.
4. Closed questions: a question with options, and a reply that names one.
5. Whether a passing practice or lab record was assisted, and so did not
   count toward level 3, shown to the learner.
6. A way for a surface to show a session's terminal inside itself: the host
   interface says how to attach to it.
7. The checker's verdict for each test, where the lab's checker reports
   tests one by one.

## What it leaves out

The app has no timer, points, leagues or reminders to study. It does not
resume a closed conversation, and it does not run on phones or the web. The
[fixed schedule profile](DESIGN.md#schedule-profiles) stays in the terminal
and the panel.

Running agents with no separate host and no terminal at all would arrive as
one more session host behind the same interface. The app would not change.
