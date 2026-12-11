# How opsimath works

opsimath keeps a learner's state in plain files and lets agents teach and
examine against it. The agents never decide what the learner knows. The `opsi`
engine derives levels and review dates from a log of evidence, by fixed rules.

![Learner, agent roles, the opsi engine and the files each one reads and writes](img/architecture.svg)

*Agents talk to the learner and report evidence to `opsi`. Only `opsi` writes
the log, the notes and the derived state.*

This document uses the engine's words, as do commands, their arguments, JSON
and the vault's files. The learner reads others, in `opsi`'s text output, in
what sessions say and in the panel: a topic is a subject, a node a lesson, a
module a part of a subject, a capstone a part project, a review session a quick
check, a gate an exam (where a part has no capstone), a teach check a
teach-back, a diagnostic a placement check, the focus next, stale fading or
faded, provisional "placed, unconfirmed", and retrievability recall.

## How a subject is studied

You open opsimath to one thing: your next lesson. Each sitting is one block
with a tutor that begins with a short cold warm-up on what the lesson builds
on, repairs what faded in place, and moves into new material. There is no exam
per lesson and no review queue. When the lessons of a part are done you build
one small real piece of work and talk it through with an independent examiner
for a few minutes, which confirms the part. Memory is tracked quietly; onward
work refreshes what it uses; a short optional mixed check appears at most once
a week; you can ask for a review lesson on anything at any time. Lessons are
not started, in progress, worked through or confirmed, and never lose standing
on a miss.

## Evidence is the only input

![opsi record, check, override, appeal, rule and strike pass the recording rules into log.jsonl, which is replayed into levels and review cards](img/evidence.svg)

*Every command recomputes state from the logs. `state.json` is output only.*

Each line of a topic's `log.jsonl` is one piece of evidence: the node, the kind,
the grade, whether the learner had help, who graded it, the session, its run
(`run`) when opsi started the session, and with the channel on, the learner's
message it rests on (`message`). Appeals and rulings are lines too, naming the
record they concern by its time (`of`). A ruling changes how that one record
counts. Nothing rewrites the log, so every level traces back to the lines that
produced it. One record at a time is checked and appended, under a lock, as a
single write. An unfinished last line, as a crash leaves, is skipped with a
warning, and the next record removes it. A record counts once it is in the log,
even if `state.json` then fails to update.

A host gives a closed session's id to later sessions, so opsi keeps each run:
one id from its start to its close. Each log record, message and note write from
a session opsi started names its run by the run's start. What a run did is its
by the run each line names, not by the clock. Lines from before runs were named
carry none and go by their time. A strike is the dean's line against one run and
holds the run's start as `since`. Replay ignores the run's records, and opsi
marks its messages struck; a line without a run is the run's from `since` to the
run's end (`until`) or the strike. A strike line from before strikes named a run
takes a named run only if it began by the strike. opsi also closes the run if it
is open and removes the misconceptions it wrote. Striking a run again finishes
taking its notes back and writes no second line.

A strike takes notes back by their states, rebuilt from each note's writes in
order. A note write is recorded before the file changes, so a crash between the
two leaves a write a strike can see. A state belongs to the session whose write
made it, or to nobody for the template or a hand edit. A text that stood before
opsi's first record of a note, other than the template, is some session's of
that time. It counts unless a struck session recorded before records began; then
opsi cannot tell. opsi sees a hand edit where a write replaced a text the write
before did not write, or where the file holds something other than the last
write's text. A strike's put-back is recorded too, with whose state it put back
(`restores`), and its state is that owner's. Where opsi cannot tell a write's
state from a hand edit after it, the put-back records both readings, and its
state counts while that write is not struck. A put-back from before `restores`
was kept is worked out once from its strike. If the resume note holds a struck
session's state, it goes back to the latest earlier state that is nobody's or a
session's not struck. A put-back of a text from before records began says opsi
has no record of who wrote it. When the note already holds the text, nothing is
written, and the strike says so. A session note in a struck session's state
moves to `.opsimath/struck/<topic>/` instead, never over a note struck before.

A note whose state is not a struck session's stays, and the strike says that it
changed. A write without a fingerprint, or without a record of what it replaced,
leaves opsi unable to tell only where it decides the answer; then opsi leaves
the note alone and says so. What opsi cannot place stays, and the strike names
it for the dean: a misconception line opsi has no record of that the run could
have written, one whose words another run also wrote when some were removed by
hand, and an old session note with no record whose name ends with the struck
session's id. An appeal the run filed goes with it while still open. A ruled
appeal stands, and the strike says so; a ruling answers the appeal it follows,
so a struck appeal stays struck.

## A level is derived, not awarded

![The levels from 0 to 5: passing evidence raises a level; misses mark a demonstrated level faded without lowering it](img/levels.svg)

*Levels rise on passing evidence; freshness tracks how a demonstrated level holds now.*

| level | state | earned by |
|---|---|---|
| 0 | not started | no evidence |
| 1 | in progress | a `lesson` |
| 2 | in progress | a passing `practice` or `lab`, with or without help |
| 3 | worked through | three tasks by `practice` or `lab`, each passed unassisted the first time it was answered, one after another or with one miss or assisted answer between them; or for a `capstone = true` node, one unassisted `lab` pass (or one unassisted `practice` pass where it has no `check_cmd`) |
| 4 | confirmed | a passing `capstone` `gate` that covers the lesson at 0.5 or more (or a later passing examiner `review` after the part's capstone passed, or a per-lesson `gate` at least `gate_min_gap_hours` after reaching 3 where a module has no capstone) |
| 5 | can teach it | level 4, a passing `teach` check, and a passing review 30 or more days after the previous passing review, gate or teach check |

In a module that has a `capstone = true` node, ordinary lessons are never put up
for an exam of their own. The capstone is first the subject's next lesson: the
learner builds their own work until one unassisted check (or one unassisted
`practice` pass without `check_cmd`) brings it to level 3. Its walkthrough
(`gate`) then opens once the capstone is at level 3, every other lesson of the
module is at level 3 or above, and `gate_min_gap_hours` (plus any tutor hold,
counted from the last tutor sitting on the capstone even before it has a card)
have passed. Passing the capstone confirms it (level 4) and confirms every
lesson of that module it `covers` at 0.5 or more from 3 to 4, along with
`covers` credit — except any module lesson with an unanswered miss, which stays
at level 3 (`faded`, with its recap) and is neither confirmed nor credited until
a later passing examiner `review` confirms it. A miss on a lesson starts the
same `gate_min_gap_hours` wait as a failed exam, whatever a tutor records in
between; once its recap is done and both that post-miss wait and any tutor hold
have passed, `today` offers that lesson to the examiner as a one-item
part-confirming quick check (`"kind": "reviews"`, `"capstone": true`, outside
the weekly limit and even in the last part or a finished subject) until it is
confirmed (and `opsi record` refuses a confirming examiner `review` before
`gate_min_gap_hours` after the latest miss). A capstone module is not finished
until every lesson covered at 0.5 or more reaches level 4. A module without a
capstone uses per-lesson gates. Lessons already at level 4 are never asked
again.

A demonstrated level does not fall on a failed `review` or `gate`, does not
restart the count to level 3, and locks nothing. A failed `gate` at level 3 (or
a failed capstone `gate`) stays where it is and waits `gate_min_gap_hours`
again, and level 5 once earned stays 5. Only an unconfirmed placement
(`provisional`) drops one step (never below 1) and clears its count if it fails
its first examiner review or gate. The card is still rated on every exam, so a
miss shortens spacing and marks the node `faded`.

Assisted work never counts toward level 3, because work done with an AI present
overstates what a learner can do alone. A task's first answer decides it: an
unassisted pass counts, and a miss or an assisted answer is a slip. A later pass
of a task already answered adds nothing, since it shows the learner remembers
the answer; a later miss or assisted answer on it is still a slip. Three counted
passes earn level 3 with at most one slip between the first and the last. The
node's lab is one task, worked on until its check passes: a failed check decides
nothing, and the first pass decides the lab. Practice is told apart by its
question text, whatever its first letter's case, runs of spaces, a question mark or
full stop at the end or end marks after a last letter, and practice in older logs without question text is a task of its own each time. Answers that add nothing are still logged and still give
feedback. A placement, an override, or a failed gate or review on a provisional
placement starts the count afresh and forgets which tasks were answered.

While a tutor session teaches a lesson, only that tutor records unassisted
practice and labs for it, since only the tutor knows whether it helped. A
check run anywhere else, as a surface or the learner's own terminal runs it,
still runs the checker and keeps its output, but records nothing, and opsi
names the tutor and tells the learner to tell it. `opsi record` refuses such a
record by hand in the same words. A tutor opened for a subject without a lesson
counts as open for each of its lessons, and a tutor opsi opened for one lesson
records lessons, practice and labs only there. With no tutor open for the
lesson, the record goes in, and so does one marked `--assisted`, which cannot
overstate. opsi decides as it writes the record, under the lock that orders
records, so a tutor that opens while a checker runs holds that check back.

opsi sees the tutors it registered and the sessions its host lists. Without a
host, or when the host cannot list its sessions, a registered tutor counts as
open, and opsi says why it could not ask: a record held back can still be
made, and an unassisted pass made in error cannot be taken back. A tutor whose
terminal lives on after its tab is closed is still open as far as opsi can
tell; `opsi sessions` lists it.

The rule stops drift and leniency, not a learner set on getting round it. A
tutor started by hand outside opsi is not registered, so opsi cannot see it.
A learner who sets `OPSI_ROLE=tutor` while no registered tutor is open, or who
closes the tutor and then runs the check, records as if no tutor had helped.

A `diagnostic` places a node at 0 to 4. A placement above 0 shows as
provisional until a review, a passing gate or an override settles it. A node
placed at 3 or below also settles when practice and labs earn it level 3 as
above. Provisional is a label: it changes no level or schedule. The
learner's `opsi override` sets any level, with a note, and is logged. An
override or placement resets the teach-back and long-held review behind level
5: an override to 5 sets both, anything else clears them, and a new 30-day
review counts from the next passing exam. Confirmation waits at least
`gate_min_gap_hours` (20 hours by default) after working through the part
project or lesson, so the map moves slower than a tutor that hands out levels
in the chat.

## One session day

![A day: the dean reads opsi today and opens a tutor, which runs a cold warm-up, teaches, checks the lab, and hands off to an examiner when an optional quick check or part project is next](img/day.svg)

*Each role runs in its own fresh session.*

The learner never has to start, end or close a session, or type an `opsi`
command. Each session updates `resume.md` and its note after each record, so
closing it loses nothing. It decides when it is done, since long dialogues teach
worse. The learner's next message opens what `opsi today` lists first.

When `opsi brief` marks absorbed foundations, the tutor opens with a short cold
warm-up on them before recording `lesson` and entering new material. Where no
warm-up or recap probe already showed where the learner stands, it opens with a
"what would you do first?" probe, since the map can be wrong either way. It
explains first to a learner with nothing to retrieve, where question-only
teaching loses, and sets a problem first for one who has a model.

## Who decides whether an answer is right

1. **A machine, where the node allows it.** `opsi check` runs the node's
   `check_cmd` with `sh -c` in `labs/<node>/`. The checker's output is piped
   to opsi, which prints it as it comes, so the checker does not write to a
   terminal. Exit 0 is a pass, and no agent can argue. Exit 126 or 127, or a
   signal, means the checker itself could not run, so nothing is recorded.
   Once the checker exits, opsi waits one second for the rest of its output,
   which a process the checker left running can hold open, and goes on. Only
   `opsi check` writes the `machine` grader. opsi keeps each lesson's last
   check in the vault, in `.opsimath/checks/`, with the last 64 KiB of the
   checker's output and whether the check was recorded and, if not, why.
   Bytes of output that are not UTF-8 are kept as replacement characters.
   That file is not evidence: a check that could not run leaves the one before
   it, a strike leaves it, and a check whose file cannot be written still
   counts, with a warning. `opsi lab <topic> <node>` shows it with the lab's
   folder, its task in `README.md` and a worked example in `example.md`, if
   the lab has one. A lesson whose `check` is `question` and that has no
   `check_cmd` or folder has no lab, and `opsi lab` says so. It also says
   what a lab waits for: its folder, or, for a lesson not checked by
   questions, its `check_cmd`. `opsi lab --json` gives these as `has_lab`,
   `waiting` with the same sentence, and `can_check`, true when `opsi check`
   would run the checker now.
   `opsi check --json` prints one JSON object whatever happens once its
   arguments parse: whether the checker ran, its exit code, the verdict,
   whether a record was made or why not, the lesson's level before and after
   the record as `level_before` and `level_after` under `outcome`, with the rest of
   the level line as `opsi record --json` gives it, and the error
   that stopped opsi, if one did. A record is not made with `--no-record`,
   while a tutor is open for the lesson, when the rules refuse it, when it
   cannot be written, or when the checker did not run. Standard output holds
   only that object, so the checker's output goes to standard error, and a
   surface reads it, as kept, from `opsi lab --json`. It exits 0 when the
   check passed, 1 when it failed, and 2 when opsi stopped with an error. The
   text form exits with the checker's own code, and 1 on an error.
2. **A fresh examiner session otherwise.** It writes the rubric before it asks
   and never saw the lesson. LLM graders mark partly correct answers as
   correct, so it takes the lower of two grades.
3. **The learner**, through `opsi override`, which is logged.
4. **The dean, on appeal.** The learner, or the dean, tutor or examiner for
   them, contests a node's latest review, gate or teach check that did not
   pass, once, with `opsi appeal`. A dean session that did not give the grade
   rules with `opsi rule`, with a reason the learner is told: upheld, the grade
   stands; regraded, it counts as a pass; set aside, it counts for nothing.
   Until the ruling, the node takes no new review, gate or teach check.

Once a record is in, `opsi record`, `opsi check`, `opsi override` and
`opsi rule` print one line for the lesson. It says how the level moved, in
numbers and in the learner's words, then whether the level is a placement not
yet confirmed, then the lesson's next review:

    rust/r9.1: stays at level 4 (confirmed), next review 2026-12-04
    beta/b: level 0 to 4 (not started to confirmed), placed, unconfirmed, next review 2026-11-05
    rust/r1.1: level 0 to 1 (not started to in progress), no review scheduled yet

After a `practice` or `lab` record that leaves the lesson below level 3, the
line ends with how many more new tasks passed unassisted would earn
level 3 if none is missed, one, two or three. A pass that adds nothing toward
level 3 because its task was answered before says so first:

    rust/r1.1: stays at level 2 (in progress), no review scheduled yet; one more new task passed without help earns level 3, if none is missed
    rust/r1.1: stays at level 2 (in progress), no review scheduled yet; this task was answered before, so its pass adds nothing toward level 3; one more new task passed without help earns level 3, if none is missed

The words are the learner's plain states: 0 not started, 1 and 2 in progress,
3 worked through, 4 confirmed, 5 can teach it. `opsi map` in text shows these
words directly instead of a numeric bar.

`opsi record --json` prints the lesson as `node`, the line as fields under
`outcome`, and the notes and warnings, and nothing else on standard output; a
refused record prints no object. `outcome` holds `level_before`,
`level_after`, `provisional` and `next_review`. Where the line ends with the
new tasks that earn level 3, it also holds their number as `passes_to_3` and
whether this task was answered before as `answered_before`; elsewhere both are
absent. `opsi check --json` gives the same `outcome`.

`opsi record` refuses, and says why, when:

- a session with a role records a kind outside that role's column in the roles
  table below; records with no role, made by hand, are accepted
- a tutor records `review` outside its allowed cold checks, or passes a grader
  other than `tutor`: a lesson tutor may record `review good|again` on at most
  three non-provisional one-hop foundations (`requires`, or `covers` 0.4 and
  up) with a card, once per node per run, before any `lesson`, `practice` or
  `lab` in the run, or a single cold `review good` on its own lesson already at
  level 3 or above before teaching it; a subject-scoped review tutor (`node`
  unset) or a tutor outside `hc` (`OPSI_ROLE=tutor` with `OPSI_SESSION` set)
  may record cold `review good|again` on any non-provisional card-bearing node
  (in that subject when scoped), once per node per sitting, before `lesson`,
  `practice` or `lab` on that node. With the channel on, one learner reply may
  carry several tutor `review` records on distinct nodes before teaching begins
- a new `review` carries `hard` or `easy` (only `good` or `again` are accepted;
  older logs replay as graded)
- a `practice` has no `--question`, since the question tells tasks apart
- a record by hand claims `--grader machine`
- a `review`, `gate` or `teach` is `--assisted` (help means `again` for a
  review, `fail` for a gate or teach check)
- a `gate` or `teach` comes from the run that taught, practised or ran the lab
  check for that node
- a tutor opsi started records a `lesson`, `practice` or `lab` outside its own
  node
- an unassisted `practice` or `lab` comes from anyone but the tutor open for
  that node
- inside a session opsi started, `OPSI_SESSION` or `OPSI_ROLE` differs from it,
  since those name sessions opsi did not start
- a `gate` comes below level 3 (and for a `capstone`, while another lesson of
  its module is below level 3) or before `gate_min_gap_hours` have passed
- a `review`, `gate` or `teach` comes within `gate_min_gap_hours` of a tutor
  teaching a node that already has a card (or a capstone even before its card)
- a `review` targets a node with no card, or a `teach` a node below level 4

An exam, review or teach check counts only where it could have been recorded.
One whose node lost its level or card to a strike counts in no view: not in
levels, the day, the week or an appeal. `opsi log` marks it "counts for
nothing", and its JSON `"void": true`.

An agent with a shell can still record false evidence. The engine stops drift
and leniency, not sabotage, and every line names its grader and session.

## Scheduling

A node gets an FSRS review card at level 3, and reviews, gates and teach checks
rate it. An override or placement below 3 removes the card, and a review is due
only at level 3 or above: a node that falls below 3 is taught again first. When
a tutor teaches a node that already has a card (a tutor `lesson`, `practice` or
`lab`, or an assisted check — not a solo lab passed alone), the card keeps its
difficulty and resets stability to at most a fresh card's initial stability
from that day, the 30-day clock for level 5 clears, any `review`, `gate` or
`teach` on the node waits `gate_min_gap_hours`, the sitting is not charged a
30-minute lesson against the day, and with the channel on a `lesson` record on
such a node waits until the learner has replied in that run. FSRS uses default
parameters, since fitting them to one person pays off only after hundreds of
reviews. Each review asks new questions.

Credit flows down the graph. A `good` or `easy` review, gate or teach check, an
unassisted lab pass, or reaching level 3 refreshes each node it `covers` up to
two hops away (weights multiplied on the second hop, taking the highest weight
across paths, floor 0.2, never self). Each credit measures elapsed time in whole
days just as `rate` does, scales the covered card's stability geometrically and
moves its `last_review` linearly toward a direct `good` pass, combining
multiple credits on the same local day by probabilistic union from that day's
starting state so credits never exceed a direct pass; a direct rating on a day
with credit starts from that day's starting state, and credit on a day already
rated directly does nothing. Difficulty stays untouched and `due` never moves
earlier. Credit never raises a level, earns the long hold or confirms a
placement. Review load stays flat as the graph grows.

A review is due from the start of the day its card falls due, in the offset of
now, and never on the day of the card's last rating, because sessions and the
learner name reviews by their day. A review taken that morning can therefore
come up to a day before the card's due time. FSRS counts whole days since the
last rating, so it sees such a review as a day earlier and raises the interval
a little less.

A tutor's cold `review` check uses the same `review` record kind under
`role = "tutor"` and `grader = "tutor"`. A `good` check applies weighted credit
of 0.75 through the same-day union with no reset, no tutor hold, no long-hold
credit and no placement confirmation. An `again` check rates the card with
`Again`, starts the `gate_min_gap_hours` hold, asks for no separate recap, and
clears any recap already waiting on that node.

`opsi today` absorbs up to three due or faded, non-provisional one-hop
foundations of the suggested lesson (from unheld subjects, excluding lessons
with a ready gate or waiting on a part-confirming check) out of the review
pool, reporting only their count as `absorbed` on the lesson step and never
naming them to the learner. For anything left unabsorbed without an open recap,
part-confirming check or ready gate, `today` offers at most one optional quick check
(`"optional": true`, at most five items, best remembered first, capped at
`min(review_share capacity, 5) - reviews_done`) only when a subject is active
(has an unfinished module) or sets `keep_fresh = true`, at least one due or
faded lesson remains, and at least seven days have passed since the last
examiner review on an earlier day (once started today, the remaining items stay
until taken or the day ends). No count of leftover reviews is shown anywhere
(`reviews_left` stays `0` in JSON), and `today`'s text shows only the item
count and minutes with no lesson names or recall figures (the examiner reads the
exact lesson ids from `opsi today --json`). `opsi graph lint`
reports any `covers` cycle (self, mutual or longer) and any module with more
than one capstone or a capstone not placed last as errors, and warns on `covers`
weights above 0.8, below 0.2, summing above 3.0 on a non-capstone node, or
module lessons a capstone covers below 0.5. A card's freshness shows nothing at
or above `stale_below`, `fading` below it, and `faded` below 0.4 or after an
unanswered examiner miss; `map`'s text shows a subject's lessons worked through
and confirmed (no percentage bar), each lesson's plain state with `fading` or
`faded` where it applies, no `review due`, no `exam ready` or
`talk through part project` while a recap is pending, `build part project` vs
`talk through part project` for the two part-project steps, and unreached
lessons unmarked. New
`review` records take only `good` or `again`; older records replay as they were
graded.
After `new_per_day` new nodes in one day, `today` suggests lab work, because one
long day does not give several days of spacing. Only a lesson begun while the
node is below level 3 counts as new.

`today` ends with "Coming up": dated exams and part projects opening in the next
14 days (`upcoming`, never listing reviews), plus undated look-ahead
(`coming_next`, in graph order) naming the next lesson after the current focus
and, when at most two lessons remain in a capstone part, the part's capstone.
`opsi map --json` gives each level 3 node whose exam opens (a capstone, or a
lesson in a module without a capstone) `gate_opens`, marks capstones with
`capstone: true` and `keep_fresh` topics with `keep_fresh: true`, and gives
`review_due` only to a node with a review of its own. It gives each topic the
vault's `target_level`, and each node the nodes it `requires`, as `topic/id`
keys, with those still below level 3 as `waits_for`, the nodes that keep it
locked.

## The day's agenda

`opsi today` orders the day across topics, as `agenda` in its JSON:

1. Any review lessons requested for another day via `opsi recap <topic> <node>...`
   (stored in `.opsimath/requests.json`, beside `day.json`), shown as
   `"kind": "lesson"` with `"recap": true` until a tutor works on those nodes
   or `opsi recap --drop` clears them. Review lessons and recaps (one node or
   several) start `opsi start tutor <topic> --about <node>...`.
2. The suggested lesson (started lessons first, including `build part project`
   `"kind": "lesson"`, `"capstone": true`), a ready `talk through part project`
   (`"kind": "gate"`, `"capstone": true`), and any one-item part-confirming
   check (`"kind": "reviews"`, `"capstone": true`, listed as `confirming the
   part` in text without naming the lesson), with one lesson or diagnostic per
   topic rotating oldest-taught first. Up to three due or faded foundations
   ride on the suggested lesson as `absorbed`.
3. Short post-miss recaps (`"kind": "lesson"`, `"recap": true`, 15 minutes,
   outside `new_per_day`) for lessons at level 3 or above with an unanswered
   examiner miss not already absorbed or under appeal; a lesson with an
   unanswered miss appears once (as its recap or absorbed, never also in the
   quick check or as an exam the same day), and skipping a recap blocks nothing.
4. Exams (`gate`) and teach-backs (`teach`) for modules without a capstone.
5. Last, the optional weekly quick check (`"kind": "reviews"`,
   `"optional": true`, at most five items).

When two or more finished parts of an active or `keep_fresh` subject hold
`faded` lessons, `today` prints a `Re-entry suggested` line and `today --json`
reports the subject in `reentry`, computed from memory state alone and never
from calendar days away. `today` still names the next lesson or ready part
project under `Next` when the day's time is used up, so what comes next stays
visible. A node under appeal is out of the day until the dean rules. `today`
lists open appeals before the steps. Its JSON gives today's grades, today's
rulings with their reason and the dean session that ruled (`ruled_by`), and
every lesson's latest result that did not pass and can still be appealed; the
text lists the rulings under "Rulings today" and marks a result that can still
be appealed.

Each result in the JSON carries the grader's note (`note`); the node's level
just before and just after the result, with the result counted as it stands
now, a regraded one as a pass and one set aside as nothing (`level_before`,
`level_after`); and what examines the node next (`next`), when the result is
the node's latest. A gate or teach check that did not pass, as graded or as
upheld or set aside, brings back its own kind where that kind still applies: a
gate once its `gate_opens` wait is over (matching `upcoming`), or, below 3 with
no `gate_opens`, once teaching brings the node back to level 3; a teach check,
while the target is 5 and the node is not taught, at once at level 4, or below
4 once teaching brings it back to 4.
Otherwise `next` is the node's next review, or its gate where the gate stands
in for that review by opening first or being open already. That covers a pass,
a failed review, a gate failed at level 5, and a gate or teach check failed
before an override or placement. `next` is a date (`"after": "date"`, with
`kind` and `opens`), a level to reach again (`"after": "level"`, with `kind` and
`level`), or the ruling on the node's open appeal (`"after": "ruling"`).

Each step has an estimate in minutes: `review_minutes_each` per review,
`gate_minutes`, `teach_minutes`, `diagnostic_minutes`, and `lesson_minutes`,
which a node's own `minutes` in `graph.toml` overrides. Today's records count as
steps done — by the same estimates for lessons and diagnostics, and by measured
sitting time for examiner steps when known — and use up the day. A lesson
taught today that is still its topic's next one stays one open step, charged
once.

A lesson is charged to a day once, by one figure: what was left of it when the
day began. That is its estimate less the time it had taken before the plan's
day began, never less than 15 minutes, or the estimate where that is smaller,
since a lesson that ran over still needs time to close. A lesson begun today,
or with no time known, is charged its whole estimate. The plan reserves that
figure while the lesson is under way, and "Done today" and `minutes_done` count
the same figure once it is finished today, so finishing a lesson moves nothing
else in the plan. The time counts from the lesson's latest exam, review or
teach-back, so a lesson taught again after one starts from nothing; one set
aside on appeal counts for nothing here too. The figure is a step's `minutes`
in the JSON; a lesson charged less than its estimate, open or done, also gives
`estimate_minutes`. The estimate stays the lesson's whole
size, which the tutor's lesson time compares against. `opsi today` measures
time only for the lessons it lists and those taught today. A new lesson
past `new_per_day` waits for tomorrow: it uses no minutes, comes last and cannot
be started. The open steps then fill what is left in order: a step that fits is
for today, one that does not is beyond today's time and uses nothing, so a
shorter step after it can still fit. The agenda lists done steps, then today's,
then the rest. Only the first open examiner step carries the `opsi start`
arguments, since the same session takes the others. A lesson's are
`tutor <topic> <node>`, and a diagnostic's `dean <topic> <node>`, with the
lesson whose module it places. The first open examiner step for today, and the first beyond today's time, count
what the session takes with it in `takes`: the reviews (with how many are
`fading` and how many are `faded`), gates and teach checks of that status, which
a surface can show without naming the nodes. Each lesson step, open or done, gives `sources`, how
many sources its subject's `resources.md` lists under it, as `opsi resources`
lists them, and `has_lab`, whether it has a lab, as `opsi lab` says. `sources`
is left out when `resources.md` cannot be read.

A lesson not finished that a tutor has recorded anything of carries what its
tutors have spent on it so far, over all its sittings on every day, as
`spent_minutes`, counted as a tutor's lesson time is (below) but up to the last
thing that happened, never to now, and from its latest exam, review or
teach-back. A closed sitting with no time to measure, under a minute, adds
nothing to it and counts in `unmeasured_sittings`; an open one adds nothing
until it passes a minute. With no sitting measured, `spent_minutes` is left
out. When every sitting was measured, the text gives what the lesson has
taken beside what is left, when the charge is the estimate less that time, as
"about 15 min left; 30 min so far"; else beside what was planned, as "45 min
planned; 30 min so far", and what the day keeps for it when that is less, as
"30 min planned; 2 h 05 so far; 15 min kept for today". Beside a sitting not
measured, what is left is not known, so it gives what was planned and what was
measured, as "30 min planned; 5 min measured, 1 sitting not measured; 25 min
kept for today", or "30 min planned; 1 sitting not measured" when nothing was.
With no time known it gives the estimate alone, as "30 min".

The minutes the learner gives with `--minutes`, `--hours` or `--more` hold for
the rest of that day, for every session and surface; they are kept in
`.opsimath/day.json`, which is not evidence. `--more N` plans from now: the day
becomes the minutes done, plus what the lessons under way have already used of
their charge, plus N, so of the N a lesson under way takes only what is left of
it now. A lesson is under way once it has a record today; time spent today on
one without a record today adds nothing to the day. `max_active_modules` holds per
topic, so parallel subjects do not trip it. A part counts toward it until it is
finished, once one of its lessons is taught or worked on or has a review card;
a placement that schedules nothing does not count.

`opsi topic hold <topic>` keeps a topic out of the learner's days: for today,
until a day (`--until`, the day it comes back), or until `opsi topic resume`.
The hold is a setting of the topic, `hold = { until = "2026-12-01" }` in its
`graph.toml`, and a dated one ends by itself at the start of that day. While it
lasts, nothing from the topic is in `today`, `due`, the upcoming list or the
week's review counts, its modules count toward no limit, and `opsi start`
refuses a tutor for it. It refuses an examiner only when every subject the
examiner would take is held: the one named, or with none named, all of them.
Levels and cards are derived from every topic, so a pass in a held
topic still credits others, and its due reviews show again when the hold ends.
`map` and `today` name held topics and until when.

## Schedule profiles

Both profiles run the same rules, and under both a gap costs nothing extra.
They differ only in planning and display.

| `profile` | `opsi today` budget | `opsi week` | streaks |
|---|---|---|---|
| `bursty` (default) | the minutes given today, or `default_minutes` | no slots | never shown |
| `fixed` | the minutes given today, or the slot that covers now or comes later today | slots, `done`, `missed` or `upcoming` (no review counts) | with `show_streak` |

A slot is `done` only on a day of study. Overrides, appeals, rulings and
strikes are not study.

## What is stored

    opsimath.toml              settings
    AGENTS.md, CLAUDE.md       instructions for any agent that opens the vault
    .opsimath/state.json       derived, rewritten on every change, git-ignored
    .opsimath/sessions.json    sessions: role, topic, node, host, host id,
                               and what tells the terminal from a later one
    .opsimath/messages.jsonl   what sessions told and asked the learner, and
                               replies, each naming its run
    .opsimath/attachments/<message id>/
                               copies of the files attached to a delivered
                               reply or tell, or to a say or ask
    .opsimath/day.json         the minutes the learner gave for today
    .opsimath/requests.json    review lessons queued for a later sitting via `opsi recap`
    .opsimath/runs.json        every run opsi registered, kept after it closes,
                               and the earlier run a dean or tutor run follows
    .opsimath/instructions.json
                               a hash of what each registered dean, tutor and
                               examiner run last read with `opsi role show`
    .opsimath/herdr-core.json  the herdr-core host's own bookkeeping: the
                               herdr-app space the learner's sessions were
                               last in
    .opsimath/written.jsonl    who wrote each note and misconception, in
                               which run and role, a fingerprint of each note,
                               the text each resume note replaced, and what
                               strikes put back with whose state each was
    .opsimath/struck/<topic>/  the notes of struck sessions
    .opsimath/checks/<topic>/  each lesson's last `opsi check`: when, the
                               verdict, the last 64 KiB of its output, whether
                               it was assisted and recorded, and why not
    <topic>/
      brief.md                 goal, background, constraints, time pattern,
                               and under `## Drawing` the commands that render
                               the topic's pictures
      graph.toml               title, hold, keep_fresh, modules and nodes (with optional
                               capstone = true), in teaching order
      resources.md             vetted sources per node, listed by `opsi resources`
      log.jsonl                evidence, append-only, with each registered
                               session's run
      misconceptions.md        wrong models, in the learner's words
      resume.md                where the learner left off
      labs/<node>/             task (README.md), worked example (example.md)
                               if any, scaffold, checker, the learner's work
      sessions/                one note per session, named as in Layers

## Roles

| role | job | records |
|---|---|---|
| `dean` | plans topics by chat, runs diagnostics, rules on appeals, strikes sessions, queues review lessons, opens the day's sessions | `diagnostic`, `ruling`, `strike`, `appeal` |
| `tutor` | teaches one node per session (starting from `opsi brief`), runs cold foundation checks and review lessons | `lesson`, `practice`, `lab`, cold `review`, `appeal` |
| `examiner` | runs part capstone walkthroughs, optional weekly quick checks, exams and teach checks, in a fresh context | `review`, `gate`, `teach`, `appeal` |
| `builder` | writes lab tasks and checkers, never solutions | nothing |
| `scout` | vets sources and drafts module graphs with a capstone per part | nothing |

`opsi brief <topic> [node...]` gives a tutor one read-only briefing (text or
`--json`) with the subject's goal, background (`## Background` or
`## Starting point`), constraints, `## Drawing` commands and resume note, the
lesson's status, time spent, lab verdict, resources, misconceptions and one-hop
foundations (marking up to three due or faded non-provisional foundations from
unheld subjects as `absorbed` to check cold first, and showing provisional ones
only for awareness). It takes several nodes for a review lesson and excludes
examiner session notes, past exam questions and rubrics, lab checker source and
unrelated due reviews.

`opsi role show <role>` prints a role's prompt. For the dean, tutor and
examiner it adds the words the learner knows, and with the channel on, how to
talk to the learner. `opsi role show drawing` prints how to render a picture
to attach, with a recipe per kind, each ending in a PNG at twice its size. A
session reads it only when it is about to draw, so the prompt it reads at
every start stays short. With the channel on, a scout drafting a topic taught
with pictures renders a test picture with each tool the topic needs and lists
the commands that worked under `## Drawing` in `brief.md`, which every
session sees at its start (directly or through `opsi brief`).

`opsi start <role> [topic] [node]` opens a session through the session host,
herdr-core (`hc`), in a herdr-app tab such as `Tutor rust/r1.3`, or prints an
`hc attach <name>` line. With `[learner] channel` on, the learner talks to
sessions through a surface, so the tab opens behind theirs and
`opsi sessions focus` brings it forward, and without a tab no attach line is
printed. It closes any other live session of
that role and topic, and a calling tutor or examiner, so each session hands off
to the next. The examiner, like the dean, is one per vault whatever the topic,
since it takes every topic's queue. A caller stays open when only an attach line
was printed, to pass it on. A scout's third argument is the module it drafts.
`opsi start dean` opens or shows the vault's one dean, for planning.
`opsi start dean <topic> <node>` does the same and asks the dean for the
diagnostic of that lesson's module, when `today` lists one for it now; for any
other lesson it asks for nothing. The dean still takes no topic of its own, so
`opsi start dean <topic>` is refused. A dean it starts is told in its first
message to start with that diagnostic, by the module's id and title, the
topic's, and the lesson's id. With the channel on, a dean already open stays
behind the learner's tab. When the command runs outside any session, as a
surface runs it when the learner presses Start, that dean hears the request
through the learner's channel: opsi sends a tell in the learner's words, with
titles, such as "Start the placement check for Ownership in Rust
programming.", logged and delivered as any tell is, and waits up to 15
seconds for a working dean to stop. The tell is timed from when it is sent, so
a dean another start has just opened counts as starting. A dean that has
closed by then leaves the start undone: `reason` says the dean has just closed
and to press Start again. Any other tell that is not delivered leaves the
start succeeded, with the reason in `warnings`, which ends by saying to press
Start again where it says anything to do. Run inside a session, as a tutor or
examiner hands off, the command puts no words in the learner's mouth, so an
open dean gets no tell. With the channel off nothing is typed into the dean:
its terminal comes forward, and the learner asks it there. Run by a surface,
even when other starts open or close the dean meanwhile,
`opsi start dean <topic> <node>` waits at most 78 seconds on hc, herdr-app and
the lock, besides reading and writing the vault's own files, so it ends within
the 90 seconds a surface gives a start. Handed off from inside a session it
may wait up to 82 seconds, since it first asks hc which session it runs in and
last closes that session.
Run from outside any session, as a surface runs it, `opsi start` closes no
caller and shows a tutor or examiner already open for the same work instead of
starting another, except an examiner that has sent its results, which it
replaces. The new tab opens in the herdr-app space of the vault's live
sessions, or with none live, in the space they were last in, as Layers
describes. `--json` prints one object: the session and whether it was started
or shown, or why not. Once the new session is registered the start has
succeeded. A session it replaces, or a caller, that cannot be closed stays open,
and opsi says so in a warning, in `warnings` with `--json`.

A session runs the agent CLI chosen at `opsi init` or with `opsi config`, which
can also give a role its own command. opsimath names no model unless asked, so
the CLI's default applies, and `opsi config show` prints each exact command
line. Giving the examiner a different model from the tutor keeps grading
independent: with one model, its gaps in the subject shape both what is taught
and what is marked correct. `--model` on `opsi config agent` and `opsi config
role --agent` names one: opsi knows each known CLI's model flag, as its
`--help` gives it, and refuses a model for a CLI whose flag it does not know
rather than guess one.

Setup is the same from a terminal or a surface. A person at a terminal answers
`opsi init`'s questions. A surface asks its own and passes the answers as
flags: `opsi init <dir> --agent <name> [--model <m>] [--channel] --json` asks
nothing and prints what it created and the settings that result. A folder that
is a vault already is reported as one, with its files kept, so the surface can
open it. Before any vault exists, `opsi config show --json` lists the known
agents, which are on PATH, which take a model, and whether `hc` is present, so
the surface holds no list of agents of its own. `opsi config channel on|off`
sets `[learner] channel`. Every change to `opsimath.toml` keeps its other keys
and its comments.

## Layers

![Surfaces talk to the opsi engine, which keeps the vault and starts agent sessions through one session host interface](img/layers.svg)

*Parts marked later are planned and do not exist yet.*

Surfaces show what `opsi` computes and hold no rules. There are three: the
terminal, where `opsi` prints plain text; a herdr-app panel in
`surfaces/herdr-app/`, which draws the `--json` views and, with the channel
on, the conversation with a reply box; and the desktop app in `app/`, a
window over the same views and channel, for a learner who never opens a
terminal. It starts no agents. Its sessions run under the host, as
the panel's do, and when a session is blocked on its own prompt it brings that
terminal forward, opens a terminal emulator on it, or shows the command to run.
[The opsimath app](APP.md) gives its design.
The engine owns levels, the schedule, roles and the list of live sessions. It
reaches sessions only through the session host interface (start, list, close,
focus, attach, send), with one adapter per host. herdr-core is the only host
today. A surface names its vault with `--vault`, so an inherited `OPSI_VAULT`
cannot redirect it, and brings a session forward with `opsi sessions focus`,
which also puts the keyboard in the session's pane, even one in the learner's
own tab. A session blocked on a prompt of its own, such as a permission
question or a login, needs the learner at its terminal. Where the host has no
window to show it in, `focus --json` answers `"shown": false`, and the surface
runs the session's `attach` in a terminal emulator instead. `attach` is the
host's command that puts a terminal on the session, as an array of arguments,
such as `["hc", "attach", "t1"]` for herdr-core. `opsi sessions --json` gives
it for each live session, and `opsi sessions focus --json` for the session it
was asked to show, while that session is live.

Session bookkeeping lives in the vault, not in the host.
`.opsimath/sessions.json` records each session's role, topic, node, host and id
on that host, so a host only has to run terminals. A host gives a closed
terminal's id to later ones, so an id is not enough to know a terminal by.
Where the host can say what tells a terminal from a later one under its id,
the entry keeps that as `instance`, which opsi only compares; herdr-core gives
the time hc made the terminal. A host may keep a file of its
own there, named after it. The herdr-core host keeps `.opsimath/herdr-core.json`,
whose `learner_space` is the herdr-app space a learner-facing session last
started in or the dean was last claimed in. A learner-facing session opens in
the caller's space; with no caller, in the space of another live session of the
vault, asking hc first about those that talk to the learner, since only they
open in a space, then about builders and scouts, newest first in each. It asks
nothing new after 3 seconds, so the search ends within 6.2 seconds, the last
answer included. Then it opens in the remembered space, if `herdr-app ls`
still lists it; then in the space the window shows. So a learner looking at
another project's space when a surface starts their session still finds it
with the vault's others.
A missing, unreadable or stale file only skips that step.
A registered session is live only while the terminal under its id is the one
it registered. Where the entry and the live terminal both state an `instance`,
the instance decides and the name is not compared, so a terminal the learner
renamed is still the session. Where either has none, as an entry written
before opsi kept it, the terminal must hold the registered name. A terminal the
host lists with no name goes by its id, as a dean claimed in it was registered.
An agent restarted in the same terminal is the same session.
Listing sessions, finding the session a command runs in, dropping sessions
that have ended, sending to a session, showing it and closing its terminal all
go by this one rule, so a terminal that only took a closed session's id is
never listed as that session, never acts as it, and is never shown, typed into
or closed in its place. The host's live list answers it for every session at
once; herdr-core gets that list, with each terminal's name, creation time and
processes, from one `hc connect`, which must answer `hello` for the protocol
generation opsi asked for. A command run in a terminal the host cannot
describe at all fails with an error that names the host, rather than act as no
session.
Listing sessions joins the registry with the host's live list and changes
neither. `opsi start` and
`opsi role claim` drop entries whose session has ended, and only those they read
before asking the host, so a session registered meanwhile stays. A host answer
opsi cannot trust, such as one that omits the session opsi runs in, is an error,
never an empty list, and a failure says what the host printed on stderr. The
herdr-core host leaves out a terminal that sits at the prompt of its own shell
and reports no status: the agent started there has exited, or the terminal was
restored without it, so the session has ended. A session that starts but
cannot be registered is closed, if a last look still finds it; the error says
whether it was closed, was not there to close, or could not be closed. When
`hc run` fails or does not answer in time, hc may still have opened the
terminal, so opsi looks for one under the name it gave that no registered
session holds. A terminal's name carries no vault, so another vault's session
may hold the same name: opsi closes the terminal only when it is plainly the
one asked for, opened in the vault's folder and made since the start began,
as hc's list says. It leaves any other under that name open, names it in the
error, and says which it found.
A session opsi closes leaves `sessions.json` in the same step that closes its
run, and only that run leaves: a later run registered under the same id since
stays. A session whose terminal was not there to close, or exited as opsi
killed it, leaves too, and opsi says it had closed already. One whose terminal
could not be closed stays registered, and opsi says why. `opsi role release`
unregisters a dean that claimed the role in place, and leaves its terminal
open.
A send looks at the registry and the host's list under one lock,
`.opsimath/reply.lock`, and holds it while it types. Every change that could
make the two disagree holds the same lock: deciding whether to start a session
and under what name, starting it and registering it, closing a session and
unregistering it, claiming and releasing the dean's role, dropping sessions
that are gone, and closing a session to strike it. So a send never finds a new
terminal under an id the registry still gives to an earlier session, and two
starts at once never open two sessions of one kind or share a name. This lock
is taken before the registry's own, `.opsimath/sessions.lock`, and never while
that one is held. Nothing waits on it without a bound. Every host call made
under it has a time limit: 3 seconds for a list, a kill or a description of
one terminal, 5 for `hc run`, each with up to 0.2 seconds more for the call to
be killed and its output read. No call starts once its deadline has passed, and
a program that has exited is waited on only half a second more for its output.
A send holds the lock for at most 7.2 seconds, a start for 8.4 (a list and
`hc run`), and closing a session for 9.6 (a last look, a kill and, when the
kill fails, a list), besides reading and writing the vault's own files. A
start that must close a terminal after a failure lets go of the lock and takes
it again for that. A command that cannot take the lock within 11 seconds says
opsi is busy with another session and to try again. Work that only finds
where a new session should open, and naming its tab and bringing it to the
front, wait on hc and the learner's window, so they come before the lock and
after the session is registered. A start looks for where to open only when a
first look finds no open session to show instead; if that session closes
before the look under the lock, the start lets go of the lock, looks, and
takes it again. A session that
closes its own terminal leaves the registry first, since closing the terminal
may end `opsi` itself. A registration replaced by a new one under the same id is kept as a closed
run. A run begins when it was registered, unless another run of the id began
in that second; then it begins in the next free one. No two runs of one id
share a start, and each line names its own.
Agent sessions call back into `opsi` with `record`, `check`, `appeal`, `rule`,
`strike`, `note`, `start` and `end`, and write the resume note, session notes
and misconceptions only through `note`. Only the dean, tutor and examiner write
the resume note, since they talk to the learner; builders and scouts leave
theirs in their session note, then close their own session with `opsi end`,
which refuses until that note is written. A session opsi started names its note
`date-HHMMSS-role-node-session.md`, by the run's start, so each run keeps a note
of its own; any other session writes `date-role-node-session.md`.
`opsi today --json` gives each resume note with the role of the session that
wrote it and when (`role`, `written`), the most recently written first. A held
topic is out of the day, so its note is not in `resumes` but in
`held_resumes`, in the same form, for a surface's page of that topic; the text
output leaves it out. Whose a
note is, opsi reads as a strike does: the session's whose write made the text
the file holds, for a put-back the session's whose state it put back, and for a
struck session's text that the note would go back to anyway, the earlier
writer's. A note that is nobody's, such as the template or a hand edit, or
whose writer opsi cannot be sure of, has no role and the file's time. When
`written.jsonl` or `runs.json` cannot be read, `opsi today` warns and shows the
notes without their writers.
`opsi sessions --past` lists recent runs, closed ones too, with what each
recorded. A run opsi did not see end shows as ended once the host no longer
lists it, and `open` in its JSON says which. Its JSON gives each run's
`results`: the reviews, gates and teach checks it graded that are neither
struck nor void, set-aside ones included with their ruling, in the form
`opsi today` gives the day's. The run's start is `run` in
`sessions`, `start` and `messages` JSON too, and `opsi log --json` gives each record's
`session`.

A dean or tutor run takes over from an earlier one, because the learner sees
one dean and one tutor per lesson and refers to what they said before. A dean's
run, started or claimed, follows the vault's latest dean run. A tutor's follows
the latest run that taught the same lesson. A struck run is never followed; the
run before it is. An examiner follows nothing, since it must judge without the
lesson's conversation, and neither do builders, scouts or a tutor started
without a lesson. `runs.json` keeps the earlier run as `follows`, its id and
start (`run`), and `sessions --json` and `sessions --past --json` give it for
each run that has one. The first message `opsi start` gives such a session says
when the earlier one ended and to read it before writing to the learner;
`opsi role claim` prints the same line. With the channel off opsi keeps no
messages, so the line points to the resume note and session notes instead. `opsi messages --previous`, from the
session, prints the earlier run's last 30 messages, `--all` every one, and
`--previous 2` the run before that. It says plainly when the session follows
none, and in one line when the earlier run follows another. A message still
reaches only the run it was sent to; what passes on is the record of it.

A dean, tutor or examiner reads its instructions once, with
`opsi role show <role>`, and may stay open for days. What `role show` prints
changes when opsi is updated or `[learner] channel` is switched. When a
registered session runs `role show` for its own role, opsi keeps a hash of what
it printed, for that run, in `.opsimath/instructions.json`. Each command that
finds the session it runs in, such as `say`, `ask`, `record`, `note`, `check`,
`appeal`, `rule`, `strike`, `start`, `role claim` and `messages --previous`,
then compares that hash with what `role show` would print now. When they
differ, or the run has no hash, opsi writes one line to stderr after the
command's own output: "Your instructions have changed since you read them. Run
`opsi role show dean` and follow what is new." The line comes only after a
command that succeeded, and repeats until the session reads its instructions
again. Stdout stays the same, with or without `--json`. Builders and scouts
never get the line. A `role show` outside a vault or a host, by a session that
is not registered, or for another role prints the same text and records
nothing. Recording waits at most 0.2 seconds for the file's lock, and a
`role show` that cannot record still succeeds; the session then gets the line
on its next command. Each write drops the hashes of runs no longer registered.

A tutor has no clock, does not see when the learner's messages came, and loses
count over a long lesson or a takeover. opsi keeps every time and every grade,
so it tells a tutor two facts about the lesson it teaches, each as one line on
stderr after the command's own output, the time first, and tells an examiner
its time today once it reaches 45 minutes or on a later sitting. Neither
changes stdout or the exit code, and the dean, builders and scouts never get
them. Both count the study day, which turns over at 04:00 in the offset of now,
so a lesson begun at 23:30 and carried on at 00:15 is one day's work. The
plan's day, for `opsi today` and the day's minutes, turns over at midnight;
when examiner sittings have measurable time today, `today`'s done examiner
minutes use the minutes spent while open step estimates stay the configured
settings.

    Lesson time today: about 77 min over 2 sittings, 12 min in this one; estimate 30 min. Local time 00:54.

A sitting is one tutor run of the lesson that recorded something there or, with
the channel on, sent or received a message. Its times are those records and
messages, the run's start and its close, and now for the run that runs the
command. A message not delivered, or still pending, is no time; one that names
no run belongs to the run its time falls in. A struck run is no sitting. A
tutor opened for a whole subject is a sitting of each lesson it records, with
only those records as its times, since its messages and its span may belong to
another lesson. The lesson time adds up the gaps between consecutive times of
each sitting, each counted up to 15 minutes, so an hour alone on a lab counts
15. A gap longer than an hour is a break and counts nothing, so a night or an
afternoon away with the tutor left open adds no time, and the time between two
sittings counts not at all. The gap from a sitting's last record or message to
its close counts only when it is 15 minutes or less, so a tutor left idle and
closed later adds nothing. A gap counts for the study day it ends in, so a
sitting carried on past 04:00 counts today only from its last time before
04:00. A sitting is one of the study day's when it did something there other
than close, so a run that worked before 04:00 and was closed after it is none
of the new day's. With the channel off there are fewer times, so the count is
lower. Another sitting of the day that counts under a minute, such as one whose
times are all one moment, has no time to measure, adds nothing, and is said so:
"about 12 min over 2 sittings, 1 of them with no time to measure". From the day's second
sitting on, the line also gives the time of the sitting that hears it, as "12
min in this one", so a tutor that agreed a bound when it took over can keep to
it. The estimate is the node's `minutes`, else `lesson_minutes`.

The line comes only to a registered tutor run, after its `lesson`, `practice`
or `lab` record or recorded `opsi check` of the lesson, once the time today
reaches the estimate or 45 minutes, whichever is lower, every time after. In a
run that is not the day's first sitting it follows each of them whatever the
time, so a tutor that takes over learns what the lesson has already taken and
has a clock for a bound the learner agreed.

    Misses in this lesson today: 4 of 9 graded answers; 3 of the last 4; the last 2 in a row.

The misses count the tutors' practice and lab grades of the lesson in the study
day, from every sitting, struck ones left out; a miss is a fail. "Of the last
4" comes once four answers are graded today. "In a row" counts the fails at the
end, and any pass, assisted or not, ends them; with one, the line leaves it
out. The line follows any record of a fail with the tutor's role, from the
day's second fail on, in a registered run or with `OPSI_ROLE=tutor` outside
one, including an `opsi check` that exits with the checker's failure.

With `[learner] channel` on, the dean, tutor and examiner talk to the learner
only through `opsi say` and `opsi ask`, and a surface answers a question with
`opsi reply`. `.opsimath/messages.jsonl` keeps every message, append-only. A
session has at most one open question, and a new ask replaces it. A reply goes
only to the session that asked, through `send`, as `[<ask id>] <text>`. opsi
sends it only while the question is open and the session is registered, live,
and reported idle or done. Otherwise nothing is sent, and the reason is logged
with the reply: the question was answered or replaced, or the session has
ended, is working, is blocked on a prompt or reports no status. `--wait` waits
for a working session to stop. It also waits for a session opsi started within
the last minute that reports no status yet: an agent CLI loads and reports its
first status within seconds, and within half a minute on a slow machine or
with many plugins. At the deadline it is refused, with a reason that says to
send again in a moment. A run the registry moved a second ahead, since its id
began another run in the same second, counts as just started. A session that
claimed its role was running already, and one whose start the clock puts
further in the future says nothing about its age: either is refused at once
when it reports no status, as is one started longer ago.
A send goes only into the terminal the session was registered with, by the
rule above, checked when opsi looks and again in a fresh list, filtered as
every list is, just before it types; closing or showing a session's terminal
takes the same last look. A terminal that fails it, or that is back at its
shell prompt, counts as an ended session. Between that
last look and the host typing or closing, the host could still give the id to
another terminal: `hc send` and `hc kill` take no word on which terminal they
are for. A session's status comes from the agent CLI
through the host, so a CLI that reports none can take no replies. The learner
can also speak first: `opsi tell` sends their words to the dean, tutor or
examiner as `[tell] <text>`, under the same conditions and with the same
`--wait`, except that no question is needed, and an open one stays open. It
is logged as a `tell`, delivered or not. `--run <TIME>` names the run the
words are for, by its start as `opsi sessions --json` gives it. If the session
registered under that id or name is another run, for as long as the tell
waits, it is refused as a tell to an ended session is, and logged with the run
it named. A surface passes `--run`, since the learner wrote to the session they
saw. A reply needs no such flag: its question names its run. `say`, `ask`, `reply`, `tell` and
`poke` work only with the channel on, and builders and scouts can neither post
nor take a tell or poke.
A reply or tell may carry files: `--attach <path>`, once per file, and then
the text may be left out. A session runs on the vault's machine with the vault
as its working folder, so a file reaches it through that folder, not by
upload. opsi opens each file once and decides from the open file, so a path
swapped meanwhile changes nothing. It copies each file to
`.opsimath/attachments/<message id>/`, under a name close to the original:
letters and digits of any script with their accents, `.`, `-` and `_` stay,
each run of anything else between them becomes one `_`, and a leading `.` or
`-` goes. An empty result is `file`. A name over 100 bytes is cut to 100,
keeping its extension. A second file of the same name in the message, in any
case, gets `-2` within the same 100 bytes, and so does a file whose name the
file system already holds, as one that counts two Unicode forms of a name as
one name does; `-3` and so on follow. The session reads the copy, so a
file the learner changes or deletes afterwards does not change what was sent.
What opsi types for a message with files starts with a head of its own,
`[m4; message m7 has 2 files]` for an answer to m4 or
`[tell; message m7 has 1 file]`, then one line per file,
`[attachment] <path> (<type>, <size>)`, with the path from the vault's root,
then the learner's words. A session counts the lines the head names, under
`.opsimath/attachments/<that message's id>/`, as opsi's, and anything of that
shape among the learner's words as theirs. `opsi messages` gives the count in
the message's head line and the file lines before the text. A name of a file
not kept shows its control characters escaped, so no name breaks a line. The
message's line in the log lists each file's name as the learner had it, its
path, size, media type and SHA-256, so a grade that rests on the message rests
on those exact bytes. For a PNG, JPEG, GIF or WebP whose header gives its
size, the line also holds its `width` and `height` in pixels, read from the
header without decoding the picture, and its `scale`: 2 or 3 when the copy's
name ends its stem in `@2x` or `@3x`, 1 otherwise. A surface draws the picture
at `width` and `height` divided by `scale`, so a picture rendered at twice its
size is sharp on a dense screen and the right size on any. A header that gives
a side of 0 pixels gives no size. A GIF or WebP is one only when opsi's walk
reads all of it as the decoders that draw it read it, without decoding a frame.
A GIF holds its header, screen and colour table, then only the extension
blocks the format defines and frames, each inside the screen, with a colour
table and LZW codes that end once they give all its pixels, then the trailer
and nothing after it. A WebP's RIFF size is the file's, and its chunks fill it
exactly, each padded to an even length. Its first chunk decides its kind: a
lone `VP8 ` or `VP8L` picture, or a `VP8X` header of ten bytes followed by one
picture, or by `ANIM` and its `ANMF` frames in a row. No chunk but `ANMF`
comes twice, and every picture's own header gives the size it is drawn at.
GIF's decoder reads some broken blocks for ever, and both decoders make room
for the size a frame's header gives, so a file they could read otherwise is
not a picture: its type is `application/octet-stream`. For an animated GIF or
WebP the line also holds `frames`, how many frames the walk counted. A
picture of one frame has no `frames`. `opsi messages --json` gives these as
logged; a line written before opsi kept them has none of them, and a surface
reads the picture's size from the file. opsi gives a path from the log, in `opsi messages` and
what it types, only in the form it writes, the message's own folder and a name
it could have made, from the text alone; any other path shows as a file not
kept, with a warning naming the message. The type says what the bytes are.
A raster picture, PDF, archive, audio or video type comes only from that
format's signature at the start of the file, such as an MPEG frame header
for an MP3 without an ID3 tag, or the `DocType` of a Matroska or WebM file;
the extension chooses only among zip containers (docx, xlsx, pptx, odt,
epub). SVG comes from a `.svg` file whose text, after any XML declaration,
comments and document type, starts with an `svg` element. A text type,
chosen by extension, comes only from bytes that read as UTF-8 without NUL.
Anything else is `application/octet-stream`, not known. The copy and the message's line succeed or fail together, under the
lock that orders the log: opsi copies the files to a staging folder first,
moves them to the message's folder as it writes the pending line and removes
them if that line cannot be written. If the send fails, it writes the outcome
line, which lists the files without a path, and then removes them; if that
line cannot be written, they stay, as the pending line names them. A refused
file sends and logs nothing, and the reason says what to do: the path is
missing, names a folder or something that is not a file, is in the vault's
`.opsimath/`, or the file is over `max_attachment_mb` (20 by default, from 1
to 10,000, in units of 1,000,000 bytes), or the message has more than
`max_attachments` files (8 by default, from 1 to 100), both set under
`[learner]`. Sessions on another machine than the vault cannot read
attachments.
`opsi say` and `opsi ask` take `--attach <path>` too, so a tutor can show a
circuit diagram or a plot and an examiner can ask about one. These files are
copied, typed, limited and logged as the learner's are, and must pass
stricter checks. The learner chooses what they send, but a session's file is
shown to the learner without their choosing it, and a file the system's opener
receives can run as a program.

- Its type, from its bytes, must be a raster picture every surface draws
  (PNG, JPEG, GIF or WebP), audio, video or PDF. Anything else is refused with
  what to do instead, such as putting text in a code block or converting a
  picture.
- An SVG is refused whatever it holds, with the reason to render it as a PNG
  at twice its size named `<name>@2x.png`, where `<name>` is the SVG's stem
  without any `@2x` or `@3x`, so `diagram@2x.svg` becomes `diagram@2x.png`. An SVG is a program for whatever
  opens it: it can name other files to read and scripts to run, and no scan
  of its text settles what a renderer or a browser will do with it.
- Its extension must belong to its type, so a PNG named `plot.desktop` is
  refused. An empty file is refused by name, and so is one whose bytes are not
  what its extension says ("plot.png is not a PNG: it reads as text"), which
  is what a renderer that failed leaves behind.
- A picture must give its size in its header, or it is refused the same way.
  A GIF or WebP that the walk above does not read whole is refused as bytes
  that are not what its name says. A picture is refused when a side is over
  4096 pixels, since some GPUs hold no larger picture. An animated GIF or WebP is refused when its frames hold over
  16,000,000 pixels together, its frame count times its width times its
  height, since a surface decodes every frame into memory at once. The reason
  gives the count and the size, and says to make it shorter or smaller.
- Its name may hold only ASCII letters, digits, `.`, `-` and `_`, and may end
  its stem in `@2x` or `@3x`, as in `circuit@2x.png`; `@` goes nowhere else.
  Otherwise the reason gives the name to use ("rename my plot.png to
  my_plot.png"). The copy keeps that name, so the name in the text is always
  the copy's, and no two of a session's names differ only in how an accent is
  written. A name made for a session stays within 100 bytes with its `@2x` or
  `@3x`, cutting its stem.
- No two of its files may have names that differ at most in case, since the
  text could not tell them apart. opsi refuses them before it copies any, and
  the reason names the file. A learner's copy follows the learner's rules, in which `@` becomes
  `_`, so its scale is 1.
- Its message needs words. Files alone are refused with a reason that says to
  say what each file shows.

The text places a file with a placing line: at most three spaces, `![`, the
caption, `](`, the name, `)`, then only spaces, on a line outside code,
quotes and list items. The caption runs to the first `](` on the line, so it
may hold brackets but not `](`. The name holds only ASCII letters, digits,
`.`, `-` and `_`, may end its stem in `@2x` or `@3x`, and starts with neither
`.` nor `-`, so `.`, `..` and an option are never names. A placing line puts
the file of that name there, with the caption under it. Any other line, such
as two pictures on one line or a picture followed by a link, is prose, and
`say` and `ask` do not refuse it. A file the text does not place shows after
the words, in the order attached. opsi refuses a `say` or `ask` whose text
places a file it does not attach or places one file twice. Each reason names
the file. A line that places nothing, in
an older message or the learner's, reads as prose, and nothing in the
learner's words places a file. `opsi messages` shows a session's files as it
shows the learner's, with the path of each copy, so another session, such as
the dean on an appeal, can open what the learner saw.

`opsi messages --json` gives each message `blocks`, worked out when asked and
never stored: the log keeps the text as written. opsi keeps the indentation
of a message's first line, a session's and the learner's alike, and drops
only the blank lines around the text; in a session's text that indentation
can make the first line code, and the learner's last line keeps its spaces
too. Blocks come in the order the text gives them, each one
of three kinds:

- `{"kind": "code", "info", "text"}` is a code block or a formula. A fenced
  block opens and closes with a fence after at most three spaces, gives the
  info string after its opening fence as written, and loses as much
  indentation as that fence had. Outside a list item or a quote, lines indented four
  spaces or a tab are code when they follow anything but a paragraph, even
  when they start with a list marker. A formula is a `code` block with the info string `math`, whether it
  is written as a fenced `math` block, between two lines that are `$$`, or as
  `$$`, the formula and `$$` on one line.
- `{"kind": "file", "file", "caption"}` is a file, by its place among the
  message's files.
- `{"kind": "prose", "text"}` is everything else.

A `$$` line opens a formula only outside quotes and list items, and only when
the next `$$` line is outside code, reading the lines between as prose would
be read. A `$$` that nothing closes is prose, so a fence after it is still a
fence, and a `$$` inside code is code. opsi refuses no formula: one that does
not parse is the surface's to show.

A list item and a quote end where CommonMark ends them. Everything in one is
prose, its fences, formulas and placing lines too, so a placing line in a
list item places nothing. An item holds the lines indented to its content,
items nest, and a line of words that continues an item's or a quote's
paragraph stays in it. A line less indented that continues no paragraph ends
it, and so does a quote, fence, heading, rule or formula line. A fence in an
item ends with the item, so a fence at the margin after it opens a block of
its own. In a quote or an item, a line of two or more dollars, then words
without a dollar, opens a formula as a fence does, as the app's Markdown
parser reads it. The formula runs to a line of at least as many dollars, or to
the end of the quote or item. A fence or formula there is no paragraph, so a
line after it that is neither quoted nor indented to the item ends the quote
or item, and a placing line there places its file. Only a bulleted item or one numbered 1 starts in the middle of a
paragraph. Messages that nest lists or quotes inside a quote are read less
exactly than CommonMark reads them.

Every block also gives `source`, its part of the text exactly as written,
blank lines after it included. The sources in order give back the text, and
a file the text does not place has an empty one. A session's placed files
come where the text places them, then those it does not place, with no
caption. The learner's message is a `prose` block of their words as written,
when they wrote any, then a `file` block for each of its files. The same code
makes the blocks and decides what `say` and `ask` refuse, so a surface never
reads a message's text for its structure. `opsi lab --json` gives the worked
example's `example_blocks` the same way.

A surface draws a `code` block with the info string `math` as a formula, a
`code` block with the info string `hint` as a hint (in lessons only, since a
grade cannot show whether the learner opened one), and any other `code` block
as code, with syntax colouring where the surface knows its language. It draws a
`file` block by its type, and a block of a kind it does not know as its
`source`, in prose. Beyond `$$` formulas, opsi treats no language or tool
specially, so a new kind of material needs no change to opsi to show. Within
prose, sessions write a formula as `$…$` and a callout as a quote starting
`> [!note]`, `> [!tip]` or `> [!warning]`; a surface also reads `[!important]`
as a note and `[!caution]` as a warning. A surface that does not draw one of
these shows its source.
`opsi poke`, the learner's button for a session they hear nothing from, types
a `[poke]` line into it when it is idle, asking it to say where things stand
and to end with an ask if it needs an answer. When opsi stays busy with
another session, it sends nothing and says to try again shortly.
The reasons a reply, tell, poke or `opsi sessions focus` gives are written for
the learner: they name a session by its role and hold no ids.
A reply, tell or poke returns within its `--wait` plus 18 seconds, whatever the
session does: up to 11 for whatever holds the lock to let go, and up to 7 for
its own. hc holds a send while the session's terminal has unsent text, for as
long as the `hc send` that asked runs. opsi ends that `hc send`, with the
process group it runs in, 7 seconds after it took the lock, before it says how
the send went, and also when opsi itself dies, so a held send is called off
and never typed later. When hc held
it 4 seconds or more, the reason says there is unsent text in the session's
terminal; a send held less than that only did not get through in time. Each send is logged just before it starts and again, under the same
id, with how it went. One with no second line was cut short when opsi
stopped, so `opsi messages --json` shows it with `"delivered": null`, never
as not sent. `opsi messages --after <id>` returns a message again, in its
latest state, when its outcome lands or a strike marks it after the cursor.
With the channel on, opsi also gates each run on what the learner sent it, by
the order of the message log; a run's messages and records are its by the run
they name. opsi knows that the learner spoke, not what they
said. After an ask, a run posts again only once the learner has replied, told
or poked. While its question is open, nothing that rests on the learner is
accepted: a grade (practice, a lab recorded by hand, review, gate, teach
check), a placement, an appeal, a misconception note. Each needs a reply or
tell sent to the run, and a grade, placement or appeal stores
its id as `message`. One message carries one grade, except a tutor's warm-up
cold `review` checks on distinct nodes before teaching starts. Placements share
a message until the dean posts again or files an appeal on it. Appeals share
one, which must come after the result each contests. Misconception notes share
one too. A tutor's or examiner's resume note waits until the learner has spoken
to the run. Some things stay open: a tutor's `lesson` record for a node with no
review card yet (on a card-bearing node it waits for a learner reply); `opsi
check`, since the checker grades; session notes, which say what the session
did; a session that hides its host id, which records as one opsi did not start;
and everything with the channel off.
`opsi today --json` says whether the channel is on.

An examiner sends its feedback on the exam's questions in one message with
`opsi say --results`, which carries `"results": true` in `opsi messages --json`
and `, results` after its kind in `opsi messages`. With the channel on,
`opsi sessions --json` gives each examiner run `examining`: true from its start,
false once it has posted that message, so a surface knows the exam is over
while the session is still open to say what comes next. A run sends one such
message; opsi refuses a second, so more examining goes to a fresh examiner,
which `opsi start examiner` opens in its place whoever asks.
Only an examiner may post with `--results`; opsi refuses it from the dean or a
tutor, since no other role holds an exam.

## Where the evidence is thin

- No trial compares a question-only LLM tutor with one that explains first.
- No study measures learning with and without a separate examiner.
- No validated mastery thresholds exist for hands-on lab skills.
- FSRS is validated on fixed flashcards, not on new questions about a concept.
- With the channel off, opsi cannot know what the learner said, so nothing is
  gated, and a session in its own terminal is trusted to wait for an answer.
  That trust matters: a model can write the learner's side of the conversation
  itself, then grade it.
- opsi takes the computer's clock as it is. After it steps back, records replay
  out of the order they were written: an exam can count for nothing, reviews
  rate a card out of order, or a record is refused. Exam openings, reviews and
  the day's plan follow record times and the local date, so they can shift or
  count a day twice. A strike is exact for lines that name their run; others go
  by time, so a strike can miss one or take one from another run of the id.
  `--since` is exact given a run's start; a minute with lines of one run finds
  that run, whenever it began, and a minute with lines of two runs is refused
  with both. `opsi messages --after` can miss a newly struck message
  until a full reload.

## Studies behind the rules

- Explain first to novices, less to experts: Kirschner et al. 2006, Kalyuga et al. 2003.
- Count unassisted, later performance: Bastani et al. 2025.
- Three correct in a row: Kelly et al. 2015. opsi allows one miss or assisted
  answer among the three passes; no study is claimed for that.
- Lenient grading of partly correct answers: arXiv 2601.08843, 2026.
- Tutoring failure over long dialogues: SafeTutors, arXiv 2603.17373, 2026.
- Credit down a prerequisite graph: Skycak, Fractional Implicit Repetition.
- No praise for ability: Kluger and DeNisi 1996.
