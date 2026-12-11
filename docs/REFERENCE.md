# Reference

Commands, configuration details, environment variables and manual-session setup
for `opsi`. In commands, arguments and vault files, a study folder is called a
vault, a subject is a `topic`, a lesson is a `node`, a part of a subject is a
`module`, a part project is a `capstone`, a quick check is a `review`, an exam
is a `gate`, a teach-back is `teach`, and a placement check is `diagnostic`.

## Try it without an agent

To inspect a sample vault with no agent CLI or `hc`, clone this repository,
install `opsi` (or run it from the build), and run:

```sh
OPSI_NOW=2026-11-28T09:00:00Z opsi --vault examples/vault map
OPSI_NOW=2026-11-28T09:00:00Z opsi --vault examples/vault today
```

[`examples/vault`](../examples/vault/) has one Rust subject with five days of
evidence and a runnable lab. At `2026-11-28`, `today` prints the notes from the
last session, the next lesson (`rust/r1.4 Structs and ownership`), one exam
ready (`rust/r1.3 Slices`), an optional quick check (1 item, 2 minutes), and
the next lesson coming up (`rust/r2.1 Recoverable errors with Result`).

## Agents and models

`opsi init` asks which agent CLI runs the sessions, and `opsi config` changes
it later. `opsi` knows Claude Code (`claude`), Codex (`codex`), Gemini CLI
(`gemini`), pi (`pi`), OpenCode (`opencode`) and Cursor Agent (`cursor-agent`).
For any other CLI, give its command, with `{message}` where the first message
goes if the CLI takes it through a flag. Passing `--agent` skips the prompt:

```sh
opsi init ~/opsimath --agent claude
```

No model is named by default, so each CLI uses its own default. To pin a model,
pass `--model` with a known agent name, for every role or for one. A different
model for the examiner keeps grading independent.

```sh
opsi config agent claude --model sonnet
opsi config role examiner --agent codex --model gpt-5
opsi config role examiner "claude --model opus"   # a command of your own
opsi config role examiner --default               # back to the shared command
opsi config show                                  # the exact command per role
```

`opsi` adds `--model <model>` for Claude Code, Codex, Gemini CLI, pi and Cursor
Agent. OpenCode's interactive session takes no model flag, so `opsi` refuses
`--model` for it: choose the model in OpenCode's own settings.

`opsi config show --json` gives each role's command, the agent and model it
names, whether the role has a command of its own, and the vault's shared agent.
It also lists the known agents, which are on `PATH`, and which take a model,
and says whether the learner channel is on, how many files of what size a
message may carry, and whether `hc` is present. Outside a vault it gives the
agents and `hc` alone, for a surface setting a vault up.

Builder and scout work without you. With Claude Code they start with
`--permission-mode auto`. With other CLIs they may stop at a permission prompt,
unless `[agent] unattended` in `opsimath.toml` gives them their own command.

## Terminal sessions: with and without hc

With `hc` and `[learner] channel = false` (the default), sessions run in
terminals:

- If the [Herdr app](https://herdr.dev) is installed, each new session opens in
  its own tab and comes to the front. You can also add the optional
  [Herdr sidebar panel](../surfaces/herdr-app/) to show the plan, subjects, and
  conversation beside your terminals.
- Without the Herdr app, `opsi start` prints an `hc attach <name>` line instead
  of opening a tab, and the calling session stays open to pass that line on.

Without `hc`, `opsi init` does not offer to start the dean: run
`cd ~/opsimath && opsi start dean` instead, or open your agent in `~/opsimath`.
`opsi start` prints a first message to paste into a new agent session, plus a
ready-to-run shell command with `OPSI_ROLE` and `OPSI_SESSION` set.

`opsi --skill` prints a manual for agents. Saved as an Agent Skill
([`skills/opsimath/SKILL.md`](../skills/opsimath/SKILL.md)), it lets an agent
set opsimath up when you ask.

## Learner channel

`[learner] channel = true` in `opsimath.toml` has the dean, tutor and examiner
talk to you only through `opsi say` and `opsi ask`, for a surface (such as the
desktop app or the Herdr panel) that shows the conversation instead of their
terminals. The surface sends your answers with `opsi reply`, and anything you
say first with `opsi tell`, each with any files you attach. A session can send
you files too, such as a diagram or a plot, and place each in its words. New
sessions then start in the background (in background tabs if `herdr-app` is
running, or headless under `hc`). A session cannot post again, or grade you,
until you have answered it.

The channel is off by default, and while it is off `say`, `ask`, `reply`,
`tell` and `poke` refuse. Builders and scouts never use it.
`opsi config channel on` turns it on, and `opsi init --channel` does so for a
new vault.

## Commands

```text
opsi --skill                          print the manual for agents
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
opsi topic new <name> [--title T]     create a subject, or retitle one
opsi topic hold <name> [--today | --until DATE]
                                      keep a subject out of your days
opsi topic resume <name>              bring a held subject back
opsi graph lint [topic]               check graph.toml
opsi map [topic]                      progress per subject and state per lesson
opsi brief <topic> [node...] [--json] tutor briefing for a lesson or review,
                                      without exam notes or rubrics
opsi recap [topic] [node...] [--drop] queue, list or drop requested review lessons
opsi today [--minutes N | --hours H | --more N]
                                      the day in order, sized to its minutes (--more:
                                      N from now, on top of those done and those
                                      lessons under way have used), and what is coming
                                      up (next lesson plus exams/projects in 14 days)
opsi week                             this week's slots (fixed profile)
opsi due                              lessons due for review
opsi resources <topic> [node]         sources listed for each lesson
opsi record <topic> <node> <kind> [grade] [--level N] [--assisted]
            [--grader G] [--question TEXT] [--note TEXT] [--json]
opsi check <topic> <node> [--assisted] [--no-record] [--json]
                                      run the lesson's checker; run outside
                                      a session while the lesson's tutor is
                                      open, it records nothing and the tutor
                                      records the check. --json exits 0 on a
                                      pass, 1 on a fail, 2 on an error
opsi lab <topic> <node> [--json]      the lesson's lab: task, worked example,
                                      folder and last check with its output,
                                      and what it waits for, if anything
opsi override <topic> <node> <level> --note TEXT
opsi appeal <topic> <node> [objection]
                                      contest the lesson's latest exam, review or
                                      teach-back, if it did not pass
opsi rule <topic> <node> upheld|regraded|set-aside --reason TEXT
                                      the dean's ruling on that appeal
opsi strike <id-or-name> [--since T] --reason TEXT
                                      the dean strikes one run of a session: its
                                      records stop counting, its notes are taken
                                      back; --since, a time inside the run to
                                      the minute or second, names it when its
                                      id ran more than once
opsi note resume <topic>              replace resume.md from stdin, at most
                                      8 lines (dean, tutor and examiner only)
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
                                      in a vault, write hc templates, so
                                      `hc run opsi-tutor` starts a role by hand
opsi start dean [--dry-run] [--with A]
                                      open the dean, or show it if open
opsi start dean <topic> <node> [--dry-run] [--with A]
                                      the same, for the placement check of
                                      that lesson's part
opsi start tutor <topic> --about <node>... [--dry-run] [--with A]
                                      open a tutor review lesson or recap covering
                                      one or more lessons of the subject
opsi start <role> [topic] [node] [--dry-run] [--with A]
                                      open a session; the examiner's topic is
                                      optional, and a scout's [node] is a module
opsi sessions                         live sessions in this vault
opsi sessions --past [-n N]           recent sessions, closed ones too, with
                                      what each recorded
opsi end                              a builder or scout closes its own session,
                                      once its note is written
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
```

`init`, `config show`, `config channel`, `map`, `brief`, `today`, `due`,
`resources`, `record`, `check`, `lab`, `week`, `log`, `state`, `sessions` (with
`--past` too), `start`, `sessions focus`, `topic hold`, `topic resume`,
`reply`, `tell` and `messages`, except with `--previous`, take `--json`.
`sessions --json` and `sessions focus --json` give a live session's `attach`:
the command, as an array of arguments, that puts a terminal on it, for a
surface whose host cannot show the session.
`--with` starts one session with another agent and changes no settings.
`--vault <dir>`, before or after any command, names the vault and outranks
`OPSI_VAULT`.

## Environment variables

```text
OPSI_VAULT    the vault, unless --vault names one; otherwise the nearest
              opsimath.toml upward
OPSI_ROLE     the role on records, in a session opsi did not start
OPSI_SESSION  the session on records, in a session opsi did not start;
              otherwise the host's id for it, else "manual". In a session
              opsi started, both are refused unless they match it
OPSI_NOW      an RFC 3339 time to use as now, for tests and demos
```
