//! Draws the day: the day's minutes, its steps with a Start on each that can be started,
//! the dates coming up, and the subjects, which can be put off. The day column beside the
//! thread and the home page are made of these pieces.

use std::rc::Rc;

use chrono::{DateTime, Datelike, Days, Local, NaiveDate};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::lesson_sheet;
use crate::model::{self, Coming, Day, DayStep, StepState, Subject};
use crate::subjects::OnKey;
use crate::theme::{Palette, SANS};
use crate::thread::{self, OnClick};

/// The day lengths offered, in minutes.
pub const MINUTES: [u32; 4] = [30, 45, 60, 120];

pub fn minutes_label(minutes: u32) -> String {
    match minutes {
        m if m >= 60 && m % 60 == 0 => format!("{} h", m / 60),
        m if m >= 60 => format!("{} h {} min", m / 60, m % 60),
        m => format!("{m} min"),
    }
}

pub type OnMinutes = Rc<dyn Fn(u32, &mut Window, &mut App) + 'static>;
/// Starts a step by its `opsi start` arguments.
pub type OnStart = Rc<dyn Fn(&[String], &mut Window, &mut App) + 'static>;
/// Puts a subject off with these `opsi topic hold` arguments, or with none, resumes it.
pub type OnHold = Rc<dyn Fn(&str, Option<Vec<String>>, &mut Window, &mut App) + 'static>;
pub type OnPick = Rc<dyn Fn(&mut Window, &mut App) + 'static>;

/// What the day's buttons do, and the state they show.
#[derive(Clone)]
pub struct Actions {
    pub on_minutes: OnMinutes,
    pub on_start: OnStart,
    pub starting: bool,
    /// Opens a done step's chapter in the thread.
    pub on_chapter: OnKey,
    /// Opens a subject on the Subjects sheet.
    pub on_subject: OnKey,
    /// The subject open on the sheet, if it is open.
    pub open_subject: Option<String>,
    pub hold: Hold,
    /// For a step whose session waits on its own terminal.
    pub terminals: thread::Terminals,
    /// The links to the lessons' reading, on Home.
    pub reading: Option<lesson_sheet::Links>,
}

/// Putting a subject off: whose choices are open, and what is under way.
#[derive(Clone)]
pub struct Hold {
    /// The subject whose choices show, and whether its days to pick from show too.
    pub open: Option<(String, bool)>,
    pub busy: Option<String>,
    pub error: Option<(String, String)>,
    /// Opens or closes a subject's choices.
    pub on_choices: OnKey,
    /// Shows or hides the days to pick from.
    pub on_pick: OnPick,
    pub on_hold: OnHold,
}

#[allow(clippy::too_many_arguments)]
pub fn column(
    day: Option<&Day>,
    error: Option<&str>,
    now: DateTime<Local>,
    width: f32,
    p: Palette,
    actions: Actions,
    on_theme: OnClick,
    theme_label: &'static str,
) -> Stateful<Div> {
    let mut col = v_flex()
        .id("day")
        .w(px(width))
        .h_full()
        .flex_none()
        .overflow_y_scroll()
        .bg(p.column)
        .border_r_1()
        .border_color(p.rule)
        .px(px(22.))
        .pt(px(22.))
        .pb(px(18.))
        .gap(px(22.))
        .font_family(SANS)
        .text_size(px(14.))
        .line_height(relative(1.45))
        .text_color(p.ink);

    col = col.child(
        v_flex()
            .flex_none()
            .child(
                div()
                    .text_size(px(15.))
                    .line_height(px(18.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Today"),
            )
            .child(
                div()
                    .mt(px(3.))
                    .text_size(px(13.))
                    .text_color(p.muted)
                    .child(now.format("%A %-d %B").to_string()),
            )
            .child(chips(day, &actions.on_minutes, p).mt(px(12.))),
    );

    if let Some(error) = error {
        col = col.child(
            div()
                .flex_none()
                .text_size(px(13.))
                .text_color(p.ink2)
                .child(format!("The plan could not be read: {error}")),
        );
    }

    if let Some(day) = day {
        col = col.child(
            v_flex()
                .flex_none()
                .child(label("In this order", p))
                .child(steps(day, &actions, p, false)),
        );
        if !day.more.is_empty() {
            col = col.child(
                v_flex()
                    .flex_none()
                    .child(label("If you have more time", p))
                    .child(more(day, &actions, p, false)),
            );
        }
        if !day.coming.is_empty() {
            col = col.child(
                v_flex()
                    .flex_none()
                    .child(label("Coming up", p))
                    .child(coming(&day.coming, p)),
            );
        }
    }
    let subjects = day.map(|d| d.subjects.as_slice()).unwrap_or_default();
    col.child(
        v_flex()
            .flex_none()
            .mt_auto()
            .pt(px(14.))
            .border_t_1()
            .border_color(p.rule)
            .gap(px(2.))
            .when(!subjects.is_empty(), |el| el.child(label("Subjects", p)))
            .child(subject_list(subjects, &actions, now, p, false))
            .child(
                div()
                    .id("theme")
                    .mt(px(8.))
                    .px(px(6.))
                    .mx(px(-6.))
                    .py(px(3.))
                    .rounded(px(5.))
                    .text_size(px(12.5))
                    .text_color(p.muted)
                    .cursor_pointer()
                    .hover(|el| el.bg(p.hover).text_color(p.ink))
                    .active(|el| el.bg(p.selected))
                    .on_click(on_theme)
                    .child(theme_label),
            ),
    )
}

pub fn label(text: &str, p: Palette) -> Div {
    div()
        .mb(px(8.))
        .text_size(px(12.))
        .line_height(px(14.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(p.muted)
        .child(text.to_string())
}

/// The day lengths to pick from, the chosen one filled.
pub fn chips(day: Option<&Day>, on_minutes: &OnMinutes, p: Palette) -> Div {
    h_flex()
        .p(px(3.))
        .gap(px(2.))
        .rounded(px(8.))
        .bg(p.sunk)
        .children(MINUTES.iter().map(|&minutes| {
            let on = day.is_some_and(|d| d.budget_minutes == minutes);
            let handler = on_minutes.clone();
            div()
                .id(("minutes", minutes as usize))
                .flex_1()
                .py(px(7.))
                .rounded(px(6.))
                .text_center()
                .text_size(px(13.))
                .line_height(px(13.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(if on { p.ink } else { p.muted })
                .when(on, |el| {
                    el.bg(p.selected).shadow(vec![BoxShadow {
                        color: p.shadow,
                        offset: point(px(0.), px(1.)),
                        blur_radius: px(2.),
                        spread_radius: px(0.),
                        inset: false,
                    }])
                })
                .when(!on, |el| {
                    el.cursor_pointer()
                        .hover(|el| el.bg(p.hover).text_color(p.ink))
                        .active(|el| el.bg(p.selected))
                        .on_click(move |_, window, cx| handler(minutes, window, cx))
                })
                .child(minutes_label(minutes))
        }))
}

/// Today's steps in order, numbered, each with its Start. `wide` sets them at the home
/// page's size, with the next step's Start filled.
pub fn steps(day: &Day, actions: &Actions, p: Palette, wide: bool) -> Div {
    if day.steps.is_empty() {
        return div()
            .text_size(px(13.))
            .text_color(p.muted)
            .child("Nothing to do today.");
    }
    let next = day
        .steps
        .iter()
        .position(|s| s.state != StepState::Done && s.start.is_some() && !s.live);
    let gutter = Some(gutter(day.steps.len()));
    v_flex()
        .gap(px(if wide { 6. } else { 10. }))
        .children(day.steps.iter().enumerate().map(|(i, s)| {
            let lead = wide && Some(i) == next;
            let mark = if s.state == StepState::Done {
                "✓".to_string()
            } else {
                (i + 1).to_string()
            };
            step(
                ("step", i),
                gutter.map(|w| (w, mark)),
                s,
                actions,
                p,
                wide,
                lead,
            )
        }))
}

/// The width of the numbers' column: room for the widest number of `count` steps, or a
/// tick.
fn gutter(count: usize) -> f32 {
    (count.to_string().len() as f32 * 7.5).max(10.)
}

/// The steps beyond today's time, and those the daily limit holds back. `wide` sets them
/// at the home page's size, where the first is the next step once today's are done.
pub fn more(day: &Day, actions: &Actions, p: Palette, wide: bool) -> Div {
    let lead = wide
        && day
            .steps
            .iter()
            .all(|s| s.state == StepState::Done || s.start.is_none());
    v_flex()
        .gap(px(10.))
        .children(day.more.iter().enumerate().map(|(i, s)| {
            let first = lead && i == 0 && s.start.is_some();
            step(("more", i), None, s, actions, p, wide, first)
        }))
}

/// One step: its number or tick in a column of `mark`'s width, when it has one, the
/// title beside its Start, and under them, across the row, the detail and why it waits.
fn step(
    id: (&'static str, usize),
    mark: Option<(f32, String)>,
    step: &DayStep,
    actions: &Actions,
    p: Palette,
    wide: bool,
    lead: bool,
) -> Stateful<Div> {
    let done = step.state == StepState::Done;
    let now = step.state == StepState::Now;
    let more = mark.is_none();
    let startable = !done && !step.live && step.start.is_some();
    let big = lead && wide;
    let start = step.start.clone().filter(|_| startable).map(|args| {
        let on_start = actions.on_start.clone();
        let word = if now { "Continue" } else { "Start" };
        div()
            .id((id.0, id.1 + 1000))
            .flex_none()
            .px(px(if lead { 14. } else { 9. }))
            .py(px(if lead { 8. } else { 4. }))
            .rounded(px(7.))
            .border_1()
            .text_size(px(13.))
            .line_height(px(15.))
            .font_weight(FontWeight::MEDIUM)
            .map(|el| {
                if lead {
                    el.border_color(p.ink).bg(p.ink).text_color(p.paper)
                } else {
                    el.border_color(p.rule2)
                        .text_color(p.ink2)
                        .hover(|el| el.bg(p.hover).text_color(p.ink))
                        .active(|el| el.bg(p.selected))
                }
            })
            .when(actions.starting, |el| el.opacity(0.6))
            .when(!actions.starting, |el| {
                el.cursor_pointer().on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    on_start(&args, window, cx)
                })
            })
            .child(word)
    });
    let title_line = if big { 22. } else { 20. };
    // Centres the title's first line on the button beside it.
    let button = if lead { 33. } else { 25. };
    let lift = if start.is_some() {
        (button - title_line) / 2.
    } else {
        0.
    };
    let indent = mark.as_ref().map_or(0., |(width, _)| width + 7.);
    let chapter = step.chapter.clone();
    let on_chapter = actions.on_chapter.clone();
    let link = actions
        .reading
        .as_ref()
        .zip(step.lesson.as_deref())
        .and_then(|(links, lesson)| links.link(lesson, p));
    v_flex()
        .id(id)
        .px(px(8.))
        .mx(px(-8.))
        .py(px(if wide { 8. } else { 4. }))
        .rounded(px(7.))
        .when(big, |el| el.bg(p.raised).border_1().border_color(p.rule2))
        .when_some(chapter, |el, key| {
            el.cursor_pointer()
                .hover(|el| el.bg(p.hover))
                .active(|el| el.bg(p.selected))
                .on_click(move |_, window, cx| on_chapter(&key, window, cx))
        })
        .child(
            h_flex()
                .items_start()
                .gap(px(7.))
                .when_some(mark, |el, (width, mark)| {
                    el.child(
                        div()
                            .w(px(width))
                            .flex_none()
                            .mt(px(lift))
                            .text_size(px(12.))
                            .line_height(px(title_line))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(if now { p.accent } else { p.muted })
                            .child(mark),
                    )
                })
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .mt(px(lift))
                        .text_size(px(if big { 16. } else { 14. }))
                        .line_height(px(title_line))
                        .font_weight(if done || more {
                            FontWeight::NORMAL
                        } else {
                            FontWeight::MEDIUM
                        })
                        .text_color(if done {
                            p.muted
                        } else if more {
                            p.ink2
                        } else {
                            p.ink
                        })
                        .child(step.title.clone()),
                )
                .children(start),
        )
        .child(
            h_flex()
                .items_start()
                .pl(px(indent))
                .mt(px(1.))
                .text_size(px(13.))
                .line_height(relative(1.4))
                .text_color(p.muted)
                .when(now, |el| {
                    el.child(
                        div()
                            .flex_none()
                            .mt(px(2.))
                            .mr(px(6.))
                            .px(px(6.))
                            .py(px(1.))
                            .rounded(px(4.))
                            .bg(p.accent_soft)
                            .text_size(px(11.))
                            .line_height(px(13.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(p.accent)
                            .child("now"),
                    )
                })
                .child(
                    h_flex()
                        .flex_1()
                        .min_w_0()
                        .flex_wrap()
                        .child(div().min_w_0().child(unbroken(&step.detail)))
                        .when_some(link, |el, link| {
                            el.child(
                                h_flex()
                                    .flex_none()
                                    .child(div().px(px(5.)).child("·"))
                                    .child(link),
                            )
                        }),
                ),
        )
        .when_some(step.held_back.clone(), |el, why| {
            el.child(
                div()
                    .pl(px(indent))
                    .mt(px(2.))
                    .text_size(px(12.5))
                    .line_height(relative(1.4))
                    .text_color(p.muted)
                    .child(why),
            )
        })
        .when(step.blocked.is_some(), |el| {
            el.child(div().pl(px(indent)).mt(px(4.)).child(thread::blocked_mark(
                "needs you in its terminal".into(),
                p.accent,
            )))
        })
}

/// A duration such as "15 min" kept on one line when the detail wraps.
fn unbroken(text: &str) -> String {
    text.replace(" min", "\u{a0}min")
}

pub fn coming(coming: &[Coming], p: Palette) -> Div {
    v_flex()
        .children(coming.iter().map(|c| {
            h_flex()
                .items_start()
                .py(px(3.))
                .text_size(px(13.))
                .line_height(relative(1.4))
                .text_color(p.ink2)
                .child(
                    div()
                        .min_w(px(74.))
                        .pr(px(8.))
                        .flex_none()
                        .whitespace_nowrap()
                        .font_weight(FontWeight::MEDIUM)
                        .child(c.date.format("%a %-d %b").to_string()),
                )
                .child(div().flex_1().min_w_0().child(c.text.clone()))
        }))
        .child(
            div()
                .mt(px(6.))
                .text_size(px(12.5))
                .line_height(relative(1.45))
                .text_color(p.muted)
                .child(
                    "The earliest each one opens, not a deadline. Nothing is lost by coming later.",
                ),
        )
}

/// The subjects, each opening the Subjects sheet, each with "Not today…" to put it off or
/// Resume when it is put off. `progress` adds each subject's progress line, for the home
/// page.
pub fn subject_list(
    subjects: &[Subject],
    actions: &Actions,
    now: DateTime<Local>,
    p: Palette,
    progress: bool,
) -> Div {
    v_flex().gap(px(2.)).children(subjects.iter().map(|s| {
        let topic = s.topic.clone();
        let on_subject = actions.on_subject.clone();
        let on = actions.open_subject.as_deref() == Some(s.topic.as_str());
        let hold = &actions.hold;
        let busy = hold.busy.as_deref() == Some(s.topic.as_str());
        let choosing = hold
            .open
            .as_ref()
            .filter(|(topic, _)| *topic == s.topic)
            .map(|(_, picking)| *picking);
        let side = if s.held {
            let on_hold = hold.on_hold.clone();
            let topic = s.topic.clone();
            small_button(
                SharedString::from(format!("resume-{}", s.topic)),
                if busy { "Resuming…" } else { "Resume" },
                p,
            )
            .when(on, |el| el.text_color(p.ink2))
            .on_click(move |_, window, cx| {
                cx.stop_propagation();
                on_hold(&topic, None, window, cx)
            })
        } else {
            let on_choices = hold.on_choices.clone();
            let topic = s.topic.clone();
            small_button(
                SharedString::from(format!("put-off-{}", s.topic)),
                "Not today…",
                p,
            )
            .when(on, |el| el.text_color(p.ink2))
            .when(choosing.is_some(), |el| el.bg(p.selected).text_color(p.ink))
            .on_click(move |_, window, cx| {
                cx.stop_propagation();
                on_choices(&topic, window, cx)
            })
        };
        let error = hold
            .error
            .as_ref()
            .filter(|(topic, _)| *topic == s.topic)
            .map(|(_, error)| error.clone());
        v_flex()
            .child(
                h_flex()
                    .id(SharedString::from(format!("open-{}", s.topic)))
                    .gap(px(8.))
                    .items_center()
                    .py(px(6.))
                    .px(px(8.))
                    .mx(px(-8.))
                    .rounded(px(6.))
                    .text_size(px(13.5))
                    .line_height(relative(1.35))
                    .cursor_pointer()
                    .when(on, |el| el.bg(p.selected))
                    .when(!on, |el| el.hover(|el| el.bg(p.hover)))
                    .active(|el| el.bg(p.selected))
                    .on_click(move |_, window, cx| on_subject(&topic, window, cx))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .child(div().font_weight(FontWeight::MEDIUM).child(s.title.clone()))
                            .when(progress, |el| el.child(progress_line(s, p)))
                            .when(!progress || s.lessons > 0, |el| {
                                el.child(
                                    div()
                                        .text_size(px(12.5))
                                        .text_color(if on { p.ink2 } else { p.muted })
                                        .child(s.next.clone()),
                                )
                            }),
                    )
                    .child(side)
                    .when(progress, |el| {
                        el.child(
                            div()
                                .flex_none()
                                .text_size(px(15.))
                                .text_color(p.faint)
                                .child("›"),
                        )
                    }),
            )
            .when_some(choosing, |el, picking| {
                el.child(hold_choices(&s.topic, picking, busy, hold, now, p))
            })
            .when_some(error, |el, error| {
                el.child(
                    div()
                        .mt(px(4.))
                        .text_size(px(12.5))
                        .text_color(p.ink2)
                        .child(format!("Could not change it: {error}")),
                )
            })
    }))
}

/// How far a subject has come: a thin bar and "2 of 5 lessons at your target", or that it
/// has no lessons yet.
fn progress_line(s: &Subject, p: Palette) -> Div {
    if s.lessons == 0 {
        return div()
            .text_size(px(12.5))
            .text_color(p.ink2)
            .child("no lessons yet");
    }
    let Some(reached) = s.reached else {
        return div()
            .text_size(px(12.5))
            .text_color(p.ink2)
            .child(s.progress.clone());
    };
    let share = reached as f32 / s.lessons as f32;
    h_flex()
        .gap(px(8.))
        .items_center()
        .child(
            div()
                .flex_none()
                .w(px(72.))
                .h(px(4.))
                .rounded_full()
                .bg(p.rule2)
                .child(div().h_full().w(relative(share)).rounded_full().bg(p.ink2)),
        )
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_size(px(12.5))
                .text_color(p.ink2)
                .child(s.progress.clone()),
        )
}

fn small_button(id: SharedString, text: &str, p: Palette) -> Stateful<Div> {
    div()
        .id(id)
        .flex_none()
        .px(px(7.))
        .py(px(3.))
        .rounded(px(6.))
        .text_size(px(12.))
        .line_height(px(14.))
        .text_color(p.muted)
        .cursor_pointer()
        .hover(|el| el.bg(p.hover).text_color(p.ink))
        .active(|el| el.bg(p.selected))
        .child(text.to_string())
}

/// How long to put a subject off: today, a week, a picked day, or until it is resumed.
fn hold_choices(
    topic: &str,
    picking: bool,
    busy: bool,
    hold: &Hold,
    now: DateTime<Local>,
    p: Palette,
) -> Div {
    let week = now.date_naive().checked_add_days(Days::new(7));
    let chip = |id: &str, text: &str, on: bool| {
        div()
            .id(SharedString::from(format!("hold-{topic}-{id}")))
            .flex_none()
            .px(px(8.))
            .py(px(4.))
            .rounded(px(6.))
            .border_1()
            .border_color(p.rule2)
            .text_size(px(12.))
            .line_height(px(14.))
            .text_color(p.ink)
            .when(on, |el| el.bg(p.selected))
            .cursor_pointer()
            .hover(|el| el.bg(p.hover))
            .active(|el| el.bg(p.selected))
            .child(text.to_string())
    };
    let put = |until: Vec<String>| {
        let on_hold = hold.on_hold.clone();
        let topic = topic.to_string();
        move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
            on_hold(&topic, Some(until.clone()), window, cx)
        }
    };
    let on_pick = hold.on_pick.clone();
    v_flex()
        .mt(px(4.))
        .mb(px(6.))
        .gap(px(6.))
        .child(
            h_flex()
                .flex_wrap()
                .gap(px(5.))
                .child(chip("today", "Not today", false).on_click(put(vec!["--today".into()])))
                .when_some(week, |el, week| {
                    el.child(
                        chip("week", "Next week", false)
                            .on_click(put(vec!["--until".into(), iso(week)])),
                    )
                })
                .child(
                    chip("pick", "Pick a date…", picking)
                        .on_click(move |_, window, cx| on_pick(window, cx)),
                )
                .child(chip("hold", "On hold", false).on_click(put(Vec::new()))),
        )
        .when(picking, |el| el.child(calendar(topic, hold, now, p)))
        .child(
            div()
                .text_size(px(12.))
                .line_height(relative(1.4))
                .text_color(p.muted)
                .child(if busy {
                    "Putting it off…"
                } else {
                    "Nothing is lost: its reviews show again when it comes back."
                }),
        )
}

/// The next four weeks, by weekday, to pick the day a subject comes back.
fn calendar(topic: &str, hold: &Hold, now: DateTime<Local>, p: Palette) -> Div {
    let days = model::hold_days(now);
    let first = days.first().copied();
    let lead = first.map_or(0, |d| d.weekday().num_days_from_monday() as usize);
    let mut cells: Vec<Option<NaiveDate>> = vec![None; lead];
    cells.extend(days.into_iter().map(Some));
    let week_rows: Vec<Vec<Option<NaiveDate>>> = cells.chunks(7).map(<[_]>::to_vec).collect();
    let head = h_flex().children(["M", "T", "W", "T", "F", "S", "S"].map(|d| {
        div()
            .flex_1()
            .text_center()
            .text_size(px(11.))
            .text_color(p.muted)
            .child(d)
    }));
    v_flex()
        .p(px(6.))
        .rounded(px(8.))
        .border_1()
        .border_color(p.rule)
        .bg(p.raised)
        .gap(px(2.))
        .child(head)
        .children(week_rows.into_iter().map(|week| {
            h_flex().children((0..7).map(|i| {
                let cell = div().flex_1().h(px(26.));
                match week.get(i).copied().flatten() {
                    None => cell,
                    Some(day) => {
                        let on_hold = hold.on_hold.clone();
                        let topic = topic.to_string();
                        cell.child(
                            div()
                                .id(SharedString::from(format!("hold-{topic}-{day}")))
                                .size_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(px(5.))
                                .text_size(px(12.))
                                .text_color(p.ink)
                                .cursor_pointer()
                                .hover(|el| el.bg(p.hover))
                                .active(|el| el.bg(p.selected))
                                .on_click(move |_, window, cx| {
                                    on_hold(
                                        &topic,
                                        Some(vec!["--until".into(), iso(day)]),
                                        window,
                                        cx,
                                    )
                                })
                                .child(day.format("%-d").to_string()),
                        )
                    }
                }
            }))
        }))
}

fn iso(day: NaiveDate) -> String {
    day.format("%Y-%m-%d").to_string()
}

#[cfg(test)]
mod tests {
    use super::minutes_label;

    #[test]
    fn day_lengths_read_as_minutes_or_hours() {
        let labels: Vec<String> = [30, 45, 60, 90, 120].map(minutes_label).into();
        assert_eq!(labels, ["30 min", "45 min", "1 h", "1 h 30 min", "2 h"]);
    }
}
