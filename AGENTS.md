# opsimath

A local tool for LLM-guided learning. The `opsi` binary owns a learner's state:
a prerequisite graph per topic, an append-only evidence log, and levels and
review dates derived from that log. Agents teach and examine; the engine decides
what the evidence adds up to. Design and reasons: `docs/DESIGN.md`.

## Layout

    src/                 the engine (library plus a thin `opsi` binary)
    tests/               integration tests that drive the binary
    app/                 the desktop app, a package of its own (app/AGENTS.md)
    roles/               prompts for dean, tutor, examiner, builder, scout
    templates/           files `opsi init` and `opsi topic new` write
    third_party/         vendored material with its licence
    docs/                how the tool works and why

## Checks

    cargo fmt --check
    cargo clippy --all-targets -- -D warnings
    cargo test

Run all three before reporting work as done, and quote their last lines.
There is no CI. Do not add GitHub Actions workflows or trigger runs.

## Code

Written to be read by people, including people new to Rust.

- Plain, idiomatic Rust. No async, no macros except `derive`, no trait objects
  or generics unless a function needs them.
- Comments are rare: only a reason the code cannot show. Never restate code.
- Errors use `anyhow` with context. No `unwrap` or `expect` outside tests.
- Ask before adding a dependency.

## Writing

- Docs and prompts state current facts. No history, no changelog, no "we
  decided", no mention of tasks, specs, reviews or who asked for what.
- Short sentences, concrete nouns, no filler.
- Role prompts are instructions to a model. Say what to do and why it matters,
  not a list of prohibitions in capitals.

## Working

- Do non-trivial work carefully and in small steps.
- Stay inside the files you were given. Do not commit, push, or start other
  agents unless told to.
- This repo is public. Nothing personal goes in it (learner data, names, local
  paths), and no planning material: no specs, task lists, decision logs or
  notes about how the work was done.
