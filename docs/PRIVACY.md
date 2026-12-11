# Privacy

opsimath is local software. Neither `opsi`, the desktop app nor the Herdr panel
collects telemetry, crash reports or analytics, checks for updates, or opens a
network connection on its own.

## What is stored and where

Everything about your study lives as plain, unencrypted files in your vault
folder:

- Your settings (`opsimath.toml`) and agent instructions (`AGENTS.md`,
  `CLAUDE.md`).
- Per subject: your goals and background (`brief.md`), prerequisite graph
  (`graph.toml`), links (`resources.md`), resume and session notes (`resume.md`,
  `sessions/`), misconceptions (`misconceptions.md`), lab work (`labs/`), and
  the append-only evidence log (`log.jsonl`).
- Runtime state under `.opsimath/`: derived state (`state.json`), session and
  run records (`sessions.json`, `runs.json`), today's minute budget
  (`day.json`), queued review lessons (`requests.json`), hashes of role prompts
  each run read (`instructions.json`), the last `herdr-app` space a session
  opened in (`herdr-core.json`), note-write history (`written.jsonl`), moved
  notes from struck sessions (`.opsimath/struck/`), and the last 64 KiB of each
  lab checker's output (`.opsimath/checks/`). With `[learner] channel = true`,
  `.opsimath/messages.jsonl` keeps every message and
  `.opsimath/attachments/<message id>/` keeps copies of every delivered file or
  picture.

Outside the vault:

- `opsi roles install` writes role templates to
  `~/.config/herdr-core/templates/` when you run it. `opsi` writes nothing else
  outside the vault.
- The desktop app stores its own preferences (last vault path, theme, column
  widths and notification toggle) in `$XDG_CONFIG_HOME/opsimath/` (else
  `~/.config/opsimath/`, or `%APPDATA%\opsimath` on Windows). A picture pasted
  from the clipboard is written to a temporary folder (mode `0700` on Unix) in
  the system temp directory until sent or removed.
- The Herdr panel writes no files of its own; it keeps expanded-row state per
  vault in Herdr's `localStorage` (`opsimath.open:<vault>`).

## What leaves your machine

- **Your AI agent CLIs.** `opsi` starts the agent CLIs you configure (`claude`,
  `codex`, `gemini`, `pi`, `opencode`, `cursor-agent`, or your own command)
  with the vault as their working directory. Anything an agent reads in the
  vault — your notes, logs, lab files and attached files or pictures — is sent
  to your AI provider under your own subscription and that provider's terms. If
  different roles use different agents, each role's provider can read the vault.
- **The session host (`hc`) and `herdr-app`.** `opsi` runs `hc` and `herdr-app`
  locally to start, list, focus, close and message terminals.
- **Local terminal and file openers.** When you click "Show its terminal" on a
  blocked session whose host cannot bring its window forward, the desktop app
  runs `xdg-terminal-exec` with the host's attach command (for example
  `hc attach <id>`). Clicking a verified attachment or "Open the lab folder"
  opens it with the system's default program (directly from the desktop app, or
  via `xdg-open` / `open` from the Herdr panel after checking the file locally).
- **Links and lab checkers.** Neither the desktop app nor the panel loads remote
  images or raw HTML from messages. Clicking an `http` or `https` link opens it
  in your browser. Running `opsi check` runs the lesson's `check_cmd` through
  `sh -c`, which can use the network if that command does (for example `cargo`
  or `pip`).

## Before you put personal notes or pictures in a vault

- **Agents see the whole vault.** Treat every file in the vault — and every
  picture or screenshot you attach, including its metadata and anything visible
  in the background — as visible to the AI providers configured for your roles.
  Keep passwords, tokens and unrelated personal files out of the vault.
- **Records and attachment copies stay on disk.** Logs are append-only. Deleting
  an original file outside the vault does not delete the copy in
  `.opsimath/attachments/`, and striking a session moves its notes to
  `.opsimath/struck/` rather than erasing them. To remove data locally, delete
  the files from the vault; your AI provider's own retention still applies.
- **Git backups.** The default `.gitignore` excludes `.opsimath/` (messages and
  attachments), not `brief.md`, notes or `log.jsonl`. Keep any synced vault
  repository private.
- **Desktop notifications.** When enabled, the desktop app sends only a short
  status line (such as which role is waiting) through `notify-send`, never
  message text.
