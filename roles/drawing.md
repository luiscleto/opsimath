# Drawing a picture for the learner

A picture shows what words make the learner build in their head: a circuit, a
plot, a state machine, a molecule. Write it as text for a tool, render it to a
file, look at it, and attach it to `opsi say` or `opsi ask`.

## Render outside the vault

Render into a temporary folder, so the vault holds only the copy opsi makes
of what you attach:

    d=$(mktemp -d)

Run Python tools with `uv run --no-project -q --with <package>`. uv fetches
the package into its cache and installs nothing on the learner's machine.

Write SVG where the tool can, since it stays sharp at any size. Draw dark
lines and text, and leave the background alone: surfaces put a light plate
behind every picture. Label axes with units and name the parts you will talk
about. Draw one idea per picture.

If `brief.md` has a `## Drawing` section, use the commands it lists. They
were tried for this subject on this machine.

## Look before you send

A wrong drawing teaches the wrong thing, so open every picture before you
attach it. To see an SVG, convert it to PNG:

    uv run --no-project -q --with cairosvg cairosvg "$d/plot.svg" -o "$d/look.png" -b white

Check that every label is there, nothing overlaps, and it shows what your
words say it shows. Then attach the SVG, not `look.png`:

    opsi say --attach "$d/plot.svg" <<'EOF'
    Charging a capacitor through a resistor:

    ![Capacitor voltage against time, in time constants](plot.svg)
    EOF

## When a tool is missing

If a command is not found, or uv cannot fetch a package, tell the learner
once which tool would draw it and the exact command that installs it, such
as `cargo install mermaid-rs-renderer`. Then go on in words. Install nothing
yourself: the machine is the learner's, and so is the choice.

## Recipes

Each recipe writes one file into `$d`.

**Plots**, with matplotlib:

    uv run --no-project -q --with matplotlib python - "$d/plot.svg" <<'EOF'
    import sys
    import numpy as np
    import matplotlib
    matplotlib.use("svg")
    import matplotlib.pyplot as plt
    t = np.linspace(0, 5, 200)
    fig, ax = plt.subplots(figsize=(5, 3))
    ax.plot(t, 1 - np.exp(-t), color="black")
    ax.set_xlabel("t / RC")
    ax.set_ylabel("V / V₀")
    fig.savefig(sys.argv[1], bbox_inches="tight", transparent=True)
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

**Circuits and logic gates**, with schemdraw:

    uv run --no-project -q --with schemdraw --with matplotlib python - "$d/circuit.svg" <<'EOF'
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

**Molecules**, from SMILES with RDKit:

    uv run --no-project -q --with rdkit python - "$d/molecule.svg" <<'EOF'
    import sys
    from rdkit import Chem
    from rdkit.Chem.Draw import rdMolDraw2D
    drawer = rdMolDraw2D.MolDraw2DSVG(400, 300)
    drawer.drawOptions().clearBackground = False
    drawer.DrawMolecule(Chem.MolFromSmiles("CC(=O)Oc1ccccc1C(=O)O"))
    drawer.FinishDrawing()
    open(sys.argv[1], "w").write(drawer.GetDrawingText())
    EOF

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

**Motion**, such as a wave travelling or a system settling, as a short GIF
with matplotlib. Keep it to a few seconds and small, since attachments have a
size limit. Save one frame as PNG to look at:

    uv run --no-project -q --with matplotlib python - "$d/wave.gif" "$d/look.png" <<'EOF'
    import sys
    import numpy as np
    import matplotlib
    matplotlib.use("agg")
    import matplotlib.pyplot as plt
    from matplotlib.animation import FuncAnimation
    x = np.linspace(0, 2 * np.pi, 200)
    fig, ax = plt.subplots(figsize=(4, 2.5))
    (line,) = ax.plot(x, np.sin(x), color="black")
    ax.set_ylim(-1.2, 1.2)
    def frame(i):
        line.set_ydata(np.sin(x - i / 10))
        return (line,)
    FuncAnimation(fig, frame, frames=60, interval=50).save(sys.argv[1], writer="pillow", dpi=100)
    fig.savefig(sys.argv[2])
    EOF

A formula is not a picture: write it in the message as math, which the app
typesets.
