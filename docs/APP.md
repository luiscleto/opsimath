# The opsimath app

The opsimath app is a desktop window for studying with opsimath. The learner
installs it, says what they want to learn, and studies. They never open a
terminal of their own, type an `opsi` command or manage a session.

*The app is being built in [`app/`](../app/). The home page, the thread, the
day column, the exam room for open questions, results, Subjects, the lab
drawer, first open, Settings and the notice of a session blocked on its own
terminal exist. The terminal view inside the window, installing a session host
or an agent from inside the app, closed questions and installers do not.
This document is the design of the whole.*

It is for someone who wants to learn a subject properly without running agent
CLIs by hand. `opsi` still owns the record and decides what it adds up to.

## Where it sits

The app is one more surface in the [layers](DESIGN.md#layers). It talks only
to `opsi`, with `[learner] channel` on: it reads the `--json` views, shows
what sessions say and ask, sends the learner's words with `opsi reply`,
`opsi tell` and `opsi poke`, and runs a lab's check with `opsi check`. It
holds no rules. The one other thing it does
is draw a terminal [when one is needed](#when-a-terminal-appears).

It starts no agents. `opsi` starts sessions through the session host
interface, and they run under the session host, as they do for the
[herdr-app panel](../surfaces/herdr-app/). So the app works with any agent
the host can run and holds no code for a particular agent. Which agent runs
stays a setting. What the app knows about a session reaches it through
`opsi`: which sessions are open, and whether each is working, waiting or
blocked.

Sessions outlive the app: closing the window ends no session. Whether a
session survives a restart of the host or the machine is up to the host. The
app runs on any system that has a session host. It can run beside the
herdr-app panel, over the same host and the same vault.

## Build from source

Install `opsi` first so it is on `PATH`, along with `hc` to run sessions. Then
build and run the app from `app/` with Rust 1.92 or newer:

    cd app
    cargo run --locked --release

Pass a vault after `--` (`cargo run --locked --release -- ~/learning`), or
build the binary alone with `cargo build --locked --release`
(`app/target/release/opsimath [vault]`).

Platform requirements:

- **Linux:** a C compiler, `pkg-config`, and development files for
  `fontconfig`, `freetype2`, `libxkbcommon`, `libxkbcommon-x11` and `libxcb`.
  At run time, Wayland or X11 and a Vulkan or OpenGL ES driver.
- **macOS:** Xcode Command Line Tools (`xcode-select --install`).
- **Windows:** the Windows SDK (`rc.exe`, and `fxc.exe` for `--release` builds).

## First open and Settings

`opsimath <vault>` opens that vault. `opsimath` alone opens the vault it
opened last, which it keeps in its config folder beside the theme; with none,
it shows first open, in two steps.

The first asks "Where should your studies live?" with a folder such as
`~/opsimath` written out, which the learner can change, and "Choose a
folder…", the system's folder picker. A folder that is a vault already opens
as it is. Any other folder becomes a vault when the second step is done; one
that holds other files says opsimath adds its own beside them, and a file is
refused. When the vault opened last has gone, first open says so.

The second asks which agent runs the sessions. The agents are the ones
`opsi config show --json` knows: those installed can be picked, the rest say
they are not installed, and "A command of your own" comes last. One choice
serves every role. A model field follows for an agent that takes one. Folded
under "Give a role its own agent or model", each of dean, tutor, examiner,
builder and scout can have an agent, a model or a command of its own; one
sentence says that a different model for the examiner than for the tutor
keeps grading independent. The app holds no list of agents or model flags:
everything shown comes from opsi.

The app turns the learner channel on for the vault without asking, since it
needs it, and says so in one line. When opsi finds no session host, the step
names the missing program and says that sessions cannot start until it is
installed; setup can still finish. Finishing runs `opsi init` with the agent,
the model and `--channel`, then `opsi config role` for each role with its own
choice, and opens the new vault's home page, where the box to the dean starts
the dean.

Settings opens from the home page's top bar. It shows the vault's folder with
"Open another vault…", the same agents part, which saves to the open vault
through `opsi config`, and the theme. It names a role's command that runs a
program not installed here, and anything opsi finds wrong with one. Wherever
opsi refuses a change, the app shows opsi's own words. A Notifications line
turns the desktop notifications on or off; they are on until turned off, and
the app keeps the choice with the theme.

The app does not yet install a session host or an agent itself; see [when a
terminal appears](#when-a-terminal-appears).

## The window

**The home page.** The window opens on the home page when no session is open,
and the Home button in the thread's top bar returns to it at any time. It fills
the window, with no day column beside it, since it holds the day itself:

- today's plan: the time picked for today, the steps in order with a Start on
  each, the next one set larger with a filled Start, "If you have more time",
  and the dates coming up;
- "Where you left off": the resume note of the subject the next step belongs
  to, with the role that wrote it and when. An exam that spans subjects
  shows the note of the subject taught most recently. The other subjects'
  notes fold under it, one row each under the subject's name, and open in
  place;
- the subjects. Each row opens Subjects on that subject and ends in a
  chevron. It shows how many of the subject's lessons are at the target, as
  a thin bar and a count such as "2 of 5 lessons at your target", or says
  "no lessons yet", and names the next lesson. "Not today…" on the row puts
  the subject off without opening it;
- the conversations open now, each with what it is, who with and when. The
  one waiting for the learner's answer comes first, marked as now. With none
  open, one quiet line says so. Under them, "Earlier conversations" unfolds
  in place the conversations that have ended, a dean's among them, the
  latest to end first, eight at a time: each says what it was, who with,
  and when it ran and ended, such as "the tutor · Wed 25 Nov, 09:10 to 09:52
  · ended", with its message count. A conversation, open or ended, that holds
  an unsent draft says "draft" beside its count. "Older conversations" under them adds
  eight more, and the app reads as many past runs as it takes to name and
  date each, so an older exam still says what it examined; when that read
  fails, the next press of either reads again. Home works out
  only the ones it lists, and nothing while they are folded, so a vault with
  hundreds of past runs opens Home no slower;
- at the foot, a box to the dean with a draft of its own. Once the message
  arrives, the thread opens on the dean's chapter, its box showing the
  dean's own draft, if any.

The top bar holds Home and Subjects buttons, on the home page and in the
thread.

**A lesson's reading from Home.** A lesson's step in the plan that has
something to read ends its detail line with a quiet link: "Lab and reading"
for a lesson with a lab, "Reading" for one with sources, as the thread's top
bar names them. A step with neither shows no link. The link opens a sheet
with the lesson's title, its lab's task when it has a lab, and its reading,
each link with its site. The sheet offers nothing to do but open a link: the
lab folder and the check stay in the thread's lab drawer. It stands on the
right of the home page, beside the plan and between the top bar and the box
to the dean, so every Start, the box and Send stay in sight and work while it
is open. Where the window has no room for both, it covers the page as the lab
drawer covers the thread: the keyboard's focus moves to it, so no key, paste
or dropped file reaches the box it covers, and goes back where it was when it
closes. Escape, a click on the page outside it and the box, Close or the link
again closes it; another lesson's link opens that lesson in its place. The
link's words come from the step's `sources` and `has_lab` in `opsi today`, so
the link is there when Home draws and does not change while the learner looks
at it. Opening the sheet reads the lesson's sources with `opsi resources` and,
unless the step says it has no lab, its lab with `opsi lab`: the title shows
at once and the rest as the reads answer, and a quiet line says so when a read
fails.

In a wide window the plan stands beside the rest; at about 780 pixels it all
runs in one column. Starting a step, opening a conversation, sending from the
box or going back to the thread lands at the thread's end: the newest message
sits just above the reply box, which has focus. A done exam or review in the
plan is the one exception: it opens its run's chapter at the results card.
An earlier conversation opens its chapter unfolded, reaching back to its day,
with its last message in view; the box writes to whoever it would anyway.
When an exam ends with the learner in its room, the room closes onto the
thread at that exam's chapter, open at its results card, whatever session
opened meanwhile and whatever the box holds. That is the one time the app
moves the learner by itself; a learner who stepped out of the room is not
moved. A session that
ends while the learner reads it moves nothing: see the stay below.

![A lesson: the day column on the left with the day's steps and the subjects, the thread with the tutor's code, the compiler output, a short exchange and the tutor's question waiting for an answer, and the reply box addressed to the tutor, answering the question above](img/app/lesson.png)

*A lesson in a wide window. The day column lists the steps, the thread
carries the lesson, and the reply box answers the tutor's question.*

**One thread, in chapters.** Every conversation runs in one thread: the dean,
the tutor, the examiner's handoff and results, and rulings on appeals. Each
session's run is a chapter under a head that says what it was, who with and
when, such as "Lesson: Lifetime annotations · the tutor · 13:05". What the
learner reads at the bottom is the chapter of whoever the reply box writes to,
or, during a stay, the chapter of the session that ended. With no session open, that is the dean's, under a divider naming
the dean even before the dean has said anything. With two sessions of one role
open, such as tutors of two subjects, the line above the box names the
subject, and opening either conversation points the box at that one. A chapter that has just
ended stays open above it, closed by its results card or an end line, until
the learner writes to someone else or starts the next step. Every other
chapter folds to one row with its message count and opens in place on a
click; the app remembers which are open while it runs. A chapter struck from
the record is one quiet line with Show. Scrolling up reaches earlier days, one
at a time as the learner gets to them, each under its date with its chapters
folded: the day reached starts at the top of the pane, above the day the
learner was reading, and the next one waits until they scroll up again. The top bar names the chapter at the top of the pane; the line above
the box names who it writes to. A short thread starts at the top of the
window. A full one keeps its newest turn above the reply box and holds its
place when the learner scrolls up: as chapters end, fold or move, the row at
the top of the pane stays at the top. When that row goes, its chapter's head
takes its place, from the head's top line; a chapter struck while read leaves
its struck line there. In the chapter the box writes to, the
last thing above the box is that session's latest message. The only card that
may follow it is an examiner's results card, right after its feedback. The chapter that has just ended proposes the next step: one
compact row under its end line, with the Start button and the step, or the
Next row of its results card. With no session open, the reply box sends to
the dean, starting the dean if none is open.

**When the session the learner is reading ends.** The learner reads a
session when the thread is on screen and they are at its end, or scrolled up
within that session's chapter. A folded chapter's one line at the top of the
pane has nothing to read, so the chapter under it is the one they read. When that session closes having said
something, the window stays. Nothing scrolls, opens, folds or changes place by
itself, whatever other sessions then write, ask or close, and the chapter gets
its end line. The reply box does not turn to someone else. In its place the
box's area says who closed and who is open or opening next, as things are
now, with one button to go there, such as "The examiner has closed. The dean
is open and has written." and "Go to the dean". Two sessions of one role are
told apart by subject, as "the tutor (Go)", or as "another examiner". The
button has the keyboard's focus, so Enter goes on, and it lands at that
session's newest words with the box writing to it. When nobody is open next,
the area says who closed, and its button starts the next step, or, with none
left, writes to the dean; the chapter that ended proposes no step of its own
meanwhile. A session is "opening" only while it is starting and has said
nothing; one waiting on a prompt in its own terminal says so. When a tutor or
the dean hands over to an examiner, the line reads "The tutor has closed. The
examiner is open." and the button, "Go to the exam", takes the learner into
the room. An exam whose room closes stays the same way on its results card,
with the line saying who is next.

The stay ends when the learner goes anywhere by any button: that button,
"Ask the dean", an appeal, the first or a later one, opening a conversation
or a done exam, the way into the exam room, Home, Settings, Subjects, a send
or a Start. Whichever way they leave for a session, the box then writes to
where they went, as if they had picked that session, and shows that
conversation's own draft; a draft for the session that closed goes with them,
as the box's place offers. Into the exam room, the box stays as it was, since
the thread's box never writes to an examiner that examines. While the stay holds, a box with words for a session
still open writes to that session and its line names it. The stay also ends after five minutes away from the
window, once the day changes, and when the session's run is struck. Then the
window is as it would be had there been no stay. A learner who is elsewhere
when the session closes, on Home, on Subjects, in the exam room or scrolled up
in another chapter, has no stay: the box writes to whoever it would write to.

A chapter whose session has closed is read-only and says so: its head gives
when it ran and that it ended, such as "Planning · the dean · 09:50 to 14:30 ·
ended", and its last row is its end line. The open chapter's head says "now".
Folded rows and heads give each chapter's time range and message count, so
chapters of one role on one day are told apart. A message is in the chapter
of the run `opsi messages --json` gives it, which is the run that held it. The
app works out no run of its own: a message opsi gives no run belongs to no
run, and joins the chapter of its session on its day that has no run, which
takes no exam results. A
session that continues an earlier one
says "continues the conversation from 09:50" and sits right under
it. While an older chapter is in view, the line above the box says the
message is new, such as "To the dean · open now; a new message, not a reply to
the conversation above", and the first key typed scrolls the box's chapter
into view.

Every box that sends to a session takes files: the thread's reply box, the
home page's box to the dean, and the exam room's answer and its question
about the question. A picture or a file on the clipboard pastes in with
Ctrl+V, which is how a screenshot arrives; files can be dropped on the box;
and a round "+" button at the box's left edge, named "Attach files", opens
the system's file picker. It sits on the box's first line, level with the
text and the send button, and stays beside the last line as the box grows.
Tab reaches it. Each file waits above the box as a
chip with its name and size, a picture shown small, and a button that takes
it off. A file over opsi's limits, or one too many, is refused at once in
opsi's words, from the limits `opsi config show --json` gives; whatever opsi
refuses on sending, it says why, and the files stay with the text. A message
may be files alone. A pasted picture is saved to a temporary file, which the
app removes once it is sent or taken off. In the thread, a message's files
show under its words: pictures small, which open larger on a click, and other
files as a row with name, type and size, which open with the system's opener.
A file shows and opens only from its own message's folder in the vault, links
followed; any other is a row that opens nothing.

The app draws rasters only: PNG, JPEG, GIF and WebP. It draws every picture,
in the thread, the exam room, the viewer or a chip above a box, the same way.
It reads the file once, away from the window, and judges the bytes it read,
not the file's name or what the log says. Then it decodes those same bytes and
draws them. It never reads the file again to draw it, so a file changed after
it was judged is not drawn. It draws a picture only when the file is at most
64 MB and its header gives a size of no more than 4096 pixels on either side,
and more than none. It draws a GIF or WebP only when it reads all of the file
as the decoder that draws it does, by the rules opsi walks it by (see
`docs/DESIGN.md`): every block or chunk one the format defines, nothing after
the end, and each frame inside the picture at the size its own header gives.
GIF's decoder reads some broken files for ever, so a stray byte, an unknown
block or a file cut short is not drawn. A GIF or WebP of more than one frame
is decoded whole before it shows, so it is drawn only when frames times width
times height is at most 16,000,000 pixels, counted from the file without
decoding it. The app never draws an SVG, whoever sent it: an SVG is a program
for whatever draws it. A picture it does not draw is a row that says why: "too large to show
here", "pictures of this kind are not shown here" for an SVG, or "cannot be
shown here". Only a drawn picture opens in the viewer. The app keeps at most
32 decoded pictures, or 256 MB of them, and lets go first of those drawn
longest ago, their textures on the GPU too. A frame that draws more keeps all
it draws. A frame of the window that draws none of them, such as a chapter of
text, the home page, Settings or first open, lets go of them all. A chip's picture follows its file: the
app looks at the file's length and time written at most once a second while
the chip shows, away from the window, and reads the picture again when either
changed. A picture is drawn at its pixel size
divided by the `scale` opsi gives (1, 2 or 3, from a name such as
`circuit@2x.png`; 1 when opsi gives none), so a picture made at twice the size
is sharp on a dense screen and the size its maker meant on any. Neither the
thread nor the viewer draws it larger than that.

A session's files are part of what it says. The app draws the `blocks` opsi
gives each message, so a file stands where the session's words place it and
the rest follow the words. A picture shows at its drawn size, made smaller to
fit the width a code figure may run to and the height of the pane it is read
in, with its caption under it in the muted colour. Every such picture
sits on a light plate, white in the light theme and a pale warm grey in the
dark one, so a drawing of dark lines on a transparent ground stays readable;
the plate shows around an opaque picture as a thin frame. A click opens the
picture in the app's own viewer, on the same plate; a session's picture never
goes to the system's opener. Every other file of a session's shows as a row,
the same row a learner's file gets, at its place. Such a row opens with the
system's opener only when three things agree: opsi logged the file as audio,
video or PDF, the copy's extension is one of that type's, and the file's first
bytes, read when the learner clicks the row, are that type's signature. Any other row of a session's, a picture the
app does not draw among them, opens nothing. The thread, the exam room's
question card, the examiner's words under it and the results message all draw
a session's message this way. The learner's own files show as above. From an
opsi that gives no `blocks`, a session's message is its text as prose, and
its files follow it.
With an opsi that gives no limits, no box offers to attach files, and each box
has no "+" and no room kept for one.

Messages sit in a column of about 70 characters. Code and compiler output
share one block, which grows past the text column when its lines are long.
Past its widest, it scrolls sideways in its own box. It never wraps. The
learner can select and copy any text, and copied code stays plain text. Copy
gives everything selected, spaces at either end included, but no line break
at its end, except in a text box, whose own Copy takes what is selected in it.
A selection of nothing but white space copies nothing.

Nothing in prose draws a picture or loads an address. A picture arrives only
as a file of its message. Before a session's prose reaches the text view, the
app checks it with the same Markdown parser and options the view uses, in at
most six rounds. Each round escapes every mark of every picture the parser
finds, so it reads as the text it is, and turns to text every formula that
fails the rule below. When a round finds nothing to change, the app compares
the result with the text as written, read with no formulas. No picture may be
left, every formula must pass the rule, every link must go to an address that
a link in the text as written went to, and every piece of code must be as
written. Prose that fails that check or has not settled in six rounds shows as
typed, as the learner's own words do: every word, space, tab, blank line and
line break is where it was typed, lines wrap at spaces, and there is no
formula, no link and nothing drawn. A tab stays a tab, and the platform's text
shaper draws it. On Linux it reaches the next stop of four space widths from
the line's start, so a tab at the start of a line is four spaces wide and one
after a wide letter can be narrow; elsewhere it takes the platform's own
default. Selected and copied, it gives back the text as typed, tabs and all,
with each line ending a plain line feed.

The parser's work grows with the square of some marks in a paragraph:
brackets, `*`, `_`, `~`, table pipes, runs of backticks and dollars,
parentheses, which it balances at the end of a bare web address, and line
endings. The mark that opens a quote or a list item costs it about two of
them, and counts as two. Its work grows with quotes and lists nested in each
other too, and its depth grows with them. The app reads lines as the parser does: a line ends
at a line feed, a carriage return and line feed, or a carriage return alone. So
the check has limits, and prose past them shows as typed at once. Prose of at
most 4 KB, 512 such marks and 128 line endings is checked while the window
waits when it settles within four parses, which take a few milliseconds at
most. Any other prose of at most 64 KB and 2,048 such marks is checked away
from the window, in a few hundred milliseconds at most, and shows as typed
until that is done. One such check runs at a time, for the prose the window
drew last, and its result is kept with the other checked prose, at most 512
texts and 8 MB. Prose over 64 KB or 2,048 such marks shows as typed, and so
does prose whose quotes and lists may nest more than 16 deep. That depth is
counted without parsing, as at most what the parser could make of it: a line
carries on a quote with its `>` and a list item with two spaces of indentation
besides the space after a mark, opens one for each mark, and may lie in all
those open above it. Indentation alone, as in an aligned diagram, is no
nesting, and each quote counts once. So `![a](b)` shows as written wherever it is: in a sentence, a
quote, a list item, a callout, a hint, an older message or the learner's
words. Raw HTML such as `<img>` or `<b>` shows as written too. Copy gives the
text as written. Should a picture get past all that, the view is told to load
nothing for it.

The text view parses prose too, and that must not hold up the window either.
Prose within the limits for checking while the window waits is parsed there,
in a few milliseconds. Any other prose is handed to the view once the frame
is drawn, and the view parses it away from the window and shows it when it is
ready. Prose shown as typed reaches the view as code blocks, whose text the
parser keeps as it is, drawn in the words' own type, without the line breaks
after its last line. It is cut at its line breaks into views of at most 64 KB
and 2,048 lines, each parsed on its own, so a long compiler log shows in full
however large it is. Within a view it is cut into blocks of at most 4 KB and
256 lines, and a line longer than 2 KB is cut after its last space within
them, or within them when it has none: selecting walks every character of the
block an end of the selection is in, and a drag stays at a few milliseconds a
frame. A line cut so shows the cut as a line break and copies one. A selection
that crosses from one view into the next copies one more line break between
them, which matters only for text past those sizes.

A session's prose may hold callouts. A quote whose first line is `[!note]`,
`[!tip]` or `[!warning]` alone, as GitHub writes its alerts, shows as a box
with its kind named at the top and a quiet colour of its own: blue for a
note, green for a tip, amber for a warning. `[!important]` reads as a note
and `[!caution]` as a warning. The words inside are ordinary prose: they
select, and their links, code and formulas work as they do outside. A quote
with no marker stays a quote. The colours follow the ground the words sit on,
so a callout under the exam room's card reads as one on the dark ground.

A code block whose info string is `hint` is a hint. It shows closed, as a row
"Show hint", and a click or Enter on it opens it in place. It stays open
until the app closes; nothing records that it was opened. Open, it is a box
with the title "Hint" over the session's words, Markdown included, and code
in it is coloured as a figure's. A message with several hints numbers them,
"Show hint 1", "Show hint 2", and each opens on its own, in any order. A hint
is never part of a code figure and has no Copy. Tab reaches each hint, and a
screen reader hears it as a button that says whether it is open. Hints are
for lessons; one that arrives on an exam's question card draws the same. The
learner's own words never show a callout or a hint: they show as typed.

**Formulas.** Wherever a session's message is drawn, the app typesets its
formulas with RaTeX, in KaTeX's fonts and the text's ink, in both themes. A
`code` block with the info string `math` is a formula on its own line,
centred in the column. It never shares a figure with code. One wider than the
column runs as far as a code figure may; past that it sets smaller, down to
three quarters of its size, and past that it scrolls sideways. Copy, shown
while the pointer is over it, puts its LaTeX on the clipboard. In a session's
prose, `$…$` is a formula in the sentence, set on the line's baseline at the
text's size and wrapping with the line, when the parser reads it as math and
it passes pandoc's rule and GitHub's together. No letter, digit or backslash
comes just before the opening dollar, and no space just after it. No space
comes just before the closing dollar, and no letter or digit just after it.
No backtick is inside, and RaTeX parses it. In the first round, every run of
dollars outside code, outside a formula that passes, and outside the address
of a link or a picture is escaped at once when it can neither open a formula
nor close one: a letter or digit comes
before it, or a space, a digit or nothing after it, and a space or nothing
comes before it, or a letter or digit after it. So a shell prompt `$ ls`, a
price `$5` and `a$b` read as written however many share a paragraph, and an
address such as `https://docs.example/Map$Entry.html`, bare, between `<` and
`>` or in a link, keeps its dollars, even after a stray dollar earlier in its
paragraph: a backslash in a bare address would be part of it. Addresses are
found as the text is written, with no formulas read. A picture's dollars are escaped once, with its other
marks. A span
that fails has its opening dollars escaped. That can change how the parser
pairs the dollars after it in its paragraph, so a later span there whose
opening dollar could not open a formula, or that lies in code as written,
waits for the next round. Every other dollar shows as written, so `$PATH is
set to "$HOME/bin"`, `$5 ($x = 1$)` and a price beside a link or in a table
read as written, and `\$` is a dollar sign.
`$\text{cost } \$5$` is a formula: the app gives it two dollars each side,
the form the parser reads past a dollar in. Selecting and copying an inline formula gives its
source, dollars included. A formula that does not parse, or whose picture
would be over 4096 device pixels on a side, counted as RaTeX rounds them,
shows its source: on its own line as a code figure labelled `math`, in a
sentence as the text it was. A paragraph that is only `$$`, a formula and `$$`
on one line, outside a list or a quote, is a formula on its own line.
Anywhere else, `$$x$$` on one line shows as written. Inside prose, as in a
callout, an opened hint, a quote or a list item, a formula on its own lines is
typeset centred in the box, and scrolls sideways when wider than it. That is a
formula between lines of `$$`, or a `math` fence. One that does not parse, or
whose picture would be over 4096 pixels on a side on a screen four times as
dense as a plain one, shows as a code block. A formula on its own line takes one of a
few sizes as the window narrows, so resizing draws few pictures. The app keeps
the layouts and pictures of at most 400 formulas, and lets go first of those
drawn longest ago, in GPUI's store and on the GPU too. A frame that draws more
keeps all it draws, and a frame of the window that draws no formula lets go of
them all. The learner's own words are never read for formulas.

**The day column.** Beside the thread in a wide window, a column shows the
day: the time picked for today, the steps in order, "If you have more time",
the dates coming up, and the subjects. Each step that can be started has a
quiet Start on its row, so the learner can take any step, not only the one
proposed. Start runs `opsi start` with the step's `start` from `opsi today
--json` as it is. For a placement check, `start` names a lesson of its part,
so the dean, started or already open, hears which part to check. A new lesson
past the day's limit says so and waits for tomorrow.
Steps one examiner session graded are one row once done, such as "Exam and a
review · one did not pass", and open that session's chapter at its results; a
single done exam or review names its lesson. "Not today…" beside a subject
offers Not today, Next week, a date picked from the next four weeks, or On
hold until it is resumed; a subject put off shows until when, with Resume.
Dates are openings, and the column says so: nothing is lost by coming later.
Each step's title sits beside its Start, and its detail wraps on the line
below across the whole row; nothing the learner needs ends in an ellipsis.
The column's edge drags to widen or narrow it, within limits; the app
remembers the width, and a double click on the edge restores the usual one.
In a window narrower than about 1000 pixels, the column folds into a button in
the top bar, such as "Today · 45 min".

![The exam room: a dark background, a question card with a code snippet and four options, option B picked with a "Send B as your answer?" row, and below the card a short exchange asking the examiner about the question](img/app/exam.png)

*Design drawing: the exam room with a closed question. Picking an option
does not send it. Asking the examiner about the question sits under the card.*

**The exam room.** The examiner's work, which is reviews, exams and
teach-backs, leaves the thread for a room that fills the window. The room
opens when the learner goes to it: by starting the exam from the app, by the
button of a stay, by "Go to the exam" above the thread, or by the examiner's
conversation on Home. An examiner that a tutor or the dean starts takes no
one anywhere: the learner stays where they were, on Home, in Settings, in
Subjects or in a chapter, and the day column and the thread show the exam as
an open step, its question waiting like any other. Words waiting in the
thread's box stay there when the learner goes into the room, held where they
were: the thread's box never writes to the examiner while it examines, and
after "Stop for now" its line names whom it writes to, or says that session
has closed. Its
background is dark in the light theme and the dark theme alike, and a bar
across the top reads "Exam · no hints · feedback at the end". It shows no day
column, no lesson name and no reading, so the learner always knows they are
being examined. Each question sits on a raised card. Questions are numbered
without a total, since the examiner decides how many to ask. An open question
takes a plain text field. A closed question shows its options in a grid.
Picking an option does not send it: a row under the grid asks, for example,
"Send B as your answer?", and picking another option changes the choice.
Enter starts a new line in an answer; Ctrl+Enter or "Send answer" sends it.
Under the card the learner can ask the examiner what the question means. That
is not an answer, and the question stays open. "Stop for now" returns to the
thread, and what has not been examined stays due; "Back to the exam" above
the thread goes back in. There is no timer.

![The results card in the thread after the exam has ended: a review that passed, still at 4, can do alone, with the date it opens next; an exam that did not pass, with the examiner's reason, the line "Down a level: from 3, can do with help, to 2, can follow along.", what brings the exam back and an appeal button; and a Next row with the placement check and its Start button](img/app/results.png)

*Results as a card in the thread, after the examiner has closed: each
lesson's outcome, how its level moved, and the next step.*

**Results.** When the exam ends, the window returns to the thread with the
examiner's results in view, as a card. The card stands right after the
examiner's feedback, the message that ended the exam, whether the examiner is
still open or not, so whatever the examiner says after it comes below the
card. Without that message, the card stands where the grades were given. Each
entry names the lesson and says whether it passed. On a line of its own, in
the text's ink, it says how the level moved, by number and words, a drop as
plainly as a rise: "Down a level: from 4, can do alone, to 3, can do with
help.", "Up a level: from 3, can do with help, to 4, can do alone." or "Still
at 4, can do alone." A pass gives the date the lesson next opens, or says it is open now.
A result that did not pass gives the examiner's reason and what brings the
exam back. It is not red, and it carries "Think this grade is wrong? Appeal
it and the dean will rule on it." beside an "Appeal this result" button.
The button puts the appeal's first words in the reply box, addressed to the
examiner if one is open, else to the dean, after any draft the learner has
for that conversation, in the box or put aside. A second appeal joins the first in
the same box and goes where the first goes. The box holds an appeal while the
first words of any appeal in it are still there. The appeals run from the
first one's first words to the end of the box's words. When the
conversation the box was held to has closed and an appeal turns the box to
whom it goes to, only the appeals go, and the files with them when no words
come before them. Words before them stay that conversation's draft, with the
files.
Once the examiner's chapter has ended, the card ends with the next step and
its Start button, or, when nothing is left within today's time, "Done for
today. If you have more time:" and the first step beyond it. The reply box under the
card sends to the examiner, so the learner can ask about any result with the
card still in view.

![A lesson with its lab: the thread on the left and a drawer on the right with the lab task, buttons to open the lab folder and run the check, the checker's verdict per test, the reading and a worked example](img/app/lab.png)

*Design drawing: the lab drawer open beside a lesson. The day column has
folded into the "Today · 45 min" button.*

**The lab drawer.** A lesson with a lab has a "Lab and reading" button in the
top bar; a lesson without one shows only its reading link. The button opens a
drawer on the right of the thread. A lesson starts with it closed.

- The task, from the lab's `README.md`, under its own heading, with "Open the
  lab folder", which opens the system's file manager, and "Run the check".
  A lab the builder has not made yet, or one with no check, says so.
- The last check: passed or "Not passed yet", when it ran, and whether it was
  recorded, recorded as assisted work, or not recorded. Under it, what the
  checker printed, in a code figure with Copy that scrolls both ways and opens
  at its end, where test runners sum up.
- The lesson's reading, each link with its site.
- The worked example, when the lab has one.

"Run the check" runs `opsi check --json` away from the window, with a deadline
of ten minutes. While it runs the button says so, and Stop ends the check and
everything the checker started; nothing is recorded then. Closing the window
or opening another vault ends it the same way. One check runs at a time: the
drawer of another lesson says which lesson is being checked. Afterwards the
drawer reads `opsi lab` again and shows what it says. The app decides nothing
about passing. When opsi refuses or the checker cannot run, the drawer gives
opsi's reason, and any notes or warnings opsi has about a check that ran.

While a tutor is open for the lesson, a check the learner runs records
nothing: opsi leaves the record to the tutor, since only it knows whether it
helped. Under the result the drawer says so, as "Not recorded: your tutor
records your practice and labs, since only it knows whether it helped. Tell
it what you did." Every check not recorded says why, from what `opsi lab`
keeps of it. The app tells no session of a check: the learner says in the
thread how it went, as for any other work.

The drawer follows the lab's task, its worked example and the check opsi
keeps, so a check the tutor runs shows too; the lab's build folders are not
watched. When `opsi lab` cannot be read again, the drawer says why and keeps
what it showed.

While the drawer is open, the day column folds into its button, so the thread
keeps its width. The drawer's edge drags like the day column's, and the app
remembers the width. In a window narrower than about 1000 pixels the drawer
opens as a sheet over the thread, with Close.

**Subjects.** Subjects opens as a sheet over the thread or the home page, from
the top bar's Subjects button or a subject's row, with the day column still
in view. It lists each subject's lessons by part, with each lesson's
level, what is due and when its next review or exam opens. Opening a lesson
shows its level and the evidence that earned it, such as "Exam passed Thu 5
Nov, graded by the examiner", and its recall. A lesson with low recall is
marked "fading" in the list. A lesson at the target level says "At your
target. Reviews keep it there." A subject with no lessons yet shows one pane
instead of the list: "No lessons yet.", the note from its last session when
there is one, "Ask the dean" to plan it, and, while it is on hold, its hold
with Resume.

**Rules that hold everywhere.**

- One proposal per moment. The chapter that has just ended proposes one next
  step with a Start button: the row under its end line, or the Next row of
  its results card. It always offers a step when one can be started: today's
  next, else the first beyond today's time. The day column and the home page
  can start any other. Outside an exam, "Ask the dean" stays in reach to
  change the plan.
- The learner can always write to whoever they are with: the dean before a
  session starts, the tutor in a lesson, the examiner during an exam (under
  the question card) and after it (under the results). The reply box names
  who it sends to. While a box has focus, a line under it says which keys
  send. Every box sends what was typed as it was typed, the first line's
  indentation and the last line's spaces too, without the blank lines
  before and after the words; a box of nothing but white space sends
  nothing. opsi keeps the learner's words the same way.
- What the learner types goes to the session the box named when they began
  typing: that session's run, by its id and start. A file attached to an empty
  box holds it the same way, and attaching or removing a file never moves a
  box already held to someone. Words or a file that land during a stay are
  held to the run that closed.
- A draft, its words and its files, belongs to the conversation it was
  written in. Each open session keeps its own, and so does the dean that
  starts when the learner sends; a draft written before any dean was open
  is the open dean's as soon as one opens, wherever it waits, and stays that
  dean's when it closes. Going to another conversation by any way,
  Home's list, the hand-off's button, "Ask the dean", a Start or a send from
  Home's box to the dean, puts the draft aside and shows that conversation's
  own, or an empty box. Coming back shows the first draft again, as it was
  left; so does the box when it turns to that session by itself, as when the
  session asks. Going Home, to Settings or Subjects, into the exam room or
  reading an ended conversation moves no draft. While a Start is on its
  way the box is empty and takes no words, files or appeals, its line says
  "Starting…" and names nobody, its placeholder says it opens once the
  session has started, and Send shows as it does with nothing to send; the
  learner can still go anywhere meanwhile, and no draft moves. Once the
  session has started, the box shows that session's draft, then the draft
  the press of Start took along, if any; a start that did not happen, or an
  exam, leaves that draft as it was. If opsi's answer to a start does not
  come, the box comes back when its time is up, and a start that failed
  gives the box back before the views are read again. A file dropped or
  pasted goes to the conversation the box shows then, and a file picked to
  the one it showed when the picker opened, even if the box shows another
  by the time it is read, or a Start is on its way. When two
  drafts of one conversation join, the earlier comes first and a file is
  kept once; files past opsi's limits stay, and the box says why opsi
  would refuse them, so the learner takes off the ones they choose.
- If the session a draft was written for closes first, the box says so and
  sends nothing until the learner clears it or chooses someone else. Such a
  draft goes where the learner goes only when they press a control of the
  thread that takes it, with the window in use and nothing over the thread:
  the hand-off's button takes the words and files to the session it goes
  to, as "Ask the dean" takes them to the dean and a Start in the thread to
  the session it starts, after any draft that session had. Leaving any other
  way, it stays with its ended conversation, which says "draft" among
  Home's earlier conversations, and opening that conversation shows it in
  the box again. A conversation that ended before its session said anything
  is listed there too while it holds a draft, and reads "nothing said"
  where an open one that has said nothing reads "nothing said yet". The line above the box always names
  whom Send writes to, and when that is nobody it says why. Clearing the box leaves the hand-off alone.
  Send takes the words and files out of the box at once: they show in the
  thread, quieter, after the last message of their conversation's chapter
  with "Sending…", while that chapter is unfolded, until opsi answers, and
  the box is free for the next message, though Send waits while any send is
  on its way. "… is writing" shows only under the conversation the send
  went to.
  Once they arrive they are gone from every draft. If they do not, they go
  back to the front of that conversation's draft, in the box when it shows
  that conversation and put aside otherwise, and the line under the box
  says why: "It is back in your draft." A send refused because its session
  closed, while the learner stays on that session or was reading it at the
  thread's end with nothing in the box, comes back into the box under the
  hand-off, held to that session, without the notice, since the line above
  the box says that session has closed; the hand-off's button takes it
  along. Another box, whose words never left
  it, says "Your message is still in the box." This holds wherever the
  learner went meanwhile, for a dean the
  app starts first, whether the start or the delivery failed, and when the
  session closes before opsi answers. A message to a session that is not an answer goes with
  `opsi tell --run <start>`, the run's start as `opsi sessions --json` gives
  it, and for a dean the app has just started, as `opsi start --json` gives
  it. opsi refuses it when the id or name now belongs to a later run, and
  sends an answer or a message only into the terminal the session was
  registered with. When opsi refuses a send because its run has closed, the box
  turns to closed at once, whether or not the sessions read after the send
  succeeds, and the line above the box is the one line that says so: the
  refusal does not show under the box while that line says the same role has
  closed. It shows when the line says something else as it arrives, as when
  the learner asked the dean while the send was on its way. Typing, taking a
  file off, appealing or asking the dean clears it. Text typed while the app starts a dean is held to the run
  `opsi start --json` gave, not to whichever dean is open later. A start that
  gives a reason sends nothing, and the box says why. A start that worked
  but came with warnings in `opsi start --json`, such as a session it could
  not close, opens the session and turns the box to it as usual, and a quiet
  line under the box gives the warnings. What a press of Start leaves, "Could
  not start it" with opsi's reason or the warnings of a start that worked, is
  kept apart from what a send leaves, so neither replaces the other. It shows
  under the box on screen, the thread's, the home page's or the exam room's,
  wherever Start was pressed and wherever the learner went while it ran, below
  a send's notice when both show. It goes when Start is pressed again, and when
  the learner types, takes a file off or sends. An `opsi` too old to take `--run` gets no
  message: the app says it is too old, and never sends without the run; when
  it found that out after opening a dean, it says a dean was opened. Outside the exam room the box
  never answers an exam question, and an appeal is never sent as an answer.
- Open steps do not name what an exam covers. The day lists "Exam and two
  reviews", and the exam room shows no lesson name. The names come with the
  results.
- Messages arrive whole. While a session works, the thread shows one quiet
  row, such as "The tutor is writing", whose three dots brighten in turn, as
  do the exam room's while the examiner writes. Nothing streams in.
- One signal gets the accent colour and may notify: a session waits for the
  learner, with a question or on a prompt in its own terminal. Everything else
  waits on screen. When a question opens or a session becomes blocked while
  the app's window is not the one in use, the app shows one desktop
  notification through `notify-send`, such as "The tutor is waiting for your
  answer" or "The tutor needs you in its terminal", with no message text in
  it. It sends one per event, none for what the learner did, none while the
  window is in use, and none on a system without `notify-send`.
- When `opsi` refuses to deliver a message, the app says why and what happens
  next in plain words, and names a session by its role.
- A link in anything a session wrote, a reading or a lab's files opens only
  when it is a web address, `http` or `https`, and shows where it leads before
  it is followed. Any other link reads as plain text.

## When a terminal appears

Two moments need a terminal: a session blocked on a prompt of its own, and
first setup with a session host or an agent missing.

**A blocked session.** A session can stop on a prompt in its own terminal,
such as a permission question or a login. opsi then gives its status as
`blocked`, and nothing the learner writes in the app reaches it. Each view
then says so once, in full and in the accent colour, as it does a question
waiting for the learner: "The tutor is waiting on a prompt in its own
terminal, such as a permission question or a login. Answer it there; nothing
you write here reaches it until then." In the thread that is the row above
the box, on the home page it is under the session's conversation, and in the
exam room it is above the question. Everywhere else it is one accent line:
"needs you in its terminal" under the session's step in the day column and
the home page's plan, "· waiting on a prompt in its own terminal" on the line
above the box, and a line under the folded chapter of another blocked
session.

The full notice has one button, "Show its terminal", which runs `opsi
sessions focus <id> --json`:

- When the host brings the session's window forward, the notice says so.
- Otherwise opsi gives the command that attaches a terminal to the session.
  The app runs it in the system's terminal emulator through
  `xdg-terminal-exec`, when that program is installed.
- Without it, the notice shows the command in a code figure with Copy, and
  says to run it in a terminal and answer the prompt there.
- When opsi cannot show it at all, the notice gives opsi's reason.

A message sent meanwhile is refused by opsi, and the box says why in opsi's
words, as for any refusal; the message stays in the box. Once the session
leaves `blocked`, the notice goes.

The app does not yet draw a session's terminal inside its own window.

**First setup.** When the app looks for a session host and an agent and finds
one missing, first open names what is missing. The app does not install them
itself, and does not yet open a terminal of its own on the install and login
steps. After setup, the first run is to hand over to the dean, and the day
column to become a "Getting started" list that ends with the first day.

## Technology

The app is written in Rust with GPUI and Longbridge's
[gpui-kit](https://github.com/longbridge/gpui-kit), and draws its own window
on each platform, with no web view. It lives in this repository as its own
package, because a desktop app needs async code and the engine has none.

Four things are not yet proven on this stack. Each is tested before the app
is built on it:

- a long conversation of rich text and code that scrolls smoothly;
- text input through an input method;
- a screen reader reaching a message and the reply box;
- a terminal view attached to a running session.

The first release does not have to work with a screen reader, but the stack
must not rule one out. A gap in the component library can be closed later. A
gap in the platform layer cannot.

The app is built in this order. First it runs on sessions as they are today,
with the thread, the day column, the exam room, results, Subjects and the lab
drawer. Then come the terminal view for blocked sessions and the first run.
A blocked session already says so and offers to show its terminal outside
the window.
Then closed questions and asking the examiner about a question. Installers,
signing and updates come last.

## What the engine gives it

- `opsi today --json` gives each result the grader's note, the lesson's level
  before and after it, and what brings it back or opens next (`next`). The
  agenda counts what one examiner session takes (`takes`), today's work and
  what lies beyond today's time each on its own step, so the day can list
  "Exam and two reviews" without reading lesson names. Each lesson step says
  how many sources it lists (`sources`) and whether it has a lab
  (`has_lab`). Each resume note says which role wrote it and when.
- `opsi map --json` gives the target level, and for each lesson the lessons
  it requires and those it still waits for.
- `opsi lab <topic> <node> --json` gives a lesson's task, worked example,
  folder and last check with the checker's output, and why a check was not
  recorded. `opsi check --json` runs the checker and says what became of the
  check, with the checker's output left to `opsi lab`.
- `opsi sessions --past --json` gives each run's results, for the results
  card of a past chapter.
- `opsi messages --json` gives each file sent with a message: its name, its
  path from the vault's root, size, type and SHA-256. It gives each message
  `blocks`, which the thread draws as described above, and for each picture
  its pixel `width`, `height` and `scale`. `opsi lab --json` gives the worked
  example's `example_blocks` the same way. `opsi config show --json` gives the
  limits on files, `attachments`, and only an opsi that can attach files gives
  it.
- `opsi sessions --json` gives each examiner run `examining`, true until it
  posts its feedback with `opsi say --results`, so the exam room closes on it
  rather than on the plan.
- `opsi sessions --json` gives each session its status, `blocked` among
  them, and `attach`, the command that attaches a terminal to it as a list of
  words. `opsi sessions focus <id> --json` asks the host to bring the
  session's window forward and answers whether it did (`shown`), why not
  (`reason`), and `attach` while the session is live.
- The resume notes for "Where you left off" do not name what an exam covers.
  That is a rule of the role prompts, not a check in the engine; the notes are
  the sessions' own words.

## What the engine will provide

None of these exists yet. Each serves the panel too.

1. A way to ask the examiner about a question without answering it, which
   leaves the question open.
2. Closed questions: a question with options, and a reply that names one.
3. Whether a passing practice or lab record was assisted, and so did not
   count toward level 3, shown to the learner.
4. The checker's verdict for each test, where the lab's checker reports
   tests one by one.

## What it leaves out

The app has no timer, points, leagues or reminders to study. It does not
resume a closed conversation, and it does not run on phones or the web. The
[fixed schedule profile](DESIGN.md#schedule-profiles) stays in the terminal
and the panel.

Running agents with no separate host and no terminal at all would arrive as
one more session host behind the same interface. The app would not change.
