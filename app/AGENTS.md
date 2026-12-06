# The opsimath app

A desktop window over the `opsi` binary, written with GPUI and gpui-kit. It
reads `opsi ... --json` views and sends the learner's words with `opsi reply`,
`tell` and `start`. It links no engine code and holds no rules. Design:
`../docs/APP.md`.

    opsimath [study-folder]

## Layout

    src/main.rs          arguments, fonts, theme, background setting writes, and the
                         window, which holds first open or the open vault
    src/views.rs         the JSON views of opsi, as types, and the last good read of one
    src/views/           the types of one or a few views each:
      messages.rs        messages, and the answers to reply, tell and start
      sessions.rs        open sessions, past runs, and what focus did
      today.rs           the day's plan, resume notes, coming dates, today's grades
      map.rs             the map, the log and a lesson's reading
      lab.rs             a lab and its checks
      config.rs          the vault's agents, attachment limits, the session host
    src/alert.rs         desktop notifications, through notify-send where there is one
    src/opsi.rs          runs opsi, without the caller's session variables, and
                         stops a lab's check with all it started
    src/model.rs         what the window shows, worked out from opsi's views: names
                         what the app takes from the modules below, and the views
                         they all read
    src/model/           one part each, with its tests beside it:
      place.rs           where the learner is: the exam they went to, the stay, whom
                         the box is held to; changed only by `step`, one event at a time
      recipient.rs       who the reply box writes to, and what stays after a send
      reply.rs           what typing, a file, an appeal and a finished send do to
                         the reply box's pin, appeals, files and notice, `BoxGate` /
                         `BoxMode` for all four boxes' send/attach/lock rules,
                         `focus_after_remove`, and `focus_box_on_send`
      aside.rs           the thread box's drafts, one to a conversation, those put
                         aside while it writes elsewhere, and the send on its way
      chapters.rs        what each session's run said, as the thread's chapters,
                         speaker grouping, struck lines and row auto-focus rules
      rows.rs            which chapters fold, earlier days, where the thread lands
      day.rs             the day's steps, what is coming up, the step proposed next
      reading.rs         a lesson's reading from Home: a step's link, where the
                         sheet stands, what the sheet has read of its lesson
      motion.rs          how the dots beside "is writing" brighten in turn
      pictures.rs        how large a session's picture draws
      results.rs         the results card of an examiner's run
      room.rs            the exam room, its focus policy and its scroll state
      subjects.rs        the Subjects sheet: lessons, evidence, sheet width and columns
      home.rs            where the learner left off, and the open conversations
      keys.rs            unified layer stack (`Layers`, `LayerInput`), keyboard
                         shortcuts, Escape order, focus-trap priority, top-bar
                         prominence, `box_takes_page_key` and `exam_card_in_view`
      alerts.rs          blocked sessions, notifications, showing a terminal
      lab.rs             the lab drawer's words, and where the drawer stands
      words.rs           numbers, lists, levels, days, headings and links in words
      fixtures.rs        what the model's tests are built from
      walk.rs            a test that walks short sequences of what the learner and
                         the sessions do to the thread's box
    src/syntax.rs        the colours of code and compiler output, as tokens
    src/terminal.rs      opens a terminal on a blocked session, through the system's
                         terminal emulator
    src/window.rs        the window's state, `Workspace`, where it is made, and what
                         its modules share: key hints and a page's frame
    src/window/          what the window does, one concern to a file:
      loading.rs         reading opsi's views, and watching the vault
      sending.rs         what the boxes send, and the notice when a send did not arrive
      starting.rs        starting a step, the day's minutes, putting a subject off
      attachments.rs     files in the boxes, and a message's files in the thread
      terminals.rs       sessions blocked on a prompt in their own terminal
      lab_drawer.rs      the lab of the lesson the box writes to, and its check
      subjects_sheet.rs  the Subjects sheet
      settings_page.rs   the Settings page, and switching the theme and notifications
      home_page.rs       the home page and the ways off it
      reading_sheet.rs   the reading panel a lesson step's link opens on Home (in-flow
                         beside the plan at two columns, or a covering sheet below), the
                         reads it makes when it opens, and its focus
      thread_pane.rs     the thread's top bar, rows and reply box, and reaching back
                         to earlier days
      layout.rs          what shows where as the width allows, Escape and global
                         shortcuts, overlays and focus traps, the shared top bar, the
                         exam room's view, the day column and its resize edge
    src/send.rs          what a send does through opsi, and what the boxes show when a
                         send did not arrive or a start did not simply work
    src/watch.rs         what the app watches in the vault, and which writes matter
    src/controls.rs      the app's controls: buttons (filled, quiet, icon), links,
                         choices, input frames, disclosure marks, focusable regions
                         and roving items, `OnKey`, scroll wrappers (`scroll_y`,
                         `scroll_x`, `reveal_in_scroll`, `scroll_to_bottom`,
                         `on_page_scroll`, `on_page_scroll_boxes`, `on_page_scroll_with`,
                         `scroll_area_by_key`, `PAGE_STEP`), focus helpers (`give_focus`,
                         `focus_for_input`, `focus_layer`, `clear_app_focus`,
                         `begin_frame`), tooltips (`with_shortcut`, `tooltip`) and
                         the shared focus ring
    src/topbar.rs        the one top bar shared by Home, the thread, and Settings
    src/thread.rs        draws the thread's rows: what every row needs, and which module
                         below draws each kind
    src/thread/          one kind of row each:
      messages.rs        what sessions and the learner said
      chapters.rs        chapter heads, date lines, end lines, the writing row
      cards.rs           the "Exam in progress" card, the next step's row and the
                         results card with its appeals
      blocked.rs         the notice of a session blocked on its own terminal
      prose.rs           Markdown in a voice, and links that open only web addresses
      figures.rs         code figures, with Copy and syntax colours
      asides.rs          callouts in prose, and hints that open when asked
      formulas.rs        formulas on their own line and in a sentence, typeset
    src/markdown.rs      the blocks opsi split a message into, as figures, formulas
                         and hints, the kinds of callout, and the learner's words as
                         Markdown
    src/math.rs          the rule a formula in a sentence passes, and a formula
                         typeset by RaTeX into a picture with its baseline
    src/room.rs          draws the exam room
    src/subjects.rs      draws the Subjects sheet
    src/hold.rs          draws the subject hold control ("Not today…" and Resume) in Subjects
    src/day.rs           draws the day column and the day's parts of the home page
    src/lab.rs           draws the lab drawer
    src/home.rs          draws the home page
    src/lesson_sheet.rs  draws a lesson step's link to its reading, and the sheet it opens
    src/drafts.rs        files waiting in a box: opsi's limits, what a send keeps,
                         and the app's own copies of pasted pictures
    src/confine.rs       where a file or folder opsi names really is, and whether it
                         lies inside the vault
    src/picture.rs       whether the window may draw a picture: a raster, by its own
                         bytes and the size its header gives, and a GIF or WebP only
                         when its blocks or chunks read whole as its decoder reads
                         them; a file's stamp, and the pictures the window keeps
                         drawn and when it lets them go
    src/picture/
      moving.rs          tests that GIFs and WebPs are judged as `image` decodes them
                         and as opsi's walk reads them
    src/viewed.rs        prose as the text view is given it, checked with the view's
                         own Markdown parser: no picture, and only formulas that pass;
                         the limits that keep the check cheap, and the prose waiting
                         to be checked away from the window
    src/files.rs         draws files: chips, the "+" attach button, the learner's
                         files, a session's files at their place, the picture viewer
    src/settings.rs      what the app remembers between runs, in the config folder
    src/scratch.rs       for tests: a folder a test makes, removed when it is done or fails
    src/setup.rs         what opens at launch, and what first open and Settings send
                         to opsi for the learner's choice of agents
    src/setup_view.rs    draws first open and Settings: the form's shared pieces
    src/setup_view/      one page or part each:
      first_open.rs      first open: the folder, then the agents
      agents.rs          the agents part of first open and Settings
      settings.rs        Settings: the study folder, its agents, theme, notifications,
                         `shortcuts_section` and `leave_prompt` ("Leave without saving?")
    src/theme.rs         the palette, `Ground::{Page, Room}` and the bundled fonts
    src/theme.json       the same colours for gpui-kit's components
    tools/               demo vault (`demo-vault.sh`) and private headless sway
                         (`session.sh`, `session-inner.sh`, `sway.conf`, `shot.sh`,
                         `in.sh`)

The fonts are embedded from `../third_party/`.

## Checks

Run these in `app/`:

    cargo fmt --check
    cargo clippy --all-targets -- -D warnings
    cargo test

Run all three before reporting work as done, and quote their last lines. Run
the root checks too when the change touches anything outside `app/`.

## Code

Plain Rust, written to be read by people new to Rust.

- No macros of our own. Derives are fine, including GPUI's `Action`.
- Async only where GPUI needs it: `cx.spawn` for work that waits, with
  blocking calls such as running `opsi` inside `background_executor().spawn`.
- No trait objects or generics unless a function needs them. Boxed click
  handlers are the exception GPUI asks for.
- Logic that needs no window lives in `model.rs` and `model/`, `views.rs` and `views/`,
  `syntax.rs`, `markdown.rs`, `math.rs`, `setup.rs`, `settings.rs`, `drafts.rs`, `confine.rs`,
  `picture.rs`, `viewed.rs`, `send.rs` and `watch.rs`, and is tested there. Drawing code stays out of them.
- Comments are rare: only a reason the code cannot show.
- Errors use `anyhow` with context. No `unwrap` or `expect` outside tests.
- `use gpui_kit::*` brings in GPUI's `test` attribute, which hides the
  standard one. Test modules import what they need by name instead of
  `use super::*`.
- Never chain `.track_focus(&handle)` by hand onto a control returned by
  `controls.rs`: GPUI ignores `.tab_index` and disabled gating once
  `tracked_focus_handle` is set. Use `controls::with_focus` or
  `controls::focusable_roving` instead.
- Ask before adding a dependency. GPUI is pinned through `gpui-kit = "=0.11.0"`,
  whose `gpui-base` requires `gpui-pre =0.3.14`. Upgrade both on purpose.

## Trying it

`tools/session.sh` starts a private headless sway (using `tools/session-inner.sh`
and `tools/sway.conf`). Run it in the background, send keys with `tools/in.sh`,
and photograph a scene with `tools/shot.sh`:

    tools/session.sh &
    tools/shot.sh lesson dark /tmp/lesson-dark.png

`tools/demo-vault.sh` builds the vault each scene runs on, with a stand-in
`hc`, so no real agent session starts and no display is needed.
