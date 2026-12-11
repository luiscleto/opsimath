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
tutors. AI agents take separate roles: one plans your curriculum by chat,
another teaches each lesson, and a separate examiner checks what stuck.

![The opsimath desktop app Home screen showing today's study plan, where you left off, your subjects, and a box to message the planner.](docs/img/app/home.png)

- **Curriculum by chat.** Say what you want to learn; opsimath drafts lessons, vets reading links, and builds labs.
- **Gap repair as you go.** When something a lesson builds on has faded, the tutor checks and fixes it first.
- **Part projects and independent checks.** Each subject splits into parts, ending with a small part project reviewed by a separate examiner.
- **No review backlog.** Miss days with no pile-up; later lessons refresh earlier ones, with at most one optional weekly check.
- **Plain files on disk.** Everything lives as readable files in one folder, driven by your own agent CLI.

## Getting started

- **Status:** early software (`v0.1.0`), built from source, with no installers yet.
- **Platforms:** developed and used on Linux; macOS build steps are in [docs/APP.md](docs/APP.md#build-from-source) (untested); Windows is not supported.
- **Cost:** opsimath is free and open source; AI usage runs on your own agent CLI subscription across several sessions.

### Desktop app

Needs [Rust](https://rustup.rs) 1.92+, the build libraries in [docs/APP.md](docs/APP.md#build-from-source) (expect a few minutes to compile), a logged-in agent CLI such as [Claude Code](https://claude.com/claude-code) or [Codex](https://github.com/openai/codex), and [herdr-core](https://github.com/herdrdev/herdr-core) (`hc`) to launch and manage agent sessions in the background. Install `hc`, clone the repository, install the `opsi` engine and the desktop app, and open it:

```sh
curl -fsSL https://releases.herdr.dev/core/install.sh | sh
git clone https://github.com/luiscleto/opsimath
cd opsimath
cargo install --locked --path .
cargo install --locked --path app
opsimath
```

Pick your study folder (default `~/opsimath`) and agent CLI on first open, then
write to the planner (the dean) at the bottom of Home. It asks your goal and
background, drafts lessons and labs, runs a short placement check, and opens
your first lesson; every session hands off inside the same window.

### Terminal only

To skip building the desktop app (needs Rust 1.91+, an agent CLI, and `hc`):

```sh
cargo install --locked --git https://github.com/luiscleto/opsimath
opsi init ~/learning
```

Pick your agent CLI, accept the defaults, and start the dean. The
[Herdr app](https://herdr.dev) opens sessions in tabs (with an optional
[Herdr panel](surfaces/herdr-app/)); other terminals print `hc attach` lines.
See [docs/REFERENCE.md](docs/REFERENCE.md#terminal-sessions-with-and-without-hc)
for manual handoffs and running without `hc`.

## How a lesson works

You open opsimath to your next lesson. When something it builds on has faded,
the tutor runs a brief no-hints check and fixes gaps first. Adapting Jane
Street's [socratic-tutor skill](https://github.com/janestreet/agent_skills),
the tutor asks before telling and pairs discussion with test-checked labs.

![A lesson in the desktop app showing compiler output, a tutor question, the reply box, and the lab and reading drawer.](docs/img/app/lab.png)

At the end of a part, you build a small part project and talk it through with an
independent examiner in a fresh session. The examiner also runs no-hints exams
and optional weekly quick checks in an exam room, and you can ask for a review
lesson on anything. Lessons are not started, in progress, worked through or
confirmed, and demonstrated progress never drops on a miss.

![The exam room in the desktop app showing a coding question, an answer box, and a separate box to clarify the question.](docs/img/app/exam.png)

## Agents and models

Works with Claude Code (`claude`), Codex (`codex`), Gemini CLI (`gemini`), pi
(`pi`), OpenCode (`opencode`), and Cursor Agent (`cursor-agent`) on their
default models. Change agents or pin a model in Settings or your study folder:

```sh
opsi config agent claude --model sonnet
opsi config role examiner --agent codex --model gpt-5
opsi config show
```

Pinning a different model for the examiner keeps grading independent. Custom
CLIs, the example folder, commands and environment variables:
[docs/REFERENCE.md](docs/REFERENCE.md).

## How it works

Sessions report what you did to `opsi`, which keeps the curriculum graph, notes,
labs and an append-only evidence log as plain files and computes lesson states
by fixed rules. Agents teach and examine, never set progress: automated tests
grade labs where one exists, and a fresh examiner grades everything else. See
[docs/DESIGN.md](docs/DESIGN.md) for the full rules and design.

## Privacy

Local software with no telemetry, analytics or network calls of its own. Files
and attachments in your study folder are read by your configured agent CLIs
under your provider's terms; see [docs/PRIVACY.md](docs/PRIVACY.md).

## Licence

Dual-licensed under [Apache License 2.0](LICENSE-APACHE) or [MIT](LICENSE-MIT).
Tutor and examiner prompts adapt Jane Street's
[socratic-tutor skill](https://github.com/janestreet/agent_skills) (MIT,
[`third_party/socratic-tutor/`](third_party/socratic-tutor/)). Bundled
third-party material: [Prism](https://prismjs.com) (MIT,
[`third_party/prism/`](third_party/prism/));
[Source Serif 4](https://github.com/adobe-fonts/source-serif),
[Geist](https://github.com/vercel/geist-font) and
[JetBrains Mono](https://github.com/JetBrains/JetBrainsMono) (SIL OFL 1.1,
[`third_party/`](third_party/)); and
[RaTeX](https://crates.io/crates/ratex-render) (MIT) with
[KaTeX](https://katex.org) fonts (SIL OFL 1.1,
[`third_party/katex-fonts/`](third_party/katex-fonts/)).
