//! The day: today's steps in the plan's order, what lies beyond today's time, dated work
//! coming up, each subject's line, and the step a card proposes next.

use chrono::{DateTime, Datelike, Local, NaiveDate};

use crate::views::{
    ComingNext, Focus, Graded, GradedResult, MapNode, MapTopic, Role, Step, StepKind, StepStatus,
    Takes, Time, Today, Upcoming, UpcomingKind, find_node,
};

use super::Views;
use super::alerts::Blocked;
use super::chapters::{chapter_key, lesson_title};
use super::results::{
    capstone_part, counts_as, part_confirm_module, results_title, walkthrough_confirmed,
};
use super::subjects::{LessonStart, lesson_start, open_subject_tutor, reached};
use super::words::{
    capitalise, capitalise_keep_article, examined_title, join_and, level_words, number,
};

/// The step a card proposes.
#[derive(Debug, Clone, PartialEq)]
pub struct Next {
    pub step: DayStep,
    /// Nothing is left within today's time; this is the first step beyond it.
    pub beyond: bool,
}

/// The step a card proposes: today's next non-optional one that can be started, else the
/// first non-optional one beyond today's time.
pub fn next_step(today: &Today, views: &Views, now: DateTime<Local>) -> Option<Next> {
    let day = day(today, views, now);
    let open =
        |step: &DayStep| step.state != StepState::Done && step.start.is_some() && !step.optional;
    if let Some(step) = day.steps.iter().find(|s| open(s)) {
        return Some(Next {
            step: step.clone(),
            beyond: false,
        });
    }
    day.more.iter().find(|s| open(s)).map(|step| Next {
        step: step.clone(),
        beyond: true,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepState {
    Done,
    /// Its session is open, or it was begun today.
    Now,
    Waiting,
}

/// One row of the day column. Examined steps that one examiner session takes together
/// are one row.
#[derive(Debug, Clone, PartialEq)]
pub struct DayStep {
    pub title: String,
    pub detail: String,
    pub state: StepState,
    /// The arguments of `opsi start`; none for a step done, held back, or taken by the
    /// session of the step above.
    pub start: Option<Vec<String>>,
    /// Its session is open.
    pub live: bool,
    /// Its session waits on a prompt in its own terminal.
    pub blocked: Option<Blocked>,
    /// Why it cannot be started today.
    pub held_back: Option<String>,
    /// Quiet line under an examiner step when an optional quick check follows in that session.
    pub note: Option<String>,
    /// The chapter of the examiner run that graded it, for a done examined step.
    pub chapter: Option<String>,
    /// The subjects it belongs to, in the plan's order.
    pub topics: Vec<String>,
    /// The lesson, as `topic/node`, for a lesson's step.
    pub lesson: Option<String>,
    /// An optional step (weekly quick check or re-entry): quiet, never takes the filled lead.
    pub optional: bool,
    /// Optional weekly quick check, kept last among open steps.
    pub quick_check: bool,
}

/// The day lengths offered by default, in minutes.
const STANDARD_MINUTES: [u32; 4] = [30, 45, 60, 120];

/// A day's length in words: minutes under an hour, hours and minutes above.
pub fn minutes_label(minutes: u32) -> String {
    match minutes {
        m if m >= 60 && m % 60 == 0 => format!("{} h", m / 60),
        m if m >= 60 => format!("{} h {} min", m / 60, m % 60),
        m => format!("{m} min"),
    }
}

/// Which step, if any, Home promotes to the filled primary lead card.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HomeLead {
    Today(usize),
    More(usize),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Day {
    pub budget_minutes: u32,
    /// What fits the day's minutes, and what was done.
    pub steps: Vec<DayStep>,
    pub more: Vec<DayStep>,
    pub coming: Vec<Coming>,
    pub subjects: Vec<Subject>,
}

impl Day {
    /// The day lengths to offer as chips: the four standard ones plus `budget` in order
    /// when it is none of them.
    pub fn minute_choices(budget: Option<u32>) -> Vec<u32> {
        let mut choices = STANDARD_MINUTES.to_vec();
        if let Some(minutes) = budget.filter(|&m| m > 0 && !choices.contains(&m)) {
            choices.push(minutes);
            choices.sort_unstable();
        }
        choices
    }

    /// Which step Home promotes to the filled lead card. While an exam is open, Home
    /// promotes no later step so the exam button in the bar stays the sole primary action.
    /// Optional steps (quick check, re-entry) never take the filled lead.
    pub fn home_lead(&self, exam_open: bool) -> Option<HomeLead> {
        if exam_open {
            return None;
        }
        let promotable =
            |s: &DayStep| s.state != StepState::Done && s.start.is_some() && !s.live && !s.optional;
        if let Some(i) = self.steps.iter().position(promotable) {
            return Some(HomeLead::Today(i));
        }
        let today_clear = self
            .steps
            .iter()
            .all(|s| s.state == StepState::Done || s.optional || (s.start.is_none() && !s.live));
        if today_clear && let Some(i) = self.more.iter().position(promotable) {
            return Some(HomeLead::More(i));
        }
        None
    }

    /// The month or months shown in the four-week hold calendar.
    pub fn hold_caption(now: DateTime<Local>) -> String {
        let today = now.date_naive();
        let last = hold_days(now).last().copied().unwrap_or(today);
        if today.year() == last.year() && today.month() == last.month() {
            today.format("%B %Y").to_string()
        } else if today.year() == last.year() {
            format!("{} – {}", today.format("%B"), last.format("%B %Y"))
        } else {
            format!("{} – {}", today.format("%B %Y"), last.format("%B %Y"))
        }
    }

    /// The hold calendar's rows (Monday to Sunday), starting with today and running
    /// through the next four weeks of pickable days.
    pub fn hold_weeks(now: DateTime<Local>) -> Vec<Vec<Option<NaiveDate>>> {
        let today = now.date_naive();
        let lead = today.weekday().num_days_from_monday() as usize;
        let mut cells: Vec<Option<NaiveDate>> = vec![None; lead];
        cells.push(Some(today));
        cells.extend(hold_days(now).into_iter().map(Some));
        while !cells.len().is_multiple_of(7) {
            cells.push(None);
        }
        cells.chunks(7).map(<[_]>::to_vec).collect()
    }

    /// The short text inside a hold calendar cell: labels the first of a new month.
    pub fn hold_cell_label(day: NaiveDate, today: NaiveDate) -> String {
        if day > today && day.day() == 1 {
            day.format("%-d %b").to_string()
        } else {
            day.format("%-d").to_string()
        }
    }

    /// The full date shown for the focused or hovered calendar day.
    pub fn hold_date_label(day: NaiveDate, today: NaiveDate) -> String {
        if day == today {
            format!("Today · {}", day.format("%a %-d %b"))
        } else if today.succ_opt() == Some(day) {
            format!("Tomorrow · {}", day.format("%a %-d %b"))
        } else {
            day.format("%A %-d %B").to_string()
        }
    }

    /// Moves from `current` by `delta` days within the pickable `days`: horizontal
    /// steps clamp at the ends, and vertical steps stay put if a week away is out of range.
    pub fn hold_move(days: &[NaiveDate], current: NaiveDate, delta: i64) -> NaiveDate {
        let Some(index) = days.iter().position(|&d| d == current) else {
            return days.first().copied().unwrap_or(current);
        };
        let next = index as i64 + delta;
        if delta.abs() == 1 {
            let clamped = next.clamp(0, (days.len().saturating_sub(1)) as i64) as usize;
            days[clamped]
        } else if next >= 0 && (next as usize) < days.len() {
            days[next as usize]
        } else {
            current
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Coming {
    /// Formatted date ("Sat 12 Dec") for a dated opening, or "Next" / "Part project" for look-ahead.
    pub when: String,
    pub text: String,
    /// True for a dated opening, which carries the "not a deadline" note.
    pub dated: bool,
}

/// The next lesson a subject offers to start from Home.
#[derive(Debug, Clone, PartialEq)]
pub struct SubjectNext {
    pub title: String,
    pub start: LessonStart,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Subject {
    pub topic: String,
    pub title: String,
    pub next: String,
    /// The next lesson to start from Home; none when held, empty, or all reached.
    pub next_lesson: Option<SubjectNext>,
    /// "2 of 5 lessons worked through or confirmed".
    pub progress: String,
    /// How many of its lessons are worked through or confirmed, of how many; none without
    /// lessons.
    pub reached: Option<usize>,
    pub lessons: usize,
    pub held: bool,
}

impl Subject {
    /// Compact share of lessons worked through or confirmed for Home's one-line row.
    pub fn home_count(&self) -> String {
        if self.lessons == 0 {
            return "no lessons yet".to_string();
        }
        match self.reached {
            Some(reached) => format!("{reached} of {}", self.lessons),
            None => self.progress.clone(),
        }
    }

    /// The hold status when the subject is put off, else none.
    pub fn hold_line(&self) -> Option<&str> {
        self.held.then_some(self.next.as_str())
    }

    /// The summary line for the subject's head in the Subjects sheet.
    pub fn sheet_status(&self) -> String {
        if self.held {
            return self.next.clone();
        }
        if self.lessons == 0 {
            return "No lessons yet".to_string();
        }
        self.progress.clone()
    }
}

/// The day column's contents, worked out from today's view.
pub fn day(today: &Today, views: &Views, now: DateTime<Local>) -> Day {
    let mut steps = Vec::new();
    let mut more = Vec::new();
    let mut waiting = Vec::new();
    let mut last_examiner: Option<(bool, usize)> = None;
    let mut runs = Some(graded_runs(today, views, now));
    let mut agenda = today.agenda.iter().peekable();
    while let Some(first) = agenda.next() {
        if first.daily_limit {
            if first.status != StepStatus::Done {
                waiting.push(held_back(today, views, first));
            }
            continue;
        }
        if first.kind.examined() && first.status == StepStatus::Done {
            steps.extend(runs.take().into_iter().flatten());
            continue;
        }
        if first.kind.examined() && first.status != StepStatus::Done && first.start.is_none() {
            if first.kind == StepKind::Reviews
                && first.optional
                && let Some((in_more, idx)) = last_examiner
            {
                let target = if in_more {
                    more.get_mut(idx)
                } else {
                    steps.get_mut(idx)
                };
                if let Some(target) = target {
                    target.note = Some(format!(
                        "then, if you like, a quick check, about {} min",
                        first.minutes
                    ));
                }
            }
            continue;
        }
        let mut group = vec![first];
        while first.kind.examined()
            && !first.optional
            && !first.capstone
            && let Some(next) = agenda.next_if(|s| {
                s.kind.examined()
                    && !s.optional
                    && !s.capstone
                    && s.start.is_none()
                    && s.status == first.status
            })
        {
            group.push(next);
        }
        let step = day_step(today, views, &group);
        let tracks_examiner = first.kind.examined() && first.status != StepStatus::Done;
        match first.status {
            StepStatus::Beyond => {
                if tracks_examiner {
                    last_examiner = Some((true, more.len()));
                }
                more.push(step);
            }
            _ => {
                if tracks_examiner {
                    last_examiner = Some((false, steps.len()));
                }
                steps.push(step);
            }
        }
    }
    if let Some(runs) = runs {
        steps.splice(0..0, runs);
    }
    if let Some(reentry) = reentry_step(today, views) {
        // Place re-entry beside the lesson, before any optional quick check, never in the
        // lesson's place.
        let at = steps.iter().position(|s| s.optional).unwrap_or(steps.len());
        steps.insert(at, reentry);
    }
    // Keep optional quick checks last within today's steps and within "If you have more time".
    steps.sort_by_key(|s| s.quick_check);
    more.sort_by_key(|s| s.quick_check);
    more.extend(waiting);
    Day {
        budget_minutes: today.budget_minutes,
        steps,
        more,
        coming: coming(today, &today.upcoming, &today.coming_next),
        subjects: subjects(today, views, now),
    }
}

/// Whether every lesson of `module` is confirmed (`level >= 4`).
fn module_finished(module: &crate::views::MapModule) -> bool {
    !module.nodes.is_empty() && module.nodes.iter().all(|n| n.level >= 4)
}

/// Lessons of the latest finished part of `topic` that hold faded material: its part project
/// (when present) plus any faded lessons of that part, in graph order.
fn reentry_about_nodes(topic: &MapTopic) -> Vec<String> {
    let Some(module) = topic.modules.iter().rev().find(|module| {
        module_finished(module)
            && module
                .nodes
                .iter()
                .any(|n| n.freshness == Some(crate::views::Freshness::Faded))
    }) else {
        return Vec::new();
    };
    module
        .nodes
        .iter()
        .filter(|n| n.capstone || n.freshness == Some(crate::views::Freshness::Faded))
        .map(|n| n.id.clone())
        .collect()
}

/// One quiet re-entry sitting when `today.reentry` lists subjects from `opsi`.
fn reentry_step(today: &Today, views: &Views) -> Option<DayStep> {
    if today.reentry.is_empty() {
        return None;
    }
    let active = today.reentry.clone();
    let names: Vec<String> = active
        .iter()
        .map(|t| today.subject(t).to_string())
        .collect();
    let (start, live) = if active.len() == 1 {
        let topic = &active[0];
        let open = open_subject_tutor(views.sessions, topic);
        let about = views
            .map
            .iter()
            .find(|t| t.name == *topic)
            .map(reentry_about_nodes)
            .unwrap_or_default();
        let mut args = vec!["tutor".to_string(), topic.clone()];
        if !about.is_empty() {
            args.push("--about".to_string());
            args.extend(about);
        }
        (args, open)
    } else {
        let open = views.sessions.iter().find(|s| s.role == Role::Dean);
        (vec!["dean".to_string()], open)
    };
    let blocked = live.and_then(Blocked::of);
    let live = live.is_some();
    Some(DayStep {
        title: "Find what has slipped".to_string(),
        detail: format!("optional · {}", join_and(&names)),
        state: if live {
            StepState::Now
        } else {
            StepState::Waiting
        },
        start: Some(start),
        live,
        blocked,
        held_back: None,
        note: None,
        chapter: None,
        topics: active,
        lesson: None,
        optional: true,
        quick_check: false,
    })
}

/// Today's grades as done steps, one per examiner run that gave them: by the run each
/// fell in, not by the plan's order. One grade names its lesson, now that it is done.
fn graded_runs(today: &Today, views: &Views, now: DateTime<Local>) -> Vec<DayStep> {
    let mut runs: Vec<(&str, Option<Time>, Vec<&GradedResult>)> = Vec::new();
    let graded_today = today
        .results
        .iter()
        .filter(|r| r.at.with_timezone(&Local).date_naive() == now.date_naive());
    for result in graded_today {
        let live = views.sessions.iter().map(|s| (&s.id, s.run));
        let past = views.past.iter().map(|p| (&p.id, p.run));
        let run = live
            .chain(past)
            .filter(|(id, run)| **id == result.session && *run <= result.at)
            .map(|(_, run)| run)
            .max();
        match runs
            .iter_mut()
            .find(|(session, at, _)| *session == result.session && *at == run)
        {
            Some((_, _, results)) => results.push(result),
            None => runs.push((&result.session, run, vec![result])),
        }
    }
    runs.sort_by_key(|(_, _, results)| results.iter().map(|r| r.at).min());
    runs.into_iter()
        .map(|(session, run, results)| {
            let counted: Vec<(bool, bool)> = results.iter().map(|r| counts_as(r)).collect();
            let failed = counted.iter().filter(|(p, aside)| !p && !aside).count();
            let aside = counted.iter().filter(|(_, aside)| *aside).count();
            let (title, detail) = match results[..] {
                [one] => {
                    let cap = (one.kind == Graded::Gate)
                        .then(|| capstone_part(views, &one.node))
                        .flatten();
                    let confirm = part_confirm_module(views, &results, one);
                    let capstone = cap.is_some();
                    let all_confirmed = cap
                        .map(|(module, node)| {
                            let topic = one.node.split('/').next().unwrap_or("");
                            walkthrough_confirmed(topic, module, node, &results)
                                .1
                                .is_empty()
                        })
                        .or_else(|| {
                            confirm.map(|module| module.nodes.iter().all(|other| other.level >= 4))
                        })
                        .unwrap_or(false);
                    let label = if capstone {
                        "Part project walkthrough"
                    } else if confirm.is_some() {
                        "Confirming the part"
                    } else if one.kind == Graded::Review {
                        "Quick check"
                    } else {
                        one.kind.name()
                    };
                    (
                        format!("{} · {}", capitalise(label), lesson_title(views, &one.node)),
                        match (counted[0], capstone, confirm.is_some(), all_confirmed) {
                            ((true, _), true, _, true) | ((true, _), _, true, true) => {
                                "part confirmed"
                            }
                            ((true, _), true, _, false) => "walkthrough passed",
                            ((true, _), false, _, _) => "confirmed",
                            ((false, true), _, _, _) => "set aside",
                            ((false, false), _, _, _) => "needs another look",
                        }
                        .to_string(),
                    )
                }
                _ => {
                    let title = results_title(views, &results);
                    let mut parts = Vec::new();
                    if failed == 1 {
                        parts.push("one needs another look".to_string());
                    } else if failed > 1 {
                        parts.push(format!("{} need another look", number(failed)));
                    }
                    if aside > 0 {
                        parts.push(format!("{} set aside", number(aside)));
                    }
                    let detail = match parts.is_empty() {
                        true => "all confirmed".to_string(),
                        false => parts.join(", "),
                    };
                    (title, detail)
                }
            };
            DayStep {
                title,
                detail,
                state: StepState::Done,
                start: None,
                live: false,
                blocked: None,
                held_back: None,
                note: None,
                chapter: run.map(|run| chapter_key(session, run, false)),
                topics: topics_of(results.iter().map(|r| r.node.as_str())),
                lesson: None,
                optional: false,
                quick_check: false,
            }
        })
        .collect()
}

/// A new lesson past the day's limit of new lessons, which waits for tomorrow.
fn held_back(today: &Today, views: &Views, step: &Step) -> DayStep {
    let lessons = match today.new_today {
        1 => "one new lesson".to_string(),
        n => format!("{} new lessons", number(n as usize)),
    };
    DayStep {
        start: None,
        held_back: Some(format!(
            "You have started {lessons} today, your daily limit. This one waits for tomorrow."
        )),
        ..day_step(today, views, &[step])
    }
}

fn day_step(today: &Today, views: &Views, group: &[&Step]) -> DayStep {
    let first = group[0];
    let minutes: u32 = group.iter().map(|s| s.minutes).sum();
    let open = |role: Role, node: Option<&str>| {
        views.sessions.iter().find(|s| {
            s.role == role
                && node.is_none_or(|node| {
                    s.topic
                        .as_deref()
                        .zip(s.node.as_deref())
                        .map(|(t, n)| format!("{t}/{n}"))
                        == Some(node.to_string())
                })
        })
    };
    let subject = first.topic.as_deref().map(|t| today.subject(t).to_string());
    let done = first.status == StepStatus::Done;
    let (title, detail, live, optional) = match first.kind {
        StepKind::Lesson if first.recap => {
            let names: Vec<String> = first
                .nodes
                .iter()
                .map(|node| lesson_title(views, node))
                .collect();
            let title = format!("Recap: {}", join_and(&names));
            let tail = if done {
                "done".to_string()
            } else {
                format!("{minutes} min")
            };
            let detail = subject
                .into_iter()
                .chain([tail])
                .collect::<Vec<_>>()
                .join(" · ");
            let subject_tutor = first
                .topic
                .as_deref()
                .and_then(|topic| open_subject_tutor(views.sessions, topic));
            let live = if first.nodes.len() > 1 {
                subject_tutor
            } else {
                open(Role::Tutor, first.nodes.first().map(String::as_str)).or(subject_tutor)
            };
            (title, detail, live, false)
        }
        StepKind::Lesson => {
            let node = first.nodes.first().map(String::as_str).unwrap_or("");
            let level = find_node(views.map, node).map(|n| level_words(n.level).to_string());
            let mut tail = match done {
                true => ["done".to_string()].into_iter().chain(level).collect(),
                false => vec![format!("{minutes} min")],
            };
            if !done && first.absorbed > 0 {
                tail.push("starts with a short warm-up".to_string());
            }
            let kind_label = match (first.capstone, done) {
                (true, false) => "build part project",
                (true, true) => "part project",
                (false, _) => "lesson",
            };
            let detail = [kind_label.to_string()]
                .into_iter()
                .chain(subject)
                .chain(tail)
                .collect::<Vec<_>>()
                .join(" · ");
            (
                lesson_title(views, node),
                detail,
                open(Role::Tutor, Some(node)),
                false,
            )
        }
        StepKind::Diagnostic => {
            let tail = if done {
                "done".to_string()
            } else {
                format!("{minutes} min")
            };
            let detail = subject
                .into_iter()
                .chain([tail])
                .collect::<Vec<_>>()
                .join(" · ");
            ("Placement check".to_string(), detail, None, false)
        }
        StepKind::Gate if first.capstone => {
            let node = first.nodes.first().map(String::as_str).unwrap_or("");
            let (kind_label, tail) = if done {
                ("part project walkthrough", "done".to_string())
            } else {
                ("talk through part project", format!("about {minutes} min"))
            };
            let detail = [kind_label.to_string()]
                .into_iter()
                .chain(subject)
                .chain([tail])
                .collect::<Vec<_>>()
                .join(" · ");
            (
                lesson_title(views, node),
                detail,
                open(Role::Examiner, None),
                false,
            )
        }
        StepKind::Reviews if first.capstone => {
            let count = if first.nodes.len() <= 1 {
                "one short question".to_string()
            } else {
                format!("{} short questions", number(first.nodes.len()))
            };
            let tail = if done {
                "done".to_string()
            } else {
                format!("about {minutes} min")
            };
            let detail = [count]
                .into_iter()
                .chain(subject)
                .chain([tail])
                .collect::<Vec<_>>()
                .join(" · ");
            (
                "Finish the part".to_string(),
                detail,
                open(Role::Examiner, None),
                false,
            )
        }
        StepKind::Reviews if first.optional => (
            "Quick check".to_string(),
            format!("optional · about {minutes} min"),
            open(Role::Examiner, None),
            true,
        ),
        _ => {
            let title = match first.takes {
                Some(Takes {
                    reviews,
                    gates,
                    teach_checks,
                    ..
                }) => {
                    let separate_reviews: usize = today
                        .agenda
                        .iter()
                        .filter(|s| {
                            s.status == first.status
                                && !s.daily_limit
                                && s.kind == StepKind::Reviews
                                && (s.optional || s.capstone)
                        })
                        .map(|s| s.nodes.len())
                        .sum();
                    let separate_gates: usize = today
                        .agenda
                        .iter()
                        .filter(|s| {
                            s.status == first.status
                                && !s.daily_limit
                                && s.kind == StepKind::Gate
                                && s.capstone
                        })
                        .map(|s| s.nodes.len())
                        .sum();
                    let reviews = reviews.saturating_sub(separate_reviews);
                    let gates = gates.saturating_sub(separate_gates);
                    if gates == 0 && teach_checks == 0 && reviews == 0 {
                        let parts: Vec<String> = group.iter().map(|s| examined_name(s)).collect();
                        capitalise(&join_and(&parts))
                    } else {
                        examined_title(gates, teach_checks, reviews)
                    }
                }
                None => {
                    let parts: Vec<String> = group.iter().map(|s| examined_name(s)).collect();
                    capitalise(&join_and(&parts))
                }
            };
            (
                title,
                format!("about {minutes} min"),
                open(Role::Examiner, None),
                false,
            )
        }
    };
    let blocked = live.and_then(Blocked::of);
    let live = live.is_some();
    let state = match first.status {
        StepStatus::Done => StepState::Done,
        _ if live || first.started => StepState::Now,
        _ => StepState::Waiting,
    };
    DayStep {
        title,
        detail,
        state,
        start: first.start.clone().filter(|_| state != StepState::Done),
        live,
        blocked,
        held_back: None,
        note: None,
        chapter: None,
        topics: topics_of(
            group
                .iter()
                .flat_map(|s| s.topic.iter().chain(&s.nodes))
                .map(String::as_str),
        ),
        lesson: (first.kind == StepKind::Lesson && !first.recap)
            .then(|| first.nodes.first().cloned())
            .flatten(),
        optional,
        quick_check: first.kind == StepKind::Reviews && first.optional,
    }
}

/// The subjects of `topic/node` keys and bare topics, each once, in order.
fn topics_of<'a>(keys: impl Iterator<Item = &'a str>) -> Vec<String> {
    let mut topics: Vec<String> = Vec::new();
    for key in keys {
        let topic = key.split('/').next().unwrap_or(key);
        if !topic.is_empty() && !topics.iter().any(|t| t == topic) {
            topics.push(topic.to_string());
        }
    }
    topics
}

fn examined_name(step: &Step) -> String {
    let count = step.nodes.len().max(1);
    match (step.kind, count) {
        (StepKind::Gate, 1) => "an exam".to_string(),
        (StepKind::Gate, n) => format!("{} exams", number(n)),
        (StepKind::Teach, 1) => "a teach-back".to_string(),
        (StepKind::Teach, n) => format!("{} teach-backs", number(n)),
        _ => "a quick check".to_string(),
    }
}

/// Dated openings (capstones and exams, never reviews) followed by undated `coming_next`.
fn coming(today: &Today, upcoming: &[Upcoming], coming_next: &[ComingNext]) -> Vec<Coming> {
    let mut days: Vec<(chrono::NaiveDate, Vec<&Upcoming>)> = Vec::new();
    for item in upcoming
        .iter()
        .filter(|item| item.kind != UpcomingKind::Review)
    {
        let date = item.opens.with_timezone(&Local).date_naive();
        match days.last_mut() {
            Some((day, items)) if *day == date => items.push(item),
            _ => days.push((date, vec![item])),
        }
    }
    let mut out: Vec<Coming> = days
        .into_iter()
        .map(|(date, items)| {
            let capstones = items
                .iter()
                .filter(|i| i.kind == UpcomingKind::Gate && i.capstone)
                .count();
            let exams = items
                .iter()
                .filter(|i| i.kind == UpcomingKind::Gate && !i.capstone)
                .count();
            let teach = items
                .iter()
                .filter(|i| i.kind == UpcomingKind::Teach)
                .count();
            let mut parts = Vec::new();
            for (count, one, many) in [
                (
                    capstones,
                    "a part project walkthrough",
                    "part project walkthroughs",
                ),
                (exams, "an exam", "exams"),
                (teach, "a teach-back", "teach-backs"),
            ] {
                match count {
                    0 => {}
                    1 => parts.push(one.to_string()),
                    n => parts.push(format!("{} {many}", number(n))),
                }
            }
            let verb = if items.len() == 1 { "opens" } else { "open" };
            let mut subjects: Vec<&str> = Vec::new();
            for item in &items {
                let topic = item.node.split('/').next().unwrap_or("");
                let subject = today.subject(topic);
                if !subjects.contains(&subject) {
                    subjects.push(subject);
                }
            }
            let what = capitalise_keep_article(&join_and(&parts));
            Coming {
                when: date.format("%a %-d %b").to_string(),
                text: format!("{what} {verb} · {}", subjects.join(", ")),
                dated: true,
            }
        })
        .collect();
    let multi = today.topic_titles.len() > 1;
    for item in coming_next {
        let title = today.title(&item.node);
        let topic = item.node.split('/').next().unwrap_or("");
        let text = if multi {
            format!("{title} · {}", today.subject(topic))
        } else {
            title.to_string()
        };
        out.push(Coming {
            when: if item.capstone {
                "Part project"
            } else {
                "Next"
            }
            .to_string(),
            text,
            dated: false,
        });
    }
    out
}

fn subjects(today: &Today, views: &Views, now: DateTime<Local>) -> Vec<Subject> {
    today
        .topic_titles
        .iter()
        .map(|(topic, title)| {
            let held = today.held.iter().find(|h| &h.topic == topic);
            let focus = today
                .focus
                .iter()
                .find(|f| f.node().split('/').next() == Some(topic.as_str()));
            let found = views.map.iter().find(|t| &t.name == topic);
            let (reached, lessons) = found.map_or((None, 0), counts);
            let next = match (held, focus) {
                (Some(held), _) => hold_words(held.until, now),
                (None, Some(Focus::Continue { node })) => format!("next: {}", today.title(node)),
                (None, Some(Focus::Diagnostic { .. })) => "next: a placement check".to_string(),
                (None, None) if lessons == 0 => "no lessons yet".to_string(),
                (None, None) => "nothing open".to_string(),
            };
            let next_lesson = if held.is_some() {
                None
            } else {
                subject_next(topic, focus, found, today, views)
            };
            Subject {
                topic: topic.clone(),
                title: title.clone(),
                next,
                next_lesson,
                progress: found.map(progress).unwrap_or_default(),
                reached,
                lessons,
                held: held.is_some(),
            }
        })
        .collect()
}

fn subject_next(
    topic: &str,
    focus: Option<&Focus>,
    found: Option<&MapTopic>,
    today: &Today,
    views: &Views,
) -> Option<SubjectNext> {
    if let Some(focus) = focus {
        let key = focus.node();
        let (t, id) = key.split_once('/')?;
        if matches!(focus, Focus::Diagnostic { .. }) {
            let args = today
                .agenda
                .iter()
                .find(|s| {
                    s.kind == StepKind::Diagnostic
                        && s.nodes.first().map(String::as_str) == Some(key)
                })
                .and_then(|s| s.start.clone())
                .unwrap_or_else(|| vec!["dean".into(), t.into(), id.into()]);
            return Some(SubjectNext {
                title: "Placement check".to_string(),
                start: LessonStart {
                    args,
                    underway: false,
                    session: None,
                    blocked: None,
                },
            });
        }
        let title = find_node(views.map, key)
            .map(|n| n.title.clone())
            .unwrap_or_else(|| today.title(key).to_string());
        return Some(SubjectNext {
            title,
            start: lesson_start(t, id, Some(today), views.sessions),
        });
    }
    let found = found?;
    let node = found
        .modules
        .iter()
        .flat_map(|m| &m.nodes)
        .find(|n| !reached(n))?;
    Some(SubjectNext {
        title: node.title.clone(),
        start: lesson_start(topic, &node.id, Some(today), views.sessions),
    })
}

/// How many of a subject's lessons are worked through or confirmed, of how many.
fn counts(topic: &MapTopic) -> (Option<usize>, usize) {
    let nodes: Vec<&MapNode> = topic.modules.iter().flat_map(|m| &m.nodes).collect();
    let done = (!nodes.is_empty()).then(|| nodes.iter().filter(|n| reached(n)).count());
    (done, nodes.len())
}

/// "2 of 5 lessons worked through or confirmed".
fn progress(topic: &MapTopic) -> String {
    let (done, total) = counts(topic);
    let lessons = match total {
        0 => return String::new(),
        1 => "1 lesson".to_string(),
        n => format!("{n} lessons"),
    };
    match done {
        Some(done) => format!("{done} of {lessons} worked through or confirmed"),
        None => lessons,
    }
}

/// A held subject in the learner's words. `until` is the day it comes back.
pub(super) fn hold_words(until: Option<NaiveDate>, now: DateTime<Local>) -> String {
    match until {
        None => "On hold until you resume it".to_string(),
        Some(day) if now.date_naive().succ_opt() == Some(day) => {
            "Not today, back tomorrow".to_string()
        }
        Some(day) => format!("On hold until {}", day.format("%a %-d %b")),
    }
}

/// The days a subject can be put off until, for the choices: tomorrow on, four weeks.
pub fn hold_days(now: DateTime<Local>) -> Vec<NaiveDate> {
    now.date_naive().iter_days().skip(1).take(28).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::fixtures::{
        at, graded, lesson_step, map_node, now, past, rust_map, session, step, today, tutor, views,
    };
    use crate::model::results::outcome;
    use crate::views::{Held, NextExam};
    use chrono::NaiveDate;

    #[test]
    fn with_nothing_left_today_the_card_offers_the_first_step_beyond_it() {
        let plan = today(vec![
            step(StepKind::Gate, StepStatus::Done, &["rust/r9.1"], None),
            step(
                StepKind::Lesson,
                StepStatus::Beyond,
                &["go/g3.1"],
                Some(&["tutor", "go", "g3.1"]),
            ),
        ]);
        let next = next_step(&plan, &views(&[], &[], Some(&plan)), now()).unwrap();
        assert!(next.beyond);
        assert_eq!(next.step.start.as_deref().unwrap(), ["tutor", "go", "g3.1"]);
        let none = today(vec![step(
            StepKind::Gate,
            StepStatus::Done,
            &["rust/r9.1"],
            None,
        )]);
        assert_eq!(next_step(&none, &views(&[], &[], Some(&none)), now()), None);
    }

    #[test]
    fn examined_steps_one_session_takes_are_one_row_without_lesson_names() {
        let plan = today(vec![
            step(
                StepKind::Gate,
                StepStatus::Today,
                &["rust/r9.1"],
                Some(&["examiner"]),
            ),
            step(
                StepKind::Reviews,
                StepStatus::Today,
                &["rust/r8.1", "go/g1.1"],
                None,
            ),
            lesson_step(),
            step(
                StepKind::Lesson,
                StepStatus::Beyond,
                &["go/g3.1"],
                Some(&["tutor", "go", "g3.1"]),
            ),
        ]);
        let day = day(&plan, &views(&[], &[], Some(&plan)), now());
        let titles: Vec<&str> = day.steps.iter().map(|s| s.title.as_str()).collect();
        assert_eq!(
            titles,
            ["Exam and a quick check", "Result and the ? operator"]
        );
        assert_eq!(day.steps[0].detail, "about 15 min");
        assert_eq!(day.steps[1].detail, "lesson · Rust · 5 min");
        assert_eq!(day.more[0].title, "go/g3.1");
        assert_eq!(
            day.more[0].start.as_deref().unwrap(),
            ["tutor", "go", "g3.1"]
        );
        assert_eq!(day.subjects[1].next, "next: Result and the ? operator");
        assert_eq!(day.subjects[0].next, "no lessons yet");
    }

    #[test]
    fn what_one_examiner_session_takes_names_the_step() {
        let mut first = step(
            StepKind::Reviews,
            StepStatus::Today,
            &["rust/r8.1"],
            Some(&["examiner"]),
        );
        first.takes = Some(Takes {
            reviews: 2,
            fading: 0,
            faded: 0,
            gates: 1,
            teach_checks: 0,
        });
        let plan = today(vec![first]);
        let day = day(&plan, &views(&[], &[], Some(&plan)), now());
        assert_eq!(day.steps[0].title, "Exam and a quick check");
    }

    #[test]
    fn a_new_lesson_past_the_daily_limit_says_why_and_offers_no_start() {
        let mut held = step(
            StepKind::Lesson,
            StepStatus::Beyond,
            &["go/g3.1"],
            Some(&["tutor", "go", "g3.1"]),
        );
        held.daily_limit = true;
        let mut plan = today(vec![held]);
        plan.new_today = 4;
        let day = day(&plan, &views(&[], &[], Some(&plan)), now());
        assert_eq!(day.more[0].start, None);
        assert_eq!(
            day.more[0].held_back.as_deref(),
            Some(
                "You have started four new lessons today, your daily limit. This one waits for tomorrow."
            )
        );
    }

    #[test]
    fn the_step_whose_session_is_open_is_now_and_offers_no_start() {
        let lesson = tutor("t1", "2026-11-24T17:00:00Z");
        let plan = today(vec![
            step(StepKind::Diagnostic, StepStatus::Done, &["go/g3.1"], None),
            lesson_step(),
        ]);
        let sessions = [lesson];
        let day = day(&plan, &views(&[], &sessions, Some(&plan)), now());
        let states: Vec<StepState> = day.steps.iter().map(|s| s.state).collect();
        assert_eq!(states, [StepState::Done, StepState::Now]);
        assert!(day.steps[1].live);
        assert_eq!(day.steps[0].detail, "Go · done");
    }

    #[test]
    fn a_placement_check_starts_the_dean_even_while_one_is_open() {
        let dean = session("t5", Role::Dean, "2026-11-24T17:00:00Z");
        let plan = today(vec![step(
            StepKind::Diagnostic,
            StepStatus::Today,
            &["go/g3.1"],
            Some(&["dean", "go", "g3.1"]),
        )]);
        let sessions = [dean];
        let day = day(&plan, &views(&[], &sessions, Some(&plan)), now());
        assert_eq!(
            day.steps[0].start.as_deref().unwrap(),
            ["dean", "go", "g3.1"],
            "opsi hands back the dean that is open and tells it which check"
        );
    }

    #[test]
    fn a_placement_checks_start_runs_opsi_start_with_its_lesson() {
        let plan = today(vec![step(
            StepKind::Diagnostic,
            StepStatus::Today,
            &["go/g3.1"],
            Some(&["dean", "go", "g3.1"]),
        )]);
        let day = day(&plan, &views(&[], &[], Some(&plan)), now());
        let (dir, opsi) = crate::opsi::tests::scripted(
            "start-placement",
            "printf '%s\\n' \"$@\" > \"$(dirname \"$0\")/args\"; \
             echo '{\"id\": \"t5\", \"role\": \"dean\", \"started\": false, \"shown\": false}'",
        );
        opsi.start(day.steps[0].start.as_ref().unwrap()).unwrap();
        let args = std::fs::read_to_string(dir.join("args")).unwrap();
        assert!(
            args.ends_with("start\n--json\n--\ndean\ngo\ng3.1\n"),
            "{args}"
        );
    }

    #[test]
    fn coming_up_follows_coming_next_and_lists_no_reviews() {
        let mut plan = today(vec![]);
        plan.titles
            .insert("rust/r9.3".into(), "Errors part project".into());
        plan.titles
            .insert("go/g3.2".into(), "Wrapping errors".into());
        plan.upcoming = vec![
            Upcoming {
                node: "rust/r9.3".into(),
                kind: UpcomingKind::Gate,
                opens: at("2026-11-26T12:00:00Z"),
                capstone: true,
            },
            Upcoming {
                node: "rust/r8.1".into(),
                kind: UpcomingKind::Review,
                opens: at("2026-12-01T12:00:00Z"),
                capstone: false,
            },
            Upcoming {
                node: "go/g1.1".into(),
                kind: UpcomingKind::Review,
                opens: at("2026-12-01T12:30:00Z"),
                capstone: false,
            },
        ];
        plan.coming_next = vec![
            ComingNext {
                node: "go/g3.2".into(),
                capstone: false,
            },
            ComingNext {
                node: "rust/r9.3".into(),
                capstone: true,
            },
        ];
        let coming = day(&plan, &views(&[], &[], Some(&plan)), now()).coming;
        let shown: Vec<(&str, &str, bool)> = coming
            .iter()
            .map(|c| (c.when.as_str(), c.text.as_str(), c.dated))
            .collect();
        assert_eq!(
            shown,
            [
                (
                    "Thu 26 Nov",
                    "A part project walkthrough opens · Rust",
                    true
                ),
                ("Next", "Wrapping errors · Go", false),
                ("Part project", "Errors part project · Rust", false),
            ]
        );
    }

    #[test]
    fn a_held_subject_says_until_when() {
        let mut plan = today(vec![]);
        plan.held = vec![Held {
            topic: "go".into(),
            until: NaiveDate::from_ymd_opt(2026, 11, 25),
        }];
        let day = day(&plan, &views(&[], &[], Some(&plan)), now());
        assert!(day.subjects[0].held);
        assert_eq!(day.subjects[0].next, "Not today, back tomorrow");
        assert_eq!(
            hold_words(NaiveDate::from_ymd_opt(2026, 12, 1), now()),
            "On hold until Tue 1 Dec"
        );
        assert_eq!(hold_words(None, now()), "On hold until you resume it");
        let days = hold_days(now());
        assert_eq!(days.first(), NaiveDate::from_ymd_opt(2026, 11, 25).as_ref());
        assert_eq!(days.len(), 28);
    }

    #[test]
    fn done_examined_steps_are_one_row_per_run_that_graded_them() {
        let mut plan = today(vec![
            step(StepKind::Reviews, StepStatus::Done, &["rust/r4.1"], None),
            step(StepKind::Gate, StepStatus::Done, &["rust/r9.1"], None),
            step(StepKind::Gate, StepStatus::Done, &["go/g1.1"], None),
            lesson_step(),
        ]);
        plan.titles
            .insert("go/g1.1".into(), "Errors as values".into());
        plan.results = vec![
            graded(
                "rust/r4.1",
                Graded::Review,
                true,
                "2026-11-24T09:05:00Z",
                "t2",
            ),
            graded("go/g1.1", Graded::Gate, true, "2026-11-24T15:05:00Z", "t2"),
            graded(
                "rust/r9.1",
                Graded::Gate,
                false,
                "2026-11-24T09:10:00Z",
                "t2",
            ),
            graded(
                "rust/r8.1",
                Graded::Review,
                true,
                "2026-11-20T09:10:00Z",
                "t2",
            ),
        ];
        let runs = [
            past("t2", Role::Examiner, "2026-11-24T09:00:00Z", vec![]),
            past("t2", Role::Examiner, "2026-11-24T15:00:00Z", vec![]),
        ];
        let seen = Views {
            past: &runs,
            ..views(&[], &[], Some(&plan))
        };
        let day = day(&plan, &seen, now());
        let rows: Vec<(&str, &str)> = day
            .steps
            .iter()
            .map(|s| (s.title.as_str(), s.detail.as_str()))
            .collect();
        assert_eq!(
            rows,
            [
                ("Exam and a quick check", "one needs another look"),
                ("Exam · Errors as values", "confirmed"),
                ("Result and the ? operator", "lesson · Rust · 5 min"),
            ]
        );
        assert_eq!(
            day.steps[0].chapter,
            Some(chapter_key("t2", at("2026-11-24T09:00:00Z"), false))
        );
        assert_eq!(
            day.steps[1].chapter,
            Some(chapter_key("t2", at("2026-11-24T15:00:00Z"), false))
        );
        assert!(day.steps[..2].iter().all(|s| s.state == StepState::Done));

        plan.results.truncate(1);
        plan.results.push(graded(
            "rust/r9.1",
            Graded::Gate,
            true,
            "2026-11-24T09:10:00Z",
            "t2",
        ));
        let seen = Views {
            past: &runs,
            ..views(&[], &[], Some(&plan))
        };
        let day = super::day(&plan, &seen, now());
        assert_eq!(day.steps[0].title, "Exam and a quick check");
        assert_eq!(day.steps[0].detail, "all confirmed");
        assert_eq!(day.steps.len(), 2, "a run's grades are one row");
    }

    #[test]
    fn a_lessons_step_names_its_lesson_and_others_name_none() {
        let plan = today(vec![
            step(
                StepKind::Gate,
                StepStatus::Today,
                &["rust/r9.1"],
                Some(&["examiner"]),
            ),
            step(StepKind::Diagnostic, StepStatus::Today, &["go/g3.1"], None),
            lesson_step(),
        ]);
        let day = day(&plan, &views(&[], &[], Some(&plan)), now());
        let lessons: Vec<Option<&str>> = day.steps.iter().map(|s| s.lesson.as_deref()).collect();
        assert_eq!(lessons, [None, None, Some("rust/r9.2")]);
    }

    #[test]
    fn a_done_lesson_keeps_its_title_and_gives_its_level_now() {
        let plan = today(vec![step(
            StepKind::Lesson,
            StepStatus::Done,
            &["rust/r9.2"],
            Some(&["tutor", "rust", "r9.2"]),
        )]);
        let map = rust_map(vec![map_node("r9.2", "Result and the ? operator", 2)]);
        let seen = Views {
            map: &map,
            ..views(&[], &[], Some(&plan))
        };
        let day = day(&plan, &seen, now());
        assert_eq!(day.steps[0].title, "Result and the ? operator");
        assert_eq!(day.steps[0].detail, "lesson · Rust · done · in progress");
        assert_eq!(day.steps[0].start, None);
    }

    #[test]
    fn a_ruling_on_appeal_changes_what_a_result_counts_as() {
        let mut regraded = graded(
            "rust/r4.1",
            Graded::Review,
            false,
            "2026-11-24T17:06:30Z",
            "t2",
        );
        regraded.appeal = Some("regraded".into());
        regraded.note = Some("the examiner's note".into());
        regraded.next = Some(NextExam {
            after: "date".into(),
            kind: Some("review".into()),
            opens: Some(at("2026-12-13T09:00:00Z")),
            level: None,
        });
        let mut set_aside = graded(
            "rust/r9.1",
            Graded::Gate,
            false,
            "2026-11-24T17:11:00Z",
            "t2",
        );
        set_aside.appeal = Some("set-aside".into());
        let plan = Today {
            results: vec![regraded.clone(), set_aside.clone()],
            ..today(vec![])
        };
        let seen = views(&[], &[], Some(&plan));
        let first = outcome(&seen, &regraded, now());
        assert!(first.passed, "regraded counts as passed");
        assert!(!first.set_aside);
        assert_eq!(first.reason, None);
        assert_eq!(first.then, None, "scheduled review dates are omitted");
        let second = outcome(&seen, &set_aside, now());
        assert!(!second.passed);
        assert!(second.set_aside, "set aside counts for nothing");

        let day = day(&plan, &seen, now());
        assert_eq!(day.steps[0].detail, "one set aside", "{:?}", day.steps);
        let one = Today {
            results: vec![regraded],
            ..today(vec![])
        };
        let day = super::day(&one, &views(&[], &[], Some(&one)), now());
        assert_eq!(day.steps[0].detail, "confirmed");
    }

    #[test]
    fn a_subject_counts_its_lessons_worked_through_or_confirmed() {
        let map = rust_map(vec![
            map_node("r9.1", "Recoverable errors with Result", 3),
            map_node("r9.2", "Result and the ? operator", 4),
            map_node("r9.3", "Custom error types", 2),
        ]);
        let plan = today(vec![]);
        let seen = Views {
            map: &map,
            ..views(&[], &[], Some(&plan))
        };
        let day = day(&plan, &seen, now());
        let rust = &day.subjects[1];
        assert_eq!(rust.progress, "2 of 3 lessons worked through or confirmed");
        assert_eq!((rust.reached, rust.lessons), (Some(2), 3));
        let go = &day.subjects[0];
        assert_eq!((go.reached, go.lessons), (None, 0));
        assert_eq!(go.progress, "");
        assert_eq!(go.next, "no lessons yet", "not 'nothing open'");
    }

    #[test]
    fn day_minutes_includes_a_custom_budget_in_order() {
        assert_eq!(Day::minute_choices(None), [30, 45, 60, 120]);
        assert_eq!(Day::minute_choices(Some(45)), [30, 45, 60, 120]);
        assert_eq!(Day::minute_choices(Some(20)), [20, 30, 45, 60, 120]);
        assert_eq!(Day::minute_choices(Some(90)), [30, 45, 60, 90, 120]);
        assert_eq!(Day::minute_choices(Some(180)), [30, 45, 60, 120, 180]);
        assert_eq!(Day::minute_choices(Some(0)), [30, 45, 60, 120]);
    }

    #[test]
    fn subjects_summarise_progress_without_level_numbers() {
        let mut map = rust_map(vec![
            map_node("r9.1", "Recoverable errors with Result", 4),
            map_node("r9.2", "Result and the ? operator", 2),
        ]);
        map.push(crate::views::MapTopic {
            name: "chem".into(),
            title: "Chemistry".into(),
            modules: vec![],
            target_level: Some(4),
            keep_fresh: false,
        });
        let mut plan = today(vec![]);
        plan.topic_titles.insert("chem".into(), "Chemistry".into());
        plan.held.push(Held {
            topic: "chem".into(),
            until: None,
        });
        let seen = Views {
            map: &map,
            ..views(&[], &[], Some(&plan))
        };
        let day = day(&plan, &seen, now());
        let rust = day.subjects.iter().find(|s| s.topic == "rust").unwrap();
        assert_eq!(rust.home_count(), "1 of 2");
        assert_eq!(rust.hold_line(), None);
        assert_eq!(
            rust.sheet_status(),
            "1 of 2 lessons worked through or confirmed"
        );

        let chem = day.subjects.iter().find(|s| s.topic == "chem").unwrap();
        assert_eq!(chem.lessons, 0);
        assert!(chem.held);
        assert_eq!(chem.home_count(), "no lessons yet");
        assert_eq!(chem.hold_line(), Some("On hold until you resume it"));
        assert_eq!(chem.sheet_status(), "On hold until you resume it");
    }

    #[test]
    fn the_hold_calendar_captions_months_includes_today_labels_new_months_and_moves_by_arrows() {
        // now() is Tue 24 Nov 2026 -> 28 pickable days: Wed 25 Nov .. Tue 22 Dec 2026.
        let t = now();
        let today_date = t.date_naive();
        assert_eq!(Day::hold_caption(t), "November – December 2026");

        let weeks = Day::hold_weeks(t);
        // Tue is weekday index 1 (Mon=0, Tue=1), so row 0 starts with [None, Some(24 Nov), ...].
        assert_eq!(weeks[0][0], None);
        assert_eq!(weeks[0][1], Some(today_date));
        assert_eq!(
            weeks[0][2],
            NaiveDate::from_ymd_opt(2026, 11, 25),
            "tomorrow follows today in the first row"
        );
        let flat: Vec<NaiveDate> = weeks.into_iter().flatten().flatten().collect();
        assert_eq!(flat.len(), 29, "today plus 28 pickable days");
        assert_eq!(flat[0], today_date);
        assert_eq!(flat[28], NaiveDate::from_ymd_opt(2026, 12, 22).unwrap());

        assert_eq!(Day::hold_cell_label(today_date, today_date), "24");
        assert_eq!(
            Day::hold_cell_label(NaiveDate::from_ymd_opt(2026, 11, 25).unwrap(), today_date),
            "25"
        );
        assert_eq!(
            Day::hold_cell_label(NaiveDate::from_ymd_opt(2026, 12, 1).unwrap(), today_date),
            "1 Dec",
            "the first of a new month names its month"
        );

        assert_eq!(
            Day::hold_date_label(today_date, today_date),
            "Today · Tue 24 Nov"
        );
        assert_eq!(
            Day::hold_date_label(NaiveDate::from_ymd_opt(2026, 11, 25).unwrap(), today_date),
            "Tomorrow · Wed 25 Nov"
        );
        assert_eq!(
            Day::hold_date_label(NaiveDate::from_ymd_opt(2026, 12, 1).unwrap(), today_date),
            "Tuesday 1 December"
        );

        let dec = at("2026-12-06T12:00:00Z").with_timezone(&Local);
        assert_eq!(Day::hold_caption(dec), "December 2026 – January 2027");
        let early = at("2026-03-01T12:00:00Z").with_timezone(&Local);
        assert_eq!(Day::hold_caption(early), "March 2026");

        let days = hold_days(t);
        let first = days[0];
        let last = *days.last().unwrap();
        assert_eq!(Day::hold_move(&days, first, -1), first, "clamps at start");
        assert_eq!(Day::hold_move(&days, first, 1), days[1]);
        assert_eq!(Day::hold_move(&days, first, 7), days[7]);
        assert_eq!(
            Day::hold_move(&days, first, -7),
            first,
            "no jump before start"
        );
        assert_eq!(Day::hold_move(&days, days[7], -7), first);
        assert_eq!(Day::hold_move(&days, last, 1), last, "clamps at end");
        assert_eq!(Day::hold_move(&days, last, 7), last, "no jump past end");
        assert_eq!(Day::hold_move(&days, days[20], 7), days[27]);
    }

    #[test]
    fn day_lengths_read_as_minutes_or_hours() {
        assert_eq!(minutes_label(30), "30 min");
        assert_eq!(minutes_label(45), "45 min");
        assert_eq!(minutes_label(60), "1 h");
        assert_eq!(minutes_label(90), "1 h 30 min");
        assert_eq!(minutes_label(120), "2 h");
    }

    #[test]
    fn home_promotes_no_later_step_while_an_exam_is_open() {
        let plan = today(vec![
            step(
                StepKind::Gate,
                StepStatus::Today,
                &["rust/r9.1"],
                Some(&["examiner"]),
            ),
            step(
                StepKind::Diagnostic,
                StepStatus::Today,
                &["go"],
                Some(&["diagnostic", "go"]),
            ),
        ]);
        let examiner = session("e1", Role::Examiner, "2026-11-24T12:00:00Z");
        let day_with_exam = super::day(
            &plan,
            &views(&[], std::slice::from_ref(&examiner), Some(&plan)),
            now(),
        );
        assert_eq!(day_with_exam.steps[0].state, StepState::Now);
        assert!(day_with_exam.steps[0].live);
        assert_eq!(
            day_with_exam.home_lead(true),
            None,
            "an open exam suppresses promoting the placement check beneath it"
        );

        let day_without_exam = super::day(&plan, &views(&[], &[], Some(&plan)), now());
        assert_eq!(day_without_exam.home_lead(false), Some(HomeLead::Today(0)));

        let all_done = today(vec![
            step(StepKind::Gate, StepStatus::Done, &["rust/r9.1"], None),
            step(
                StepKind::Lesson,
                StepStatus::Beyond,
                &["go/g3.1"],
                Some(&["tutor", "go", "g3.1"]),
            ),
        ]);
        let beyond = super::day(&all_done, &views(&[], &[], Some(&all_done)), now());
        assert_eq!(beyond.home_lead(false), Some(HomeLead::More(0)));
        assert_eq!(beyond.home_lead(true), None);
    }

    #[test]
    fn each_unheld_subject_on_home_shows_its_next_lesson_with_a_start() {
        let mut map = rust_map(vec![
            map_node("r9.1", "Recoverable errors with Result", 4),
            map_node("r9.2", "Result and the ? operator", 2),
        ]);
        map.push(crate::views::MapTopic {
            name: "go".into(),
            title: "Go".into(),
            modules: vec![crate::views::MapModule {
                id: "g3".into(),
                title: "Errors".into(),
                nodes: vec![map_node("g3.1", "Errors as values", 0)],
            }],
            target_level: Some(4),
            keep_fresh: false,
        });
        let mut plan = today(vec![lesson_step()]);
        plan.focus = vec![
            Focus::Diagnostic {
                node: "go/g3.1".into(),
                module: "go/g3".into(),
            },
            Focus::Continue {
                node: "rust/r9.2".into(),
            },
        ];
        let live_rust = tutor("t3", "2026-11-24T17:00:00Z");
        let sessions = [live_rust];
        let seen = Views {
            map: &map,
            ..views(&[], &sessions, Some(&plan))
        };
        let day = super::day(&plan, &seen, now());

        let go = day.subjects.iter().find(|s| s.topic == "go").unwrap();
        let go_next = go.next_lesson.as_ref().unwrap();
        assert_eq!(go_next.title, "Placement check");
        assert_eq!(go_next.start.args, ["dean", "go", "g3.1"]);
        assert!(!go_next.start.underway);
        assert_eq!(go_next.start.session, None);

        let rust = day.subjects.iter().find(|s| s.topic == "rust").unwrap();
        let rust_next = rust.next_lesson.as_ref().unwrap();
        assert_eq!(rust_next.title, "Result and the ? operator");
        assert_eq!(rust_next.start.args, ["tutor", "rust", "r9.2"]);
        assert!(rust_next.start.underway);
        assert_eq!(rust_next.start.session.as_deref(), Some("t3"));

        // Putting a subject on hold removes its next-lesson Start.
        let mut held_plan = plan.clone();
        held_plan.held.push(Held {
            topic: "go".into(),
            until: None,
        });
        let held_seen = Views {
            map: &map,
            ..views(&[], &sessions, Some(&held_plan))
        };
        let held_day = super::day(&held_plan, &held_seen, now());
        assert_eq!(
            held_day
                .subjects
                .iter()
                .find(|s| s.topic == "go")
                .unwrap()
                .next_lesson,
            None
        );
    }

    #[test]
    fn lesson_capstone_recap_quick_check_and_reentry_order_and_copy() {
        let mut cap = step(
            StepKind::Gate,
            StepStatus::Today,
            &["rust/r9.3"],
            Some(&["examiner"]),
        );
        cap.capstone = true;
        cap.minutes = 15;
        cap.takes = Some(Takes {
            reviews: 2,
            fading: 1,
            faded: 1,
            gates: 1,
            teach_checks: 0,
        });
        let mut lesson = lesson_step();
        lesson.minutes = 30;
        lesson.absorbed = 2;
        let mut recap = step(
            StepKind::Lesson,
            StepStatus::Today,
            &["rust/r9.1"],
            Some(&["tutor", "rust", "r9.1"]),
        );
        recap.recap = true;
        recap.minutes = 15;
        let mut quick = step(
            StepKind::Reviews,
            StepStatus::Today,
            &["rust/r4.1", "rust/r4.2"],
            None,
        );
        quick.optional = true;
        quick.minutes = 4;

        let mut plan = today(vec![cap, lesson, recap, quick]);
        plan.titles
            .insert("rust/r9.1".into(), "Recoverable errors with Result".into());
        plan.titles
            .insert("rust/r9.3".into(), "Errors part project".into());
        plan.reentry = vec!["rust".into()];

        let d = super::day(&plan, &views(&[], &[], Some(&plan)), now());
        let rows: Vec<(&str, &str, bool)> = d
            .steps
            .iter()
            .map(|s| (s.title.as_str(), s.detail.as_str(), s.optional))
            .collect();
        assert_eq!(
            rows,
            [
                (
                    "Errors part project",
                    "talk through part project · Rust · about 15 min",
                    false
                ),
                (
                    "Result and the ? operator",
                    "lesson · Rust · 30 min · starts with a short warm-up",
                    false
                ),
                (
                    "Recap: Recoverable errors with Result",
                    "Rust · 15 min",
                    false
                ),
                ("Find what has slipped", "optional · Rust", true),
            ]
        );
        assert_eq!(
            d.steps[0].note.as_deref(),
            Some("then, if you like, a quick check, about 4 min")
        );
        assert_eq!(d.home_lead(false), Some(HomeLead::Today(0)));
        assert_eq!(
            d.steps[3].start.as_deref(),
            Some(&["tutor".to_string(), "rust".to_string()][..])
        );

        // When only an optional check or re-entry is open, Home promotes no filled lead.
        let mut only_quick = step(
            StepKind::Reviews,
            StepStatus::Today,
            &["rust/r4.1"],
            Some(&["examiner"]),
        );
        only_quick.optional = true;
        let mut quiet_plan = today(vec![only_quick]);
        quiet_plan.reentry = vec!["rust".into()];
        let quiet = super::day(&quiet_plan, &views(&[], &[], Some(&quiet_plan)), now());
        assert_eq!(quiet.home_lead(false), None);
        assert_eq!(
            next_step(&quiet_plan, &views(&[], &[], Some(&quiet_plan)), now()),
            None
        );
        assert_eq!(quiet.steps[0].title, "Find what has slipped");
        assert_eq!(quiet.steps[1].title, "Quick check");
    }

    #[test]
    fn part_project_build_quick_check_continuation_and_active_reentry() {
        // 1. A part project being built is a lesson step with capstone=true, reading as build.
        let mut build = step(
            StepKind::Lesson,
            StepStatus::Today,
            &["rust/r9.3"],
            Some(&["tutor", "rust", "r9.3"]),
        );
        build.capstone = true;
        build.minutes = 40;
        build.absorbed = 1;
        // 2. A started quick check with remaining items keeps its quiet Quick check step beside
        //    today's done quick check run.
        let done_check = step(StepKind::Reviews, StepStatus::Done, &["rust/r4.1"], None);
        let mut remaining_check = step(
            StepKind::Reviews,
            StepStatus::Today,
            &["rust/r4.2"],
            Some(&["examiner"]),
        );
        remaining_check.optional = true;
        remaining_check.minutes = 2;

        let mut plan = today(vec![done_check, build, remaining_check]);
        plan.titles
            .insert("rust/r9.3".into(), "Errors part project".into());
        plan.titles.insert("rust/r4.1".into(), "Moves".into());
        plan.results = vec![graded(
            "rust/r4.1",
            Graded::Review,
            true,
            "2026-11-24T17:05:00Z",
            "t2",
        )];
        plan.reentry = vec!["rust".into()];

        let mut m1_a = map_node("r1.1", "Variables", 4);
        m1_a.freshness = Some(crate::views::Freshness::Faded);
        let mut m1_cap = map_node("r1.2", "Basics part project", 4);
        m1_cap.capstone = true;
        m1_cap.freshness = Some(crate::views::Freshness::Faded);
        let mut m2_a = map_node("r4.1", "Moves", 4);
        m2_a.freshness = Some(crate::views::Freshness::Faded);
        let mut m2_cap = map_node("r4.2", "Ownership part project", 4);
        m2_cap.capstone = true;
        let m3_a = map_node("r9.1", "Errors", 1);
        let active_map = vec![crate::views::MapTopic {
            name: "rust".into(),
            title: "Rust".into(),
            target_level: None,
            keep_fresh: false,
            modules: vec![
                crate::views::MapModule {
                    id: "r1".into(),
                    title: "Basics".into(),
                    nodes: vec![m1_a, m1_cap],
                },
                crate::views::MapModule {
                    id: "r4".into(),
                    title: "Ownership".into(),
                    nodes: vec![m2_a, m2_cap],
                },
                crate::views::MapModule {
                    id: "r9".into(),
                    title: "Errors".into(),
                    nodes: vec![m3_a],
                },
            ],
        }];
        let active_views = Views {
            map: &active_map,
            ..views(&[], &[], Some(&plan))
        };
        let d = super::day(&plan, &active_views, now());
        assert_eq!(d.steps[0].title, "Quick check · Moves");
        assert_eq!(d.steps[0].state, StepState::Done);
        assert_eq!(d.steps[1].title, "Errors part project");
        assert_eq!(
            d.steps[1].detail,
            "build part project · Rust · 40 min · starts with a short warm-up"
        );
        assert_eq!(d.steps[2].title, "Find what has slipped");
        assert_eq!(
            d.steps[2].start.as_deref(),
            Some(
                &[
                    "tutor".to_string(),
                    "rust".to_string(),
                    "--about".to_string(),
                    "r4.1".to_string(),
                    "r4.2".to_string(),
                ][..]
            )
        );
        assert_eq!(d.steps[3].title, "Quick check");
        assert!(d.steps[3].optional);
        assert_eq!(
            d.steps[3].start.as_deref(),
            Some(&["examiner".to_string()][..])
        );

        // 3. Re-entry trusts `today.reentry` from opsi, picks only finished parts (all lessons >= 4),
        //    and reflects an open dean when multiple subjects are listed.
        let mut partial_map = active_map;
        partial_map[0].modules.pop();
        partial_map[0].modules[1].nodes[0].level = 3; // partial walkthrough: cap=4, lesson=3 faded
        let partial_views = Views {
            map: &partial_map,
            ..views(&[], &[], Some(&plan))
        };
        let partial = super::day(&plan, &partial_views, now());
        let reentry = partial
            .steps
            .iter()
            .find(|s| s.title == "Find what has slipped")
            .expect("reentry trusts opsi's today.reentry");
        assert_eq!(reentry.detail, "optional · Rust");
        assert_eq!(
            reentry.start.as_deref(),
            Some(
                &[
                    "tutor".to_string(),
                    "rust".to_string(),
                    "--about".to_string(),
                    "r1.1".to_string(),
                    "r1.2".to_string(),
                ][..]
            ),
            "skips the unfinished partial-walkthrough part and selects the latest finished faded part"
        );

        let mut multi_plan = plan.clone();
        multi_plan.reentry = vec!["rust".into(), "go".into()];
        let open_dean = [session("t5", Role::Dean, "2026-11-24T17:00:00Z")];
        let multi_day = super::day(
            &multi_plan,
            &views(&[], &open_dean, Some(&multi_plan)),
            now(),
        );
        let multi_reentry = multi_day
            .steps
            .iter()
            .find(|s| s.title == "Find what has slipped")
            .unwrap();
        assert_eq!(multi_reentry.detail, "optional · Rust and Go");
        assert!(multi_reentry.live);
        assert_eq!(multi_reentry.state, StepState::Now);
    }

    #[test]
    fn part_confirming_check_reads_as_finishing_the_part_and_can_lead_the_day() {
        let mut confirm = step(
            StepKind::Reviews,
            StepStatus::Today,
            &["rust/r4.2"],
            Some(&["examiner"]),
        );
        confirm.capstone = true;
        confirm.minutes = 2;
        confirm.topic = Some("rust".into());

        let mut plan = today(vec![confirm]);
        plan.titles.insert("rust/r4.2".into(), "Slices".into());
        let seen = views(&[], &[], Some(&plan));
        let d = super::day(&plan, &seen, now());
        assert_eq!(d.steps.len(), 1);
        assert_eq!(d.steps[0].title, "Finish the part");
        assert_eq!(d.steps[0].detail, "one short question · Rust · about 2 min");
        assert!(!d.steps[0].optional);
        assert!(!d.steps[0].title.contains("Slices"));
        assert!(!d.steps[0].detail.contains("Slices"));
        assert!(!d.steps[0].title.to_lowercase().contains("quick check"));
        assert!(!d.steps[0].title.to_lowercase().contains("exam"));
        assert_eq!(d.home_lead(false), Some(HomeLead::Today(0)));
        assert_eq!(
            next_step(&plan, &seen, now()).map(|n| n.step.title),
            Some("Finish the part".into())
        );

        // Once passed, the done step names the lesson and confirms the part.
        let r1 = map_node("r4.1", "Moves", 4);
        let r2 = map_node("r4.2", "Slices", 4);
        let mut cap = map_node("r4.3", "Ownership part project", 4);
        cap.capstone = true;
        let map = rust_map(vec![r1, r2, cap]);
        let mut done_confirm = step(StepKind::Reviews, StepStatus::Done, &["rust/r4.2"], None);
        done_confirm.capstone = true;
        let mut done_plan = today(vec![done_confirm]);
        done_plan.titles.insert("rust/r4.2".into(), "Slices".into());
        let mut passed = graded(
            "rust/r4.2",
            Graded::Review,
            true,
            "2026-11-24T17:10:00Z",
            "t3",
        );
        passed.level_before = Some(3);
        passed.level_after = Some(4);
        done_plan.results = vec![passed];
        let done_views = Views {
            map: &map,
            ..views(&[], &[], Some(&done_plan))
        };
        let done_day = super::day(&done_plan, &done_views, now());
        assert_eq!(done_day.steps[0].title, "Confirming the part · Slices");
        assert_eq!(done_day.steps[0].detail, "part confirmed");

        // An exam step never repeats an optional quick check as a dead row; it folds under the exam.
        let mut exam_beyond = step(
            StepKind::Gate,
            StepStatus::Beyond,
            &["rust/r9.1"],
            Some(&["examiner"]),
        );
        exam_beyond.takes = Some(Takes {
            reviews: 1,
            fading: 0,
            faded: 0,
            gates: 1,
            teach_checks: 0,
        });
        let mut opt_beyond = step(StepKind::Reviews, StepStatus::Beyond, &["rust/r4.1"], None);
        opt_beyond.optional = true;
        opt_beyond.minutes = 2;
        let beyond_plan = today(vec![exam_beyond, opt_beyond]);
        let beyond_day = super::day(&beyond_plan, &views(&[], &[], Some(&beyond_plan)), now());
        assert_eq!(beyond_day.more.len(), 1);
        assert_eq!(beyond_day.more[0].title, "Exam");
        assert_eq!(
            beyond_day.more[0].note.as_deref(),
            Some("then, if you like, a quick check, about 2 min")
        );
    }
}
