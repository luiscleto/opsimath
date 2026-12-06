//! What sessions and the learner said, as rows: a session's prose, code and files, the
//! learner's words with their files, and a nudge the learner sent.

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::files;

use crate::markdown::{Block, message_blocks};
use crate::model;
use crate::theme::SANS;
use crate::views::{Message, Time};

use super::Frame;
use super::asides::hint;
use super::figures::{Figure, figure};
use super::formulas::formula_row;
use super::prose::{Voice, prose, typed};

fn who(name: &str, ts: Time, frame: &Frame) -> Div {
    let p = frame.palette;
    h_flex()
        .gap(px(8.))
        .items_baseline()
        .font_family(SANS)
        .text_size(px(13.))
        .line_height(px(13.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(p.ink2)
        .child(name.to_string())
        .child(
            div()
                .text_size(px(12.5))
                .font_weight(FontWeight::NORMAL)
                .text_color(p.muted)
                .child(model::clock_words(ts, frame.now)),
        )
}

pub(super) fn session(message: &Message, quiet_question: bool, frame: &Frame) -> AnyElement {
    let p = frame.palette;
    let open = message.is_open_question() && !quiet_question;
    let mut header = who(message.role.label(), message.ts, frame);
    if open {
        header = header.child(
            h_flex()
                .ml(px(6.))
                .gap(px(7.))
                .items_center()
                .text_size(px(12.))
                .text_color(p.accent)
                .child(div().size(px(7.)).rounded_full().bg(p.accent))
                .child("Waiting for your answer"),
        );
    }
    let show_header = !frame.continues || open;
    let mut column = v_flex().w(frame.measure).items_center();
    let mut text = v_flex()
        .w(frame.measure)
        .when(show_header, |el| el.child(header.mb(px(9.))));
    let widths = files::Widths {
        measure: frame.measure,
        widest: frame.wide,
    };
    for (index, block) in message_blocks(message).into_iter().enumerate() {
        let id = format!("{}-{index}", message.id);
        match block {
            Block::Prose(prose_text) => {
                text = text.child(prose(&id, prose_text, Voice::session(frame), frame));
            }
            Block::Hint(words) => {
                text = text.child(hint(
                    &id,
                    &words,
                    Voice::session(frame),
                    Figure::thread(frame),
                    frame,
                ));
            }
            Block::Code(parts) => {
                column = column.child(std::mem::replace(&mut text, v_flex().w(frame.measure)));
                column = column.child(figure(&id, &parts, frame));
            }
            Block::Math(formula) => {
                column = column.child(std::mem::replace(&mut text, v_flex().w(frame.measure)));
                column = column.child(formula_row(&id, &formula, frame));
            }
            Block::File { index, caption } => {
                let (Some(shelf), Some(file)) = (&frame.files, message.attachments.get(index))
                else {
                    continue;
                };
                column = column.child(std::mem::replace(&mut text, v_flex().w(frame.measure)));
                column = column.child(files::session_file(
                    &message.id,
                    index,
                    file,
                    caption,
                    p.muted,
                    widths,
                    shelf,
                ));
            }
        }
    }
    column = column.child(text);
    let column = if open {
        column
            .border_l(px(3.))
            .border_color(p.accent)
            .pl(px(18.))
            .py(px(2.))
            .ml(px(-21.))
            .mt(px(22.))
    } else {
        column.mt(px(if show_header { 20. } else { 12. }))
    };
    column.into_any_element()
}

pub(super) fn learner(message: &Message, quiet_note: bool, frame: &Frame) -> AnyElement {
    let p = frame.palette;
    let note = if quiet_note {
        None
    } else {
        match message.delivered {
            Some(false) => Some(format!(
                "Not delivered: {}",
                message.reason.as_deref().unwrap_or(crate::model::NO_REASON)
            )),
            None => Some("Could not confirm that it arrived.".to_string()),
            Some(true) => None,
        }
    };
    v_flex()
        .w(frame.measure)
        .pl(px(88.))
        .mt(px(14.))
        .child(
            div()
                .w_full()
                .px(px(16.))
                .py(px(13.))
                .rounded(px(12.))
                .bg(p.sunk)
                .when(message.delivered == Some(false), |el| el.opacity(0.7))
                .when(message.has_words(), |el| {
                    el.child(typed(
                        &message.id,
                        message.text.clone(),
                        Voice::learner(frame),
                        frame,
                    ))
                })
                .when(
                    !message.has_words() && message.attachments.is_empty(),
                    |el| el.child(div().h(px(4.))),
                )
                .children(frame.files.as_ref().and_then(|shelf| {
                    files::attachments(&message.id, &message.attachments, shelf, p)
                })),
        )
        .when_some(note, |el, note| {
            el.child(
                div()
                    .mt(px(6.))
                    .text_size(px(12.5))
                    .text_color(p.muted)
                    .child(note),
            )
        })
        .into_any_element()
}

/// What the learner sent, on its way: their words, quieter, and the names of its files.
pub(super) fn on_the_way(text: &str, files: &[String], frame: &Frame) -> AnyElement {
    let p = frame.palette;
    let note = match files.len() {
        0 => "Sending…".to_string(),
        _ => format!("Sending… with {}", files.join(", ")),
    };
    v_flex()
        .w(frame.measure)
        .pl(px(88.))
        .mt(px(14.))
        .child(
            div()
                .w_full()
                .px(px(16.))
                .py(px(13.))
                .rounded(px(12.))
                .bg(p.sunk)
                .opacity(0.7)
                .when(!text.is_empty(), |el| {
                    el.child(typed(
                        "on-the-way",
                        text.to_string(),
                        Voice::learner(frame),
                        frame,
                    ))
                })
                .when(text.is_empty(), |el| el.child(div().h(px(4.)))),
        )
        .child(
            div()
                .mt(px(6.))
                .text_size(px(12.5))
                .text_color(p.muted)
                .child(note),
        )
        .into_any_element()
}

pub(super) fn poke(message: &Message, frame: &Frame) -> AnyElement {
    let missed = if message.delivered == Some(false) {
        " · not delivered"
    } else {
        ""
    };
    div()
        .w(frame.measure)
        .mt(px(16.))
        .text_center()
        .text_size(px(12.5))
        .text_color(frame.palette.muted)
        .child(format!(
            "You asked the {} how it is going · {}{missed}",
            message.role.name(),
            model::clock_words(message.ts, frame.now)
        ))
        .into_any_element()
}
