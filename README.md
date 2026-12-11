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
tutors. AI agents take separate roles: they chart your curriculum by chat,
teach each lesson, and examine your progress. You learn a subject properly,
the tool keeps it organized, and your AI subscriptions drive the work.

![The opsimath desktop app Home screen showing the study plan, where you left off, subjects and a message box to plan or add subjects.](docs/img/app/home.png)

- **A curriculum built by chat.** Say what you want to learn; opsimath charts the lessons, vets reading sources and builds hands-on labs.
- **Lessons that warm up and repair.** Each sitting checks what the lesson builds on, repairs what faded in place, and moves into new material.
- **Part projects and an independent examiner.** Each part ends with a small project you talk through with a separate examiner in a fresh session.
- **No review backlog.** Nothing queues up when you miss days; onward work refreshes earlier ideas, an optional quick check appears at most once a week, and you can ask for a review lesson on anything.
- **Plain files, your own subscriptions.** Everything lives as readable files in one folder on your machine, driven by the AI agent CLI you already use.

## Getting started

You need:

- A [Rust toolchain](https://rustup.rs) (1.91 or newer)
- One agent CLI you are logged in to, such as [Claude Code](https://claude.com/claude-code) or [Codex](https://github.com/openai/codex)
- A session host that starts and manages agent sessions: [herdr-core](https://github.com/herdrdev/herdr-core) (`hc`)

Install the command-line engine, `opsi`:

```sh
cargo install --locked --git https://github.com/luiscleto/opsimath
```

Create your study folder and start the planner session (the dean):

```sh
opsi init ~/learning
```

Pick your agent CLI when prompted, accept the defaults, and say yes to start
the dean. Switch to the `Dean` tab or run the `hc attach` line it prints.

Tell the dean what you want to learn. It asks about your goal and background,
drafts the lessons, runs a short placement check, and opens your first lesson.
From then on, each session hands off to the next as you reply: you never type
an `opsi` command or close a session.

## What a sitting looks like

You open opsimath to your next lesson. A tutor begins with a short cold warm-up
on what the lesson builds on, repairs anything that faded, and moves into new
material. The teaching builds on Jane Street's
[socratic-tutor skill](https://github.com/janestreet/agent_skills): the tutor
asks before it tells, and you do the work, including hands-on labs checked by
automated tests.

![A lesson in the desktop app showing compiler output, a tutor question, the reply box, and the lab and reading drawer.](docs/img/app/lab.png)

When you finish the lessons of a part, you build a small project and talk it
through with an independent examiner in a fresh session to confirm the part.
Lessons are not started, in progress, worked through or confirmed, and never
lose standing on a miss.

![The exam room in the desktop app showing a coding question, an answer box, and a separate box to clarify the question.](docs/img/app/exam.png)

## Desktop app and Herdr panel

By default, sessions run in your terminal through `hc`. Two graphical surfaces
sit over the same study folder and `opsi` engine:

- A standalone window with Home, one conversation thread, a lab drawer and an exam room: the [desktop app](docs/APP.md) ([build from source](docs/APP.md#build-from-source), Rust 1.92+).
- A sidebar mod for the [Herdr app](https://herdr.dev) showing the plan, subjects and conversation beside your terminals: the [Herdr panel](surfaces/herdr-app/).

## Agents and models

`opsi` works with Claude Code (`claude`), Codex (`codex`), Gemini CLI
(`gemini`), pi (`pi`), OpenCode (`opencode`) and Cursor Agent (`cursor-agent`),
using each CLI's own default model. Change agents or pin a model at any time
inside your study folder:

```sh
opsi config agent claude --model sonnet
opsi config role examiner --agent codex --model gpt-5
opsi config show
```

Using a different model for the examiner keeps grading independent from
teaching. For custom CLIs, running without `hc`, trying the example folder,
commands and environment variables, see [docs/REFERENCE.md](docs/REFERENCE.md).

## How it works

You talk to agent sessions, and they report what you did to `opsi`. The engine
stores everything in a folder of plain files — the curriculum graph, notes,
labs and an append-only log of evidence — and derives every lesson's state by
fixed rules. Agents teach and examine, never assign standing; an automated
checker rules where one exists, and a fresh examiner does otherwise. See
[docs/DESIGN.md](docs/DESIGN.md) for the rules and the reasons behind them.

## Privacy

opsimath is local software with no telemetry, analytics or network calls of its
own. Every file in your study folder is readable by the AI agent CLIs you
configure, so anything you put or attach there goes to your AI provider under
your subscription. See [docs/PRIVACY.md](docs/PRIVACY.md) for details.

## Licence

Licensed under either of [Apache License 2.0](LICENSE-APACHE) or
[MIT](LICENSE-MIT), at your option. The tutor and examiner prompts adapt Jane
Street's [socratic-tutor skill](https://github.com/janestreet/agent_skills)
(MIT, [`third_party/socratic-tutor/`](third_party/socratic-tutor/)). Bundled
third-party material: [Prism](https://prismjs.com) (MIT,
[`third_party/prism/`](third_party/prism/)),
[Source Serif 4](https://github.com/adobe-fonts/source-serif),
[Geist](https://github.com/vercel/geist-font) and
[JetBrains Mono](https://github.com/JetBrains/JetBrainsMono) (SIL OFL 1.1, in
[`third_party/`](third_party/)), and
[RaTeX](https://crates.io/crates/ratex-render) (MIT) with
[KaTeX](https://katex.org) fonts (SIL OFL 1.1,
[`third_party/katex-fonts/`](third_party/katex-fonts/)).
