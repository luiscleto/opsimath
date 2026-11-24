//! The thread's chapter rows: the box's chapter under its rule, folded and struck
//! chapters, the date lines of earlier days, a chapter's end line, and the writing row.

use chrono::{Local, NaiveDate};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::model::Head;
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
    h_flex()
        .id(SharedString::from(format!("chapter-{}", head.key)))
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
        .cursor_pointer()
        .when(head.open, |el| el.bg(p.selected).border_color(p.rule2))
        .hover(|el| el.bg(p.hover).border_color(p.rule2))
        .active(|el| el.bg(p.selected))
        .on_click(move |_, window, cx| on_toggle(&key, window, cx))
        .child(
            div()
                .w(px(10.))
                .flex_none()
                .text_size(px(11.))
                .text_color(p.muted)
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
                .child(
                    div()
                        .flex_none()
                        .text_color(p.muted)
                        .child(format!("· {}", head.who())),
                )
                .when_some(head.continues(), |el, continues| {
                    el.child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_color(p.muted)
                            .child(format!("· {continues}")),
                    )
                }),
        )
        .child(
            div()
                .flex_none()
                .text_size(px(12.5))
                .text_color(p.muted)
                .child(count),
        )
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
    h_flex()
        .w(frame.measure)
        .mt(px(12.))
        .gap(px(8.))
        .items_center()
        .text_size(px(12.5))
        .text_color(p.muted)
        .child(format!(
            "A {} session {when} was struck from the record.",
            head.role.name()
        ))
        .child(
            div()
                .id(SharedString::from(format!("struck-{}", head.key)))
                .px(px(6.))
                .py(px(2.))
                .rounded(px(5.))
                .text_color(p.accent)
                .cursor_pointer()
                .hover(|el| el.bg(p.hover))
                .active(|el| el.bg(p.selected))
                .on_click(move |_, window, cx| on_toggle(&key, window, cx))
                .child(if head.open { "Hide" } else { "Show" }),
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

/// The next earlier day, which shows when the learner reaches it or clicks it.
pub(super) fn earlier(day: NaiveDate, frame: &Frame, on_toggle: &OnKey) -> AnyElement {
    let p = frame.palette;
    let on_toggle = on_toggle.clone();
    h_flex()
        .w(frame.measure)
        .justify_center()
        .mt(px(10.))
        .child(
            div()
                .id("earlier-day")
                .px(px(10.))
                .py(px(5.))
                .rounded(px(6.))
                .text_size(px(12.5))
                .text_color(p.muted)
                .cursor_pointer()
                .hover(|el| el.bg(p.hover).text_color(p.ink))
                .active(|el| el.bg(p.selected))
                .on_click(move |_, window, cx| on_toggle(EARLIER, window, cx))
                .child(format!("↑ {}", day.format("%A %-d %B"))),
        )
        .into_any_element()
}

/// The key `row`'s toggle passes for the next earlier day.
pub const EARLIER: &str = "earlier-day";

/// How a finished chapter that graded nothing closes.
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
    let dot = |opacity: f32| {
        div()
            .size(px(5.))
            .rounded_full()
            .bg(p.muted)
            .opacity(opacity)
    };
    h_flex()
        .w(frame.measure)
        .mt(px(22.))
        .gap(px(10.))
        .items_center()
        .text_size(px(13.))
        .text_color(p.muted)
        .child(
            h_flex()
                .gap(px(4.))
                .child(dot(0.45))
                .child(dot(0.7))
                .child(dot(0.95)),
        )
        .child(format!("The {} is writing", role.name()))
        .into_any_element()
}
