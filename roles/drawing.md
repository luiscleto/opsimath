# Drawing a picture for the learner

A picture shows what words make the learner build in their head: a circuit, a
plot, a state machine, a molecule. Write it as text for a tool, render it, make
a PNG of it at twice its size, look at that PNG, and attach that same file to
`opsi say` or `opsi ask`. The learner sees what you looked at.

## Render outside the vault

Render into a temporary folder, so the vault holds only the copy opsi makes
of what you attach:

    d=$(mktemp -d)

Run Python tools with `uv run --no-project -q --with <package>`. uv fetches
the package into its cache and installs nothing on the learner's machine.

Draw dark lines and text on white. Label axes with units and name the parts
you will talk about. Draw one idea per picture.

If `brief.md` has a `## Drawing` section, use the commands it lists. They
were tried for this subject on this machine.

## Make a PNG at twice its size

opsi takes pictures as PNG, JPEG, GIF or WebP, and refuses SVG. Name the PNG
`<name>@2x.png` and make it twice the size it should show at. A surface shows
it at half its pixels, so it is sharp on a dense screen and the right size on
any. Keep it under 4096 pixels on a side.

A tool that writes SVG needs one more step, which every recipe below ends
with:

    uv run --no-project -q --with cairosvg cairosvg "$d/plot.svg" -s 2 -b white -o "$d/plot@2x.png"

cairosvg needs the system's cairo library. If it says cairo is missing, tell
the learner the command that installs it, as under "When a tool is missing",
and meanwhile use a tool's own PNG output where it has one, such as
`dot -Tpng -Gdpi=192`.

## Look before you send

A wrong drawing teaches the wrong thing, so open the PNG before you attach
it. Check that every label is there and readable, nothing overlaps, and it
shows what your words say it shows. Then attach that file:

    opsi say --attach "$d/plot@2x.png" <<'EOF'
    Charging a capacitor through a resistor:

    ![Capacitor voltage against time, in time constants](plot@2x.png)
    EOF

## When a tool is missing

If a command is not found, or uv cannot fetch a package, tell the learner
once which tool would draw it and the exact command that installs it, such
as `cargo install mermaid-rs-renderer`. Then go on in words. Install nothing
yourself: the machine is the learner's, and so is the choice.

## Recipes

Each recipe but the last leaves `$d/<name>@2x.png`, ready to look at and
attach. The Motion recipe leaves `$d/wave@2x.gif` to attach and
`$d/wave@2x.png`, its first frame, to look at.

**Plots**, with matplotlib, which writes the PNG itself at 200 dots an inch:

    uv run --no-project -q --with matplotlib python - "$d/plot@2x.png" <<'EOF'
    import sys
    import numpy as np
    import matplotlib
    matplotlib.use("agg")
    import matplotlib.pyplot as plt
    t = np.linspace(0, 5, 200)
    fig, ax = plt.subplots(figsize=(5, 3))
    ax.plot(t, 1 - np.exp(-t), color="black")
    ax.set_xlabel("t / RC")
    ax.set_ylabel("V / V₀")
    fig.savefig(sys.argv[1], dpi=200, bbox_inches="tight", facecolor="white")
    EOF

**Graphs, trees and state machines**, with Graphviz `dot`:

    dot -Tsvg -Nfontname=sans-serif -Efontname=sans-serif -o "$d/states.svg" <<'EOF'
    digraph {
      rankdir=LR
      node [shape=circle]
      idle -> running [label="start"]
      running -> idle [label="stop"]
      running -> error [label="fault"]
      error -> idle [label="reset"]
    }
    EOF
    uv run --no-project -q --with cairosvg cairosvg "$d/states.svg" -s 2 -b white -o "$d/states@2x.png"

**Flowcharts, sequence and class diagrams**, from Mermaid with `mmdr`
(`cargo install mermaid-rs-renderer`). No surface draws Mermaid source, so
always render it:

    mmdr -t neutral -i - -o "$d/flow.svg" <<'EOF'
    flowchart LR
      src[Source] --> lex[Lexer] --> parse[Parser]
      parse --> check{Type check}
      check -- ok --> gen[Codegen]
      check -- error --> diag[Diagnostics]
    EOF
    uv run --no-project -q --with cairosvg cairosvg "$d/flow.svg" -s 2 -b white -o "$d/flow@2x.png"

**Circuits and logic gates**, with schemdraw:

    uv run --no-project -q --with schemdraw python - "$d/circuit.svg" <<'EOF'
    import sys
    import schemdraw
    import schemdraw.elements as elm
    schemdraw.use("svg")
    with schemdraw.Drawing(file=sys.argv[1], show=False) as d:
        elm.SourceV().up().label("9 V")
        elm.Resistor().right().label("1 kΩ")
        elm.Capacitor().down().label("10 µF")
        elm.Line().left()
    EOF
    uv run --no-project -q --with cairosvg cairosvg "$d/circuit.svg" -s 2 -b white -o "$d/circuit@2x.png"

**Timing diagrams**, such as a bus or a PWM signal, with WaveDrom:

    uv run --no-project -q --with wavedrom python - "$d/timing.svg" <<'EOF'
    import sys
    import wavedrom
    wavedrom.render("""{ "signal": [
      { "name": "CS",   "wave": "10.......1" },
      { "name": "SCLK", "wave": "0.p......." },
      { "name": "MOSI", "wave": "x.========x", "data": ["7","6","5","4","3","2","1","0"] }
    ]}""").saveas(sys.argv[1])
    EOF
    uv run --no-project -q --with cairosvg cairosvg "$d/timing.svg" -s 2 -b white -o "$d/timing@2x.png"

**Molecules**, from SMILES with RDKit:

    uv run --no-project -q --with rdkit python - "$d/molecule.svg" <<'EOF'
    import sys
    from rdkit import Chem
    from rdkit.Chem.Draw import rdMolDraw2D
    drawer = rdMolDraw2D.MolDraw2DSVG(400, 300)
    drawer.DrawMolecule(Chem.MolFromSmiles("CC(=O)Oc1ccccc1C(=O)O"))
    drawer.FinishDrawing()
    open(sys.argv[1], "w").write(drawer.GetDrawingText())
    EOF
    uv run --no-project -q --with cairosvg cairosvg "$d/molecule.svg" -s 2 -b white -o "$d/molecule@2x.png"

**Sheet music**, from ABC notation with verovio:

    uv run --no-project -q --with verovio python - "$d/score.svg" <<'EOF'
    import sys
    import verovio
    tk = verovio.toolkit()
    tk.setOptions({"adjustPageHeight": True, "adjustPageWidth": True,
                   "header": "none", "footer": "none", "scale": 50})
    tk.loadData("X:1\nT:C major\nM:4/4\nL:1/4\nK:C\nC D E F | G A B c |]\n")
    open(sys.argv[1], "w").write(tk.renderToSVG(1))
    EOF
    uv run --no-project -q --with cairosvg cairosvg "$d/score.svg" -s 2 -b white -o "$d/score@2x.png"

**Motion**, such as a wave travelling or a system settling, as a short GIF
with matplotlib at 200 dots an inch, named `@2x` like a PNG. A surface holds
every frame in memory at once, so opsi refuses an animation whose frames hold
over 16 million pixels together, counting each frame at the picture's full size. This
one is 30 frames of 640 by 400 pixels, 7.7 million in all. Make a longer one
smaller, or a larger one shorter. Look at the PNG of its first frame, then
attach the GIF:

    uv run --no-project -q --with matplotlib python - "$d/wave@2x.gif" "$d/wave@2x.png" <<'EOF'
    import sys
    import numpy as np
    import matplotlib
    matplotlib.use("agg")
    import matplotlib.pyplot as plt
    from matplotlib.animation import FuncAnimation
    x = np.linspace(0, 2 * np.pi, 200)
    fig, ax = plt.subplots(figsize=(3.2, 2), facecolor="white")
    (line,) = ax.plot(x, np.sin(x), color="black")
    ax.set_ylim(-1.2, 1.2)
    fig.savefig(sys.argv[2], dpi=200)
    def frame(i):
        line.set_ydata(np.sin(x - 2 * np.pi * i / 30))
        return (line,)
    FuncAnimation(fig, frame, frames=30, interval=60).save(sys.argv[1], writer="pillow", dpi=200)
    EOF

A formula is not a picture: write it in the message as math, which the app
typesets.
