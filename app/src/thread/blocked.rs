//! The notice of a session blocked on a prompt in its own terminal, with the button that
//! shows that terminal, wherever it shows.

use std::collections::HashMap;
use std::rc::Rc;

use chrono::Local;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::controls;
use crate::markdown::Part;
use crate::model::{Blocked, Terminal};
use crate::subjects::OnKey;
use crate::theme::{Palette, SANS};

use super::Frame;
use super::figures::{Figure, code_figure};

/// What came of showing each blocked session's terminal, by session id, and the button
/// that shows it.
#[derive(Clone)]
pub struct Terminals {
    pub states: Rc<HashMap<String, Terminal>>,
    pub on_show: OnKey,
    /// The theme is dark, for the code of a command to run.
    pub dark: bool,
}

impl Terminals {
    /// The notice where no thread frame is at hand, as in the day's steps, `width` wide.
    pub fn note(&self, blocked: &Blocked, width: Pixels, p: Palette) -> Div {
        let frame = Frame {
            palette: p,
            dark: self.dark,
            measure: width,
            wide: width,
            now: Local::now(),
            continues: false,
            files: None,
        };
        blocked_note(blocked, self, NoteLook::paper(&frame), &frame)
    }
}

/// How a blocked session's notice looks on its ground.
#[derive(Clone, Copy)]
pub struct NoteLook {
    pub ink: Hsla,
    pub muted: Hsla,
    pub accent: Hsla,
    pub accent_soft: Hsla,
    pub figure: Figure,
}

impl NoteLook {
    /// On the paper of the thread, the home page and the day column.
    pub fn paper(frame: &Frame) -> NoteLook {
        let p = frame.palette;
        NoteLook {
            ink: p.ink,
            muted: p.ink2,
            accent: p.accent,
            accent_soft: p.accent_soft,
            figure: Figure::thread(frame),
        }
    }
}

/// The focus handle of a blocked session's "Show its terminal" button in the thread.
pub fn blocked_focus(session_id: &str, window: &mut Window, cx: &mut App) -> FocusHandle {
    window
        .use_keyed_state(
            SharedString::from(format!("blocked-terminal-focus-{session_id}")),
            cx,
            |_, cx| controls::tab_handle(cx),
        )
        .read(cx)
        .clone()
}

/// A session waiting on a prompt in its own terminal: what that means and what to do,
/// "Show its terminal", and what came of it. It takes the accent, as a question waiting
/// for the learner does.
pub fn blocked_note(
    blocked: &Blocked,
    terminals: &Terminals,
    look: NoteLook,
    frame: &Frame,
) -> Div {
    blocked_note_with_focus(blocked, terminals, None, look, frame)
}

fn blocked_note_with_focus(
    blocked: &Blocked,
    terminals: &Terminals,
    focus: Option<&FocusHandle>,
    look: NoteLook,
    frame: &Frame,
) -> Div {
    let id = blocked.id.clone();
    let state = terminals.states.get(&blocked.id);
    let asking = state == Some(&Terminal::Asking);
    let on_show = terminals.on_show.clone();
    let button_palette = Palette::for_ground(look.ink.l > 0.5);
    let label = if asking {
        "Showing its terminal…"
    } else {
        "Show its terminal"
    };
    let button = controls::primary_button(
        SharedString::from(format!("show-terminal-{}", blocked.id)),
        label,
        asking,
        button_palette,
    )
    .px(px(14.))
    .py(px(8.))
    .when_some(focus, |el, focus| el.track_focus(focus))
    .when(!asking, |el| {
        el.on_click(move |_, window, cx| {
            cx.stop_propagation();
            on_show(&id, window, cx)
        })
    });
    let said = |text: String| {
        div()
            .text_size(px(13.5))
            .line_height(relative(1.45))
            .text_color(look.ink)
            .child(text)
    };
    let outcome = match state {
        None | Some(Terminal::Asking) | Some(Terminal::Open(_)) => None,
        Some(Terminal::Shown) => Some(said(
            "Its terminal is in front now. Answer the prompt there.".into(),
        )),
        Some(Terminal::Opened) => Some(said(
            "A terminal opened on it. Answer the prompt there.".into(),
        )),
        Some(Terminal::Failed(reason)) => {
            Some(said(format!("Its terminal could not be shown: {reason}.")))
        }
        Some(Terminal::Command(command)) => Some(
            v_flex()
                .gap(px(8.))
                .child(said(
                    "The app cannot open a terminal here. Run this in one, then answer the \
                     prompt there:"
                        .into(),
                ))
                .child(code_figure(
                    &format!("attach-{}", blocked.id),
                    &[Part {
                        label: "bash".into(),
                        code: command.clone(),
                    }],
                    inside_note(look.figure),
                    frame,
                )),
        ),
    };
    v_flex()
        .w_full()
        .gap(px(8.))
        .pl(px(NOTE_INSET - 3.))
        .pr(px(16.))
        .py(px(12.))
        .rounded_r(px(10.))
        .border_l(px(3.))
        .border_color(look.accent)
        .bg(look.accent_soft)
        .font_family(SANS)
        .child(
            h_flex()
                .gap(px(7.))
                .items_center()
                .text_size(px(12.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(look.accent)
                .child(div().size(px(7.)).rounded_full().bg(look.accent))
                .child("Needs you in its terminal"),
        )
        .child(
            div()
                .text_size(px(14.5))
                .line_height(relative(1.5))
                .text_color(look.muted)
                .child(blocked.words()),
        )
        .child(h_flex().child(button))
        .children(outcome)
}

/// A figure set within the notice's rule and inset.
fn inside_note(figure: Figure) -> Figure {
    let width = figure.narrowest - px(NOTE_INSET);
    Figure {
        narrowest: width,
        widest: width,
        ..figure
    }
}

/// The notice's rule and the space after it.
const NOTE_INSET: f32 = 16.;

/// The notice in one accent line, where a full one shows elsewhere in the view.
pub fn blocked_mark(text: String, accent: Hsla) -> Div {
    h_flex()
        .gap(px(7.))
        .items_center()
        .text_size(px(12.5))
        .line_height(px(16.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(accent)
        .child(div().flex_none().size(px(7.)).rounded_full().bg(accent))
        .child(text)
}

/// A session other than the box's, blocked, under its folded chapter.
pub(super) fn blocked_line(blocked: &Blocked, frame: &Frame) -> AnyElement {
    let text = format!("The {} needs you in its terminal", blocked.role.name());
    div()
        .w(frame.measure)
        .mt(px(6.))
        .child(blocked_mark(text, frame.palette.accent))
        .into_any_element()
}

/// The notice as a row of the thread, after the chapter of the session it is about.
pub fn blocked_row(
    blocked: &Blocked,
    terminals: &Terminals,
    focus: &FocusHandle,
    frame: &Frame,
) -> AnyElement {
    h_flex()
        .w_full()
        .justify_center()
        .child(
            div()
                .w(frame.measure)
                .mt(px(18.))
                .child(blocked_note_with_focus(
                    blocked,
                    terminals,
                    Some(focus),
                    NoteLook::paper(frame),
                    frame,
                )),
        )
        .into_any_element()
}
