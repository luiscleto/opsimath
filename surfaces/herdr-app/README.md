# opsimath panel for Herdr

A [Herdr app](https://herdr.dev) mod that is the learner's desk: what to do
next, who is around, and how to ask for help. It runs `opsi today`, `map`,
`sessions`, `sessions --past`, `resources` and `messages` with `--json` in the
vault and draws what they return. It refreshes when the vault changes and once a minute. It
uses the learner's words, not opsi's: a lesson, not a node; a subject, not a
topic; an exam, not a gate.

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
  runs `opsi topic resume`. It leaves the day's agenda and Coming up.
- **Who is here** lists the open dean, tutor and examiner sessions with a Show
  button each. Sessions preparing material are counted in one line.
- **Lost, or want to change the plan?** stays at the bottom with Ask the
  dean, which starts the dean or shows the one that is open.

The buttons run `opsi start`, which shows work that is already open instead of
starting it again. If it fails, opsi's reason shows under the button. Rows
start collapsed, and the panel remembers which ones the learner opened.

When the vault has `[learner] channel = true`, the panel has two tabs.
Conversation is the default while a tutor or examiner is open or a question
waits; Plan holds everything above. A dot on Conversation means a question is
open or a message arrived since the learner last looked. A start button or Ask
the dean switches to Conversation.

Conversation reads like a chat, newest at the bottom. What the learner reads
at the bottom of the pane is always the conversation with whoever the box
writes to: the session the learner picked, else the one that asked a
question, else the last to speak, else the newest. Its messages sit under a
divider that names it and its time, such as "Tutor · Lifetimes · 09:50 to
now". With only the dean open, that is the dean's conversation, under a
divider naming the dean even before the dean has said anything. With nobody
open, the last session to speak is at the bottom.

A session that has just ended stays open above the box's conversation, so its
last words can be read, under a divider such as "Tutor · Lifetimes · 09:50 to
10:41 · ended". It folds like the other closed ones once the learner writes
to anyone or starts the next step, a tutor or examiner. Another open session
is one row above (who, lesson, time, message count) that opens on click.
Closed sessions sit together behind one row, "Earlier sessions", and each is
a row of its own once that is opened. A closed session's row says when it
ran and that it ended, such as "09:50 to 10:41 · ended · 14 messages", with
the date before it on other days, so sessions of one role on one day are told
apart. The time it ended is when opsi closed it, from `opsi sessions --past`,
else its last message. A session that continues an earlier one says
"Continues the conversation from 09:00" under its divider, or at the top of
its row once opened.

What a session the dean struck from the record said folds behind one quiet
line, "A tutor session on Mon 16 Nov at 18:52 was struck from the record ·
Show"; it is never at the bottom, never held open, and never picks the tab or
the card that ends a conversation. A terminal id that comes back for a later session
starts a row of its own, and a session opsi has open is not struck, even when
an earlier session under the same id was. A long session shows its last
60 messages and a row that adds 60 more. Each run of messages starts with the speaker and
the time; the learner's are "You", on the right. Sessions' text keeps its
paragraphs, lists, bold, italics, headings and links; code blocks and backtick
spans use the terminal font. A code block whose fence names a language
[Prism](https://prismjs.com) knows is coloured from the theme's terminal
colours, each made dark or light enough to read on the code background, and
its long lines scroll sideways. Any other block wraps as plain text, and
inline code stays plain. The learner's messages show as typed, with their
URLs as links. A link opens in the browser, and a long URL wraps after a slash. The open question
has an accent edge and "Waiting for your answer". New messages scroll into view
only while the learner is at the end; otherwise a "New messages" button jumps
there.

Under the session that has just ended, while no question waits, a line says
it is over, followed by a card with what the session
graded that did not pass or went to appeal, and for a dean the appeals it
ruled, with the reason, as under Today; then the next thing the plan offers:
the day's first open step without its reading, with its button and a link to
the plan. When only steps beyond the day's time are left, it says so and
offers the first of them, and when nothing can be started today, a line names
the next dated review or exam. The tab stays on Conversation, so a goodbye can be read; after five minutes away
from the window the panel opens on its default tab again.

Under the messages, one line says who the box writes to and what that session
is doing; when several sessions are open, their names switch between them.
Once the learner opens an earlier session's row, until they are back at the
end, the line says the box writes to the session open now and that this is a
new message: "To the dean · open now · a new message, not a reply to the
conversation above". An
open question is answered with `opsi reply`; anything else goes through
`opsi tell`. The box grows as the learner types. Enter or Send sends;
Shift+Enter starts a new line. A message waits up to 30 seconds for a working
session. If opsi refuses it, the text stays in the box with opsi's reason. If
opsi gives no answer, the panel reads the conversation to see whether the text
arrived, and otherwise says it could not confirm it. A session blocked on a
prompt in its terminal has a Show terminal button.

With the channel on, the start buttons and Ask the dean point the box at the
session they start or find open, and its tab stays behind. With the channel
off there are no tabs, and they bring the session's terminal forward.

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

`opsimath/conversation.js` holds what the Conversation tab shows and the
words it uses, apart from drawing. Check them with node:

    node surfaces/herdr-app/conversation.test.mjs

The panel needs no settings of its own. It writes to the vault only through
`opsi start`, `opsi reply`, `opsi tell`, `opsi today --minutes`, and
`opsi topic hold` and `resume`.
