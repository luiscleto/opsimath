# opsimath panel for Herdr

A read-only [Herdr app](https://herdr.dev) mod that shows where a learner is:
the focus node, reviews and gates due, reading for the focus node, levels per
node, and live sessions. It runs `opsi today`, `map`, `sessions` and
`resources` with `--json` in the vault and draws what they return. It refreshes
when the vault changes and once a minute.

<img src="panel.png" alt="The panel beside a session: the focus node, reviews and gates due, reading, and the map" width="304">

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
