//! Draws the subject hold control for the Subjects sheet head: "Not today…" to put a
//! subject off (for today, a week, a picked day or until resumed), and "Resume" while it
//! is put off.

use std::rc::Rc;

use chrono::{DateTime, Datelike, Days, Local, NaiveDate};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::controls;
use crate::model;
use crate::subjects::OnKey;
use crate::theme::Palette;

/// Puts a subject off with these `opsi topic hold` arguments, or with none, resumes it.
pub type OnHold = Rc<dyn Fn(&str, Option<Vec<String>>, &mut Window, &mut App) + 'static>;
pub type OnPick = Rc<dyn Fn(&mut Window, &mut App) + 'static>;

/// What the subject's hold bar shows and does.
pub struct Control {
    pub topic: String,
    /// Hold status when held, else progress summary.
    pub status: String,
    pub held: bool,
    /// Putting-off choices are open, and whether the four-week calendar shows too.
    pub choosing: Option<bool>,
    pub busy: bool,
    pub error: Option<String>,
    pub now: DateTime<Local>,
    pub on_choices: OnKey,
    pub on_pick: OnPick,
    pub on_hold: OnHold,
}

/// The subject's head strip in the Subjects sheet: status on the left, "Not today…" or
/// "Resume" on the right, and the choices and calendar when putting it off.
pub fn head_bar(control: Control, p: Palette) -> Div {
    let Control {
        topic,
        status,
        held,
        choosing,
        busy,
        error,
        now,
        on_choices,
        on_pick,
        on_hold,
    } = control;
    let action = if held {
        let on_hold = on_hold.clone();
        let topic = topic.clone();
        controls::quiet_button_state(
            SharedString::from(format!("resume-{topic}")),
            if busy { "Resuming…" } else { "Resume" },
            false,
            busy,
            p,
        )
        .when(!busy, |el| {
            el.on_click(move |_, window, cx| on_hold(&topic, None, window, cx))
        })
    } else {
        let topic = topic.clone();
        controls::quiet_button_state(
            SharedString::from(format!("put-off-{topic}")),
            "Not today…",
            choosing.is_some(),
            busy,
            p,
        )
        .aria_expanded(choosing.is_some())
        .when(!busy, |el| {
            el.on_click(move |_, window, cx| on_choices(&topic, window, cx))
        })
    };
    v_flex()
        .px(px(26.))
        .py(px(10.))
        .border_b_1()
        .border_color(p.rule)
        .bg(p.paper)
        .child(
            h_flex()
                .items_center()
                .justify_between()
                .gap(px(12.))
                .child(
                    div()
                        .min_w_0()
                        .text_size(px(13.))
                        .text_color(if held { p.ink2 } else { p.muted })
                        .child(status),
                )
                .child(action),
        )
        .when_some(choosing, |el, picking| {
            el.child(choices(&topic, picking, busy, &on_pick, &on_hold, now, p))
        })
        .when_some(error, |el, error| {
            el.child(
                div()
                    .mt(px(6.))
                    .text_size(px(12.5))
                    .text_color(p.ink2)
                    .child(format!("Could not change it: {error}")),
            )
        })
}

/// How long to put a subject off: today, a week, a picked day, or until it is resumed.
fn choices(
    topic: &str,
    picking: bool,
    busy: bool,
    on_pick: &OnPick,
    on_hold: &OnHold,
    now: DateTime<Local>,
    p: Palette,
) -> Div {
    let week = now.date_naive().checked_add_days(Days::new(7));
    let put = |until: Vec<String>| {
        let on_hold = on_hold.clone();
        let topic = topic.to_string();
        move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
            on_hold(&topic, Some(until.clone()), window, cx)
        }
    };
    let on_pick = on_pick.clone();
    v_flex()
        .mt(px(8.))
        .gap(px(6.))
        .child(
            h_flex()
                .flex_wrap()
                .gap(px(6.))
                .child(
                    controls::choice_chip(
                        SharedString::from(format!("hold-{topic}-today")),
                        "Not today",
                        false,
                        busy,
                        p,
                    )
                    .when(!busy, |el| el.on_click(put(vec!["--today".into()]))),
                )
                .when_some(week, |el, week| {
                    el.child(
                        controls::choice_chip(
                            SharedString::from(format!("hold-{topic}-week")),
                            "Next week",
                            false,
                            busy,
                            p,
                        )
                        .when(!busy, |el| {
                            el.on_click(put(vec!["--until".into(), iso(week)]))
                        }),
                    )
                })
                .child(
                    controls::choice_chip(
                        SharedString::from(format!("hold-{topic}-pick")),
                        "Pick a date…",
                        picking,
                        busy,
                        p,
                    )
                    .when(!busy, |el| {
                        el.on_click(move |_, window, cx| on_pick(window, cx))
                    }),
                )
                .child(
                    controls::choice_chip(
                        SharedString::from(format!("hold-{topic}-hold")),
                        "On hold",
                        false,
                        busy,
                        p,
                    )
                    .when(!busy, |el| el.on_click(put(Vec::new()))),
                ),
        )
        .when(picking, |el| {
            el.child(calendar(topic, busy, on_hold, now, p))
        })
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
fn calendar(topic: &str, busy: bool, on_hold: &OnHold, now: DateTime<Local>, p: Palette) -> Div {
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
        .max_w(px(280.))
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
                        let on_hold = on_hold.clone();
                        let topic = topic.to_string();
                        let label = day.format("%a %-d %b").to_string();
                        let button = div()
                            .id(SharedString::from(format!("hold-{topic}-{day}")))
                            .role(Role::Button)
                            .aria_label(label)
                            .size_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(5.))
                            .text_size(px(12.))
                            .text_color(if busy { p.muted } else { p.ink })
                            .when(!busy, |el| {
                                el.cursor_pointer()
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
                            })
                            .child(day.format("%-d").to_string());
                        cell.child(controls::focusable(button, busy, p.accent))
                    }
                }
            }))
        }))
}

fn iso(day: NaiveDate) -> String {
    day.format("%Y-%m-%d").to_string()
}
