//! The day: today's steps in the plan's order, what lies beyond today's time, dated work
//! coming up, each subject's line, and the step a card proposes next.

use chrono::{DateTime, Datelike, Local, NaiveDate};

use crate::views::{
    Focus, Graded, GradedResult, MapNode, MapTopic, Role, Step, StepKind, StepStatus, Takes, Time,
    Today, Upcoming, UpcomingKind, find_node,
};

use super::Views;
use super::alerts::Blocked;
use super::chapters::{chapter_key, lesson_title};
use super::results::counts_as;
use super::subjects::{LessonStart, at_target, lesson_start};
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

/// The step a card proposes: today's next one that can be started, else the first beyond
/// today's time.
pub fn next_step(today: &Today, views: &Views, now: DateTime<Local>) -> Option<Next> {
    let day = day(today, views, now);
    let open = |step: &DayStep| step.state != StepState::Done && step.start.is_some();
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
    /// The chapter of the examiner run that graded it, for a done examined step.
    pub chapter: Option<String>,
    /// The subjects it belongs to, in the plan's order.
    pub topics: Vec<String>,
    /// The lesson, as `topic/node`, for a lesson's step.
    pub lesson: Option<String>,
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
    /// The target level shared across subjects, when one is set.
    pub target_level: Option<u8>,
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

    /// The shared target level in words, such as "target: level 4, can do alone".
    pub fn target_summary(&self) -> Option<String> {
        let level = self.target_level?;
        Some(format!("target: level {level}, {}", level_words(level)))
    }

    /// Which step Home promotes to the filled lead card. While an exam is open, Home
    /// promotes no later step so the exam button in the bar stays the sole primary action.
    pub fn home_lead(&self, exam_open: bool) -> Option<HomeLead> {
        if exam_open {
            return None;
        }
        if let Some(i) = self
            .steps
            .iter()
            .position(|s| s.state != StepState::Done && s.start.is_some() && !s.live)
        {
            return Some(HomeLead::Today(i));
        }
        let today_clear = self
            .steps
            .iter()
            .all(|s| s.state == StepState::Done || (s.start.is_none() && !s.live));
        if today_clear
            && self
                .more
                .first()
                .is_some_and(|s| s.state != StepState::Done && s.start.is_some() && !s.live)
        {
            return Some(HomeLead::More(0));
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
    pub date: chrono::NaiveDate,
    pub text: String,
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
    /// The next lesson to start from Home; none when held, empty, or all at target.
    pub next_lesson: Option<SubjectNext>,
    /// "2 of 5 lessons at your target".
    pub progress: String,
    /// How many of its lessons are at the target, of how many; none without a target or
    /// lessons.
    pub reached: Option<usize>,
    pub lessons: usize,
    pub held: bool,
}

impl Subject {
    /// How many lessons are at the target for Home's one-line row. When `shared_target`
    /// is true, the Subjects heading already states the target level.
    pub fn home_count(&self, shared_target: bool) -> String {
        if self.lessons == 0 {
            return "no lessons yet".to_string();
        }
        match self.reached {
            Some(reached) if shared_target => format!("{reached} of {}", self.lessons),
            _ => self.progress.clone(),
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
        let mut group = vec![first];
        while first.kind.examined()
            && let Some(next) = agenda
                .next_if(|s| s.kind.examined() && s.start.is_none() && s.status == first.status)
        {
            group.push(next);
        }
        let step = day_step(today, views, &group);
        match first.status {
            StepStatus::Beyond => more.push(step),
            _ => steps.push(step),
        }
    }
    if let Some(runs) = runs {
        steps.splice(0..0, runs);
    }
    more.extend(waiting);
    Day {
        budget_minutes: today.budget_minutes,
        steps,
        more,
        coming: coming(today, &today.upcoming),
        subjects: subjects(today, views, now),
        target_level: shared_target_level(views.map),
    }
}

/// The target level shared by every topic in `map` that names one, or none if they
/// disagree or none sets one.
fn shared_target_level(map: &[MapTopic]) -> Option<u8> {
    let mut levels = map.iter().filter_map(|t| t.target_level);
    let first = levels.next()?;
    levels.all(|level| level == first).then_some(first)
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
                [one] => (
                    format!(
                        "{} · {}",
                        capitalise(one.kind.name()),
                        lesson_title(views, &one.node)
                    ),
                    match counted[0] {
                        (true, _) => "confirmed",
                        (false, true) => "set aside",
                        (false, false) => "needs another look",
                    }
                    .to_string(),
                ),
                _ => {
                    let count = |kind: Graded| results.iter().filter(|r| r.kind == kind).count();
                    let title = examined_title(
                        count(Graded::Gate),
                        count(Graded::Teach),
                        count(Graded::Review),
                    );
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
                chapter: run.map(|run| chapter_key(session, run, false)),
                topics: topics_of(results.iter().map(|r| r.node.as_str())),
                lesson: None,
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
    let (title, detail, live) = match first.kind {
        StepKind::Lesson => {
            let node = first.nodes.first().map(String::as_str).unwrap_or("");
            let level = find_node(views.map, node).map(|n| level_words(n.level).to_string());
            let tail = match done {
                true => ["done".to_string()].into_iter().chain(level).collect(),
                false => vec![format!("{minutes} min")],
            };
            let detail = ["lesson".to_string()]
                .into_iter()
                .chain(subject)
                .chain(tail)
                .collect::<Vec<_>>()
                .join(" · ");
            (
                lesson_title(views, node),
                detail,
                open(Role::Tutor, Some(node)),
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
            ("Placement check".to_string(), detail, None)
        }
        _ => {
            let title = match first.takes {
                Some(Takes {
                    reviews,
                    gates,
                    teach_checks,
                }) => examined_title(gates, teach_checks, reviews),
                None => {
                    let parts: Vec<String> = group.iter().map(|s| examined_name(s)).collect();
                    capitalise(&join_and(&parts))
                }
            };
            (
                title,
                format!("about {minutes} min"),
                open(Role::Examiner, None),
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
        chapter: None,
        topics: topics_of(
            group
                .iter()
                .flat_map(|s| s.topic.iter().chain(&s.nodes))
                .map(String::as_str),
        ),
        lesson: (first.kind == StepKind::Lesson)
            .then(|| first.nodes.first().cloned())
            .flatten(),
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
        (_, 1) => "a review".to_string(),
        (_, n) => format!("{} reviews", number(n)),
    }
}

/// Dated work by the day it opens, with the subjects it belongs to.
fn coming(today: &Today, upcoming: &[Upcoming]) -> Vec<Coming> {
    let mut days: Vec<(chrono::NaiveDate, Vec<&Upcoming>)> = Vec::new();
    for item in upcoming {
        let date = item.opens.with_timezone(&Local).date_naive();
        match days.last_mut() {
            Some((day, items)) if *day == date => items.push(item),
            _ => days.push((date, vec![item])),
        }
    }
    days.into_iter()
        .map(|(date, items)| {
            let count = |kind: UpcomingKind| items.iter().filter(|i| i.kind == kind).count();
            let mut parts = Vec::new();
            for (kind, one, many) in [
                (UpcomingKind::Gate, "an exam", "exams"),
                (UpcomingKind::Teach, "a teach-back", "teach-backs"),
                (UpcomingKind::Review, "a review", "reviews"),
            ] {
                match count(kind) {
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
                date,
                text: format!("{what} {verb} · {}", subjects.join(", ")),
            }
        })
        .collect()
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
        .find(|n| !at_target(found, n))?;
    Some(SubjectNext {
        title: node.title.clone(),
        start: lesson_start(topic, &node.id, Some(today), views.sessions),
    })
}

/// How many of a subject's lessons are at the target, of how many.
fn counts(topic: &MapTopic) -> (Option<usize>, usize) {
    let nodes: Vec<&MapNode> = topic.modules.iter().flat_map(|m| &m.nodes).collect();
    let reached = topic
        .target_level
        .filter(|_| !nodes.is_empty())
        .map(|_| nodes.iter().filter(|n| at_target(topic, n)).count());
    (reached, nodes.len())
}

/// "2 of 5 lessons at your target"; without a target, only how many lessons.
fn progress(topic: &MapTopic) -> String {
    let (reached, total) = counts(topic);
    let lessons = match total {
        0 => return String::new(),
        1 => "1 lesson".to_string(),
        n => format!("{n} lessons"),
    };
    match reached {
        Some(reached) => format!("{reached} of {lessons} at your target"),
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
            ["Exam and two reviews", "Result and the ? operator"]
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
            gates: 1,
            teach_checks: 0,
        });
        let plan = today(vec![first]);
        let day = day(&plan, &views(&[], &[], Some(&plan)), now());
        assert_eq!(day.steps[0].title, "Exam and two reviews");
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
    fn dates_coming_up_group_by_day() {
        let mut plan = today(vec![]);
        plan.upcoming = vec![
            Upcoming {
                node: "rust/r9.1".into(),
                kind: UpcomingKind::Gate,
                opens: at("2026-11-26T12:00:00Z"),
            },
            Upcoming {
                node: "rust/r8.1".into(),
                kind: UpcomingKind::Review,
                opens: at("2026-12-01T12:00:00Z"),
            },
            Upcoming {
                node: "go/g1.1".into(),
                kind: UpcomingKind::Review,
                opens: at("2026-12-01T12:30:00Z"),
            },
        ];
        let coming = day(&plan, &views(&[], &[], Some(&plan)), now()).coming;
        let texts: Vec<&str> = coming.iter().map(|c| c.text.as_str()).collect();
        assert_eq!(
            texts,
            ["An exam opens · Rust", "Two reviews open · Rust, Go"]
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
                ("Exam and a review", "one needs another look"),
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
        assert_eq!(day.steps[0].title, "Exam and a review");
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
        assert_eq!(
            day.steps[0].detail,
            "lesson · Rust · done · can follow along"
        );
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
        assert_eq!(
            first.then.as_deref(),
            Some("The next review opens Sun 13 Dec.")
        );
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
    fn a_subject_counts_its_lessons_at_the_target() {
        let map = rust_map(vec![
            map_node("r9.1", "Recoverable errors with Result", 4),
            map_node("r9.2", "Result and the ? operator", 2),
        ]);
        let plan = today(vec![]);
        let seen = Views {
            map: &map,
            ..views(&[], &[], Some(&plan))
        };
        let day = day(&plan, &seen, now());
        let rust = &day.subjects[1];
        assert_eq!(rust.progress, "1 of 2 lessons at your target");
        assert_eq!((rust.reached, rust.lessons), (Some(1), 2));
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
    fn the_day_names_the_shared_target_level_once_and_summarises_subjects_for_home() {
        let mut map = rust_map(vec![
            map_node("r9.1", "Recoverable errors with Result", 4),
            map_node("r9.2", "Result and the ? operator", 2),
        ]);
        map.push(crate::views::MapTopic {
            name: "chem".into(),
            title: "Chemistry".into(),
            modules: vec![],
            target_level: Some(4),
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
        assert_eq!(day.target_level, Some(4));
        assert_eq!(
            day.target_summary().as_deref(),
            Some("target: level 4, can do alone")
        );
        let rust = day.subjects.iter().find(|s| s.topic == "rust").unwrap();
        assert_eq!(rust.home_count(true), "1 of 2");
        assert_eq!(rust.home_count(false), "1 of 2 lessons at your target");
        assert_eq!(rust.hold_line(), None);
        assert_eq!(rust.sheet_status(), "1 of 2 lessons at your target");

        let chem = day.subjects.iter().find(|s| s.topic == "chem").unwrap();
        assert_eq!(chem.lessons, 0);
        assert!(chem.held);
        assert_eq!(chem.home_count(true), "no lessons yet");
        assert_eq!(chem.hold_line(), Some("On hold until you resume it"));
        assert_eq!(chem.sheet_status(), "On hold until you resume it");

        let mut differing = map.clone();
        differing[1].target_level = Some(5);
        let mixed = super::day(
            &plan,
            &Views {
                map: &differing,
                ..views(&[], &[], Some(&plan))
            },
            now(),
        );
        assert_eq!(mixed.target_level, None);
        assert_eq!(mixed.target_summary(), None);

        let mut with_untargeted = map.clone();
        with_untargeted.push(crate::views::MapTopic {
            name: "math".into(),
            title: "Maths".into(),
            modules: vec![crate::views::MapModule {
                id: "m1".into(),
                title: "Basics".into(),
                nodes: vec![map_node("m1.1", "Limits", 2)],
            }],
            target_level: None,
        });
        let mut plan_untargeted = plan.clone();
        plan_untargeted
            .topic_titles
            .insert("math".into(), "Maths".into());
        let partial = super::day(
            &plan_untargeted,
            &Views {
                map: &with_untargeted,
                ..views(&[], &[], Some(&plan_untargeted))
            },
            now(),
        );
        assert_eq!(partial.target_level, Some(4));
        let math = partial.subjects.iter().find(|s| s.topic == "math").unwrap();
        assert_eq!(math.reached, None);
        assert_eq!(math.home_count(true), "1 lesson");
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
        assert_eq!(go_next.title, "Errors as values");
        assert_eq!(go_next.start.args, ["tutor", "go", "g3.1"]);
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
}
