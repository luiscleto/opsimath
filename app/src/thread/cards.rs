//! The thread's cards: the next step after a chapter's end, and the results card of an
//! examiner's run with its appeals.

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::controls;
use crate::model::{Appeal, Next, Outcome, Results};
use crate::theme::SANS;

use super::prose::{Voice, prose};
use super::{Card, Frame, OnAppeal, OnClick};

/// The unmistakable card shown in the thread when an exam is open and the learner is
/// outside its room.
pub fn exam_card(
    status: &str,
    label: &str,
    blocked: bool,
    focus: Option<&FocusHandle>,
    on_enter: OnClick,
    frame: &Frame,
) -> AnyElement {
    let p = frame.palette;
    let button = controls::primary_button_on("enter-exam-card", label, false, p.raised, p)
        .px(px(16.))
        .py(px(10.))
        .text_size(px(14.))
        .line_height(px(16.))
        .when_some(focus, |el, focus| controls::with_focus(el, focus, false))
        .on_click(on_enter);
    let content = v_flex()
        .flex_1()
        .min_w_0()
        .pl(px(16.))
        .pr(px(24.))
        .py(px(22.))
        .gap(px(10.))
        .child(
            h_flex()
                .gap(px(8.))
                .items_center()
                .text_size(px(13.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.accent)
                .child(div().size(px(7.)).rounded_full().bg(p.accent))
                .child("Exam in progress"),
        )
        .child(
            div()
                .text_size(px(18.))
                .line_height(relative(1.35))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.ink)
                .child(status.to_string()),
        )
        .when(blocked, |el| {
            el.child(
                div()
                    .text_size(px(13.5))
                    .line_height(relative(1.4))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(p.accent)
                    .child("The examiner is also waiting on a prompt in its own terminal."),
            )
        })
        .child(
            div()
                .text_size(px(13.5))
                .line_height(relative(1.45))
                .text_color(p.muted)
                .child("No hints, and feedback at the end. Nothing you write in the box below goes to the examiner."),
        )
        .child(h_flex().mt(px(6.)).child(button));
    let card = raised_card(frame).mt(px(28.)).child(
        h_flex()
            .w_full()
            .items_stretch()
            .child(
                div()
                    .w(px(3.))
                    .flex_none()
                    .my(px(20.))
                    .ml(px(20.))
                    .rounded_full()
                    .bg(p.accent),
            )
            .child(content),
    );
    h_flex()
        .w_full()
        .justify_center()
        .child(card)
        .into_any_element()
}

/// The step to take next, one compact row under a chapter's end line: title and detail on
/// the left, one filled Start button on the right.
pub(super) fn next_row(next: &Next, actions: Card, frame: &Frame) -> AnyElement {
    let Card {
        starting, on_start, ..
    } = actions;
    let p = frame.palette;
    let button = controls::primary_button_on(
        "start-next",
        if starting {
            "Starting…"
        } else if next.step.state == crate::model::StepState::Now {
            "Continue"
        } else {
            "Start"
        },
        starting,
        p.raised,
        p,
    )
    .px(px(16.))
    .py(px(10.))
    .text_size(px(14.))
    .line_height(px(16.))
    .when(!starting, |el| el.on_click(on_start));
    v_flex()
        .w(frame.measure)
        .mt(px(12.))
        .font_family(SANS)
        .child(
            h_flex()
                .gap(px(14.))
                .items_center()
                .justify_between()
                .px(px(16.))
                .py(px(12.))
                .rounded(px(10.))
                .border_1()
                .border_color(p.rule)
                .bg(p.raised)
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .mb(px(2.))
                                .text_size(px(12.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(p.muted)
                                .child(if next.beyond { BEYOND } else { "Next" }),
                        )
                        .child(
                            div()
                                .text_size(px(15.))
                                .line_height(relative(1.3))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(p.ink)
                                .child(next.step.title.clone()),
                        )
                        .child(
                            div()
                                .mt(px(2.))
                                .min_w_0()
                                .truncate()
                                .text_size(px(13.))
                                .text_color(p.muted)
                                .child(next.step.detail.clone()),
                        ),
                )
                .child(button),
        )
        .into_any_element()
}

const BEYOND: &str = "Done for today. If you have more time:";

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

/// What the examiner's run graded: each lesson, passed or not, its level now and when it
/// opens next; a result that did not pass with its reason and the appeal.
pub(super) fn results_card(results: &Results, on_appeal: &OnAppeal, frame: &Frame) -> AnyElement {
    let p = frame.palette;
    let last = results.outcomes.len().saturating_sub(1);
    let outcomes = results.outcomes.iter().enumerate().map(|(index, outcome)| {
        let id = results.reason_id(index);
        result_row(&id, outcome, index == last, on_appeal, frame)
    });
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
        .child(v_flex().px(px(22.)).pb(px(14.)).children(outcomes))
        .into_any_element()
}

fn result_row(id: &str, outcome: &Outcome, last: bool, on_appeal: &OnAppeal, frame: &Frame) -> Div {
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
                .child(prose(id, reason.clone(), Voice::reason(frame), frame))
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
                        controls::quiet_button(
                            SharedString::from(format!("{id}-appeal")),
                            "Appeal this result",
                            p,
                        )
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
                .when_some(outcome.level.clone(), |el, level| {
                    el.child(
                        div()
                            .mt(px(6.))
                            .text_size(px(14.))
                            .line_height(relative(1.4))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(p.ink)
                            .child(level),
                    )
                })
                .when_some(outcome.then.clone(), |el, then| el.child(note(then)))
                .children(appeal),
        )
}
