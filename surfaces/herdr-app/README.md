# opsimath panel for Herdr

A [Herdr app](https://herdr.dev) mod that is the learner's desk: what to do
next, who is around, and how to ask for help. It runs `opsi today`, `map`,
`sessions`, `resources` and `messages` with `--json` in the vault and draws
what they return. It refreshes when the vault changes and once a minute. It
uses the learner's words, not opsi's: a lesson, not a node; a subject, not a
topic; an exam, not a gate.

From the top:

- **Next** is one card for the one thing to do now. Reviews come first, as a
  review session with its minutes and a Start review button. Otherwise it is
  the next lesson of the most recent subject, with what to read first and a
  Start lesson button, or a placement check that starts the dean. When a
  session for that work is open, the button shows it instead. When the daily
  limit of new lessons is reached, the card says so and has no button.
- **Also ready** lists exams and teach-backs by lesson, with one button that
  starts the examiner. It is not shown when nothing is ready.
- **Subjects** has one row per subject with its progress and next lesson.
  A row opens to that subject's next lesson, every lesson with a bar for its
  level, and the notes the last session left.
- **Who is here** lists the open dean, tutor and examiner sessions with a Show
  button each. Sessions preparing material are counted in one line.
- **Lost, or want to change the plan?** stays at the bottom with Ask the
  dean, which starts the dean or shows the one that is open.

The buttons run `opsi start`, which shows work that is already open instead of
starting it again. If it fails, opsi's reason shows under the button. Rows
start collapsed, and the panel remembers which ones the learner opened.

When the vault has `[learner] channel = true` and a dean, tutor or examiner is
open, the panel opens with the conversation: what the sessions said and asked
through `opsi say` and `opsi ask`, and what the learner wrote, oldest first. A
line marks each change of session. Text is shown as plain text. Fenced code,
code indented by four spaces, and backtick spans use the terminal font. The
learner's messages show as typed.

Under the messages, a state line says whether the session is waiting, working,
asked a question, or blocked on a prompt in its terminal, which has a Show
terminal button. The box below it says who it writes to, such as "To the
tutor". When several sessions are open, a row of names switches between them.
An open question is answered with `opsi reply`; anything else goes through
`opsi tell`. Enter sends and Shift+Enter starts a new line. A message waits up
to 30 seconds for a working session. If opsi refuses it, the text stays in the
box with opsi's reason. If opsi gives no answer, the panel reads the
conversation to see whether the text arrived, and otherwise says it could not
confirm it. New messages appear within about a second.

With the channel on, the start buttons and Ask the dean point the box at the
session they start or find open, and its tab stays behind. With the channel
off, they bring its terminal forward. With nobody open, the last conversation
is one collapsed row at the bottom.

<img src="panel.png" alt="The panel: the next lesson with its reading, exams and teach-backs ready, one subject, and Ask the dean" width="304"> <img src="conversation.png" alt="The panel with the channel on: a tutor's question with a code block, the box that writes to the tutor, and the next lesson below" width="304">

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

The panel needs no settings of its own. It writes to the vault only through
`opsi start`, `opsi reply` and `opsi tell`.
