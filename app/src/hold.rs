//! Draws the subject hold control for the Subjects sheet head: "Not today…" to put a
//! subject off (for today, a week, a picked day or until resumed), and "Resume" while it
//! is put off.

use std::rc::Rc;

use chrono::{DateTime, Days, Local, NaiveDate};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::controls;
use crate::model::{self, Day};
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
    /// Non-zero after a hold or resume finishes: focuses the toggle button once.
    pub focus_toggle: u64,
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
        focus_toggle,
        now,
        on_choices,
        on_pick,
        on_hold,
    } = control;
    let action = ToggleButton {
        topic: topic.clone(),
        held,
        choosing: choosing.is_some(),
        busy,
        focus_toggle,
        on_choices,
        on_hold: on_hold.clone(),
        p,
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

/// One stable button for "Not today…" and "Resume" so keyboard focus lands back on it
/// when a hold or resume finishes.
#[derive(IntoElement)]
struct ToggleButton {
    topic: String,
    held: bool,
    choosing: bool,
    busy: bool,
    focus_toggle: u64,
    on_choices: OnKey,
    on_hold: OnHold,
    p: Palette,
}

impl RenderOnce for ToggleButton {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let id = SharedString::from(format!("hold-toggle-{}", self.topic));
        let focus = window
            .use_keyed_state(SharedString::from(format!("{id}-focus")), cx, |_, cx| {
                controls::tab_handle(cx)
            })
            .read(cx)
            .clone();
        if self.focus_toggle > 0 && !self.busy {
            let seen = window.use_keyed_state(
                SharedString::from(format!("{id}-focus-gen")),
                cx,
                |_, _| 0u64,
            );
            if *seen.read(cx) != self.focus_toggle {
                seen.update(cx, |last, _| *last = self.focus_toggle);
                controls::give_focus(&focus, window, cx);
            }
        }
        let label = if self.held {
            if self.busy { "Resuming…" } else { "Resume" }
        } else {
            "Not today…"
        };
        let active = !self.held && self.choosing;
        let topic = self.topic;
        let on_hold = self.on_hold;
        let on_choices = self.on_choices;
        let held = self.held;
        controls::with_focus(
            controls::quiet_button_state(id, label, active, self.busy, self.p)
                .when(!held, |el| el.aria_expanded(self.choosing)),
            &focus,
            self.busy,
        )
        .when(!self.busy, |el| {
            el.on_click(move |_, window, cx| {
                if held {
                    on_hold(&topic, None, window, cx)
                } else {
                    on_choices(&topic, window, cx)
                }
            })
        })
    }
}

/// How long to put a subject off: today, a week, until resumed, or a picked day.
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
                        SharedString::from(format!("hold-{topic}-hold")),
                        "On hold",
                        false,
                        busy,
                        p,
                    )
                    .when(!busy, |el| el.on_click(put(Vec::new()))),
                )
                .child(
                    controls::choice_chip(
                        SharedString::from(format!("hold-{topic}-pick")),
                        "Pick a date…",
                        picking,
                        busy,
                        p,
                    )
                    .aria_expanded(picking)
                    .when(!busy, |el| {
                        el.on_click(move |_, window, cx| on_pick(window, cx))
                    }),
                ),
        )
        .when(picking, |el| {
            el.child(CalendarGrid {
                topic: topic.to_string(),
                busy,
                on_hold: on_hold.clone(),
                now,
                p,
            })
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

#[derive(Clone, Copy)]
struct CalendarState {
    active: NaiveDate,
    hovered: Option<NaiveDate>,
}

/// The next four weeks, by weekday, starting from today: Tab enters and leaves the grid
/// as one stop, arrow keys move between pickable days, and Enter or click picks a day.
#[derive(IntoElement)]
struct CalendarGrid {
    topic: String,
    busy: bool,
    on_hold: OnHold,
    now: DateTime<Local>,
    p: Palette,
}

impl RenderOnce for CalendarGrid {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let CalendarGrid {
            topic,
            busy,
            on_hold,
            now,
            p,
        } = self;
        let today = now.date_naive();
        let days = model::hold_days(now);
        let first_day = days.first().copied().unwrap_or(today);
        let state = window.use_keyed_state(
            SharedString::from(format!("hold-cal-state-{topic}")),
            cx,
            |_, _| CalendarState {
                active: first_day,
                hovered: None,
            },
        );
        let mut current = *state.read(cx);
        if !days.contains(&current.active) {
            current.active = first_day;
            state.update(cx, |s, _| s.active = first_day);
        }
        let grid_focus = window
            .use_keyed_state(
                SharedString::from(format!("hold-cal-focus-{topic}")),
                cx,
                |_, cx| controls::tab_handle(cx),
            )
            .read(cx)
            .clone();
        let grid_focused = !busy && grid_focus.is_focused(window);

        let caption = Day::hold_caption(now);
        let week_rows = Day::hold_weeks(now);
        let head = h_flex().children(["M", "T", "W", "T", "F", "S", "S"].map(|d| {
            div()
                .flex_1()
                .text_center()
                .text_size(px(11.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(p.muted)
                .child(d)
        }));

        let shown_date = current.hovered.unwrap_or(current.active);
        let date_words = Day::hold_date_label(shown_date, today);

        let key_days = days.clone();
        let key_state = state.clone();
        let key_topic = topic.clone();
        let key_hold = on_hold.clone();
        v_flex()
            .id(SharedString::from(format!("hold-calendar-{topic}")))
            .role(Role::Grid)
            .aria_label(format!("Pick a date, {caption}"))
            .w(px(336.))
            .p(px(8.))
            .rounded(px(8.))
            .border_1()
            .border_color(if grid_focused { p.ink2 } else { p.rule })
            .bg(p.raised)
            .gap(px(4.))
            .when(!busy, |el| {
                el.track_focus(&grid_focus)
                    .on_key_down(move |event: &KeyDownEvent, window, cx| {
                        let current_day = key_state.read(cx).active;
                        let moved = match event.keystroke.key.as_str() {
                            "left" => Some(Day::hold_move(&key_days, current_day, -1)),
                            "right" => Some(Day::hold_move(&key_days, current_day, 1)),
                            "up" => Some(Day::hold_move(&key_days, current_day, -7)),
                            "down" => Some(Day::hold_move(&key_days, current_day, 7)),
                            "home" => key_days.first().copied(),
                            "end" => key_days.last().copied(),
                            "enter" | "space" => {
                                cx.stop_propagation();
                                key_hold(
                                    &key_topic,
                                    Some(vec!["--until".into(), iso(current_day)]),
                                    window,
                                    cx,
                                );
                                return;
                            }
                            _ => None,
                        };
                        if let Some(next) = moved {
                            cx.stop_propagation();
                            key_state.update(cx, |s, cx| {
                                s.active = next;
                                s.hovered = None;
                                cx.notify();
                            });
                            window.refresh();
                        }
                    })
            })
            .child(
                div()
                    .px(px(4.))
                    .pb(px(2.))
                    .text_size(px(12.5))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(p.ink2)
                    .child(caption),
            )
            .child(head)
            .children(week_rows.into_iter().map(|week| {
                h_flex().gap(px(2.)).children((0..7).map(|i| {
                    let cell = div().flex_1().h(px(28.));
                    match week.get(i).copied().flatten() {
                        None => cell,
                        Some(day) if day == today => {
                            let hover_state = state.clone();
                            let tip = Day::hold_date_label(day, today);
                            cell.child(controls::tooltip(
                                div()
                                    .id(SharedString::from(format!("hold-{topic}-today-cell")))
                                    .size_full()
                                    .flex()
                                    .flex_col()
                                    .items_center()
                                    .justify_center()
                                    .rounded(px(5.))
                                    .bg(p.sunk)
                                    .text_size(px(11.5))
                                    .line_height(px(12.))
                                    .text_color(p.muted)
                                    .on_hover(move |hovered, window, cx| {
                                        hover_state.update(cx, |s, cx| {
                                            s.hovered = if *hovered {
                                                Some(day)
                                            } else if s.hovered == Some(day) {
                                                None
                                            } else {
                                                s.hovered
                                            };
                                            cx.notify();
                                        });
                                        window.refresh();
                                    })
                                    .child(Day::hold_cell_label(day, today))
                                    .child(
                                        div().mt(px(2.)).size(px(3.)).rounded_full().bg(p.muted),
                                    ),
                                tip,
                            ))
                        }
                        Some(day) => {
                            let on_hold = on_hold.clone();
                            let hover_state = state.clone();
                            let topic = topic.clone();
                            let tip = Day::hold_date_label(day, today);
                            let selected = grid_focused && current.active == day;
                            let button = controls::tooltip(
                                div()
                                    .id(SharedString::from(format!("hold-{topic}-{day}")))
                                    .role(Role::Button)
                                    .aria_label(tip.clone())
                                    .size_full()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded(px(5.))
                                    .text_size(px(12.))
                                    .text_color(if busy { p.muted } else { p.ink })
                                    .when(selected, |el| {
                                        el.bg(p.selected)
                                            .font_weight(FontWeight::MEDIUM)
                                            .shadow(controls::focus_ring(p.accent))
                                    })
                                    .when(!busy, |el| {
                                        el.cursor_pointer()
                                            .hover(|el| el.bg(p.hover))
                                            .active(|el| el.bg(p.selected))
                                            .on_hover(move |hovered, window, cx| {
                                                hover_state.update(cx, |s, cx| {
                                                    s.hovered = if *hovered {
                                                        Some(day)
                                                    } else if s.hovered == Some(day) {
                                                        None
                                                    } else {
                                                        s.hovered
                                                    };
                                                    cx.notify();
                                                });
                                                window.refresh();
                                            })
                                            .on_click(move |_, window, cx| {
                                                on_hold(
                                                    &topic,
                                                    Some(vec!["--until".into(), iso(day)]),
                                                    window,
                                                    cx,
                                                )
                                            })
                                    })
                                    .child(Day::hold_cell_label(day, today)),
                                tip,
                            );
                            cell.child(button)
                        }
                    }
                }))
            }))
            .child(
                h_flex()
                    .mt(px(2.))
                    .pt(px(4.))
                    .px(px(4.))
                    .border_t_1()
                    .border_color(p.rule)
                    .justify_between()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .text_size(px(12.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(if shown_date == today { p.muted } else { p.ink2 })
                            .child(if shown_date == today {
                                date_words
                            } else {
                                format!("Back: {date_words}")
                            }),
                    )
                    .when(grid_focused, |el| {
                        el.child(
                            div()
                                .flex_none()
                                .text_size(px(11.))
                                .text_color(p.muted)
                                .child("Arrows · Enter"),
                        )
                    }),
            )
    }
}

fn iso(day: NaiveDate) -> String {
    day.format("%Y-%m-%d").to_string()
}
