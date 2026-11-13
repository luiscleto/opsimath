# How opsimath works

opsimath keeps a learner's state in plain files and lets agents teach and
examine against it. The agents never decide what the learner knows. The `opsi`
engine derives levels and review dates from a log of evidence, by fixed rules.

![Learner, agent roles, the opsi engine and the files each one reads and writes](img/architecture.svg)

*Agents talk to the learner and report evidence to `opsi`. Only `opsi` writes
the log and the derived state.*

## Evidence is the only input

![opsi record and check pass the recording rules into log.jsonl, which is replayed into levels and review cards](img/evidence.svg)

*Every command recomputes state from the logs. `state.json` is output only.*

Each line of a topic's `log.jsonl` is one piece of evidence: the node, the kind,
the grade, whether the learner had help, who graded it, and the session. Nothing
rewrites the log, so every level traces back to the lines that produced it.

## A level is derived, not awarded

![The level ladder from 0 to 5 and the record that moves a node between levels](img/levels.svg)

*Levels rise on passing evidence and fall one step on a failed review or gate.*

| level | meaning | earned by |
|---|---|---|
| 0 | unaware | no evidence |
| 1 | heard of it | a `lesson` |
| 2 | can follow along | a passing `practice` or `lab`, with or without help |
| 3 | can do with help | three unassisted passing `practice` or `lab` records in a row |
| 4 | can do alone | a passing `gate`, at least `gate_min_gap_hours` after reaching 3 |
| 5 | can teach it | level 4, a passing `teach` check, and a passing review 30 or more days after the previous passing review, gate or teach check |

A failed `review` or `gate` drops the level by one, never below 1. Assisted work
never counts toward level 3, because work done with an AI present overstates
what a learner can do alone. A `diagnostic` places a node at 0 to 4 and marks it
provisional until its first review. `opsi override` sets any level. It belongs
to the learner, needs a note, and is logged. Level 4 takes at least two days
per node by default, so the map moves slower than a tutor that hands out levels
in the chat. That is the trade.

## One session day

![A day: the lead reads opsi today, an examiner runs reviews, a tutor teaches the focus node and a checker rules on the lab](img/day.svg)

*Each role runs in its own fresh session.*

Sessions are short because tutoring quality falls over long dialogues. The tutor
opens with a "what would you do first?" probe, because the map can be wrong in
either direction. With no model yet, it explains or works an example, then fades
it. With a partial model, it sets a problem first. With a solid one, it asks for
edge cases and teach-backs. Question-only teaching loses to explicit instruction
for a learner who has nothing to retrieve yet.

## Who decides whether an answer is right

1. **A machine, where the node allows it.** `opsi check` runs the node's
   `check_cmd` in `labs/<node>/`. Exit 0 is a pass, and no agent can argue.
2. **A fresh examiner session otherwise.** It writes the rubric before it asks
   and never saw the lesson. LLM graders mark partly correct answers as
   correct, so it takes the lower of two grades.
3. **The learner**, through `opsi override`, which is logged.

`opsi record` refuses, and says why, when:

- a session with role `tutor` records a `review`, `gate` or `teach`
- a `review`, `gate` or `teach` is `--assisted` (help means the grade is `again`)
- a `gate` or `teach` comes from a session that taught or practised that node
- a `gate` comes below level 3 or before `gate_min_gap_hours` have passed
- a `review` targets a node with no card, or a `teach` a node below level 4

An agent with a shell can still record false evidence. The engine stops drift
and leniency, not sabotage, and every line names its grader and session.

## Scheduling

A node gets an FSRS review card at level 3, and reviews, gates and teach checks
rate it. FSRS uses default parameters, since fitting them to one person pays off
only after hundreds of reviews. Each review asks new questions.

Credit flows down the graph. A `good` or `easy` review, gate or teach check, or
an unassisted lab pass, pushes back the due date of each node it `covers`: to at
least now plus the weight times that node's interval. One hop only. Review load
stays flat as the graph grows.

`opsi today` caps reviews at `review_share` of the session. A due node covered
with weight 0.5 or more by another due node drops out. The rest wait for another
day when they do not fit. A node with low recall shows as `stale`, but its level
drops only on a failed review. After `new_per_day` new nodes in one day, `today`
suggests lab work, because one long day does not give several days of spacing.

## Schedule profiles

The rules are the same under both. A profile sets planning and display.
`bursty` suits irregular time: the scheduler uses real elapsed time, so a gap
costs nothing extra.

| `profile` | `opsi today` budget | `opsi week` | streaks |
|---|---|---|---|
| `bursty` (default) | `--minutes`, `--hours` or `default_minutes` | no slots | never shown |
| `fixed` | the slot that covers now or comes later today | slots, `done` or `missed` | with `show_streak` |

## What is stored

    opsimath.toml          settings
    AGENTS.md, CLAUDE.md   instructions for any agent that opens the vault
    .opsimath/state.json   derived, rewritten on every change, git-ignored
    <topic>/
      brief.md             goal, background, constraints, time pattern
      graph.toml           modules and nodes, in teaching order
      resources.md         vetted sources mapped to node ids
      log.jsonl            evidence, append-only
      misconceptions.md    wrong models, in the learner's words
      resume.md            where the learner left off
      labs/<node>/         task, scaffold, checker, the learner's work
      sessions/            one short note per session

## Roles

| role | job | records |
|---|---|---|
| `lead` | plans topics, runs diagnostics, dispatches the day | `diagnostic` |
| `tutor` | teaches one node per session | `lesson`, `practice`, `lab` |
| `examiner` | reviews, gates, teach checks, in a fresh context | `review`, `gate`, `teach` |
| `builder` | writes lab tasks and checkers, never solutions | nothing |
| `scout` | vets sources and drafts graph nodes | nothing |

`opsi start <role> <topic> [node]` opens a session through herdr-core (`hc`).
Run from herdr-app, a tutor or examiner session opens in its own tab of the
current space; elsewhere, it is opened with `hc attach <name>`. Without `hc`, it
prints the first message to paste into any agent.

## Interface

The engine's plain-text output and the files are the interface. Two displays
could sit on top. Both would read `.opsimath/state.json` and hold no logic.

- **A read-only herdr app panel** beside the tutor terminal: today, the map,
  figures, and buttons that start sessions. It renders markdown, PNG, SVG,
  tables and progress bars, but has no web view or typeset maths.
- **A local web page** adds typeset maths and live simulators in a second window.

## Where the evidence is thin

- No trial compares a question-only LLM tutor with one that explains first.
- No study measures learning with and without a separate examiner.
- No validated mastery thresholds exist for hands-on lab skills.
- FSRS is validated on fixed flashcards, not on new questions about a concept.

## Studies behind the rules

- Explain first to novices, less to experts: Kirschner et al. 2006, Kalyuga et al. 2003.
- Count unassisted, later performance: Bastani et al. 2025.
- Three correct in a row: Kelly et al. 2015.
- Lenient grading of partly correct answers: arXiv 2601.08843, 2026.
- Tutoring failure over long dialogues: SafeTutors, arXiv 2603.17373, 2026.
- Credit down a prerequisite graph: Skycak, Fractional Implicit Repetition.
- No praise for ability: Kluger and DeNisi 1996.
