//! The thread's chapter rows: the box's chapter under its rule, folded and struck
//! chapters, the date lines of earlier days, a chapter's end line, and the writing row.

use chrono::{Local, NaiveDate};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use std::time::Duration;

use crate::controls;
use crate::model::{self, Head};
use crate::subjects::OnKey;
use crate::theme::SANS;
use crate::views::Role;

use super::Frame;

/// The head of the chapter the box writes to: a rule with what, who and when on it.
pub(super) fn divider(head: &Head, frame: &Frame) -> AnyElement {
    let p = frame.palette;
    let line = || div().flex_1().min_w(px(24.)).h(px(1.)).bg(p.rule2);
    let rule = h_flex()
        .w(frame.measure)
        .mt(px(26.))
        .mb(px(4.))
        .gap(px(14.))
        .items_center()
        .text_size(px(13.))
        .text_color(p.muted)
        .child(line())
        .child(
            h_flex()
                .flex_shrink(1.)
                .min_w_0()
                .gap(px(6.))
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(p.ink2)
                        .child(head.what.clone()),
                )
                .child(div().flex_none().child(format!("· {}", head.who())))
                .when(head.count > 0, |el| {
                    el.child(
                        div()
                            .flex_none()
                            .child(format!("· {}", messages(head.count))),
                    )
                }),
        )
        .child(line())
        .into_any_element();
    match head.continues() {
        Some(continues) => v_flex()
            .items_center()
            .child(rule)
            .child(
                div()
                    .text_size(px(12.5))
                    .text_color(p.muted)
                    .child(continues),
            )
            .into_any_element(),
        None => rule,
    }
}

fn messages(count: usize) -> String {
    match count {
        1 => "1 message".to_string(),
        n => format!("{n} messages"),
    }
}

/// A chapter before the box's: one row that opens it in place, and closes it again.
pub(super) fn folded(head: &Head, frame: &Frame, on_toggle: &OnKey) -> AnyElement {
    let p = frame.palette;
    let key = head.key.clone();
    let on_toggle = on_toggle.clone();
    let count = messages(head.count);
    let el = h_flex()
        .id(SharedString::from(format!("chapter-{}", head.key)))
        .role(gpui_kit::Role::Button)
        .aria_expanded(head.open)
        .w(frame.measure)
        .mt(px(if head.open { 22. } else { 8. }))
        .px(px(12.))
        .py(px(9.))
        .gap(px(10.))
        .items_center()
        .rounded(px(9.))
        .border_1()
        .border_color(p.rule)
        .font_family(SANS)
        .text_size(px(13.5))
        .line_height(px(17.))
        .text_color(if head.open { p.ink2 } else { p.muted })
        .cursor_pointer()
        .when(head.open, |el| el.bg(p.selected).border_color(p.rule2))
        .hover(|el| el.bg(p.hover).border_color(p.rule2).text_color(p.ink2))
        .active(|el| el.bg(p.selected).text_color(p.ink2))
        .child(
            div()
                .w(px(10.))
                .flex_none()
                .text_size(px(11.))
                .child(if head.open { "▾" } else { "▸" }),
        )
        .child(
            h_flex()
                .flex_1()
                .min_w_0()
                .gap(px(6.))
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(p.ink)
                        .child(head.what.clone()),
                )
                .child(div().flex_none().child(format!("· {}", head.who())))
                .when_some(head.continues(), |el, continues| {
                    el.child(div().min_w_0().truncate().child(format!("· {continues}")))
                }),
        )
        .child(div().flex_none().text_size(px(12.5)).child(count));
    controls::focusable(el, false, p.accent)
        .on_click(move |_, window, cx| on_toggle(&key, window, cx))
        .into_any_element()
}

/// A chapter struck from the record: one quiet line, with Show to read it.
pub(super) fn struck(head: &Head, frame: &Frame, on_toggle: &OnKey) -> AnyElement {
    let p = frame.palette;
    let key = head.key.clone();
    let on_toggle = on_toggle.clone();
    let clock = head
        .at
        .map(|at| at.with_timezone(&Local).format("%H:%M").to_string())
        .unwrap_or_default();
    let when = match head.day {
        Some(day) => format!("on {} at {clock}", day.format("%a %-d %b")),
        None => format!("today at {clock}"),
    };
    let what = match head.role {
        Role::Tutor => "A lesson",
        Role::Examiner => "An exam",
        Role::Dean => "A conversation with the dean",
        Role::Other => "A conversation",
    };
    h_flex()
        .w(frame.measure)
        .mt(px(12.))
        .gap(px(8.))
        .items_center()
        .text_size(px(12.5))
        .text_color(p.muted)
        .child(format!("{what} {when} was struck from the record."))
        .child(
            controls::focusable(
                div()
                    .id(SharedString::from(format!("struck-{}", head.key)))
                    .role(gpui_kit::Role::Button)
                    .aria_expanded(head.open)
                    .px(px(6.))
                    .py(px(2.))
                    .rounded(px(5.))
                    .text_color(p.ink2)
                    .cursor_pointer()
                    .hover(|el| el.bg(p.hover).underline())
                    .active(|el| el.bg(p.selected))
                    .child(if head.open { "Hide" } else { "Show" }),
                false,
                p.accent,
            )
            .on_click(move |_, window, cx| on_toggle(&key, window, cx)),
        )
        .into_any_element()
}

/// The start of an earlier day, or of today under earlier days.
pub(super) fn date_line(day: NaiveDate, frame: &Frame) -> AnyElement {
    let p = frame.palette;
    let text = if day == frame.now.date_naive() {
        "Today".to_string()
    } else if frame.now.date_naive().pred_opt() == Some(day) {
        format!("Yesterday · {}", day.format("%A %-d %B"))
    } else {
        day.format("%A %-d %B").to_string()
    };
    h_flex()
        .w(frame.measure)
        .mt(px(30.))
        .mb(px(2.))
        .gap(px(12.))
        .items_center()
        .text_size(px(12.5))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(p.ink2)
        .child(text)
        .child(div().flex_1().h(px(1.)).bg(p.rule))
        .into_any_element()
}

/// The next earlier day, which shows when the learner reaches it or activates it.
pub(super) fn earlier(day: NaiveDate, frame: &Frame, on_toggle: &OnKey) -> AnyElement {
    let p = frame.palette;
    let on_toggle = on_toggle.clone();
    let button = controls::focusable(
        div()
            .id("earlier-day")
            .role(gpui_kit::Role::Button)
            .px(px(10.))
            .py(px(5.))
            .rounded(px(6.))
            .text_size(px(12.5))
            .text_color(p.muted)
            .cursor_pointer()
            .hover(|el| el.bg(p.hover).text_color(p.ink))
            .active(|el| el.bg(p.selected).text_color(p.ink))
            .child(earlier_label(day)),
        false,
        p.accent,
    )
    .on_click(move |_, window, cx| on_toggle(EARLIER, window, cx));
    h_flex()
        .w(frame.measure)
        .justify_center()
        .mt(px(10.))
        .child(button)
        .into_any_element()
}

fn earlier_label(day: NaiveDate) -> String {
    format!("↑ Show earlier · {}", day.format("%A %-d %B"))
}

/// The key `row`'s toggle passes for the next earlier day.
pub const EARLIER: &str = "earlier-day";

/// How a finished chapter closes.
pub(super) fn ended(text: &str, frame: &Frame) -> AnyElement {
    div()
        .w(frame.measure)
        .mt(px(18.))
        .text_center()
        .text_size(px(12.5))
        .text_color(frame.palette.muted)
        .child(text.to_string())
        .into_any_element()
}

pub(super) fn writing(role: Role, frame: &Frame) -> AnyElement {
    let p = frame.palette;
    h_flex()
        .w(frame.measure)
        .mt(px(22.))
        .gap(px(10.))
        .items_center()
        .text_size(px(13.))
        .text_color(p.muted)
        .child(writing_dots("writing-dots", p.muted))
        .child(format!("The {} is writing", role.name()))
        .into_any_element()
}

/// How long the brightness takes to pass along the dots and come round again.
const WAVE: Duration = Duration::from_millis(1200);

/// The most frames a second the dots ask for. Each frame draws the window's view again, so
/// they ask for no more than a gentle wave needs.
const WAVE_FPS: f32 = 24.;

/// Three dots in `color` that brighten in turn while a session writes, on the app's shared
/// animation clock, so every set of them moves together. With reduced motion asked for,
/// they stay still.
pub fn writing_dots(id: &'static str, color: Hsla) -> impl IntoElement {
    let animation = Animation::new(WAVE).repeat_synced().with_max_fps(WAVE_FPS);
    h_flex()
        .gap(px(4.))
        .with_animation(id, animation, move |row, delta| {
            row.children((0..3).map(|index| {
                div()
                    .size(px(5.))
                    .rounded_full()
                    .bg(color)
                    .opacity(model::wave(delta, index, 3))
            }))
        })
}

#[cfg(test)]
mod tests {
    use chrono::NaiveDate;

    use super::earlier_label;

    #[test]
    fn earlier_day_line_names_its_action_and_date() {
        let day = NaiveDate::from_ymd_opt(2026, 12, 5).unwrap();
        assert_eq!(earlier_label(day), "↑ Show earlier · Saturday 5 December");
    }
}
