# opsimath panel for Herdr

A [Herdr app](https://herdr.dev) mod that shows where a learner is: the focus
node, reviews and gates due, reading for the focus node, levels per node, and
live sessions. It runs `opsi today`, `map`, `sessions` and `resources` with
`--json` in the vault and draws what they return. It refreshes when the vault
changes and once a minute.

When the vault has `[learner] channel = true`, the panel opens with the
conversation: what the sessions said and asked through `opsi say` and
`opsi ask`, and the learner's replies, oldest first. A line marks each change of
session. Text is shown as plain text. Fenced code, code indented by four
spaces, and backtick spans use the terminal font. The learner's replies show as
typed. Under the messages, a state line says whether a session is waiting
for an answer, working, quiet or blocked, and the box below it sends the
answer with `opsi reply`. Enter sends and Shift+Enter starts a new line. A
reply waits up to 30 seconds for a working session. If opsi refuses it, the
text stays in the box with opsi's reason. A quiet session has a Poke action
(`opsi poke`), and a blocked one has Show terminal. New messages appear within
about a second. The plan, reading, map and sessions follow below the
conversation.

<img src="panel.png" alt="The panel beside a session: the focus node, reviews and gates due, reading, and the map" width="304"> <img src="conversation.png" alt="The panel with the channel on: an examiner's question with a code block, the reply box, and the plan below" width="304">

## Install

Link the mod folder into Herdr's mods:

    ln -s "$PWD/surfaces/herdr-app/opsimath" ~/.config/herdr-app/mods/opsimath

Or copy it there. `opsi` must be on your PATH.

## Open it

As a tab whose only pane is the panel:

    herdr-app do tab.new --mod opsimath --props '{"vault":"~/learning"}'

Or beside the focused pane:

    herdr-app do pane.split --direction right --mod opsimath --props '{"vault":"~/learning"}'

`vault` is the vault folder. Click a source to open it in the browser, and a
session to bring its tab to the front.

The panel needs no settings of its own. It writes to the vault only through
`opsi reply` and `opsi poke`.
