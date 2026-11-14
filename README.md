# opsimath

A local tool for learning a technical subject with LLM agents as tutor and
examiner. The `opsi` binary keeps the learner's state in plain files: a
prerequisite graph per topic, an append-only log of evidence, and the levels
and review dates derived from it.

## The idea

- Agents teach and examine. The engine decides what the evidence adds up to.
- A level comes from logged evidence by fixed rules. No agent can set one.
- Only unassisted work counts, and level 4 needs a gate on a later day.
- A test rules on answers where one exists. Otherwise a fresh examiner does.
- Reviews are spaced with FSRS and sized to the time you have today.

![Learner, agent roles, the opsi engine and the files each one reads and writes](docs/img/architecture.svg)

*Agents talk to the learner and report evidence to `opsi`.*

[How opsimath works](docs/DESIGN.md) explains the rules and the reasons for them.

## Install

    cargo install --path .

Sessions run through herdr-core (`hc`), each in its own herdr-app tab. Outside
herdr-app you get an `hc attach <name>` line, and without `hc` a first message
to paste into any agent.

`opsi --skill` prints the manual for agents. Save it as an Agent Skill
([`skills/opsimath/SKILL.md`](skills/opsimath/SKILL.md)), and an agent can set
opsimath up when you ask it to.

## A first session

    opsi init ~/learning          # a vault: opsimath.toml, AGENTS.md, CLAUDE.md

Answer yes when it offers to start the dean, and setup is done. The dean asks
what you want to learn, creates the topic, interviews you for `brief.md`, has a
scout draft the graph, runs a short diagnostic, and opens the first tutor or
examiner session.

After that you only talk. Each session keeps the vault current, so you can
stop at any point, and decides for itself when it is finished. Your next
message then opens what comes next in a new tab. Sessions bring the dean back
when you want to plan or change the course.

## Commands

    opsi --skill                          print the manual for agents
    opsi init [dir] [--start]             create a vault, offer to open the dean
    opsi topic new <name>                 create a topic folder
    opsi graph lint [topic]               check graph.toml
    opsi map [topic]                      levels per node
    opsi today [--minutes N | --hours H]  what to do now
    opsi week                             this week's slots (fixed profile)
    opsi due                              nodes due for review
    opsi record <topic> <node> <kind> [grade] [--level N] [--assisted]
                [--grader G] [--question TEXT] [--note TEXT]
    opsi check <topic> <node> [--assisted] [--no-record]
                                          run the node's checker
    opsi override <topic> <node> <level> --note TEXT
    opsi log [topic] [-n N]               recent evidence
    opsi state                            write .opsimath/state.json
    opsi role list | show <role>          role prompts
    opsi role claim dean                  make this session the dean
    opsi roles install [--dry-run] [--overwrite]
                                          write hc templates for the roles
    opsi start dean [--dry-run]           open the dean, or show it if open
    opsi start <role> <topic> [node] [--dry-run]
    opsi sessions                         live sessions in this vault

`map`, `today`, `due`, `week`, `state` and `sessions` take `--json`.

## Status

Early. One person uses it, and the rules and file formats still change.

## Licence

Licensed under either of [Apache License 2.0](LICENSE-APACHE) or
[MIT](LICENSE-MIT), at your option.

## Credit

The tutor and examiner prompts adapt Jane Street's
[socratic-tutor skill](https://github.com/janestreet/agent_skills), MIT
licensed. An unmodified copy with its licence is in
[`third_party/socratic-tutor/`](third_party/socratic-tutor/).
