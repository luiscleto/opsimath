<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/img/logo/mark-dark.svg">
    <img src="docs/img/logo/mark-light.svg" width="96" alt="">
  </picture>
</p>

# opsimath

AI made execution fast, but neural implants aren't here to speed up
understanding yet.

Until then, opsimath gives you what used to take a household of private
tutors. AI agents take on several roles: they chat with you to chart your
curriculum, then teach it and examine your progress. You learn a subject
properly, the tool keeps it organized, and your AI subscriptions drive the
work.

The teaching method builds on Jane Street's
[socratic-tutor skill](https://github.com/janestreet/agent_skills): the tutor
asks before it tells, and you do the work.

![opsi map: levels per lesson in a Rust subject, with a review due, an exam ready and the next lesson](docs/img/map.png)

## Prerequisites

- A [Rust toolchain](https://rustup.rs) (1.91 or newer), to install `opsi`
- One agent CLI you are logged in to, such as [Claude Code](https://claude.com/claude-code) or [Codex](https://github.com/openai/codex)
- [herdr-core](https://github.com/herdrdev/herdr-core) (`hc`), needed to start
  sessions for you, and for the desktop app, the Herdr panel and the learner
  channel. Without it you start each session yourself, with a command `opsi`
  prints.
- Optional: the [Herdr app](https://herdr.dev), which shows each session in its own tab

## Install

    cargo install --locked --git https://github.com/luiscleto/opsimath

## Try it first

To inspect a small vault with no agent CLI or `hc`, clone this repository and
run:

    OPSI_NOW=2026-11-12T09:00:00Z opsi --vault examples/vault map
    OPSI_NOW=2026-11-12T09:00:00Z opsi --vault examples/vault today

[`examples/vault`](examples/vault/) has one Rust subject with five days of
evidence and a runnable lab.

## Start

    opsi init ~/learning

Pick the agent CLI that runs your sessions, and say yes when it offers to start
the dean. Then tell the dean what you want to learn.

Without `hc`, `opsi init` does not offer to start the dean: run
`cd ~/learning && opsi start dean` instead, or open your agent in `~/learning`.

The dean asks about your goal and background, has a scout draft the lessons,
and runs a short placement check. From then on each session teaches or
tests one thing, keeps notes, and opens the next one when you reply. You only
talk: you never type an `opsi` command or close a session.

Without the Herdr app, `opsi` prints an `hc attach` line for each new session
instead of opening a tab.

## What a day looks like

![opsi today: notes from the last session, one review due, one exam ready and the next lesson](docs/img/today.png)

*`opsi` plans each day from your evidence: reviews and exams first, then a
lesson from each subject in turn, as many as fit the time you have. Sessions
work through this list as you reply.*

## How it works

![Surfaces talk to the opsi engine, which keeps the vault and starts agent sessions through one session host interface](docs/img/layers.svg)

You talk to agent sessions, and they report what you did to `opsi`. The engine
keeps the vault, a folder of plain files, and derives levels and review dates
from its log. It starts and closes sessions through one session host interface,
which herdr-core implements today. The surfaces today are the terminal, where
`opsi` prints plain text, an optional [herdr-app panel](surfaces/herdr-app/),
and a [desktop app](docs/APP.md) ([build from source](docs/APP.md#build-from-source)).
Parts marked later do not exist yet.

- Agents teach and examine. The engine decides what the evidence adds up to.
- A level comes from logged evidence by fixed rules. No agent can set one.
- Only unassisted work counts, and level 4 needs an exam on a later day.
- A test rules on answers where one exists. Otherwise a fresh examiner does.
- You can appeal a result that did not pass, and the dean rules it upheld,
  regraded or set aside. The dean can also strike a session's work from the
  record. Each is a new log line, and no graded line is rewritten.
- Reviews are spaced with FSRS and sized to the time you have today.

[How opsimath works](docs/DESIGN.md) gives the rules and the reasons for them.
[Privacy](docs/PRIVACY.md) says what stays on your machine and what leaves it.

## Agents and models

`opsi init` asks which agent CLI runs the sessions, and `opsi config` changes
it later. opsi knows Claude Code (`claude`), Codex (`codex`), Gemini CLI
(`gemini`), pi (`pi`), OpenCode (`opencode`) and Cursor Agent (`cursor-agent`).
For any other CLI, give its command, with `{message}` where the first message
goes if the CLI takes it through a flag. `opsi init <dir> --agent <name>` asks
nothing.

No model is named, so each CLI uses its own default. To pin one, give the
agent with `--model`, for every role or for one. A different model for the
examiner keeps grading independent.

    opsi config agent claude --model sonnet
    opsi config role examiner --agent codex --model gpt-5
    opsi config role examiner "claude --model opus"   # a command of your own
    opsi config role examiner --default     # back to the shared command
    opsi config show                        # the exact command per role

opsi adds `--model <model>` for Claude Code, Codex, Gemini CLI, pi and Cursor
Agent. OpenCode's interactive session takes no model flag, so opsi refuses
`--model` for it: choose the model in OpenCode's own settings.

`opsi config show --json` gives each role's command, the agent and model it
names, and whether the role has a command of its own, and the vault's shared
agent on its own. It also lists the known
agents, which are on PATH, and which take a model, and says whether the
learner channel is on, how many files of what size a message may carry, and
whether `hc` is present. Outside a vault it gives
the agents and `hc` alone, for a surface setting a vault up.

Builder and scout work without you. With Claude Code they start with
`--permission-mode auto`. With other CLIs they may stop at a permission prompt,
unless `[agent] unattended` in `opsimath.toml` gives them their own command.

Without `hc`, `opsi start` prints a first message to paste into a new agent
session. `opsi --skill` prints a manual for agents. Saved as an Agent Skill
([`skills/opsimath/SKILL.md`](skills/opsimath/SKILL.md)), it lets an agent set
opsimath up when you ask.

## Commands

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
    opsi map [topic]                      levels per lesson
    opsi today [--minutes N | --hours H | --more N]
                                          the day in order, sized to its minutes (--more:
                                          N from now, on top of those done and those
                                          lessons under way have used), and the next 14 days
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
    opsi start dean [--dry-run]           open the dean, or show it if open
    opsi start dean <topic> <node> [--dry-run]
                                          the same, for the placement check of
                                          that lesson's part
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

In the arguments, a topic is a subject, a node is a lesson and a module is a
part of a subject; the kinds `gate`, `teach` and `diagnostic` are an exam, a
teach-back and a placement check.
`init`, `config show`, `config channel`, `map`, `today`, `due`, `resources`,
`record`, `check`, `lab`, `week`, `log`, `state`, `sessions`, `start`, `sessions focus`, `topic hold`, `topic resume`, `reply`, `tell` and
`messages`, except with `--previous`, take `--json`.
`sessions --json` and `sessions focus --json` give a live session's `attach`:
the command, as an array of arguments, that puts a terminal on it, for a
surface whose host cannot show the session.
`--with` starts one session with another agent and changes no settings.
`--vault <dir>`, before or after any command, names the vault and outranks
`OPSI_VAULT`.

`[learner] channel = true` in `opsimath.toml` has the dean, tutor and examiner
talk to you only through `opsi say` and `opsi ask`, for a surface that shows
the conversation instead of their terminals. The surface sends your answers
with `opsi reply`, and anything you say first with `opsi tell`, each with any
files you attach. A session can send you files too, such as a diagram or a
plot, and place each in its words. New sessions
then open their tabs in the background. A session then cannot post again, or
grade you, until you have answered it. It is off by default, and then `say`,
`ask`, `reply`, `tell` and `poke` refuse. Builders and scouts never use it.
`opsi config channel on` turns it on, and `opsi init --channel` does so for a
new vault.

## Environment variables

    OPSI_VAULT    the vault, unless --vault names one; otherwise the nearest
                  opsimath.toml upward
    OPSI_ROLE     the role on records, in a session opsi did not start
    OPSI_SESSION  the session on records, in a session opsi did not start;
                  otherwise the host's id for it, else "manual". In a session
                  opsi started, both are refused unless they match it
    OPSI_NOW      an RFC 3339 time to use as now, for tests and demos

## Roadmap

- Today: plain-text output in a terminal, sessions run by herdr-core, a
  herdr-app panel that shows the plan and the map and, with the channel on,
  the conversation with a reply box, and [a desktop app](docs/APP.md) built
  from this repository. The app shows every conversation in one thread, gives
  exams a room of their own, and leaves running the agents to the session
  host.
- Later: Rex as a second session host, and installers for the app, for
  learners who never open a terminal.

## Licence

Licensed under either of [Apache License 2.0](LICENSE-APACHE) or
[MIT](LICENSE-MIT), at your option. The tutor and examiner prompts adapt Jane
Street's [socratic-tutor skill](https://github.com/janestreet/agent_skills)
(MIT). An unmodified copy with its licence is in
[`third_party/socratic-tutor/`](third_party/socratic-tutor/).
The herdr-app panel bundles [Prism](https://prismjs.com) (MIT) to highlight
code. Its licence is in [`third_party/prism/`](third_party/prism/).
The desktop app in [`app/`](app/) bundles three fonts under the SIL Open Font
License 1.1: [Source Serif 4](https://github.com/adobe-fonts/source-serif),
[Geist](https://github.com/vercel/geist-font) and
[JetBrains Mono](https://github.com/JetBrains/JetBrainsMono). Each font and its
licence is in [`third_party/source-serif-4/`](third_party/source-serif-4/),
[`third_party/geist/`](third_party/geist/) and
[`third_party/jetbrains-mono/`](third_party/jetbrains-mono/).
It draws formulas with [RaTeX](https://crates.io/crates/ratex-render) (MIT),
which embeds the [KaTeX](https://katex.org) fonts under the SIL Open Font
License 1.1. Their licence is in
[`third_party/katex-fonts/`](third_party/katex-fonts/).
