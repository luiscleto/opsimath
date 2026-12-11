---
name: opsimath
description: Set up and run opsimath, a local tool in which LLM agents tutor and examine a person in a subject over weeks while the `opsi` command tracks their progress from logged evidence. Use when someone wants to learn a subject properly over time with tracked progress, or mentions opsimath, `opsi`, or an opsimath vault.
---

# opsimath: learn a subject with agents, tracked by evidence

opsimath helps a person learn a subject over days and weeks. The
`opsi` command keeps their state in a folder of plain files, the vault: a
prerequisite graph per topic, an append-only log of evidence, and levels and
review dates derived from that log. Agents in fixed roles teach, examine,
write labs and vet sources, and report what happened through `opsi`.

This manual uses the engine's words, as do commands, their arguments and
JSON. The person reads others in `opsi`'s text output and should hear them from
you: a topic is a subject, a node a lesson, a module a part of a subject, a
capstone a part project, a review check a quick check, a gate an exam, a teach
check a teach-back, a diagnostic a placement check, the focus next, stale
fading or faded, provisional "placed, unconfirmed", retrievability recall, and
levels 0–5 as "not started", "in progress", "worked through", "confirmed", and
"can teach it".

Suggest it when someone wants to learn a subject properly over time, such as
"help me learn Rust properly". It is not for a one-off question, a quick
explanation or a task to get done: answer those directly.

## Check and install

`opsi --version` tells if opsimath is installed. If not, ask the person before
installing anything. It needs a Rust toolchain (1.91 or newer), which `cargo --version` shows.

```sh
cargo install --locked --git https://github.com/luiscleto/opsimath
cargo install --locked --path .  # instead, from a checkout of the repository
```

herdr-core (`hc`) and herdr-app are optional and give each session its own tab.
Without `hc`, `opsi start` prints a first message to paste into a new agent
session. If a tool is missing, tell the person its exact install command
instead of working around it.

## Set up from scratch

1. Ask the person where the vault should live, such as `~/learning`, and
   which agent CLI should run the sessions: `claude`, `codex`, `gemini`, `pi`,
   `opencode`, `cursor-agent`, or a command.
   `opsi config show` run outside a vault lists the known agents and which
   are on PATH. Then run `opsi init <dir> --agent <name>`. It writes
   `opsimath.toml`, `AGENTS.md`, `CLAUDE.md` and `.gitignore`, and asks
   nothing. A folder that is a vault already keeps its files. `opsi config
   show` prints the command each role starts with. No model is named, so the
   CLI's default applies; `--model <model>` names one for every agent but
   OpenCode, whose interactive session takes no model flag. `--channel` turns
   the learner channel on, for a person who will use a surface instead of the
   sessions' terminals.
2. Then do one of these:
   - Become the dean in place: `cd <dir>`, run `opsi role claim dean`, then
     `opsi role show dean`, and follow that prompt exactly. Outside hc,
     `claim` prints an environment prefix to put before every `opsi` command.
   - Open a separate dean: add `--start` to `opsi init`, or run
     `opsi start dean` inside the vault. It opens a tab titled `Dean`, or
     prints an `hc attach` line. Tell the person where to find it.
3. The dean plans the topic by chat. It asks what the person wants to learn,
   creates the topic, interviews them for `brief.md`, has a scout draft the
   graph, runs a short diagnostic, and opens the first tutor or examiner.
   The person only talks and never types a command: each session keeps the
   vault current, decides when it is done, and opens the next one.

## Work in an existing vault

`opsi` uses the vault `--vault <dir>` names, else the one in `OPSI_VAULT`, else
the nearest `opsimath.toml` upward.

1. Read the vault's `AGENTS.md`. It says how to pick your role.
2. `opsi role show <role>` is the manual for that role. Follow it exactly.
   The dean plans and opens sessions, a tutor teaches one node, an examiner
   runs reviews and gates, a builder writes labs, and a scout vets sources.

3. Read the state before you say anything about progress:

```sh
opsi today              # the day in order: lesson or part project first, recaps, exams, optional quick check, and what comes up
opsi map [topic]        # progress per subject and state per lesson
opsi brief <topic> [node...]  # one read-only tutor briefing with exam isolation
opsi recap [topic] [node...]  # queue, list or drop requested review lessons
opsi sessions           # live agent sessions in this vault
opsi log [topic]        # recent evidence
```

Levels run from 0 to 5. A lesson gives 1 and a passed practice item 2. Three
tasks each passed unassisted the first time they were answered give 3, one
after another or with one miss or assisted answer between them; a part project
(`capstone = true`) reaches 3 on one unassisted pass of its check (or one
unassisted `practice` pass where it has no `check_cmd`). A gate (or capstone
walkthrough, which also confirms the part's lessons it covers at 0.5 or more)
passed on a later day gives 4. Level 5 needs level 4, a passed teach check,
and a review held 30 or more days later. Demonstrated levels never drop on a
miss: a missed review or exam keeps the level, marks the lesson `faded`, and
schedules a short recap (or absorbs it into the next lesson's warm-up). Only
unconfirmed placements drop by one on their first miss. Practice is told apart
by its `--question` text and a node's lab counts once, so a rerun gives
feedback but adds nothing.

## Rules for every agent

- Levels come only from logged evidence, by fixed rules. No agent sets one.
  `opsi override` belongs to the learner, with a note saying why.
- A learner who disputes an exam, review or teach-back grade appeals it: the
  dean, a tutor or an examiner files their objection with `opsi appeal`, and
  only the dean rules with `opsi rule`, never the session that gave the grade.
  A ruling is upheld (the grade stands), regraded (it counts as passed) or
  set-aside (it counts for nothing). It is a new log line; the log is never
  rewritten. Until the ruling, the lesson is out of the day.
- The dean can strike a session that recorded work the learner never did:
  `opsi strike` adds a line to each subject's log it wrote to, and replay then
  ignores what it recorded, from its start to its close. A host reuses
  session ids, so a strike takes one run of an id, never an earlier or later
  session with the same id. opsi also takes back the misconceptions and
  session notes it wrote, puts back the resume note it replaced, and marks its
  messages struck.
- Never edit `log.jsonl` or anything in `.opsimath/` by hand. The engine
  derives levels from the log, so a hand edit corrupts the learner's record.
- Evidence goes in only through `opsi record`, `opsi check`, `opsi appeal`,
  `opsi rule` and `opsi strike`. If `opsi` refuses a record, it says why. Act
  on the reason instead of working around it.
- With the learner channel on, a session that asked waits: while its question
  is open, opsi refuses its next post and any grade, placement, appeal or
  misconception note. Each grade rests on one message from the learner (except
  a tutor's warm-up cold checks on distinct foundations, which may share the
  warm-up reply before teaching starts), so ask one graded question at a time
  and record its grade before the next. A `lesson` record on a card-bearing
  node also waits for a learner reply. Never write or grade an answer the
  learner did not send.
- A reply or tell may carry files: `--attach <path>`, once per file, up to
  `max_attachments` files of `max_attachment_mb` MB each, set under
  `[learner]`. opsi copies them to `.opsimath/attachments/<message id>/`. The
  session gets a head that counts them, such as
  `[m4; message m7 has 2 files]`, one `[attachment] <path> (<type>, <size>)`
  line per file, then the learner's words. A file attached to an answer is
  part of that answer.
- `opsi say` and `opsi ask` take `--attach <path>` too, under the same limits,
  for a PNG, JPEG, GIF or WebP picture up to 4096 pixels on a side, audio,
  video or a PDF, with an extension of its type and a name of only ASCII
  letters, digits, `.`, `-` and `_`. opsi refuses SVG. A picture rendered at
  twice or three times its size is named `<name>@2x.png` or `<name>@3x.png`,
  and `opsi messages --json` gives each picture's `width`, `height` and
  `scale`. A line of its own `![caption](name)` places the file named `name`
  there. opsi refuses files without words, a line that places a file not
  attached or one placed twice, and two attached files of one name.
- In what a session says or asks, a formula is `$…$` inside a sentence, or a
  block between two `$$` lines or in a fence tagged `math`; a callout is a
  quote starting `> [!note]`, `> [!tip]` or `> [!warning]`; and a fence
  tagged `hint` shows closed until the learner opens it. Hints are for
  lessons only, since a grade cannot show whether one was opened. A session
  renders a picture itself and attaches it: `opsi role show drawing` says
  how, and a topic taught with pictures lists the commands that work under
  `## Drawing` in its `brief.md`, written by the scout that drafted it.
- Inside a session opsi started, opsi knows who is speaking; `OPSI_ROLE` and
  `OPSI_SESSION` are for sessions it did not start, and it refuses them when
  they differ.
- Never write the learner's solutions. Evidence counts only if the work is
  theirs. Scaffolds, tests, checkers and criticism are fine.
- The session that taught a node does not examine it. Exams (`gate`),
  teach-backs (`teach`) and quick checks (`review`) come from an examiner in a
  separate session. A tutor may record cold `review good|again` checks (as
  grader `tutor`, never on unconfirmed placements, before teaching starts): up
  to three one-hop foundations in a lesson warm-up, a cold `review good` on its
  own lesson already at level 3 or above, or cold checks in a review lesson.
- Each role records only its own kinds: the dean diagnostics; a tutor lessons,
  practice, labs and cold reviews (only for the lesson or subject opsi opened
  it for); an examiner reviews (`good` or `again` only), gates and teach
  checks. Builders and scouts record nothing. Only `opsi check` records a
  `machine` grade.
- While a tutor for a lesson is open, only it records unassisted practice and
  labs there: only the tutor knows whether it helped. A check the learner runs
  outside any session records nothing, and `opsi record` refuses such a record
  by hand. The tutor reads the check's verdict and output with
  `opsi lab <topic> <node>` and records the lab by running `opsi check`
  itself, with `--assisted` if it helped.
- `resume.md`, `misconceptions.md` and the notes in `sessions/` change only
  through `opsi note` (with the text on stdin for `resume` and `session`, and
  as arguments for `misconception`). Never edit them directly: file edits
  clutter the learner's view, and `opsi` keeps the format `today` reads.
  The resume note belongs to the dean, tutor and examiner, who talk to the
  learner. Each session's note is its own file, named after the session.

## Commands

    opsi --skill                          print this manual
    opsi init [dir] [--start] [--agent A [--model M]] [--channel] [--json]
                                          create a vault, offer to open the dean;
                                          an existing vault is kept and reported
    opsi config                           choose the agent CLIs, step by step
    opsi config show [--json]             the command each role starts with, the
                                          channel and hc; outside a vault, the agents
    opsi config agent <name-or-command> [--model M]
                                          set the agent for every role
    opsi config role <role> <command> | --agent A [--model M] | --default
                                          a role's own command, or remove it
    opsi config channel [on|off] [--json] turn the learner channel on or off, or say
                                          which it is
    opsi topic new <name> [--title T]     create a topic folder, or retitle one
    opsi topic hold <name> [--today | --until DATE]
                                          keep a topic out of the day until DATE, or until resumed
    opsi topic resume <name>              end a topic's hold
    opsi graph lint [topic]               check graph.toml
    opsi map [topic]                      progress per subject and state per lesson
    opsi brief <topic> [node...] [--json] read-only tutor briefing with exam isolation
    opsi recap [topic] [node...] [--drop] queue, list or drop requested review lessons
    opsi today [--minutes N | --hours H | --more N]
                                          the day in order, sized to the minutes given
                                          for it, and what opens in the next 14 days;
                                          --more adds N minutes from now to those done
                                          and those lessons under way have used
    opsi week                             this week's slots (fixed profile)
    opsi due                              nodes due for review
    opsi resources <topic> [node]         sources listed for each node
    opsi record <topic> <node> <kind> [grade] [--level N] [--assisted]
                [--grader G] [--question TEXT] [--note TEXT] [--json]
    opsi check <topic> <node> [--assisted] [--no-record] [--json]
                                          run the node's checker; run outside
                                          a session while the node's tutor is
                                          open, it records nothing and the tutor
                                          records the check. --json exits 0 on a
                                          pass, 1 on a fail, 2 on an error
    opsi lab <topic> <node> [--json]      the node's lab: task, worked example,
                                          folder and last check with its output,
                                          and what it waits for, if anything
    opsi override <topic> <node> <level> --note TEXT
    opsi appeal <topic> <node> [objection]
                                          contest the lesson's latest exam, review or
                                          teach-back grade, in the learner's words
    opsi rule <topic> <node> upheld|regraded|set-aside --reason TEXT
                                          the dean's ruling on the open appeal
    opsi strike <id-or-name> [--since T] --reason TEXT
                                          the dean makes one session's work count
                                          for nothing, by a new log line; --since,
                                          a time inside the run, names it when an id
                                          ran more than once
    opsi note resume <topic>              replace resume.md from stdin, at most 8 lines
                                          (dean, tutor and examiner only)
    opsi note session <topic> [--name N]  write this session's note from stdin
    opsi note misconception <topic> <node> <words>
                                          append the learner's words
    opsi log [topic] [-n N]               recent evidence
    opsi state                            write .opsimath/state.json
    opsi role list | show <role>          role prompts
    opsi role show drawing                how a session renders a picture to attach
    opsi role claim dean                  make this session the dean
    opsi role release                     stop being the dean; the terminal stays
    opsi roles install [--dry-run] [--overwrite]
                                          write hc templates for the roles, from
                                          inside a vault
    opsi start dean [--dry-run]           open the dean, or show it if open
    opsi start dean <topic> <node> [--dry-run]
                                          the same, for the placement check of
                                          that lesson's part
    opsi start tutor <topic> --about <node>... [--dry-run] [--with A]
                                          a tutor review lesson or recap covering one
                                          or more lessons of the subject
    opsi start <role> [topic] [node] [--dry-run] [--with A]
                                          a tutor or builder for a node, a scout for
                                          a module; the vault's one examiner takes
                                          the topic optionally
    opsi sessions                         live sessions in this vault
    opsi sessions --past [-n N]           recent sessions, closed ones too, with
                                          what each recorded
    opsi end                              a builder or scout ends its own session,
                                          once its session note is written
    opsi sessions focus <id-or-name>      show a session and focus its pane
    opsi say [text] [--results] [--attach PATH]...
                                          tell the learner something, from a session;
                                          --results: an examiner's feedback, which
                                          ends its exam
    opsi ask [text] [--attach PATH]...    ask the learner, from a session
    opsi reply <ask> [text] [--attach PATH]... [--wait S]
                                          deliver the learner's answer to the asker,
                                          with files copied into the vault
    opsi tell <id-or-name> [text] [--attach PATH]... [--wait S] [--run TIME]
                                          deliver what the learner says unasked
                                          (--run: only to the run begun at TIME)
    opsi messages [--session ID] [--after ID]
                                          what sessions said and asked, and replies
    opsi messages --previous [N] [--all]  from a dean or tutor: the last 30 messages
                                          of the earlier session it takes over from;
                                          N goes further back
    opsi poke <id-or-name>                remind an idle session to say or ask

`init`, `config show`, `config channel`, `map`, `brief`, `today`, `due`,
`resources`, `record`, `check`, `lab`, `week`, `log`, `state`, `sessions`
(with `--past` too), `start`, `sessions focus`, `topic hold`, `topic resume`,
`reply`, `tell` and `messages`, except with `--previous`, take `--json`.
`sessions --json` and `sessions focus --json` give a live session's `attach`:
the command, as an array of arguments, that puts a terminal on it, for a
surface whose host cannot show the session.
`--with` starts one session with another agent and changes no settings.
`say`, `ask`, `reply`, `tell` and `poke` work only with `[learner] channel = true`,
and only for the dean, tutors and examiners.
`--vault <dir>`, before or after any command, names the vault and outranks
`OPSI_VAULT`.
