<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/img/logo/mark-dark.svg">
    <img src="docs/img/logo/mark-light.svg" width="96" alt="">
  </picture>
</p>

# opsimath

AI made execution fast, but neural implants aren't here to speed up
understanding yet.

Until then, opsimath gives you what used to take a household of private tutors.
It splits your AI agent into separate roles: **the dean** plans your curriculum
by chat, a **tutor** teaches each lesson, and a separate **examiner** checks what stuck.

![The opsimath desktop app Home screen showing today's study plan, where you left off, your subjects, and a box to message the dean.](docs/img/app/home.png)

- **Curriculum by chat.** Say what you want to learn; opsimath drafts lessons, vets reading links, and builds labs.
- **Gap repair as you go.** When something a lesson builds on has faded, the tutor checks and fixes it first.
- **Part projects and independent checks.** Each subject splits into parts, ending with a small part project reviewed by a separate examiner.
- **No review backlog.** Miss days with no pile-up; later lessons refresh earlier ones, with at most one optional weekly **quick check** on earlier material.
- **Plain files on disk.** Everything lives as readable files in one folder, run through your own agent CLI (Claude Code, Codex, and others).

## Getting started

- **Status:** early software (`v0.1.0`), built from source, with no installers yet.
- **Platforms:** developed and used on Linux; macOS build steps are in [docs/APP.md](docs/APP.md#build-from-source) (untested); Windows is not supported.
- **Cost:** free and open source; AI usage runs on your own agent CLI subscription (opsimath starts separate sessions for planning, lessons, labs, and checks).

### Desktop app

Needs [Rust](https://rustup.rs) 1.92+, a logged-in agent CLI ([Claude Code](https://claude.com/claude-code), [Codex](https://github.com/openai/codex), and others), the build libraries in [docs/APP.md](docs/APP.md#build-from-source) (compiling takes a few minutes), and [herdr-core](https://github.com/herdrdev/herdr-core) (`hc`) to run sessions in the background.
Install `hc`, build and install the `opsi` engine and desktop app, and open it:

```sh
curl -fsSL https://releases.herdr.dev/core/install.sh | sh
git clone https://github.com/luiscleto/opsimath
cd opsimath
cargo install --locked --path .
cargo install --locked --path app
opsimath
```

On first open, pick your study folder (default `~/opsimath`) and agent CLI,
then write to the dean at the bottom of Home. It asks your goal and background,
drafts lessons and labs, runs a short placement check, and hands off to your
first lesson — all inside the same window.

### Terminal only

To skip building the desktop app (needs Rust 1.91+ and a logged-in agent CLI):

```sh
curl -fsSL https://releases.herdr.dev/core/install.sh | sh
cargo install --locked --git https://github.com/luiscleto/opsimath
opsi init ~/opsimath
```

Pick your agent CLI, accept the defaults, and start the dean. With the
[Herdr app](https://herdr.dev), sessions open in tabs; otherwise `opsi` prints
an `hc attach` command for each session. See
[docs/REFERENCE.md](docs/REFERENCE.md#terminal-sessions-with-and-without-hc) for manual handoffs, the Herdr panel, and running without `hc`.

## How a lesson works

You open opsimath to your next lesson. When something it builds on has faded,
the tutor runs a brief no-hints warm-up to repair it first, then asks before
telling and pairs discussion with test-checked labs.

![A lesson in the desktop app showing compiler output, a tutor question, the reply box, and the lab drawer with test output and reading links.](docs/img/app/lab.png)

Lessons move from not started to in progress, and become **worked through**
after practice and labs with the tutor. Finishing a part's project and talking
it through with an independent examiner in a fresh session marks those lessons
**confirmed** and offers the next lesson. The examiner also runs optional
weekly quick checks, you can ask for a review lesson on anything, and demonstrated progress never drops on a miss.

![A completed part project walkthrough in the desktop app showing the examiner's wrap-up, a Part confirmed card, a Start card for the next lesson, and the box to message the dean.](docs/img/app/results.png)

## Agents and models

Works with Claude Code (`claude`), Codex (`codex`), Gemini CLI (`gemini`), pi
(`pi`), OpenCode (`opencode`), and Cursor Agent (`cursor-agent`) on their default
models. Change agents or pin a model in Settings, or from your study folder:

```sh
opsi config agent claude --model sonnet
opsi config role examiner --agent codex --model gpt-5
opsi config show
```

A different model for the examiner keeps grading independent. For custom CLIs,
a sample folder to try without an agent, commands, and environment variables, see [docs/REFERENCE.md](docs/REFERENCE.md).

## How it works

Sessions report to `opsi`, which keeps the curriculum graph, notes, labs, and an
append-only evidence log as plain files and computes lesson states by fixed rules.
Agents never set progress directly: tutors grade practice up to worked through,
automated tests grade checked labs, and a fresh examiner grades everything that
confirms a lesson. See [docs/DESIGN.md](docs/DESIGN.md) for the full design.

## Privacy

Local software with no telemetry, analytics or network calls of its own. Files
and attachments in your study folder are read by your configured agent CLIs
under your provider's terms; see [docs/PRIVACY.md](docs/PRIVACY.md).

## Licence

Dual-licensed under [Apache License 2.0](LICENSE-APACHE) or [MIT](LICENSE-MIT).
Tutor and examiner prompts adapt Jane Street's [socratic-tutor skill](https://github.com/janestreet/agent_skills)
(MIT, [`third_party/socratic-tutor/`](third_party/socratic-tutor/)). Bundled
third-party material: [Prism](https://prismjs.com) (MIT, [`third_party/prism/`](third_party/prism/));
[Source Serif 4](https://github.com/adobe-fonts/source-serif),
[Geist](https://github.com/vercel/geist-font), and
[JetBrains Mono](https://github.com/JetBrains/JetBrainsMono) (SIL OFL 1.1, [`third_party/`](third_party/));
and [RaTeX](https://crates.io/crates/ratex-render) (MIT) with [KaTeX](https://katex.org) fonts (SIL OFL 1.1, [`third_party/katex-fonts/`](third_party/katex-fonts/)).
