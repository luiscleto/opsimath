//! The thread's cards: the next step after a chapter's end, and the results card of an
//! examiner's run with its appeals.

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::model::{Appeal, DayStep, Next, Outcome, Results};
use crate::theme::{Palette, SANS};

use super::prose::{Voice, prose};
use super::{Card, Frame, OnAppeal, OnClick};

/// The step to take next, one compact row under a chapter's end line: its Start button
/// and the step.
pub(super) fn next_row(next: &Next, actions: Card, frame: &Frame) -> AnyElement {
    let Card {
        starting,
        error,
        on_start,
        ..
    } = actions;
    let p = frame.palette;
    let (label, words) = start_words(&next.step);
    let words = if next.beyond {
        format!("{BEYOND} {words}")
    } else {
        words
    };
    v_flex()
        .w(frame.measure)
        .mt(px(12.))
        .font_family(SANS)
        .child(
            h_flex()
                .gap(px(12.))
                .items_center()
                .px(px(14.))
                .py(px(10.))
                .rounded(px(10.))
                .border_1()
                .border_color(p.rule)
                .bg(p.raised)
                .child(
                    div()
                        .id("start-next")
                        .flex_none()
                        .px(px(14.))
                        .py(px(8.))
                        .rounded(px(8.))
                        .bg(p.ink)
                        .text_color(p.paper)
                        .text_size(px(13.5))
                        .line_height(px(16.))
                        .font_weight(FontWeight::MEDIUM)
                        .when(!starting, |el| el.cursor_pointer().on_click(on_start))
                        .when(starting, |el| el.opacity(0.6))
                        .child(if starting {
                            "Starting…".to_string()
                        } else {
                            label
                        }),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(px(13.5))
                        .text_color(p.ink2)
                        .child(words),
                ),
        )
        .when_some(error, |el, error| el.child(start_error(error, p)))
        .into_any_element()
}

const BEYOND: &str = "Done for today. If you have more time:";

fn start_error(error: &str, p: Palette) -> Div {
    div()
        .mt(px(10.))
        .text_size(px(13.))
        .text_color(p.ink2)
        .child(format!("Could not start it: {error}"))
}

/// A card of the tool's own in the thread: raised, ruled and shadowed.
fn raised_card(frame: &Frame) -> Div {
    let p = frame.palette;
    v_flex()
        .w(frame.measure)
        .mt(px(16.))
        .rounded(px(14.))
        .border_1()
        .border_color(p.rule)
        .bg(p.raised)
        .shadow(vec![BoxShadow {
            color: p.shadow,
            offset: point(px(0.), px(8.)),
            blur_radius: px(24.),
            spread_radius: px(0.),
            inset: false,
        }])
        .font_family(SANS)
}

fn start_button(label: String, starting: bool, on_start: OnClick, p: Palette) -> Stateful<Div> {
    div()
        .id("start-next")
        .flex_none()
        .px(px(18.))
        .py(px(12.))
        .rounded(px(9.))
        .bg(p.ink)
        .text_color(p.paper)
        .text_size(px(15.))
        .line_height(px(18.))
        .font_weight(FontWeight::MEDIUM)
        .when(!starting, |el| el.cursor_pointer().on_click(on_start))
        .when(starting, |el| el.opacity(0.6))
        .child(if starting {
            "Starting…".to_string()
        } else {
            label
        })
}

/// A plain bordered button, such as "Appeal this result".
pub fn quiet_button(id: impl Into<ElementId>, label: &str, p: Palette) -> Stateful<Div> {
    div()
        .id(id)
        .flex_none()
        .px(px(12.))
        .py(px(8.))
        .rounded(px(7.))
        .border_1()
        .border_color(p.rule2)
        .bg(p.raised)
        .text_size(px(13.))
        .line_height(px(13.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(p.ink)
        .cursor_pointer()
        .hover(|el| el.bg(p.hover))
        .active(|el| el.bg(p.selected))
        .child(label.to_string())
}

/// What the examiner's run graded: each lesson, passed or not, its level now and when it
/// opens next; a result that did not pass with its reason and the appeal; then the next
/// step and its Start button.
pub(super) fn results_card(results: &Results, actions: Card, frame: &Frame) -> AnyElement {
    let Card {
        starting,
        error,
        on_start,
        on_appeal,
    } = actions;
    let p = frame.palette;
    let last = results.outcomes.len().saturating_sub(1);
    let outcomes = results
        .outcomes
        .iter()
        .enumerate()
        .map(|(index, outcome)| result_row(index, outcome, index == last, &on_appeal, frame));
    let next = match &results.next {
        Some(Next { step: next, beyond }) => {
            let label = if is_lesson(next) {
                "Start lesson"
            } else {
                "Start"
            };
            h_flex()
                .gap(px(14.))
                .items_center()
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .mb(px(3.))
                                .text_size(px(12.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(p.muted)
                                .child(if *beyond { BEYOND } else { "Next" }),
                        )
                        .child(
                            div()
                                .text_size(px(15.5))
                                .line_height(relative(1.3))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(next.title.clone()),
                        )
                        .child(
                            div()
                                .mt(px(2.))
                                .min_w_0()
                                .truncate()
                                .text_size(px(13.))
                                .text_color(p.muted)
                                .child(next.detail.clone()),
                        ),
                )
                .child(start_button(label.to_string(), starting, on_start, p))
        }
        None => h_flex().child(
            div()
                .text_size(px(13.5))
                .text_color(p.muted)
                .child("Nothing more to do today."),
        ),
    };
    raised_card(frame)
        .pt(px(18.))
        .child(
            h_flex()
                .px(px(22.))
                .justify_between()
                .items_baseline()
                .gap(px(12.))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(px(16.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.ink)
                        .child(results.title.clone()),
                )
                .child(
                    div()
                        .flex_none()
                        .text_size(px(13.))
                        .text_color(p.muted)
                        .child("graded by the examiner"),
                ),
        )
        .child(v_flex().px(px(22.)).pb(px(8.)).children(outcomes))
        .when(results.latest, |el| {
            el.child(
                v_flex()
                    .mt(px(-2.))
                    .px(px(22.))
                    .py(px(14.))
                    .border_t_1()
                    .border_color(p.rule)
                    .bg(p.column)
                    .rounded_b(px(14.))
                    .child(next)
                    .when_some(error, |el, error| el.child(start_error(error, p))),
            )
        })
        .into_any_element()
}

fn result_row(
    index: usize,
    outcome: &Outcome,
    last: bool,
    on_appeal: &OnAppeal,
    frame: &Frame,
) -> Div {
    let p = frame.palette;
    let mark = if outcome.passed {
        div()
            .size(px(22.))
            .flex_none()
            .rounded_full()
            .bg(p.pass)
            .text_color(p.raised)
            .flex()
            .items_center()
            .justify_center()
            .text_size(px(12.))
            .font_weight(FontWeight::SEMIBOLD)
            .child("✓")
    } else {
        div()
            .size(px(22.))
            .flex_none()
            .rounded_full()
            .border(px(1.5))
            .border_color(p.ink2)
            .text_color(p.ink2)
            .flex()
            .items_center()
            .justify_center()
            .text_size(px(12.))
            .font_weight(FontWeight::SEMIBOLD)
            .child("–")
    };
    let heading = v_flex()
        .child(
            div()
                .text_size(px(15.5))
                .line_height(relative(1.3))
                .font_weight(FontWeight::SEMIBOLD)
                .child(outcome.title.clone()),
        )
        .child(
            h_flex()
                .min_w_0()
                .mt(px(2.))
                .gap(px(5.))
                .text_size(px(13.5))
                .line_height(relative(1.4))
                .child(
                    div()
                        .flex_none()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(p.ink2)
                        .child(match (outcome.passed, outcome.set_aside) {
                            (true, _) => "Passed",
                            (false, true) => "Set aside",
                            (false, false) => "Did not pass",
                        }),
                )
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_color(p.muted)
                        .child(format!("· {}", outcome.detail)),
                ),
        );
    let reason = match (&outcome.reason, outcome.passed) {
        (Some(reason), _) => Some(
            div()
                .mt(px(7.))
                .child(prose(
                    &format!("result-{index}"),
                    reason.clone(),
                    Voice::reason(frame),
                    frame,
                ))
                .into_any_element(),
        ),
        (None, false) if !outcome.set_aside => Some(
            div()
                .mt(px(5.))
                .text_size(px(13.5))
                .line_height(relative(1.45))
                .text_color(p.ink2)
                .child("The examiner's feedback above says why.")
                .into_any_element(),
        ),
        (None, _) => None,
    };
    let note = |text: String| {
        div()
            .mt(px(5.))
            .text_size(px(13.5))
            .line_height(relative(1.45))
            .text_color(p.muted)
            .child(text)
    };
    let appeal = match &outcome.appeal {
        Appeal::None => None,
        Appeal::Open { draft } => {
            let draft = draft.clone();
            let on_appeal = on_appeal.clone();
            Some(
                h_flex()
                    .mt(px(10.))
                    .gap(px(14.))
                    .items_center()
                    .justify_between()
                    .text_size(px(13.5))
                    .line_height(relative(1.4))
                    .text_color(p.ink2)
                    .child(div().flex_1().min_w_0().child(
                        "Think this grade is wrong? Appeal it and the dean will rule on it.",
                    ))
                    .child(
                        quiet_button(("appeal", index), "Appeal this result", p)
                            .on_click(move |_, window, cx| on_appeal(&draft, window, cx)),
                    )
                    .into_any_element(),
            )
        }
        Appeal::Filed { status, reason } => Some(
            v_flex()
                .mt(px(8.))
                .text_size(px(13.5))
                .line_height(relative(1.45))
                .text_color(p.ink2)
                .child(status.clone())
                .when_some(reason.clone(), |el, reason| {
                    el.child(
                        div()
                            .text_color(p.muted)
                            .child(format!("The dean: {reason}")),
                    )
                })
                .into_any_element(),
        ),
    };
    h_flex()
        .items_start()
        .gap(px(12.))
        .py(px(13.))
        .when(!last, |el| el.border_b_1().border_color(p.rule))
        .when(last, |el| el.pb(px(6.)))
        .child(mark)
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .child(heading)
                .children(reason)
                .when(!outcome.standing.is_empty(), |el| {
                    el.child(note(outcome.standing.clone()))
                })
                .children(appeal),
        )
}

/// A step a tutor starts.
fn is_lesson(next: &DayStep) -> bool {
    next.start
        .as_ref()
        .and_then(|args| args.first())
        .is_some_and(|role| role == "tutor")
}

/// The Start button's words and the line beside it. A lesson's title is too long for a
/// button, so it moves beside it.
fn start_words(next: &DayStep) -> (String, String) {
    if is_lesson(next) {
        (
            "Start lesson".to_string(),
            format!("{} · {}", next.title, next.detail),
        )
    } else {
        (
            format!("Start {}", lower_first(&next.title)),
            next.detail.clone(),
        )
    }
}

fn lower_first(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) if chars.clone().next().is_some_and(char::is_lowercase) => {
            first.to_lowercase().chain(chars).collect()
        }
        Some(first) => std::iter::once(first).chain(chars).collect(),
        None => String::new(),
    }
}
