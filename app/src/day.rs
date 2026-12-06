//! Draws the day: the day's minutes, its steps with a Start on each that can be started,
//! the dates coming up, and the subjects. The day column beside the thread and the home
//! page are made of these pieces.

use std::rc::Rc;

use chrono::{DateTime, Local};
use gpui_kit::component::scroll::{Scrollbar, ScrollbarMode};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::controls;
use crate::lesson_sheet;
use crate::model::{self, Coming, Day, DayStep, HomeLead, StepState, Subject};
use crate::subjects::OnKey;
use crate::theme::{Palette, SANS};
use crate::thread::{self, OnClick};

pub type OnMinutes = Rc<dyn Fn(u32, &mut Window, &mut App) + 'static>;
/// Starts a step by its `opsi start` arguments.
pub type OnStart = Rc<dyn Fn(&[String], &mut Window, &mut App) + 'static>;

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
    /// For a step whose session waits on its own terminal.
    pub terminals: thread::Terminals,
    /// The links to the lessons' reading, on Home.
    pub reading: Option<lesson_sheet::Links>,
    /// An exam is open now, so Home promotes no later step to the filled lead card.
    pub exam_open: bool,
}

/// A vertically scrollable container that draws a persistent scrollbar whenever its
/// content overflows.
#[derive(IntoElement)]
pub struct VerticalScroll {
    id: SharedString,
    content: Div,
    p: Palette,
    scroll_top: u64,
}

pub fn vertical_scroll(id: impl Into<SharedString>, content: Div, p: Palette) -> VerticalScroll {
    VerticalScroll {
        id: id.into(),
        content,
        p,
        scroll_top: 0,
    }
}

impl VerticalScroll {
    /// Resets scroll position to the top whenever `generation` changes.
    pub fn scroll_top(mut self, generation: u64) -> Self {
        self.scroll_top = generation;
        self
    }
}

impl RenderOnce for VerticalScroll {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let handle = window
            .use_keyed_state(
                SharedString::from(format!("{}-scroll", self.id)),
                cx,
                |_, _| ScrollHandle::new(),
            )
            .read(cx)
            .clone();
        if self.scroll_top > 0 {
            let seen = window.use_keyed_state(
                SharedString::from(format!("{}-scroll-top", self.id)),
                cx,
                |_, _| 0u64,
            );
            if *seen.read(cx) != self.scroll_top {
                seen.update(cx, |last, _| *last = self.scroll_top);
                handle.set_offset(point(px(0.), px(0.)));
            }
        }
        let p = self.p;
        let scroll_keys = handle.clone();
        div()
            .relative()
            .size_full()
            .overflow_hidden()
            .on_key_down(move |event: &KeyDownEvent, window, cx| {
                if controls::scroll_by_key(&scroll_keys, event, window) {
                    cx.stop_propagation();
                }
            })
            .child(controls::scroll_y(
                handle.clone(),
                div()
                    .id(self.id.clone())
                    .size_full()
                    .flex()
                    .flex_col()
                    .overflow_y_scroll()
                    .child(self.content.flex_none()),
            ))
            .child(
                div().absolute().inset_0().child(
                    Scrollbar::vertical(&handle)
                        .id(SharedString::from(format!("{}-scrollbar", self.id)))
                        .mode(ScrollbarMode::Always)
                        .viewport_from_layout()
                        .styles(move |styles| {
                            styles
                                .track(|s| s.bg(transparent_black()))
                                .thumb(|s| s.bg(p.faint).width(px(6.)).inset(px(3.)).radius(px(3.)))
                                .thumb_hover(|s| {
                                    s.bg(p.muted).width(px(7.)).inset(px(3.)).radius(px(3.5))
                                })
                                .thumb_active(|s| {
                                    s.bg(p.ink2).width(px(7.)).inset(px(3.)).radius(px(3.5))
                                })
                        }),
                ),
            )
    }
}

#[allow(clippy::too_many_arguments)]
pub fn column(
    day: Option<&Day>,
    error: Option<&str>,
    now: DateTime<Local>,
    width: f32,
    p: Palette,
    actions: Actions,
    first_focus: Option<&FocusHandle>,
    on_theme: OnClick,
    theme_label: &'static str,
) -> Stateful<Div> {
    let mut inner = v_flex()
        .w_full()
        .min_h_full()
        .px(px(22.))
        .pt(px(22.))
        .pb(px(18.))
        .gap(px(22.));

    inner = inner.child(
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
            .child(
                time_today_with_focus(day, &actions.on_minutes, first_focus, p, false).mt(px(12.)),
            ),
    );

    if let Some(error) = error {
        inner = inner.child(
            div()
                .flex_none()
                .text_size(px(13.))
                .text_color(p.ink2)
                .child(format!("The plan could not be read: {error}")),
        );
    }

    if let Some(day) = day {
        inner = inner.child(
            v_flex()
                .flex_none()
                .child(label("In this order", p))
                .child(steps(day, &actions, p, false)),
        );
        if !day.more.is_empty() {
            inner = inner.child(
                v_flex()
                    .flex_none()
                    .child(label("If you have more time", p))
                    .child(more(day, &actions, p, false)),
            );
        }
        if !day.coming.is_empty() {
            inner = inner.child(
                v_flex()
                    .flex_none()
                    .child(label("Coming up", p))
                    .child(coming(&day.coming, p)),
            );
        }
    }
    let subjects = day.map(|d| d.subjects.as_slice()).unwrap_or_default();
    let theme = controls::with_shortcut(
        controls::focusable(
            div()
                .id("theme")
                .role(Role::Button)
                .mt(px(8.))
                .px(px(6.))
                .mx(px(-6.))
                .py(px(3.))
                .rounded(px(5.))
                .text_size(px(12.5))
                .text_color(p.muted)
                .cursor_pointer()
                .hover(|el| el.bg(p.hover).text_color(p.ink))
                .active(|el| el.bg(p.selected).text_color(p.ink))
                .on_click(on_theme)
                .child(theme_label),
            false,
            p.accent,
        ),
        theme_label,
        model::KEY_THEME,
    );
    inner = inner.child(
        v_flex()
            .flex_none()
            .mt_auto()
            .pt(px(14.))
            .border_t_1()
            .border_color(p.rule)
            .gap(px(2.))
            .when(!subjects.is_empty(), |el| el.child(label("Subjects", p)))
            .child(column_subjects(subjects, &actions, p))
            .child(theme),
    );

    div()
        .id("day-column")
        .w(px(width))
        .h_full()
        .flex_none()
        .bg(p.column)
        .border_r_1()
        .border_color(p.rule)
        .font_family(SANS)
        .text_size(px(14.))
        .line_height(relative(1.45))
        .text_color(p.ink)
        .child(vertical_scroll("day", inner, p))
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

/// "Time today" with the day-length chips; `inline` places the label beside the chips.
pub fn time_today(day: Option<&Day>, on_minutes: &OnMinutes, p: Palette, inline: bool) -> Div {
    time_today_with_focus(day, on_minutes, None, p, inline)
}

fn time_today_with_focus(
    day: Option<&Day>,
    on_minutes: &OnMinutes,
    first_focus: Option<&FocusHandle>,
    p: Palette,
    inline: bool,
) -> Div {
    let caption = div()
        .flex_none()
        .text_size(px(12.))
        .line_height(px(14.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(p.muted)
        .child("Time today");
    let row = chips(day, on_minutes, first_focus, p);
    if inline {
        h_flex()
            .flex_wrap()
            .items_center()
            .gap_x(px(10.))
            .gap_y(px(6.))
            .child(caption)
            .child(row)
    } else {
        v_flex().gap(px(6.)).child(caption).child(row)
    }
}

/// The day lengths to pick from, including the day's own minutes when they are none of
/// the four standard lengths.
fn chips(
    day: Option<&Day>,
    on_minutes: &OnMinutes,
    first_focus: Option<&FocusHandle>,
    p: Palette,
) -> Div {
    let choices = Day::minute_choices(day.map(|d| d.budget_minutes));
    h_flex()
        .flex_wrap()
        .gap(px(4.))
        .children(choices.into_iter().enumerate().map(|(i, minutes)| {
            let on = day.is_some_and(|d| d.budget_minutes == minutes);
            let handler = on_minutes.clone();
            let chip = controls::choice_chip(
                ("minutes", minutes as usize),
                &model::minutes_label(minutes),
                on,
                false,
                p,
            )
            .px(px(9.))
            .py(px(5.))
            .line_height(px(14.))
            .when(!on, |el| {
                el.on_click(move |_, window, cx| handler(minutes, window, cx))
            });
            match first_focus.filter(|_| i == 0) {
                Some(handle) => controls::with_focus(chip, handle, false),
                None => chip,
            }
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
    let next = match day.home_lead(actions.exam_open) {
        Some(HomeLead::Today(i)) if wide => Some(i),
        _ => None,
    };
    let gutter = Some(gutter(day.steps.len()));
    v_flex()
        .gap(px(if wide { 4. } else { 10. }))
        .children(day.steps.iter().enumerate().map(|(i, s)| {
            let lead = Some(i) == next;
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
    let lead = match day.home_lead(actions.exam_open) {
        Some(HomeLead::More(i)) if wide => Some(i),
        _ => None,
    };
    v_flex()
        .gap(px(if wide { 4. } else { 10. }))
        .children(day.more.iter().enumerate().map(|(i, s)| {
            let first = Some(i) == lead;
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
        let start_id = SharedString::from(format!("{}-start-{}", id.0, id.1));
        let button = if lead {
            controls::primary_button(start_id, word, actions.starting, p)
                .px(px(14.))
                .py(px(7.))
        } else {
            controls::quiet_button_state(start_id, word, false, actions.starting, p)
                .px(px(10.))
                .py(px(5.))
        };
        button.when(!actions.starting, |el| {
            el.on_click(move |_, window, cx| {
                cx.stop_propagation();
                on_start(&args, window, cx)
            })
        })
    });
    let title_line = if big { 22. } else { 20. };
    // Centres the title's first line on the button beside it.
    let button = if lead { 29. } else { 25. };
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
    let row = v_flex()
        .id(id)
        .px(px(8.))
        .mx(px(-8.))
        .py(px(if big {
            7.
        } else if wide {
            5.
        } else {
            4.
        }))
        .rounded(px(7.))
        .text_color(p.muted)
        .when(big, |el| el.bg(p.raised).border_1().border_color(p.rule2))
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
                            .when(now, |el| el.text_color(p.accent))
                            .child(mark),
                    )
                })
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .mt(px(lift))
                        .text_size(px(if big { 15.5 } else { 14. }))
                        .line_height(px(title_line))
                        .font_weight(if done {
                            FontWeight::NORMAL
                        } else if big || !more {
                            FontWeight::MEDIUM
                        } else {
                            FontWeight::NORMAL
                        })
                        .when(!done, |el| {
                            el.text_color(if big || !more { p.ink } else { p.ink2 })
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
                        .items_center()
                        .gap_x(px(12.))
                        .gap_y(px(2.))
                        .child(div().min_w_0().child(unbroken(&step.detail)))
                        .when_some(link, |el, link| el.child(link)),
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
        });
    match chapter {
        Some(key) => controls::focusable(
            row.role(Role::Button)
                .cursor_pointer()
                .hover(|el| el.bg(p.hover).text_color(p.ink2))
                .active(|el| el.bg(p.selected).text_color(p.ink2))
                .on_click(move |_, window, cx| on_chapter(&key, window, cx)),
            false,
            p.accent,
        ),
        None => row,
    }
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

/// The day column's subject rows: name, next step or hold status, and a chevron opening
/// the Subjects sheet on that subject.
fn column_subjects(subjects: &[Subject], actions: &Actions, p: Palette) -> Div {
    v_flex().gap(px(2.)).children(subjects.iter().map(|s| {
        let topic = s.topic.clone();
        let on_subject = actions.on_subject.clone();
        let on = actions.open_subject.as_deref() == Some(s.topic.as_str());
        let group = SharedString::from(format!("day-subject-{}", s.topic));
        let row = h_flex()
            .id(SharedString::from(format!("open-{}", s.topic)))
            .group(group.clone())
            .role(Role::Button)
            .gap(px(8.))
            .items_center()
            .py(px(6.))
            .px(px(8.))
            .mx(px(-8.))
            .rounded(px(6.))
            .text_size(px(13.5))
            .line_height(relative(1.35))
            .text_color(if on { p.ink2 } else { p.muted })
            .cursor_pointer()
            .when(on, |el| el.bg(p.selected))
            .when(!on, |el| el.hover(|el| el.bg(p.hover).text_color(p.ink2)))
            .active(|el| el.bg(p.selected).text_color(p.ink2))
            .on_click(move |_, window, cx| on_subject(&topic, window, cx))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(p.ink)
                            .child(s.title.clone()),
                    )
                    .child(div().text_size(px(12.5)).child(s.next.clone())),
            )
            .child(
                chevron(if on { p.ink2 } else { p.faint })
                    .group_hover(group, |el| el.text_color(p.ink2)),
            );
        controls::tooltip(controls::focusable(row, false, p.accent), SUBJECT_TOOLTIP)
    }))
}

const SUBJECT_TOOLTIP: &str = "Lessons and levels, and putting the subject off";

/// Home's subjects, one line each: name, lessons at the target (with a thin bar when it
/// has lessons and a target), hold status when held, and a chevron opening Subjects.
pub fn home_subjects(
    subjects: &[Subject],
    shared_target: bool,
    actions: &Actions,
    p: Palette,
) -> Div {
    v_flex().gap(px(1.)).children(subjects.iter().map(|s| {
        let topic = s.topic.clone();
        let on_subject = actions.on_subject.clone();
        let on = actions.open_subject.as_deref() == Some(s.topic.as_str());
        let group = SharedString::from(format!("home-subject-{}", s.topic));
        let count = s.home_count(shared_target);
        let hold = s.hold_line().map(str::to_string);
        let bar = s.reached.filter(|_| s.lessons > 0).map(|reached| {
            let share = reached as f32 / s.lessons as f32;
            div()
                .flex_none()
                .w(px(48.))
                .h(px(4.))
                .rounded_full()
                .bg(if on { p.paper } else { p.rule2 })
                .group_hover(group.clone(), |el| el.bg(p.paper))
                .child(div().h_full().w(relative(share)).rounded_full().bg(p.ink2))
        });
        let row = h_flex()
            .id(SharedString::from(format!("open-{}", s.topic)))
            .group(group.clone())
            .role(Role::Button)
            .gap(px(10.))
            .items_center()
            .py(px(5.))
            .px(px(10.))
            .mx(px(-10.))
            .rounded(px(7.))
            .text_size(px(14.))
            .line_height(px(19.))
            .text_color(if on { p.ink2 } else { p.muted })
            .cursor_pointer()
            .when(on, |el| el.bg(p.selected))
            .when(!on, |el| el.hover(|el| el.bg(p.hover).text_color(p.ink2)))
            .active(|el| el.bg(p.selected).text_color(p.ink2))
            .on_click(move |_, window, cx| on_subject(&topic, window, cx))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(p.ink)
                    .child(s.title.clone()),
            )
            .child(
                h_flex()
                    .flex_none()
                    .items_center()
                    .gap(px(6.))
                    .text_size(px(12.5))
                    .children(bar)
                    .child(div().text_color(p.ink2).child(count))
                    .when_some(hold, |el, hold| el.child("·").child(hold)),
            )
            .child(
                chevron(if on { p.ink2 } else { p.faint })
                    .group_hover(group, |el| el.text_color(p.ink2)),
            );
        controls::tooltip(controls::focusable(row, false, p.accent), SUBJECT_TOOLTIP)
    }))
}

pub(crate) fn chevron(color: Hsla) -> Div {
    div()
        .flex_none()
        .text_size(px(15.))
        .text_color(color)
        .child("›")
}
