# opsimath panel for Herdr

A [Herdr app](https://herdr.dev) mod that is the learner's desk: what to do
next, who is around, and how to ask for help. It runs `opsi today`, `map`,
`sessions`, `sessions --past`, `resources` and `messages` with `--json` in the
vault and draws what they return. It reads them again when the vault changes,
when opsi writes down a message or who is open (a change to who is open also
reads the past runs again; a change the host reports only as the `.opsimath`
folder itself reads everything again), and once a minute. While a session of the vault is
open and the window is in front, it looks once a second at that session's
terminal, from the first look after it read who is open: a terminal that has
gone means its session ended, and a change of status redraws the panel. Other
terminals do not concern it. With the window in the background nothing ticks,
and the minute's refresh waits. Herdr does not tell a mod when its window comes
back to the front, so what waited runs when the pointer moves over the panel,
when the box takes the keyboard, or at the next minute. A vault whose
`.opsimath` folder does not exist yet is watched once opsi makes it. It uses the learner's words, not opsi's: a lesson, not a node; a
subject, not a topic; an exam, not a gate.

From the top:

- **Today** is the day's agenda across subjects, as `opsi today` orders and
  sizes it. Four choices set the day's time (30 min, 45 min, 1 h, 2 h) with
  `opsi today --minutes`, which holds for the rest of the day; a line and a
  bar show how much is done. An appeal the dean has not ruled on comes
  first, with the learner's objection, and an appeal ruled today on an
  earlier result, with the ruling and the dean's reason. Steps done today
  follow, ticked and quiet; more than three fold into one row, except those
  with a result to name. Under a done step, each result of today that did
  not pass has Appeal this result, which puts a draft in the reply box
  addressed to the examiner, or the dean when no examiner is open, for the
  learner to finish and send; an appealed result says "under appeal",
  "appeal upheld", "regraded: passed" or "set aside", with the dean's reason
  once ruled. Today's open steps follow, numbered when there are two or more;
  a lone step's card takes the full width. Steps beyond the day's time follow
  under "If you have more time", still startable. Each open step is a row
  with a small Start that opens into a card with its length, an explainer,
  what to read first as links, and its Start button; today's steps keep
  their number in the left column, and the others a chevron. The first step
  of today starts open, and the panel remembers which ones the learner
  opened. A lesson begun today stays among today's steps, marked started,
  with Continue lesson once its tutor has closed. A step that the session of
  the step above also takes says so and has no button. New lessons past the
  daily limit come last, under "Waits for tomorrow", with their reading and
  no button. When nothing is left for today, a card says the day is done.
  Warnings, and the subjects on hold, follow in one line each.
- **Coming up** lists the reviews and exams that open in the next two weeks,
  earliest first: a review by its day, an exam by its day and time, in local
  time, with the subject when there are several. Five show, and the rest
  behind "Show N more". One line says these are the earliest each can happen,
  not deadlines. It is not shown when nothing is dated.
- **Subjects** has one row per subject with its progress and next lesson.
  A row opens to that subject's next lesson, every lesson with a bar for its
  level and, for one that waits for its exam, from when, a lesson under
  appeal marked so, an earlier result that did not pass with Appeal this
  result, and the notes the last session of that subject left.
- A subject can be paused from its open row ("Pause this subject…") or from
  a lesson of the day ("Not today…"): not today, next week, until a day
  picked on a month, or on hold until resumed, with `opsi topic hold`. A
  held subject is dimmed, says until when, sorts last, and has Resume, which
  runs `opsi topic resume`. It leaves the day's agenda and Coming up. A
  pause that fails says why under the choices until they are opened again
  or a later pause works; a resume that fails says why under the subject's
  row until Resume is pressed again; a change of the day's time that fails
  says so until a later one works.
- **Who is here** lists the open dean, tutor and examiner sessions with a Show
  button each. Sessions preparing material are counted in one line.
- **Lost, or want to change the plan?** stays at the bottom with Ask the
  dean, which starts the dean or shows the one that is open.

The buttons run `opsi start`, which shows work that is already open instead of
starting it again. If it fails, or answers with a reason though it named a
session, opsi's reason shows under the button, until the button is pressed
again or the session it was for is open; an opsi too old stays so. A start that
worked may come with warnings, such as a session it replaced that could not be
closed; they show under the button too, and the start goes on. They stay until
the button is pressed again, its session is reached another way, or that run
has closed. Rows
start collapsed, and the panel remembers which ones the learner opened.

When the vault has `[learner] channel = true`, the panel has two tabs.
Conversation is the default while a tutor or examiner is open or a question
waits; Plan holds everything above. A dot on Conversation means a question is
open or a message arrived since the learner last looked. A start button or Ask
the dean switches to Conversation.

Conversation reads like a chat, newest at the bottom. Each run of a session
is one conversation: a terminal id that comes back for a later session starts
one of its own. A message belongs to the run `opsi messages` names for it; one
it names no run for belongs to no run, and joins what its session said that day
without one, with no close time, results or earlier conversation of its own.
`opsi sessions --past` is asked for 20 runs, and twice as many each time those
may leave out the oldest run the conversation shows. What the learner reads at the bottom of the pane is the conversation of the session the
box writes to, under a divider that says what it is, who with and when, such
as "Lesson: Lifetimes · the tutor · 09:50 · now · 14 messages". Before that
session has said anything, the divider stands over "Nothing said yet", with no
line about a run it continues. With nobody open, the run that ended last is at
the bottom, and there is no box.

The run that has just ended stays open above the box's conversation, so its
last words can be read, under a divider such as "Lesson: Lifetimes · the
tutor · 09:50 to 10:41 · ended". It stays while it ended today, nothing has
been said since and no session has started since; a message of the learner's
that was struck or never arrived does not count. Under it, a line says when it
ended, such as "The lesson ended at 10:41.", from when opsi closed it in
`opsi sessions --past`, else its last message. A card follows with what the
run graded that did not pass or went to appeal, and for a dean the appeals it
ruled, with the reason, as under Today. While no tutor or examiner is open,
the card also offers the next thing the plan offers: the day's first open step
without its reading, with its button and a link to the plan. When only steps
beyond the day's time are left, it says so and offers the first of them, and
when nothing can be started today, a line names the next dated review or exam.
The tab stays on Conversation, so a goodbye can be read; after five minutes
away from the window the panel opens on its default tab again.

Every other run that has said something is one row that opens on click: what
it was, and "the tutor · 09:50 to 10:41 · ended · 14 messages", with the day
for one that began on another day, and seconds for two that began in the same
minute. An examiner's run that has ended is named by what it graded, such as
"An exam and two reviews", from `opsi sessions --past` or else from today's
results; otherwise it is "Exam". A closed run opened from its row ends with its
end line and its results card. An open session that has said nothing has no
row. Two or more closed runs sit together behind one row, "Earlier sessions";
a single one is its own row. A run that continues an earlier one says
"continues the conversation from 09:00" under its divider, or at the top of its
row once opened, when that run is in the pane and not struck. Wherever both are
shown, the run it continues sits just above it: among the closed rows, beside
an open session's row, or above the box's conversation. What a session the dean struck from the record said folds behind
one quiet line, "A tutor session on Mon 16 Nov at 18:52 was struck from the
record. Show"; it is never at the bottom, never held open, and never picks the
tab or the card that ends a conversation.

A long run shows its last 60 messages and a row that adds 60 more. Each run of
messages starts with the speaker and the time; the learner's are "You", on the
right. Sessions' text keeps its paragraphs, lists, bold, italics, headings and
links; code blocks and backtick spans use the terminal font. A code block whose
fence names a language [Prism](https://prismjs.com) knows is coloured from the
theme's terminal colours, each made dark or light enough to read on the code
background, and its long lines scroll sideways. Any other block wraps as plain
text, and inline code stays plain. The learner's messages show as typed, with
their URLs as links. Only `http` and `https` links open, in the browser; any
other link, in a message or a reading, is plain text. A long URL wraps after a
slash. The open question has an accent edge and "Waiting for your answer".
While the box's session works, or a message is on its way, a last row says
"The tutor is writing". New messages scroll into view only while the learner
is at the end; otherwise a "New messages" button jumps there.

Above the box, one line says whom it writes to and the one state it is in,
such as "To the tutor · answering the question above". When several sessions
are open, their names stand in the line and switch between them; two of one
role also name their subject. An empty box writes to the session the learner
picked until another session speaks, else the one whose question waits, else
the one that spoke last, else the newest. From the first character typed, the
box holds to that session's run. Another session speaking or asking does not
move it. If that session ends, or its id comes back for another run, nothing is
sent: the text stays and the line says "To the tutor · closed. Your message
stays here: clear the box, or ask the dean." Ask the dean then takes the text
to the dean, starting one if none is open, and so it does for a box whose
session did not open. Clearing the box lets it follow again. Picking a session
in the line takes the text along. A dot beside the line marks a question the
box answers, or a session waiting on a prompt.

How the text goes is decided when it is sent. While the session has a question
open, it is the answer, with `opsi reply`; otherwise it is a message with
`opsi tell --run`, which names the run so that opsi refuses it if that session
has closed and its id is someone else's. The line says which at every moment:
a question asked while the learner types makes the text its answer, and one
answered elsewhere makes it a message again. An appeal is always a message,
while the box still holds the appeal's first words; written over, the text
answers again. An opsi that does not know `--run` is too old for the panel,
which says so and sends nothing.

The line says "open now; a new message, not a reply to the conversation
above", or "open now, answering its question, not the conversation above",
while the learner has scrolled up far enough that another conversation reaches
the top of the view. Scrolling up inside the box's own conversation does not
show it. The panel knows the height of the view and of the box's conversation
from layout, measured for the conversation the box writes to now. Herdr gives
it no scroll position, so it learns how far up the learner is from the bounds
that wheel turns and pointer moves and releases over the chat carry; scrolling
with the keyboard goes unseen until the pointer moves there. Until it knows
both heights, the line does not say it. The first character typed brings
the view to the end only when another conversation is in view, and the line
clears.

A session waiting on a prompt in its own terminal says so, with Show terminal.
The box grows as the learner types. Enter or Send sends; Shift+Enter starts a
new line. While a message is on its way, a line under the box says "Sending to
the tutor…". A message waits up to 30 seconds for a working session. What the
learner types or picks meanwhile stays theirs: once the message arrives, words
added after it stay in the box for the same session, and text they replaced,
or that the box now holds for someone else, stays as it is. If opsi refuses a
message, a line names the session and opsi's reason, such as "Not delivered to
the tutor: …", and says whether the box still holds it. A refusal saying the
session has closed closes the box at once, though who is open could not be
read again. If opsi cannot be run, the box says so. If
opsi gives no answer, the panel reads the conversation for a message after the
send began that can only be this one: the same session and run, kind,
question and text. A message the log names no run for is not it. Otherwise it
says it could not confirm it, until the log shows what came of it; then it does
what opsi's answer would have done, though the note stays while the sent text
sits in the box for someone else. Editing the box clears these notes.

When `opsi sessions`, `opsi messages` or `opsi sessions --past` fails, the
Conversation tab says so above the messages. An item of an opsi view the panel
cannot read is left out. A part the panel cannot draw is said in its place, as
small a part as it can be, such as one message or one step, and the console
gets the fault with its stack.

Appeal this result puts a draft in the box addressed to the examiner, or the
dean when no examiner is open. With neither open, it starts the dean, and the
box waits for it: Send does nothing until `opsi sessions` lists a dean under
the id and run that `opsi start` gave. If the dean does not start, or opsi has
not listed it after 30 seconds, the box stops waiting, keeps the text, and says
"To the dean · did not open". Clearing the box ends the wait, and the dean that
opens later takes nothing typed afterwards. A start that stops before opsi
answers ends the wait too, as if the dean did not open. What came of starting the dean, a failure or warnings, shows
under the result appealed only, and a failure goes once a dean is open. While a
dean starts for an appeal,
Appeal this result reads "Starting the dean…". A second appeal joins the one in
the box and goes where it goes; the text stays an appeal while the first words
of any of them are still there. When the box holds a message to
someone else, the panel asks the learner to send or clear it first; when that
session has closed, to clear it or ask the dean to take it.

With the channel on, a start button, Ask the dean and Go to lesson show the
conversation of the session they start or find open, and the box writes to it.
Text in the box for another session stays there, with a line that says so;
once it is sent or cleared, the box writes to the new session. An `opsi start`
that gives no run is too old for the panel: the button says so, and the panel
stays where it was. With the channel off there are no tabs, and they bring the
session's terminal forward.

<img src="panel.png" alt="The Plan tab: a review that did not pass with Appeal this result, a teach-back open, a lesson started today and a placement check, the steps for if there is more time, and what is coming up" width="304"> <img src="conversation.png" alt="The Conversation tab: a tutor's message with highlighted Rust and TOML and a compiler error, an open question, and the box that writes to the tutor" width="304">

## Install

Link the mod folder into Herdr's mods:

    ln -s "$PWD/surfaces/herdr-app/opsimath" ~/.config/herdr-app/mods/opsimath

Or copy it there. `opsi` and `hc` must be on your PATH.

## Open it

As a tab whose only pane is the panel:

    herdr-app do tab.new --mod opsimath --props '{"vault":"~/learning"}'

Or beside the focused pane:

    herdr-app do pane.split --direction right --mod opsimath --props '{"vault":"~/learning"}'

`vault` is the vault folder. Click a source to open it in the browser.

`opsimath/prism.js` is Prism, MIT licensed, built as one ES module by
`vendor-prism.sh` from the `prismjs` npm package, which it checks against a
fixed checksum. To change the version or the languages, edit the script and
run it from any folder:

    sh surfaces/herdr-app/vendor-prism.sh

The bundle covers HTML and XML, CSS, JavaScript, TypeScript, C, C++, Arduino,
C#, Java, Kotlin, Swift, Go, Python, Rust, TOML, YAML, JSON, shell, SQL, diff,
make, CMake, Verilog and VHDL. The panel also reads fence names such as `rs`,
`zsh`, `c++`, `h`, `hpp`, `cc`, `golang`, `jsx` and `tsx` as one of these.

`opsimath/conversation.js` holds what the Conversation tab shows, whom its box
writes to and the words it uses, apart from drawing. `main.test.mjs` drives
`main.js` itself, with stand-ins for Herdr's modules and a fake opsi: clicks,
typed text, and answers that come late or fail. Its stand-ins take only the
methods and values that `opsimath/gpui-kit.d.ts` declares, the runtime's type
file, which Herdr writes for the version installed:

    herdr-app types surfaces/herdr-app/opsimath

Each test runs four times: with a text box whose `set_value` and `focus` fire
nothing and with one whose do, since the type file does not say which, and on a
panel fresh from opening and on one whose hold choices, rows and tabs were
used first. After every test, a property of the panel that hides one of its
methods fails it, and a test reads `main.js` for any name it both defines as a
method and sets as a property. Check both files with node:

    node surfaces/herdr-app/conversation.test.mjs
    node surfaces/herdr-app/main.test.mjs

The panel needs no settings of its own. It writes to the vault only through
`opsi start`, `opsi reply`, `opsi tell`, `opsi today --minutes`, and
`opsi topic hold` and `resume`.
