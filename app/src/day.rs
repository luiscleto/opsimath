//! Draws the day column: the day's minutes, its steps, the dates coming up and the
//! subjects. It starts nothing; the one Start button is in the thread.

use chrono::{DateTime, Local};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::model::{Day, DayStep, StepState};
use crate::subjects::OnKey;
use crate::theme::{Palette, SANS};
use crate::thread::OnClick;

pub const WIDTH: f32 = 272.;

/// The day lengths offered, in minutes.
pub const MINUTES: [u32; 4] = [30, 45, 60, 120];

pub fn minutes_label(minutes: u32) -> String {
    match minutes {
        m if m >= 60 && m % 60 == 0 => format!("{} h", m / 60),
        m if m >= 60 => format!("{} h {} min", m / 60, m % 60),
        m => format!("{m} min"),
    }
}

pub type OnMinutes = Box<dyn Fn(u32, &mut Window, &mut App) + 'static>;

pub struct Actions {
    pub on_minutes: OnMinutes,
    pub on_theme: OnClick,
    pub theme_label: &'static str,
    /// Opens a subject on the Subjects sheet.
    pub on_subject: OnKey,
    /// The subject open on the sheet, if it is open.
    pub open_subject: Option<String>,
}

pub fn column(
    day: Option<&Day>,
    error: Option<&str>,
    now: DateTime<Local>,
    p: Palette,
    actions: Actions,
) -> Stateful<Div> {
    let Actions {
        on_minutes,
        on_theme,
        theme_label,
        on_subject,
        open_subject,
    } = actions;
    let on_minutes = std::rc::Rc::new(on_minutes);
    let label = |text: &str| {
        div()
            .mb(px(8.))
            .text_size(px(12.))
            .line_height(px(14.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(p.muted)
            .child(text.to_string())
    };
    let mut col = v_flex()
        .id("day")
        .w(px(WIDTH))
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

    let chips = h_flex()
        .mt(px(12.))
        .p(px(3.))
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
                    el.bg(p.chip_on).shadow(vec![BoxShadow {
                        color: p.shadow,
                        offset: point(px(0.), px(1.)),
                        blur_radius: px(2.),
                        spread_radius: px(0.),
                        inset: false,
                    }])
                })
                .when(!on, |el| {
                    el.cursor_pointer()
                        .on_click(move |_, window, cx| handler(minutes, window, cx))
                })
                .child(minutes_label(minutes))
        }));
    col = col.child(
        v_flex()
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
            .child(chips),
    );

    if let Some(error) = error {
        col = col.child(
            div()
                .text_size(px(13.))
                .text_color(p.ink2)
                .child(format!("The plan could not be read: {error}")),
        );
    }

    let Some(day) = day else {
        let subjects = Subjects {
            on_subject,
            open: open_subject,
            heading: label("Subjects"),
        };
        return col.child(footer(None, p, on_theme, theme_label, subjects));
    };

    if day.steps.is_empty() {
        col = col.child(
            v_flex().child(label("In this order")).child(
                div()
                    .text_size(px(13.))
                    .text_color(p.muted)
                    .child("Nothing to do today."),
            ),
        );
    } else {
        col = col.child(
            v_flex().child(label("In this order")).child(
                v_flex().gap(px(12.)).children(
                    day.steps
                        .iter()
                        .enumerate()
                        .map(|(i, s)| step(Some(i + 1), s, p)),
                ),
            ),
        );
    }
    if !day.more.is_empty() {
        col = col.child(
            v_flex().child(label("If you have more time")).child(
                v_flex()
                    .gap(px(12.))
                    .children(day.more.iter().map(|s| step(None, s, p))),
            ),
        );
    }
    if !day.coming.is_empty() {
        col = col.child(
            v_flex()
                .child(label("Coming up"))
                .children(day.coming.iter().map(|c| {
                    h_flex()
                        .items_start()
                        .py(px(3.))
                        .text_size(px(13.))
                        .line_height(relative(1.4))
                        .text_color(p.ink2)
                        .child(
                            div()
                                .w(px(74.))
                                .flex_none()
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
                        .child("The earliest each one opens, not a deadline. Nothing is lost by coming later."),
                ),
        );
    }
    let subjects = Subjects {
        on_subject,
        open: open_subject,
        heading: label("Subjects"),
    };
    col.child(footer(Some(day), p, on_theme, theme_label, subjects))
}

fn step(number: Option<usize>, step: &DayStep, p: Palette) -> Div {
    let done = step.state == StepState::Done;
    let now = step.state == StepState::Now;
    let mark = match (done, number) {
        (true, _) => "✓".to_string(),
        (false, Some(n)) => n.to_string(),
        (false, None) => String::new(),
    };
    let more = number.is_none();
    h_flex()
        .items_start()
        .gap(px(8.))
        .child(
            div()
                .w(px(18.))
                .flex_none()
                .text_size(px(12.))
                .line_height(px(20.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(if now { p.accent } else { p.muted })
                .child(mark),
        )
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .text_size(px(14.))
                        .line_height(px(20.))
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
                .child(
                    h_flex()
                        .flex_wrap()
                        .items_center()
                        .text_size(px(13.))
                        .line_height(relative(1.4))
                        .text_color(p.muted)
                        .when(now, |el| {
                            el.child(
                                div()
                                    .mr(px(6.))
                                    .px(px(6.))
                                    .py(px(2.))
                                    .rounded(px(4.))
                                    .bg(p.accent_soft)
                                    .text_size(px(11.))
                                    .line_height(px(13.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(p.accent)
                                    .child("now"),
                            )
                        })
                        .child(step.detail.clone()),
                ),
        )
}

/// The footer's subjects, each opening the Subjects sheet.
struct Subjects {
    on_subject: OnKey,
    open: Option<String>,
    heading: Div,
}

fn footer(
    day: Option<&Day>,
    p: Palette,
    on_theme: OnClick,
    theme_label: &'static str,
    subjects: Subjects,
) -> Div {
    let Subjects {
        on_subject,
        open,
        heading,
    } = subjects;
    let subjects = day.map(|d| d.subjects.as_slice()).unwrap_or_default();
    v_flex()
        .mt_auto()
        .pt(px(14.))
        .border_t_1()
        .border_color(p.rule)
        .gap(px(2.))
        .when(!subjects.is_empty(), |el| el.child(heading))
        .children(subjects.iter().map(|s| {
            let topic = s.topic.clone();
            let on_subject = on_subject.clone();
            let on = open.as_deref() == Some(s.topic.as_str());
            v_flex()
                .id(SharedString::from(format!("open-{}", s.topic)))
                .py(px(6.))
                .px(px(8.))
                .mx(px(-8.))
                .rounded(px(6.))
                .text_size(px(13.5))
                .line_height(relative(1.35))
                .cursor_pointer()
                .when(on, |el| el.bg(p.sunk))
                .when(!on, |el| el.hover(|el| el.bg(p.sunk)))
                .on_click(move |_, window, cx| on_subject(&topic, window, cx))
                .child(div().font_weight(FontWeight::MEDIUM).child(s.title.clone()))
                .child(
                    div()
                        .text_size(px(12.5))
                        .text_color(p.muted)
                        .child(s.next.clone()),
                )
        }))
        .child(
            div()
                .id("theme")
                .mt(px(8.))
                .text_size(px(12.5))
                .text_color(p.muted)
                .cursor_pointer()
                .hover(|el| el.text_color(p.ink))
                .on_click(on_theme)
                .child(theme_label),
        )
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
