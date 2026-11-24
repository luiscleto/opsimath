//! Draws the thread's rows: chapter heads, what sessions said, the learner's words, code
//! figures, the quiet working row, the next step after a chapter's end and the results
//! card; and the notice of a session waiting on its own terminal, wherever it shows.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use chrono::{DateTime, Local, NaiveDate};
use gpui_kit::base::text::CodeBlock;
use gpui_kit::base::{TextView, TextViewStyle};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::files::{self, Shelf};
use gpui_kit::component::tooltip::Tooltip;

use crate::model::{self, Appeal, Blocked, DayStep, Head, Next, Outcome, Results, Row, Terminal};
use crate::subjects::OnKey;
use crate::syntax::{self, Token};
use crate::theme::{MONO, Palette, SANS, SERIF, Syntax};
use crate::views::{Kind, Message, Role, Time};

/// The prose column, about 70 characters, and how far a code figure may run.
pub const MEASURE: f32 = 640.;
pub const WIDE: f32 = 940.;

/// What a row needs besides itself.
#[derive(Clone)]
pub struct Frame {
    pub palette: Palette,
    pub dark: bool,
    pub measure: Pixels,
    pub wide: Pixels,
    pub now: DateTime<Local>,
    /// The row before this one starts no new speaker block.
    pub continues: bool,
    /// Where a message's files are, and how to open them; none where none show.
    pub files: Option<Shelf>,
}

pub type OnClick = Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;
/// Puts an appeal's first words in the box.
pub type OnAppeal = Rc<dyn Fn(&str, &mut Window, &mut App) + 'static>;

/// What a card with a Start button needs beside its row.
pub struct Card<'a> {
    pub starting: bool,
    pub error: Option<&'a str>,
    pub on_start: OnClick,
    pub on_appeal: OnAppeal,
}

/// Draws one row. `on_toggle` opens or folds a chapter by its key.
pub fn row(row: &Row, frame: &Frame, card: Option<Card>, on_toggle: &OnKey) -> AnyElement {
    let body = match (row, card) {
        (Row::Message(message), _) if message.kind == Kind::Poke => poke(message, frame),
        (Row::Message(message), _) if message.kind.by_learner() => learner(message, frame),
        (Row::Message(message), _) => session(message, frame),
        (Row::Date(day), _) => date_line(*day, frame),
        (Row::Earlier(day), _) => earlier(*day, frame, on_toggle),
        (Row::Chapter(head), _) if head.current => divider(head, frame),
        (Row::Chapter(head), _) => folded(head, frame, on_toggle),
        (Row::Struck(head), _) => struck(head, frame, on_toggle),
        (Row::Ended(text), _) => ended(text, frame),
        (Row::Writing(role), _) => writing(*role, frame),
        (Row::Next(next), Some(card)) => next_row(next, card, frame),
        (Row::Results(results), Some(card)) => results_card(results, card, frame),
        (Row::Next(_) | Row::Results(_), None) => div().into_any_element(),
        // The window draws it, with what showing its terminal came to.
        (
            Row::Blocked {
                blocked,
                full: false,
            },
            _,
        ) => blocked_line(blocked, frame),
        (Row::Blocked { full: true, .. }, _) => div().into_any_element(),
    };
    let dim = matches!(row, Row::Message(message) if message.struck);
    h_flex()
        .w_full()
        .justify_center()
        .when(dim, |el| el.opacity(0.55))
        .child(body)
        .into_any_element()
}

pub fn clock(ts: Time, now: DateTime<Local>) -> String {
    let local = ts.with_timezone(&Local);
    if local.date_naive() == now.date_naive() {
        local.format("%H:%M").to_string()
    } else {
        local.format("%a %-d %b, %H:%M").to_string()
    }
}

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
                .child(clock(ts, frame.now)),
        )
}

fn session(message: &Message, frame: &Frame) -> AnyElement {
    let p = frame.palette;
    let open = message.is_open_question();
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
    for (index, block) in blocks(&message.text).into_iter().enumerate() {
        let id = format!("{}-{index}", message.id);
        match block {
            Block::Prose(prose_text) => {
                text = text.child(prose(&id, prose_text, Voice::session(frame), frame));
            }
            Block::Code(parts) => {
                column = column.child(std::mem::replace(&mut text, v_flex().w(frame.measure)));
                column = column.child(figure(&id, &parts, frame));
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

fn learner(message: &Message, frame: &Frame) -> AnyElement {
    let p = frame.palette;
    let note = match message.delivered {
        Some(false) => Some(format!(
            "Not delivered: {}",
            message.reason.as_deref().unwrap_or("opsi gave no reason")
        )),
        None => Some("Could not confirm that it arrived.".to_string()),
        Some(true) => None,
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
                .when(!message.text.trim().is_empty(), |el| {
                    el.child(prose(
                        &message.id,
                        plain_as_markdown(&message.text),
                        Voice::learner(frame),
                        frame,
                    ))
                })
                .when(
                    message.text.trim().is_empty() && message.attachments.is_empty(),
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

fn poke(message: &Message, frame: &Frame) -> AnyElement {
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
            clock(message.ts, frame.now)
        ))
        .into_any_element()
}

/// The head of the chapter the box writes to: a rule with what, who and when on it.
fn divider(head: &Head, frame: &Frame) -> AnyElement {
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
fn folded(head: &Head, frame: &Frame, on_toggle: &OnKey) -> AnyElement {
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
fn struck(head: &Head, frame: &Frame, on_toggle: &OnKey) -> AnyElement {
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
fn date_line(day: NaiveDate, frame: &Frame) -> AnyElement {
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
fn earlier(day: NaiveDate, frame: &Frame, on_toggle: &OnKey) -> AnyElement {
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
fn ended(text: &str, frame: &Frame) -> AnyElement {
    div()
        .w(frame.measure)
        .mt(px(18.))
        .text_center()
        .text_size(px(12.5))
        .text_color(frame.palette.muted)
        .child(text.to_string())
        .into_any_element()
}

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

/// A session waiting on a prompt in its own terminal: what that means and what to do,
/// "Show its terminal", and what came of it. It takes the accent, as a question waiting
/// for the learner does.
pub fn blocked_note(
    blocked: &Blocked,
    terminals: &Terminals,
    look: NoteLook,
    frame: &Frame,
) -> Div {
    let id = blocked.id.clone();
    let state = terminals.states.get(&blocked.id);
    let asking = state == Some(&Terminal::Asking);
    let on_show = terminals.on_show.clone();
    let button = div()
        .id(SharedString::from(format!("show-terminal-{}", blocked.id)))
        .flex_none()
        .px(px(12.))
        .py(px(7.))
        .rounded(px(7.))
        .border_1()
        .border_color(look.accent)
        .text_size(px(13.))
        .line_height(px(15.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(look.accent)
        .map(|el| match asking {
            true => el.opacity(0.6).child("Showing its terminal…"),
            false => el
                .cursor_pointer()
                .hover(|el| el.bg(look.accent_soft))
                .on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    on_show(&id, window, cx)
                })
                .child("Show its terminal"),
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
        .pl(px(NOTE_INSET - 2.))
        .border_l_2()
        .border_color(look.accent)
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
fn blocked_line(blocked: &Blocked, frame: &Frame) -> AnyElement {
    let text = format!("The {} needs you in its terminal", blocked.role.name());
    div()
        .w(frame.measure)
        .mt(px(6.))
        .child(blocked_mark(text, frame.palette.accent))
        .into_any_element()
}

/// The notice as a row of the thread, after the chapter of the session it is about.
pub fn blocked_row(blocked: &Blocked, terminals: &Terminals, frame: &Frame) -> AnyElement {
    h_flex()
        .w_full()
        .justify_center()
        .child(div().w(frame.measure).mt(px(18.)).child(blocked_note(
            blocked,
            terminals,
            NoteLook::paper(frame),
            frame,
        )))
        .into_any_element()
}

fn writing(role: Role, frame: &Frame) -> AnyElement {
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

/// The step to take next, one compact row under a chapter's end line: its Start button
/// and the step.
fn next_row(next: &Next, actions: Card, frame: &Frame) -> AnyElement {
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
fn results_card(results: &Results, actions: Card, frame: &Frame) -> AnyElement {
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

/// How a piece of prose reads: its type, size, ink, and the fill behind its inline code.
#[derive(Clone, Copy)]
pub struct Voice {
    pub family: &'static str,
    pub size: f32,
    pub line: f32,
    pub ink: Hsla,
    pub code: Hsla,
}

impl Voice {
    /// A session: the serif at reading size.
    pub fn session(frame: &Frame) -> Voice {
        Voice {
            family: SERIF,
            size: 17.5,
            line: 1.55,
            ink: frame.palette.ink,
            code: frame.palette.sunk,
        }
    }

    fn learner(frame: &Frame) -> Voice {
        Voice {
            family: SANS,
            size: 15.5,
            line: 1.55,
            ink: frame.palette.ink,
            code: frame.palette.raised,
        }
    }

    fn reason(frame: &Frame) -> Voice {
        Voice {
            size: 16.,
            ..Voice::session(frame)
        }
    }
}

/// Markdown in a voice, selectable, with inline code in the mono face.
pub fn prose(id: &str, text: String, voice: Voice, frame: &Frame) -> AnyElement {
    let p = frame.palette;
    let inline = StyleRefinement::default()
        .bg(voice.code)
        .rounded(px(4.))
        .px(px(5.))
        .font_family(MONO)
        .text_size(rems(0.84))
        .font_features(FontFeatures::disable_ligatures());
    let style = TextViewStyle::default()
        .with_foreground(voice.ink)
        .with_muted_foreground(p.muted)
        .with_link(p.accent)
        .with_selection(p.selection)
        .with_code_background(voice.code)
        .with_border(p.rule)
        .with_inline_code(HighlightStyle::default())
        .with_paragraph_gap(rems(0.7))
        .with_dark(frame.dark);
    div()
        .w_full()
        .font_family(voice.family)
        .text_size(px(voice.size))
        .line_height(relative(voice.line))
        .text_color(voice.ink)
        .child(
            TextView::markdown(SharedString::from(id.to_string()), text)
                .selectable(true)
                .style(style)
                .inline_code_style(inline)
                // Anything a session wrote may hold a link: only a web address is one,
                // with where it leads shown before it is followed.
                .link(|link, _| model::web_link(&link.url).then(|| link.clone()))
                .link_tooltip(|url, window, cx| web_tooltip(url, window, cx))
                .on_link_click(|url, _, _, cx| open_web(url, cx)),
        )
        .into_any_element()
}

/// Opens a web address with the system's browser, and nothing that is not one.
pub fn open_web(url: &str, cx: &mut App) {
    if model::web_link(url) {
        cx.open_url(url);
    }
}

/// Where a link leads, shown while the pointer is over it.
pub fn web_tooltip(url: &str, window: &mut Window, cx: &mut App) -> AnyView {
    Tooltip::new(url.to_string()).build(window, cx)
}

/// One code block of a figure: its info string and its text.
#[derive(Debug, Clone, PartialEq)]
pub struct Part {
    pub label: String,
    pub code: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Block {
    Prose(String),
    /// Code blocks with nothing between them share one figure, such as code and the
    /// compiler's answer to it.
    Code(Vec<Part>),
}

pub fn blocks(body: &str) -> Vec<Block> {
    let mut out: Vec<Block> = Vec::new();
    let mut prose = String::new();
    // The part being read, and its fence: the character and how many of it.
    let mut code: Option<(Part, char, usize)> = None;
    for line in body.lines() {
        let trimmed = line.trim_start();
        match &mut code {
            None => match opening(trimmed) {
                Some((mark, count, label)) => {
                    if !prose.trim().is_empty() {
                        out.push(Block::Prose(prose.trim_matches('\n').to_string()));
                    }
                    prose.clear();
                    let part = Part {
                        label: label.trim().to_string(),
                        code: String::new(),
                    };
                    code = Some((part, mark, count));
                }
                None => {
                    prose.push_str(line);
                    prose.push('\n');
                }
            },
            Some((_, mark, count)) if closes(trimmed, *mark, *count) => {
                if let Some((mut part, _, _)) = code.take() {
                    part.code.pop();
                    match out.last_mut() {
                        Some(Block::Code(parts)) => parts.push(part),
                        _ => out.push(Block::Code(vec![part])),
                    }
                }
            }
            Some((part, _, _)) => {
                part.code.push_str(line);
                part.code.push('\n');
            }
        }
    }
    if let Some((mut part, _, _)) = code {
        part.code.pop();
        out.push(Block::Code(vec![part]));
    }
    if !prose.trim().is_empty() {
        out.push(Block::Prose(prose.trim_matches('\n').to_string()));
    }
    out
}

/// A line that opens a code block: three or more backticks or tildes, then the label.
/// A backtick fence's label holds no backtick, as in CommonMark.
fn opening(line: &str) -> Option<(char, usize, &str)> {
    let mark = line.chars().next().filter(|c| *c == '`' || *c == '~')?;
    let count = line.chars().take_while(|c| *c == mark).count();
    let label = &line[count..];
    (count >= 3 && !(mark == '`' && label.contains('`'))).then_some((mark, count, label))
}

/// A line that closes a block opened with `count` of `mark`: at least as many, and
/// nothing after them; a line such as "```rust" inside the block is code.
fn closes(line: &str, mark: char, count: usize) -> bool {
    let run = line.chars().take_while(|c| *c == mark).count();
    run >= count && line[run..].trim().is_empty()
}

/// A figure's code sizes and colours. The question card in the exam room has its own.
#[derive(Clone, Copy)]
pub struct Figure {
    pub code: Hsla,
    pub output: Hsla,
    pub ink: Hsla,
    pub output_ink: Hsla,
    pub rule: Hsla,
    pub label: Hsla,
    /// From the column's width to how far a figure may run.
    pub narrowest: Pixels,
    pub widest: Pixels,
}

impl Figure {
    pub fn thread(frame: &Frame) -> Figure {
        let p = frame.palette;
        Figure {
            code: p.code,
            output: p.output,
            ink: p.ink,
            output_ink: p.ink2,
            rule: p.rule,
            label: p.muted,
            narrowest: frame.measure,
            widest: frame.wide,
        }
    }
}

pub const CODE_SIZE: f32 = 13.;
pub const OUTPUT_SIZE: f32 = 12.5;
/// The figure's padding and border on each side.
const FIGURE_INSET: f32 = 17.;

fn figure(id: &str, parts: &[Part], frame: &Frame) -> AnyElement {
    h_flex()
        .w(frame.wide)
        .justify_center()
        .my(px(12.))
        .child(code_figure(id, parts, Figure::thread(frame), frame))
        .into_any_element()
}

/// Code and its output in one box, as wide as its longest line between the narrowest and
/// the widest. Past the widest, each part scrolls sideways and fades at its right edge.
pub fn code_figure(id: &str, parts: &[Part], look: Figure, frame: &Frame) -> AnyElement {
    let natural = parts
        .iter()
        .enumerate()
        .map(|(index, part)| part_width(part, index > 0).max(head_width(part, index > 0)))
        .fold(0., f32::max);
    let width = px(natural).max(look.narrowest).min(look.widest);
    let sections = parts.iter().enumerate().map(|(index, part)| {
        let output = index > 0;
        let background = if output { look.output } else { look.code };
        let label = match part.label.as_str() {
            "" | "text" | "txt" | "plain" => None,
            label => Some(label.to_string()),
        };
        let clipped = px(part_width(part, output)) > look.widest;
        div()
            .relative()
            .w_full()
            .bg(background)
            .when(output, |el| el.border_t_1().border_color(look.rule))
            .child(
                div()
                    .id(SharedString::from(format!("{id}-scroll-{index}")))
                    .w_full()
                    .flex()
                    .overflow_x_scroll()
                    .child(
                        div()
                            .flex_none()
                            .w(px(part_width(part, output) - 2.))
                            .min_w(relative(1.))
                            .px(px(16.))
                            .py(px(12.))
                            .whitespace_nowrap()
                            .font_family(MONO)
                            .font_features(FontFeatures::disable_ligatures())
                            .text_size(px(if output { OUTPUT_SIZE } else { CODE_SIZE }))
                            .line_height(relative(1.5))
                            .text_color(if output { look.output_ink } else { look.ink })
                            .child(code_view(
                                &format!("{id}-code-{index}"),
                                part,
                                if output { look.output_ink } else { look.ink },
                                if output { OUTPUT_SIZE } else { CODE_SIZE },
                                frame,
                            )),
                    ),
            )
            .when(clipped, |el| {
                el.child(div().absolute().top_0().right_0().bottom_0().w(px(48.)).bg(
                    linear_gradient(
                        90.,
                        linear_color_stop(background.opacity(0.), 0.),
                        linear_color_stop(background, 1.),
                    ),
                ))
            })
            .child(
                h_flex()
                    .absolute()
                    .top(px(6.))
                    .right(px(8.))
                    .font_family(SANS)
                    .text_size(px(11.5))
                    .line_height(px(14.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(look.label)
                    .when_some(label, |el, label| {
                        el.child(
                            div()
                                .px(px(6.))
                                .py(px(3.))
                                .rounded(px(4.))
                                .bg(background)
                                .child(label),
                        )
                    })
                    .child(CopyButton {
                        id: SharedString::from(format!("{id}-copy-{index}")),
                        text: copied_text(part).to_string().into(),
                        ground: background,
                        ink: look.ink,
                        hover: look.rule,
                    }),
            )
    });
    v_flex()
        .group(FIGURE)
        .w(width)
        .flex_none()
        .rounded(px(9.))
        .border_1()
        .border_color(look.rule)
        .overflow_hidden()
        .children(sections)
        .into_any_element()
}

/// The group a figure's parts hover as, so each part's Copy shows while any is hovered.
pub const FIGURE: &str = "code-figure";

/// How long "Copied" stays after a copy.
const COPIED_FOR: Duration = Duration::from_millis(1500);

/// What a part's Copy button puts on the clipboard: its text as written, without the
/// line breaks that end it.
pub fn copied_text(part: &Part) -> &str {
    part.code.trim_end_matches(['\n', '\r'])
}

/// A figure part's Copy button. It shows while the figure is hovered or the button has
/// the keyboard's focus, and says "Copied" for a moment after it copies.
#[derive(IntoElement)]
pub struct CopyButton {
    pub id: SharedString,
    pub text: SharedString,
    pub ground: Hsla,
    pub ink: Hsla,
    pub hover: Hsla,
}

/// What a Copy button keeps between frames.
struct CopyState {
    focus: FocusHandle,
    copied: Option<Instant>,
}

impl RenderOnce for CopyButton {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window.use_keyed_state(self.id.clone(), cx, |_, cx| CopyState {
            focus: cx.focus_handle().tab_stop(true),
            copied: None,
        });
        let focus = state.read(cx).focus.clone();
        let copied = state
            .read(cx)
            .copied
            .is_some_and(|at| at.elapsed() < COPIED_FOR);
        let copy = Rc::new(move |cx: &mut App| {
            cx.write_to_clipboard(ClipboardItem::new_string(self.text.to_string()));
            state.update(cx, |state, cx| {
                state.copied = Some(Instant::now());
                cx.notify();
            });
            let later = state.downgrade();
            cx.spawn(async move |cx| {
                cx.background_executor().timer(COPIED_FOR).await;
                let _ = later.update(cx, |_, cx| cx.notify());
            })
            .detach();
        });
        let on_click = copy.clone();
        div()
            .id(self.id)
            .track_focus(&focus)
            .w(px(COPY_WIDTH))
            .text_center()
            .px(px(6.))
            .py(px(3.))
            .rounded(px(4.))
            .bg(self.ground)
            .cursor_pointer()
            .opacity(if copied { 1. } else { 0. })
            .group_hover(FIGURE, |style| style.opacity(1.))
            .focus_visible(|style| style.opacity(1.).bg(self.hover))
            .hover(|style| style.bg(self.hover).text_color(self.ink))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(move |_, _, cx| on_click(cx))
            .on_key_down(move |event, _, cx| {
                if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                    cx.stop_propagation();
                    copy(cx);
                }
            })
            .child(if copied { "Copied" } else { "Copy" })
    }
}

/// The label and Copy button in a part's top right corner, with their gaps, so a figure
/// can be wide enough that its first line ends before them. The label is set at 11.5 px,
/// about 0.55 em a character, and the button fits "Copied".
const COPY_WIDTH: f32 = 52.;

fn corner_width(part: &Part) -> f32 {
    let label = match part.label.as_str() {
        "" | "text" | "txt" | "plain" => 0.,
        label => label.chars().count() as f32 * 11.5 * 0.55 + 12.,
    };
    8. + label + COPY_WIDTH + 12.
}

/// How wide a part must be for its first line to end before the corner's label and button.
fn head_width(part: &Part, output: bool) -> f32 {
    let size = if output { OUTPUT_SIZE } else { CODE_SIZE };
    let first = part.code.lines().next().map_or(0, |line| {
        line.chars()
            .map(|c| if c == '\t' { 4 } else { 1 })
            .sum::<usize>()
    });
    first as f32 * size * 0.6 + FIGURE_INSET + corner_width(part)
}

/// How wide a part's longest line sets in the mono face, whose every character is 0.6 em
/// wide, with the figure's padding and border.
pub fn part_width(part: &Part, output: bool) -> f32 {
    let size = if output { OUTPUT_SIZE } else { CODE_SIZE };
    let longest = part
        .code
        .lines()
        .map(|line| {
            line.chars()
                .map(|c| if c == '\t' { 4 } else { 1 })
                .sum::<usize>()
        })
        .max()
        .unwrap_or(0);
    longest as f32 * size * 0.6 + 2. * FIGURE_INSET
}

pub fn code_view(id: &str, part: &Part, ink: Hsla, size: f32, frame: &Frame) -> TextView {
    fenced_view(id, fenced(part), &part.label, ink, size, frame)
}

/// A part's code as one Markdown code block, fenced longer than any run of backticks in it.
pub fn fenced(part: &Part) -> SharedString {
    let fence = "`".repeat(longest_backtick_run(&part.code).max(2) + 1);
    format!("{fence}\n{}\n{fence}", part.code).into()
}

/// A code block already fenced, which a caller can keep and hand over each frame: a view
/// given the same text again does not read it again.
pub fn fenced_view(
    id: &str,
    fenced: SharedString,
    label: &str,
    ink: Hsla,
    size: f32,
    frame: &Frame,
) -> TextView {
    // The figure draws the label; a language in the fence would make the view draw a second.
    let mut block = StyleRefinement::default();
    block.text.white_space = Some(WhiteSpace::Nowrap);
    // The view sets code in a size of its own; the figure's width is worked out from this.
    block.text.font_size = Some(px(size).into());
    block.text.line_height = Some(relative(1.5));
    block.padding.left = Some(px(0.).into());
    block.padding.right = Some(px(0.).into());
    block.padding.top = Some(px(0.).into());
    block.padding.bottom = Some(px(0.).into());
    block.border_widths.left = Some(px(0.).into());
    block.border_widths.right = Some(px(0.).into());
    block.border_widths.top = Some(px(0.).into());
    block.border_widths.bottom = Some(px(0.).into());
    block.background = Some(transparent_black().into());
    block.text.font_features = Some(FontFeatures::disable_ligatures());
    let style = TextViewStyle::default()
        .with_foreground(ink)
        .with_selection(frame.palette.selection)
        .with_code_block(block)
        .with_dark(frame.dark);
    TextView::markdown(SharedString::from(id.to_string()), fenced)
        .selectable(true)
        .style(style)
        .shared_code_block_highlighter(highlighter(label, frame.dark, frame.palette.syntax))
}

type Highlighter = Arc<dyn Fn(&CodeBlock) -> Vec<(Range<usize>, HighlightStyle)> + Send + Sync>;

thread_local! {
    static HIGHLIGHTERS: RefCell<HashMap<(String, bool), Highlighter>> = RefCell::new(HashMap::new());
}

// A code view resets its selection whenever its highlighter is a different one, which a
// closure made each frame always is; a drag across the code then selects nothing. So
// each language and theme keeps one highlighter for the life of the app.
fn highlighter(label: &str, dark: bool, colours: Syntax) -> Highlighter {
    HIGHLIGHTERS.with(|all| {
        all.borrow_mut()
            .entry((label.to_string(), dark))
            .or_insert_with(|| {
                let label = label.to_string();
                Arc::new(move |block: &CodeBlock| highlights(&label, &block.code(), colours))
            })
            .clone()
    })
}

fn highlights(label: &str, code: &str, colours: Syntax) -> Vec<(Range<usize>, HighlightStyle)> {
    syntax::tokens(label, code)
        .into_iter()
        .map(|(range, token)| {
            let (color, weight, italic) = match token {
                Token::Keyword => (colours.keyword, None, false),
                Token::Type => (colours.kind, None, false),
                Token::String => (colours.string, None, false),
                Token::Number => (colours.number, None, false),
                Token::Comment => (colours.comment, None, true),
                Token::Error => (colours.error, Some(FontWeight::SEMIBOLD), false),
                Token::Warning => (colours.kind, Some(FontWeight::SEMIBOLD), false),
                Token::Help => (colours.help, Some(FontWeight::SEMIBOLD), false),
                Token::Gutter => (colours.comment, None, false),
                Token::Command => (colours.keyword, Some(FontWeight::MEDIUM), false),
                Token::Flag => (colours.kind, None, false),
                Token::Variable => (colours.help, None, false),
            };
            let style = HighlightStyle {
                color: Some(color),
                font_weight: weight,
                font_style: italic.then_some(FontStyle::Italic),
                ..Default::default()
            };
            (range, style)
        })
        .collect()
}

fn longest_backtick_run(text: &str) -> usize {
    text.split(|c| c != '`').map(str::len).max().unwrap_or(0)
}

/// The learner's words, shown exactly as typed: every character Markdown could read as
/// markup is escaped, and each line break is kept.
pub fn plain_as_markdown(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 16);
    for (index, line) in text.lines().enumerate() {
        if index > 0 {
            out.push_str("\\\n");
        }
        // Markdown drops the spaces that open a line and the line that holds nothing;
        // no-break spaces keep the learner's indentation and blank lines.
        let words = line.trim_start_matches([' ', '\t']);
        for c in line[..line.len() - words.len()].chars() {
            let width = if c == '\t' { 4 } else { 1 };
            out.extend(std::iter::repeat_n('\u{a0}', width));
        }
        if line.is_empty() {
            out.push('\u{a0}');
        }
        for c in words.chars() {
            if c.is_ascii_punctuation() {
                out.push('\\');
            }
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{
        Block, Part, blocks, copied_text, head_width, highlighter, part_width, plain_as_markdown,
    };
    use crate::theme::Syntax;
    use gpui_kit::hsla;

    #[test]
    fn copy_takes_a_parts_text_as_written_without_its_last_line_breaks() {
        let body = "Run:\n\n```console\n$ cargo build\n   Compiling demo\n\n```\n\n```text\nerror[E0308]: mismatched types\n```";
        let found = blocks(body);
        let [Block::Prose(_), Block::Code(parts)] = found.as_slice() else {
            panic!("one figure after the prose");
        };
        assert_eq!(copied_text(&parts[0]), "$ cargo build\n   Compiling demo");
        assert_eq!(copied_text(&parts[1]), "error[E0308]: mismatched types");
        let tabs = Part {
            label: "make".into(),
            code: "all:\n\tcc -o x x.c  \n".into(),
        };
        assert_eq!(copied_text(&tabs), "all:\n\tcc -o x x.c  ");
    }

    #[test]
    fn a_figure_keeps_one_highlighter_per_language_and_theme() {
        let grey = hsla(0., 0., 0.5, 1.);
        let colours = Syntax {
            keyword: grey,
            string: grey,
            kind: grey,
            number: grey,
            comment: grey,
            error: grey,
            help: grey,
        };
        let first = highlighter("bash", false, colours);
        assert!(
            std::sync::Arc::ptr_eq(&first, &highlighter("bash", false, colours)),
            "a new one each frame would drop a selection being dragged"
        );
        assert!(!std::sync::Arc::ptr_eq(
            &first,
            &highlighter("bash", true, colours)
        ));
        assert!(!std::sync::Arc::ptr_eq(
            &first,
            &highlighter("rust", false, colours)
        ));
    }

    #[test]
    fn code_and_its_output_share_one_figure() {
        let body =
            "Look:\n\n```rust\nfn main() {}\n```\n\n```text\nerror[E0308]\n```\n\nThen this.";
        let found = blocks(body);
        assert_eq!(found.len(), 3);
        assert_eq!(found[0], Block::Prose("Look:".into()));
        let Block::Code(parts) = &found[1] else {
            panic!("{found:?}")
        };
        assert_eq!(parts.len(), 2);
        assert_eq!(parts[0].label, "rust");
        assert_eq!(parts[0].code, "fn main() {}");
        assert_eq!(parts[1].code, "error[E0308]");
        assert_eq!(found[2], Block::Prose("Then this.".into()));
    }

    #[test]
    fn prose_between_code_blocks_splits_the_figures() {
        let body = "```\na\n```\nand\n```\nb\n```";
        let found = blocks(body);
        assert!(matches!(
            &found[..],
            [Block::Code(_), Block::Prose(_), Block::Code(_)]
        ));
    }

    #[test]
    fn an_unclosed_fence_still_shows_its_code() {
        assert_eq!(
            blocks("```rust\nlet x = 1;"),
            [Block::Code(vec![Part {
                label: "rust".into(),
                code: "let x = 1;".into()
            }])]
        );
    }

    #[test]
    fn the_learners_words_escape_every_markup_character() {
        assert_eq!(
            plain_as_markdown("*a* `b`\n# c"),
            "\\*a\\* \\`b\\`\\\n\\# c"
        );
    }

    #[test]
    fn the_learners_indentation_and_blank_lines_stay() {
        assert_eq!(
            plain_as_markdown("fn f() {\n    1\n}"),
            "fn f\\(\\) \\{\\\n\u{a0}\u{a0}\u{a0}\u{a0}1\\\n\\}"
        );
        assert_eq!(plain_as_markdown("a\n\nb"), "a\\\n\u{a0}\\\nb");
    }

    #[test]
    fn a_longer_fence_holds_a_shorter_one_and_tildes_fence_too() {
        let body = "````markdown\n```rust\nfn main() {}\n```\n````\n\nAfter.";
        assert_eq!(
            blocks(body),
            [
                Block::Code(vec![Part {
                    label: "markdown".into(),
                    code: "```rust\nfn main() {}\n```".into()
                }]),
                Block::Prose("After.".into()),
            ]
        );
        let heredoc = "```sh\ncat <<EOF\n```rust is text here\nEOF\n```";
        assert_eq!(
            blocks(heredoc),
            [Block::Code(vec![Part {
                label: "sh".into(),
                code: "cat <<EOF\n```rust is text here\nEOF".into()
            }])],
            "a fence line with words after it does not close the block"
        );
        assert_eq!(
            blocks("~~~\n```\n~~~"),
            [Block::Code(vec![Part {
                label: String::new(),
                code: "```".into()
            }])]
        );
    }

    #[test]
    fn a_tab_in_the_first_line_counts_its_width_beside_the_copy_button() {
        let tabbed = Part {
            label: "make".into(),
            code: "\tcc -o x x.c".into(),
        };
        let spaced = Part {
            label: "make".into(),
            code: "    cc -o x x.c".into(),
        };
        assert_eq!(head_width(&tabbed, false), head_width(&spaced, false));
        assert_eq!(part_width(&tabbed, false), part_width(&spaced, false));
    }
}
