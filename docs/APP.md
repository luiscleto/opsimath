# The opsimath app

The opsimath app is a desktop window for studying with opsimath, built in
[`app/`](../app/). The learner picks a folder and an agent, says what they want
to learn, and studies without running agent CLIs by hand. `opsi` owns the
record and decides what it adds up to.

In its interface the app calls the learner's folder "your study folder" and the
learner channel "in-app messages". The engine, the command line and the rest of
the documentation call them a vault and `[learner] channel`. This document uses
"vault" except where it quotes the app's own words.

## Where it sits

The app is one more surface in the [layers](DESIGN.md#layers). It talks only to
`opsi`, with `[learner] channel` on: it reads the `--json` views (`today`,
`sessions`, `messages`, `map`, `log`, `resources`, `lab` and `config show`),
sends the learner's words with `opsi reply` and `opsi tell`, starts sessions
with `opsi start`, runs a lab's check with `opsi check`, holds or resumes a
subject with `opsi topic hold` and `opsi topic resume`, focuses a blocked
session with `opsi sessions focus`, and writes settings with `opsi init` and
`opsi config`. Before running `opsi`, it strips inherited session environment
variables (`HC_TERMINAL_ID`, `OPSI_SESSION`, `OPSI_ROLE`, `OPSI_VAULT`). It
holds no learning rules.

It starts no agents itself. `opsi` starts sessions through the session host
(`hc`), as it does for the [herdr-app panel](../surfaces/herdr-app/). So the
app works with any agent the host can run and holds no code for a particular
agent. What the app knows about a session reaches it through `opsi`: which
sessions are open, and whether each is working, waiting or blocked.

Sessions outlive the app: closing the window ends no session. Whether a session
survives a host or machine restart is up to the host. The app can run beside
the herdr-app panel over the same host and vault.

To stay current, the app watches the vault's root, `.opsimath` and each
subject's folder for relevant file changes (settling over 250 ms), polls
`opsi sessions` while sessions are open (every 1.5 s while one is working or a
send is on its way, every 3 s while open and idle), and refreshes all views
every 60 s.

## Build from source

Install `opsi` first so it is on `PATH`, along with `hc` to run sessions. Then
build and run the app from `app/` with Rust 1.92 or newer:

    cd app
    cargo run --locked --release

Pass a vault after `--` (`cargo run --locked --release -- ~/learning`), or
build the binary alone with `cargo build --locked --release`
(`app/target/release/opsimath [study-folder]`).

Supported platforms:

- **Linux (supported):** where the app and `opsi` are developed and used.
  Requires a C compiler, `pkg-config`, and development files for `fontconfig`,
  `freetype2`, `libxkbcommon`, `libxkbcommon-x11` and `libxcb`, plus Wayland or
  X11 and a Vulkan or OpenGL ES driver at run time.
- **macOS (untested):** build steps are given for Xcode Command Line Tools
  (`xcode-select --install`), but macOS is not tested.
- **Windows:** not supported (`opsi` itself does not build on Windows).

## First open and Settings

`opsimath <study-folder>` opens that vault; passing a folder without
`opsimath.toml` prints an error and exits. `opsimath` alone opens the vault it
opened last. With none remembered, or when the last vault is gone (which first
open says in a banner), the app opens two-step first open.

Between runs, the app keeps five preferences in its config folder
(`$XDG_CONFIG_HOME/opsimath` or `~/.config/opsimath`):
the last vault, theme (`system`, `light` or `dark`), desktop notifications
(`on` or `off`), day-column width and lab-drawer width.

**First open.** Both steps support `Ctrl+Shift+T` to switch themes and
`PageUp`/`PageDown` to scroll.

1. *"Where should your studies live?"* pre-fills `~/opsimath` and offers
   "Choose a folder…" (the system's folder picker; if unavailable, the app
   tells the learner to type the path) and "Continue". A file is refused. A
   folder that is already a vault opens directly, turning `[learner] channel`
   on if it is off. A folder where setup stopped part way continues into Step
   2. A non-empty folder notes the files opsimath adds beside existing ones.
2. *"Which agent should run your studies?"* lists the agents from
   `opsi config show --json` with arrow-key selection. Installed agents can be
   picked and the rest say "not installed"; when no supported agent is
   installed, every listed agent becomes pickable so setup can finish ahead of
   installing one. "Own command" comes last. Agents that accept a model show a
   "Model" field. Folded under "Give a role its own agent or model", each of
   dean, tutor, examiner, builder and scout can override the shared choice; one
   line notes that a different model for the examiner than for the tutor keeps
   grading independent. The step states that in-app messages are turned on
   without asking, and warns if the session host (`herdr-core (hc)`) is not
   installed while allowing setup to finish. "Set up and start" runs
   `opsi init --channel` and any per-role `opsi config role`, then opens the
   vault's home page.

**Settings.** Settings opens from the top bar's "Settings" button or `Ctrl+,`
on Home, the thread or Settings itself. It has five sections:

- **Your study folder:** shows the vault path and "Open another study folder…"
  (picking a non-vault opens first open pre-filled with that path; if the
  system picker cannot open, the app explains how to pass the path on the
  command line).
- **Agents:** the same agent form, warnings for any role whose command runs an
  uninstalled program or has a syntax problem, the in-app messages status with
  "Turn them on" when off, an "Unsaved changes" badge while edits differ from
  what is saved, and an explicit "Save" button. Permission and write failures
  show plain guidance; other refusals show opsi's own words.
- **Theme:** "As the system", "Light", "Dark".
- **Notifications:** "On" or "Off" (on until turned off).
- **Keyboard shortcuts:** a reference list of the app's shortcuts and where
  each applies, noting that navigation and theme shortcuts are inactive inside
  the exam room and while a picture or a confirmation is open.

Leaving Settings with unsaved agent edits (by the top bar, `Esc`, opening
another folder or closing the window) opens a focus-trapped "Leave without
saving?" prompt with "Discard changes" and "Keep editing" (`Esc` or clicking
outside keeps edits and returns focus). Switching themes or opening Subjects
keeps unsaved edits intact. If an exam starts while Settings holds unsaved
edits, Settings stays on screen until saved or discarded (the top bar's
"Subjects" tab is dimmed and disabled and `Ctrl+2` is inactive while an exam
sits behind Settings); "Discard changes" goes where the learner asked, stepping
out of the exam room when that is Home.

## The window

**Top bar, keyboard and focus.** Home, the thread and Settings share one top
bar: "Home" (`Ctrl+1`), "Subjects" (`Ctrl+2`) and "Settings" (`Ctrl+,`) on the
left, the current top-of-pane chapter heading in the middle on the thread, and
context actions on the right. At most one right-side button takes the filled
primary style: an exam button first, else a closed "Lab and reading" button.

The app binds these shortcuts:

| Shortcut | Action | Where |
| --- | --- | --- |
| `Ctrl+1` | Home | Outside the exam room |
| `Ctrl+2` | Subjects | Outside the exam room |
| `Ctrl+3` | Lab and reading | In a lesson with a lab |
| `Ctrl+,` | Settings | Outside the exam room |
| `Ctrl+Shift+T` | Switch theme | First open and outside the exam room |
| `Esc` | Close the topmost layer, or leave Settings | When a sheet, picture, confirmation or Settings is open |
| `PageUp` / `PageDown` | Scroll the active page or layer | Scrollable pages and sheets (inside a text box whose draft overflows its height, moves the caret instead) |
| `Ctrl+V` | Paste files into the focused message box | Home, thread and exam room |

Inside the exam room, navigation and theme shortcuts are inactive and `Esc`
closes only the picture viewer. While the picture viewer or "Leave without
saving?" is open, shortcuts and `PageUp`/`PageDown` beneath it do not fire.

`Esc` closes one layer at a time, in order from top to bottom: picture viewer,
"Leave without saving?", hold choices or calendar inside Subjects, Subjects,
Settings, covering lab sheet, covering day sheet, and the reading sheet on
Home. Entering the exam room, opening Settings, or opening or closing Subjects
clears transient layers beneath it that must not carry over.

Every enabled control is a Tab stop in paint order, activates on Enter or
Space, scrolls into view when focused by keyboard, and draws an accent focus
ring only on keyboard or app-given focus, never on a pointer press: inset on
bordered or quiet controls, outset with a gap of the ground's colour on filled
buttons. Disabled controls take no focus. Covering overlays (picture viewer,
"Leave without saving?", Subjects, Settings, and covering lab, day and reading
sheets) trap Tab focus. Opened by keyboard, a layer gives focus to its first
control (in Subjects, the selected subject tab) with its ring showing; opened
by pointer, focus enters the layer with no ring. Closing a layer returns focus
to what opened it if still on screen, else to the page's box. Scrollable pages
and sheets share one vertical scrolling container with a visible scrollbar.

![Home showing today's plan on the left, resume notes and subjects on the right, and the dean box below.](img/app/home.png)

*Home in a wide window. Today's plan stands beside the resume notes, subjects
and earlier conversations, with the box to the dean at the foot.*

**The home page.** The window opens on Home when no speaking session is live at
launch, and "Home" (`Ctrl+1`) returns to it at any time. At 1100 px and wider,
the day's plan sits on the left and the rest on the right; narrower, it runs in
one column. Home has no day column beside it. Its top bar's right side shows
"Go to" or "Back to" the open examiner sitting ("the walkthrough", "the check",
"the quick check", or "the exam") while an examiner is open, else "Back to the
<role>" while another speaking session is open, and nothing when no session is
open.

Home shows:

- **Today:** "Time today" chips ("30 min", "45 min", "1 h", "2 h", plus any
  custom day budget in sorted order), today's steps in order with "Start" (or
  "Continue" for a step begun today), "If you have more time", and "Coming up".
  A lesson or part project comes first with the one filled primary button (except
  while an exam is open "now", when no later step is promoted to the filled
  lead). A part project is first the subject's build step ("build part
  project · <subject> · <estimate>") in a tutor sitting; once built and checked,
  its walkthrough opens later as an examiner step ("talk through part
  project · <subject> · about <n> min", using `opsi`'s minutes), and neither reads as an exam. If one
  lesson in a part was left worked through after a passing walkthrough, once its
  recap and hold are done Today offers a one-item confirming check ("Finish the
  part", "one short question · <subject> · about <n> min") — never as an
  optional quick check or an exam — to finish the part. A lesson
  that absorbs due foundations into its warm-up notes at most "starts with a
  short warm-up" and never gives a count. A missed lesson appears once as its
  recap ("Recap: <lesson>") or absorbed into the next lesson's warm-up, never
  also as an exam or in the quick check the same day. When `reentry` is set on
  `today`, one quiet step ("Find what has slipped", "optional · <subjects>")
  sits beside the lesson, never in its place, and starts the tutor with
  `--about` for the latest finished faded part (a part whose lessons are all
  confirmed). An optional weekly quick check reads "Quick check" ("optional ·
  about <n> min", from `opsi`'s minutes), quiet and last, with no count of items
  waiting and never a warning colour; once started, its remaining items stay
  open for the rest of the day. When an earlier examiner step is already on the
  plan, the optional quick check is never shown as an unstartable row of its own;
  it appears as one quiet line under that step ("then, if you like, a quick
  check, about <n> min"). "Coming up" follows `coming_next` (the next lesson and
  approaching part project) plus any dated walkthroughs or exams, lists no
  reviews, and adds the "not a deadline" note only when a date is shown.
- **Where you left off:** the resume note of the next step's subject (or, for a
  multi-subject exam, the subject taught most recently), with role and time.
  Other subjects' closed notes sit beneath as wrapping inline chips and open in
  place.
- **Subjects:** the section heading reads "worked through or confirmed" and
  each row shows a compact share of lessons worked through or confirmed with a
  thin progress bar (or "no lessons yet"), with no level numbers. A held
  subject notes its hold. Each row ends in a chevron and opens Subjects on that
  subject; beneath it, an unheld subject with a next step offers a quiet
  "Start" or "Continue" button for its next placement check (when placement is
  next) or next lesson.
- **Conversations:** open conversations first, with the one waiting for an
  answer on top ("now · waiting for your answer ·") or a blocked session's full
  notice (which quiets any open-question accent). Below them, "Earlier
  conversations" unfolds ended conversations in place, eight at a time, newest
  ended first, with "Older conversations" loading eight more on demand (only
  listed conversations are computed). Any conversation with an unsent draft
  shows "draft" beside its message count; an ended one that said nothing and
  holds a draft shows "nothing said". With neither open nor earlier
  conversations, one quiet line invites writing to the dean.
- **To the dean:** a message box at the foot with its own draft. Sending starts
  the dean if none is open, disables "Send" while a Start is in flight, and
  opens the thread on the dean's chapter once the message arrives. If the dean
  is blocked, the box follows the blocked-box rule below.

If the vault cannot be read, or if in-app messages are turned off ("In-app
messages are turned off for this study folder. Turn them on in Settings."), a
banner shows above Home and the thread.

**A lesson's reading from Home.** A lesson step in Home's plan ends its detail
line with "Lab and reading" if it has a lab, or "Reading" if it lists sources
without a lab, taken from `has_lab` and `sources` in `opsi today`. Clicking it
opens a sheet with the lesson's title, its lab task (if any) and its reading
links, read from `opsi resources` and `opsi lab` (showing "Part of this lesson
could not be read." if a read fails). The lab folder and check stay in the
thread's lab drawer.

At 1100 px and wider, the sheet stands in flow in Home's right column beside
the plan and scrolls Home to the top, keeping every "Start" and the dean box
visible and usable; narrower, it covers Home as a focus-trapped overlay sheet.
`Esc`, `Ctrl+1`, "Close", clicking outside it, or the link again closes it;
another lesson's link replaces it in place.

![A lesson with the day column on the left, compiler output and the tutor's question, and the reply box.](img/app/lesson.png)

*A lesson in a wide window. The day column lists the steps, the thread carries
the lesson, and the reply box answers the tutor's question.*

**One thread, in chapters.** When any speaking session is open at launch, the
window opens on the thread (landing at today's ended exam results card if
nothing spoke after it, else at the thread's end with focus in the reply box).
Starting a step, opening an open conversation or sending from Home lands at the
thread's end; a done exam or review opens at its results card; an earlier
conversation opens unfolded at its last message.

Every speaking role runs in one thread: the dean, the tutor, the examiner and
rulings on appeals. Each run of a session is a chapter grouped by the run
`opsi messages --json` gives it (runless messages join a same-day runless
chapter, which takes no exam results). Its head gives what it was, who with,
when it ran, "now" or "ended", and its message count. A session continuing an
earlier one sits directly under it and says "continues the conversation from
...". Consecutive messages from the same session within ten minutes omit the
repeated speaker header, except open questions. A poke message ("You asked the
<role> how it is going") shows as a quiet centred line.

The chapter the reply box writes to (or the chapter of a stay) stays open at
the bottom; with no session open, an empty dean divider stands there except
while an exam is open and the dean is silent. With two open sessions of one
role, the line above the box names the subject. Today's just-ended chapter
stays open above it, closed by its end line and, outside a stay, a separate
compact next-step row ("Start" or "Continue"). Other chapters fold to one
toggle row whose open state persists while the app runs. A chapter struck from
the record is one quiet line with "Show"/"Hide", drawing open struck messages
in muted ink.

Scrolling to the top or clicking "↑ Show earlier · <Day>" loads earlier days
one at a time, each under its date line with chapters folded. As chapters end,
fold or move, the row at the top of the pane stays anchored (or its chapter
head or struck line takes its place). While scrolled up, "Jump to latest ↓"
appears on the line above the box; while reading an older chapter, that line
notes that the message is new, and the first key typed scrolls to the box's
chapter.

While an examiner session is open outside its room and no stay holds, an
in-progress card ("Part project walkthrough in progress", "Confirming the part
in progress", "Quick check in progress", or "Exam in progress") sits in the
thread showing question status, any blocked-examiner line, and "Go to" (or
"Back to" after "Stop for now") that sitting. The top bar hides its matching
button while that card is in view.

**When the session the learner is reading ends.** A learner is reading a
session when the thread is on screen at its end or scrolled up within that
session's chapter (skipping a folded row at the top). When that session closes
having said something, or when the exam room closes onto its results card, the
window holds a *stay*: nothing scrolls, opens, folds or moves by itself, and
the chapter gets its end line. Instead of turning the reply box to someone
else, the box's area shows a hand-off stating who closed and who is open,
opening or blocked next (telling two sessions of one role apart by subject, or
as "Another <role>"), with one button ("Go to the <role>", "Go to" / "Back to"
the open examiner sitting, "Start: <step>", or "Write to the dean"). If the box holds
a draft, the hand-off sits above the box; otherwise it replaces the box and its
button takes focus when nothing covers the thread and the learner is not
focused elsewhere.

The stay ends when the learner acts on any navigation or send control (the
hand-off button, "Ask the dean", an appeal, opening a conversation or done
exam, entering the exam room, Home, Subjects, a send or a Start), after five
minutes away from the window, at a calendar day change, or when the run is
struck. Opening Settings does not end a stay.

**Files, pictures, prose and code.** Every box that sends to a session (the
thread's reply box, Home's box to the dean, and the exam room's answer and
question boxes) takes files by `Ctrl+V` (clipboard images or file paths),
drag-and-drop, or the "Attach files" (`+`) picker. In the thread, Home and the
exam room's question box, `+` sits on the left edge and waiting file chips sit
above the field; in the exam room's answer box, `+` sits in a bottom bar inside
the field and chips sit below it. Each chip shows name, size, a small preview
for pictures, and a focusable "×" remove button; removing a waiting file moves
focus to the next remaining chip's "×", or back to the box when the last file
is removed. Pasting files or pictures into a box that cannot attach consumes
the paste without attaching (never inserting file paths as text), and a file
picker that returns after the box stopped accepting attachments drops the pick.
Files over the limits in
`opsi config show --json` are refused at once (naming `max_attachments` or
`max_attachment_mb` under `[learner]` in `opsimath.toml`); if `opsi` reports no
limits, attach controls are omitted. A message may be files alone. Pasted
pictures are written to a private temporary folder and deleted once sent, taken
off or when the app closes.

In messages, files show and open only from their own message's folder in the
vault, symlinks resolved; any other shows as a non-clickable row ("not found in
the study folder"). The app draws rasters only (PNG, JPEG, GIF and WebP),
reading each file once off the UI thread and judging the bytes read rather than
the extension, never re-reading to draw. Pictures must be at most 64 MiB and 1
to 4096 px per side; GIF and WebP files must pass full structural validation
matching `opsi` (see [DESIGN.md](DESIGN.md)), with multi-frame files capped at
16,000,000 frame-pixels. SVGs are never drawn. Undrawn pictures show as rows
explaining why ("too large to show here", "pictures of this kind are not shown
here", or "cannot be shown here"). Decoded pictures are cached up to 32 entries
or 256 MiB LRU (keeping all used in the current frame, and releasing all,
including GPU textures, on frames that draw none). Waiting chip thumbnails
re-check file length and modification time at most once a second.

Pictures draw at pixel size divided by `scale` (1, 2 or 3 from `opsi`, else 1)
and are never enlarged past that size. Session messages render the `blocks`
`opsi` gives (falling back to prose plus trailing files from an older `opsi`).
Session pictures sit on a light plate in both themes and open in the
focus-trapped in-app viewer (`Esc` or "Close"), never in the system opener.
Other session files open with the system opener only when three checks agree:
`opsi` logged audio, video or PDF, the copy's extension matches that type, and
the file's leading bytes match that format's signature on click.

Outside text boxes, copying selected text preserves spaces and trims only
trailing line breaks; text boxes use their own Copy. Prose never loads remote
images or renders raw HTML (`<img>`, `<b>`, `![a](b)` show as text). Before
rendering, session prose is verified with the view's own Markdown parser in up
to six rounds, escaping images and invalid formulas and checking against the
text as written: synchronously up to 4 KB, 512 structural marks, 128 line
endings and four parses, or asynchronously one at a time up to 64 KB and 2,048
marks (depth cap 16; cache 512 texts / 8 MB). Prose past those limits or
failing verification displays as typed (split into 64 KB / 2,048-line views,
4 KB / 256-line blocks and 2 KB line cuts) while preserving tabs. Only `http`
and `https` links with a valid host open, showing their target URL on hover.

Session prose supports three callout kinds: quotes starting with `[!note]` or
`[!important]` (blue), `[!tip]` (green), or `[!warning]` or `[!caution]`
(amber), coloured for the ground they sit on. A fenced `hint` code block
renders as a focusable "Show hint" button (numbered "Show hint 1", "Show hint
2" when several share a message) that toggles open and closed in place ("Hint"
/ "Hint 1"), with Markdown and syntax-coloured code inside, no Copy, and state
kept only while the app runs. Adjacent code and compiler-output blocks share a
widened non-wrapping figure with syntax colouring, sideways scroll with a
right-edge fade, and a head strip showing the language on the left and an
always-visible keyboard-focusable "Copy" button ("Copied" for 1.5 s) on the
right. The learner's own words show as typed, with no callouts, hints or
formulas.

**Formulas.** Wherever a session's message is drawn, formulas are typeset with
RaTeX in bundled KaTeX fonts and the text's ink on both themes and grounds.
Top-level `math` code blocks and standalone single-line `$$…$$` paragraphs sit
centred on their own line at 1.15× text size, shrinking down to 0.75× before
scrolling sideways with a fade; an always-visible keyboard-focusable "Copy"
button copies the LaTeX source (reserving top space when needed so it never
overlaps). Display formulas inside prose (`$$` blocks or `math` fences in
callouts, hints, quotes or lists) also typeset centred and scroll sideways.

Inline `$…$` follows pandoc's and GitHub's rules together (no letter, digit or
backslash before opening `$`; no space inside either `$`; no letter or digit
after closing `$`; no backtick inside; valid RaTeX). Stray dollars such as
`$5`, `$ ls`, `a$b`, and URLs containing `$` remain literal; `\$` inside a
formula is preserved. Selecting an inline formula copies its LaTeX source with
dollars. Unparseable formulas or ones exceeding 4096 device pixels fall back to
source (`math` code figure or literal text). Up to 400 laid-out and drawn
formulas are cached LRU, clearing completely on frames that draw none.

**The day column.** Beside the thread at 1000 px and wider, a draggable column
(double-click its edge to reset; width remembered across runs) shows "Time
today", today's steps ("Start" / "Continue"), "If you have more time", "Coming
up", and compact subject rows showing each subject's next lesson and opening
Subjects on click. Steps run `opsi start` with the `start` arguments from
`opsi today --json`. A new lesson past the daily limit says so and waits for
tomorrow. Done examiner steps group by session and open that chapter's results
card. Below 1000 px, or while the lab drawer stands beside the thread, the
column folds into a "Today · <time>" button in the top bar that opens it as a
focus-trapped sheet over the thread.

![The examiner room on a dark ground during a part project walkthrough, with an open question card, an answer box, and an Ask exchange below.](img/app/exam.png)

*The examiner room during a part project walkthrough with an open question.
Asking the examiner about the question sits under the card.*

**The exam room.** Examiner sessions (part project walkthroughs, confirming
checks that finish a part, exams, teach-backs and optional quick checks) leave
the thread for a full-window room only when the learner enters it: by starting
the step, the hand-off button, the in-progress card, the top bar's button, or
the examiner's conversation on Home. An examiner started by a tutor or the dean
never moves the learner. Thread drafts stay untouched while in the room.

The room always uses a dark ground in both light and dark themes, with a top
band reading "Stop for now", "<Exam / Part project walkthrough / Finishing the
part / Quick check> · no hints · feedback at the end", and "The examiner", and
no day column, lesson name, reading or timer. Each question sits on a raised page-ground card
numbered without a total ("Question 1", "Question 2", or a starting line before
the first). Open questions provide a multi-line Answer box (`Enter` starts a
new line, `Ctrl+Enter` or "Send answer" sends), with "You can edit this until
you send it. Once sent, it cannot be changed." above the button. A new question
clears the answer draft and opens at its first line; Tabbing to the Answer or
Ask box scrolls the box, its key hint and its button into view. While an Answer
send is in flight, the Ask box stays open and no "Waiting for the examiner…"
line appears until the answer lands. Once sent, the card shows "Your answer,
sent" (or an unconfirmed note) while the examiner writes the next question.

Under the card, "Ask the examiner about this question" ("not an answer · the
question stays open") lets the learner ask what a question means (`Enter` sends
via `opsi tell`) without answering it; the exchange stays visible under
"Questions about this question" after the answer is sent. "Stop for now"
returns to the thread with remaining work due; "Back to the walkthrough" /
"Back to the check" / "Back to the quick check" / "Back to the exam" re-enters
and restores focus to the Answer box (or "Show its terminal" if blocked). When the
exam ends (`opsi say --results`) while the learner is inside the room, the room
closes onto that exam's results card, the one time the app moves the learner by
itself; stepping out first prevents automatic movement.

![An examiner results card in the thread after a part project walkthrough confirming every lesson in the part, beside the day column.](img/app/results.png)

*Results as a card in the thread after the examiner's feedback on a part project
walkthrough: the part confirmed, the lessons it confirmed, and the next step.*

**Results.** A results card stands immediately after the examiner's feedback
message (`opsi say --results`), or where the results were recorded if no
feedback message is marked. Its heading names what ran ("Part project
walkthrough", "Confirming the part", "Quick check", "Exam and a quick check",
etc.) with "independent check" on the right, and the chapter's end line matches
("The part project walkthrough ended at ...", "The confirming check ended at
...", "The quick check ended at ...", or "The exam ended at ..."). Each entry
names the lesson and its outcome ("Confirmed", "Part confirmed" when a
walkthrough or confirming check confirmed every lesson of the part, "Walkthrough
passed" when a walkthrough passed with an idea missed, "Needs another look", or
"Set aside", never red) using plain state words and never level numbers. A
passed walkthrough names the lessons confirmed and, if one idea was missed,
plainly notes the lesson left worked through for a short recap. A miss lowers
nothing, shows the examiner's note (or "The examiner's feedback above says
why." when none is attached), notes for a missed check that the lesson stays in
its state with a short recap on the plan, and for an exam or walkthrough shows
when it opens again; no scheduled review dates are shown.

An appealable miss carries "Think this result is wrong? Appeal it and the dean
will rule on it." and "Appeal this result". The button drafts an appeal in the
reply box addressed to the open non-examining examiner, else to the dean, and
shows a confirmation line under the box. If the box holds a draft for another
conversation, the button leaves it untouched and says so. Multiple appeals join
in the same box; if words for a closed conversation sit before them, only the
appeals move when the box turns to the appeal's recipient. Filed and ruled
entries display "Under appeal. The dean rules on it.", "Appeal decided: the
result stands.", "Appeal decided: confirmed.", or "Set aside: it counts
for nothing.", followed by the dean's reason.

Once the examiner's chapter has ended (outside a stay), a separate compact
"Next" row below the end line proposes the next step with "Start" or
"Continue", or "Done for today. If you have more time:" with the first step
beyond today's budget.

![A lesson thread beside an open lab drawer showing the task, a failed check's output, and the reading links.](img/app/lab.png)

*The lab drawer open beside a lesson. The day column folds into the "Today · 45
min" button while the drawer is open.*

**The lab drawer.** In a lesson with a lab, "Lab and reading" (`Ctrl+3`) in the
top bar opens a drawer on the right (closed at the start of each lesson); a
lesson without a lab shows its first web reading link directly in the top bar.
At 1000 px and wider, the drawer stands beside the thread (folding the day
column into "Today · <time>"), draggable within limits while keeping room for
the thread (double-click its edge to reset; width remembered across runs);
below 1000 px it opens as a focus-trapped sheet with "Close".

The drawer shows:

- the task from `README.md` (or a note when the builder has not made the lab or
  check yet), with "Open the lab folder" (verified inside the vault before
  opening) and "Run the check";
- the last check ("Not checked yet.", or "Passed" / "Not passed yet" with time
  and recording status: "Recorded", "Recorded as assisted work", or "Not
  recorded" with opsi's reason, such as a live tutor recording practice and
  labs itself);
- checker output in a figure sharing the same head strip ("Output" + "Copy")
  and right-edge fade as code figures, auto-scrolling to the bottom on new
  output and scrollable in both axes by keyboard (`Up`/`Down`/`Left`/`Right`/
  `PageUp`/`PageDown`);
- the lesson's reading links and worked example (`example.md`, rendered as
  prose, code, hints and math; file blocks are skipped).

"Run the check" runs `opsi check --json` in its own process group with a
ten-minute deadline, one check at a time across lessons. Focus moves to "Stop"
while running and back to "Run the check" when done. "Stop", closing the window
or switching vaults kills the check and records nothing. The drawer watches
only the lab's `README.md`, `example.md` and check JSON (not build folders),
re-reads `opsi lab` on changes, and keeps prior content with a note if a
re-read fails.

**Subjects.** Subjects opens as a full-window focus-trapped sheet over Home,
the thread or Settings (`Ctrl+2`, top bar "Subjects", or a subject row), with
"Close" (`Esc`). Its layout depends on the window width alone: two columns when
the sheet is 900 px or wider, one column when narrower (with "← All lessons"
restoring focus to the lesson row).

Subject tabs scroll horizontally with roving focus (`Left`/`Right` arrows wrap
and keep the active tab in view, including on resize). The head bar under the
tabs shows subject status on the left and the hold control on the right: "Not
today…" opens choices ("Not today", "Next week", "On hold", or "Pick a date…"
with a keyboard-navigable four-week Monday-to-Sunday calendar) and a held
subject shows "Resume" (remaining busy across tabs while a hold change runs).
`Esc` closes the calendar or choices before closing Subjects and returns focus
to "Not today…".

Lesson rows group by part with roving focus (`Up`/`Down` arrows) and show plain
state words (`not started`, `in progress`, `worked through`, `confirmed`, `can
teach it`), with no level numbers, score bars, percentages, `"locked"` marks,
`"waits for"` labels, or review-due notes; an unreached lesson is simply `not
started`. A part project row is labelled with `part project` (and `walkthrough
ready` or `walkthrough opens ...` once built). A faded lesson carries a quiet `fading` or `faded` hint
beside its state on Subjects and nowhere else. The keyboard-scrollable detail
pane shows the lesson's plain state, prerequisites ("Builds on ..."), a quiet
keyboard-reachable "Go over this lesson" button on lessons that are worked
through or confirmed (opening a subject-scoped tutor via
`opsi start --json --about=<node> -- tutor <topic>`, with the same blocked,
starting and failed states as any Start), reading links, and "Where this comes
from" evidence (newest first, up to 2,000 records, noting assisted work and
appeal rulings). A subject with no lessons yet shows "No lessons yet.", its
resume note if any, and "Ask the dean"; its hold and "Resume" remain in the
head bar.

**Rules that hold everywhere.**

- *One proposal per moment:* an ended chapter proposes one next step with
  "Start" or "Continue". Home and the day column can start any startable step,
  and "Ask the dean" stays in reach outside exams.
- *Drafts and targeting:* every box names who it writes to, shows its send-key
  hint while focused and able to send (hiding the hint without shifting layout
  when it cannot send), preserves leading indentation and trailing spaces while
  trimming outer blank lines, and sends nothing when blank. Typing or attaching
  a file holds the box to that conversation's run; each conversation keeps its
  own draft across switches (going Home, to Settings or Subjects, into the exam
  room or reading an ended conversation moves no draft). A closed-session draft
  carries over only when triggered by an explicit thread control with nothing
  covering the thread. While a Start is in flight (90 s timeout), the thread
  box reads "Starting…", ignores appeals, and restores on failure or exam
  start.
- *Sending and notices:* thread sends appear at once at the chapter's end as
  "Sending…" while `opsi reply --wait 30` or `opsi tell --wait 30 --run
  <start>` runs (60 s timeout, one send at a time; an `opsi` too old for
  `--run` is refused). Starting a send from a button moves focus into the
  owning box. Failed or refused sends return to the front of the draft with a
  notice under the box (deduplicated against message-row errors and closed
  headers). Send notices and Start notices/warnings are tracked separately and
  clear on edit, file removal or send. Outside the exam room, no box answers an
  exam question and no appeal is sent as an answer.
- *Blocked or busy boxes:* across all four boxes, a box locks (text field,
  waiting files, focus style and accent border) only while its own send is in
  flight. While its target session is blocked or closed, another box's send or
  a start is on its way, or an overlay covers the box, the box stays editable
  and waiting files can still be removed, while sending (button, `Enter`,
  `Ctrl+Enter`) and attaching (button, paste, drop) do nothing and a blocked
  box yields the accent to the blocked notice.
- *Exam secrecy:* open plan steps and the exam room never name which lessons an
  exam covers; names appear only with the results.
- *Whole messages and motion:* messages arrive whole. While a session works, a
  quiet "The <role> is writing" row animates three dots.
- *Accent and notifications:* only a session waiting for an answer or blocked
  on its terminal takes the accent and may notify. When notifications are on
  and the window is unfocused, the app runs `notify-send` once per new event
  with a short summary (no message text), and does nothing if `notify-send` is
  absent.

## When a terminal appears

Two moments need a terminal: a session blocked on a prompt of its own, and
first setup with a session host or agent missing.

**A blocked session.** When `opsi` reports a session as `blocked` (for example
on a permission prompt or login), the app shows one full accent notice per
view, above the thread's box, under the session's conversation on Home, or
above the exam room's question card: "Needs you in its terminal", explaining
that nothing written in the app reaches the session until answered there, with
"Show its terminal". The notice takes the accent (quieting any open question)
and app-given focus on "Show its terminal" unless the learner is typing or
focused elsewhere. Elsewhere, short accent lines mark the session in the day
plan, above the reply box, on folded chapters and on the examiner-in-progress
card.

"Show its terminal" runs `opsi sessions focus <id> --json`:

- if the host brings the session's window forward, the notice says so;
- else if `opsi` gives an attach command and `xdg-terminal-exec` is installed,
  the app opens it in the system's terminal emulator;
- else the notice shows the command in a copyable code figure to run by hand;
- else it shows opsi's reason.

While blocked, the session's box stays editable for drafts and removing waiting
files, blocks sending and attaching, and returns to normal once the session
leaves `blocked`.

**First setup.** When the session host (`herdr-core (hc)`) or an agent is
missing, first open names what is missing and lets setup finish so the learner
can install and log in from a terminal outside the app.

## Technology

The app is written in Rust (`edition = 2024`, MSRV 1.92) with GPUI and
Longbridge's [gpui-kit](https://github.com/longbridge/gpui-kit) (`=0.11.0`),
drawing its own window on each platform with no web view. It is a separate
package in `app/` so async UI code stays out of the synchronous engine.

Key parts: `ratex-*` for LaTeX typesetting with embedded KaTeX fonts,
`markdown` for prose safety checks, `notify` for vault and lab watching,
bundled fonts (`Source Serif 4`, `Geist` and `JetBrains Mono` in
`third_party/`), a custom syntax tokenizer, a window-independent model layer
unit-tested without GPUI, and ARIA roles, labels and focus traps on interactive
controls.

## What the engine gives it

- `opsi today --json` (`--minutes`): day budget, agenda steps with `start`,
  `takes`, `recap`, `absorbed`, `optional`, `capstone`, `sources`, `has_lab`,
  `started` and `daily_limit`, resume notes with `role` and `written`, upcoming
  dates, `coming_next`, `reentry`, held subjects, `channel`, and today's
  `results` (with `level_before`, `level_after`, `note`, `appeal`, `reason` and
  `next`). Resume notes' exam-secrecy rule stays a role-prompt rule, not an
  engine check.
- `opsi sessions --json`, `opsi sessions --past --json` and
  `opsi sessions focus <id> --json`: live session status (`blocked` included),
  `question`, `run`, `follows`, `examining` (true until `opsi say --results`),
  `attach`, past runs with `results` and `follows`, and focus outcomes
  (`shown`, `reason`, `attach`).
- `opsi messages --json`: messages with `kind`, `run`, `struck`, `results`,
  `delivered`, `reason`, `state`, `attachments` (`name`, `path`, `size`, `type`
  and `scale`) and `blocks` (`prose`, `code` and `file`).
- `opsi map --json`, `opsi log -n 2000 --json` and `opsi resources --json`:
  lesson states, `capstone`, `freshness` (`fading` / `faded`), `keep_fresh`,
  prerequisites (`requires`, `waits_for`), evidence records (including
  `assisted`, `ruling`, `struck` and `void`), and lesson reading links.
- `opsi lab --json` and `opsi check --json`: lab folder, task, worked example
  (`example_blocks`), `has_lab`, `can_check`, `waiting`, `last_check`
  (`passed`, `output`, `recorded`, `assisted`, `unrecorded`), and check run
  notes, warnings and errors.
- `opsi config show --json`, `opsi init`, `opsi config agent`/`role`/`channel`,
  `opsi topic hold`/`resume`, `opsi start --json` (with `--about=<node>` for
  review and recap lessons), `opsi reply --wait 30 --attach --json`, and
  `opsi tell --wait 30 --run --attach --json`: agent discovery and
  configuration, attachment limits (`attachments`), holds, session startup with
  `warnings`, and run-pinned delivery.

## What is not built

- Drawing a session's terminal inside the app window.
- Installing a session host (`hc`) or an agent from inside the app, and an
  in-app login step.
- Closed (multiple-choice) questions in the engine and exam room.
- Per-test checker verdicts in the engine and lab drawer (the drawer shows
  overall pass/fail and raw checker output).
- End-to-end screen-reader verification and input-method (IME) verification on
  every platform.
- Installers, code signing and automatic updates.

## What it leaves out

The app has no timer, points, leagues or scheduled study reminders (desktop
notifications cover only live sessions waiting for an answer or blocked on a
terminal). It does not resume a closed conversation, does not run on phones or
the web, and leaves the [fixed schedule profile](DESIGN.md#schedule-profiles)
to the terminal and the panel.

Running agents with no separate host and no terminal at all would arrive as one
more session host behind the same interface without changing the app.
