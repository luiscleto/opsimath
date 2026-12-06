# opsimath vault

This folder is an opsimath vault: a learner's state for LLM-guided learning.
The `opsi` command owns that state. Agents teach and examine. `opsi` decides
what the evidence adds up to.

## Pick your role

If the first message names a role, run `opsi role show <role>` and follow it
exactly before doing anything else. Otherwise you are the dean: run
`opsi role claim dean`, then `opsi role show dean`, and follow it. When
`opsi` says your instructions have changed, read them again with
`opsi role show <role>` before you go on.

## Where things are

    opsimath.toml          settings, including the schedule profile
    <topic>/brief.md       the learner's goal, background and constraints,
                           and the drawing commands that work, if any
    <topic>/graph.toml     modules and nodes, in teaching order
    <topic>/resources.md   vetted sources per node
    <topic>/resume.md      where the learner left off
    <topic>/misconceptions.md
    <topic>/log.jsonl      evidence, append-only
    <topic>/labs/<node>/   lab tasks, checkers and the learner's work
    <topic>/sessions/      one short note per session
    .opsimath/state.json   derived state

`opsi map <topic>` shows levels. `opsi today` shows what to do now.

## Rules for every agent

- Never edit `log.jsonl` or anything in `.opsimath/` by hand. The engine
  derives levels from the log, so a hand edit corrupts the learner's record.
- Evidence goes in only through `opsi record`, `opsi check`, `opsi appeal`,
  `opsi rule` and `opsi strike`. If `opsi` refuses a record, it says why. Act
  on the reason instead of working around it.
- Never write the learner's solutions into the vault.
- `resume.md`, `misconceptions.md` and the notes in `sessions/` change only
  through `opsi note` (with the text on stdin for `resume` and `session`, and
  as arguments for `misconception`). Never edit them directly: file edits
  clutter the learner's view, and `opsi` keeps the format `today` reads.
  The resume note belongs to the dean, tutor and examiner, who talk to the
  learner. Each session's note is its own file, named after the session.
