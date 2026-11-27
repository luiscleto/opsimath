//! Draws the home page: today's plan with a Start on each step, where the learner left
//! off, the subjects, the conversations, and a box to the dean at the foot. It fills the
//! window; given room, the plan sits beside the rest.

use std::collections::HashSet;

use chrono::{DateTime, Local};
use gpui_kit::component::input::{Textarea, TextareaState};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::day::{self, Actions};
use crate::files::{self, Tray};
use crate::model::{Conversation, Conversations, Day, LeftOff, Note};
use crate::subjects::OnKey;
use crate::theme::{Palette, SANS};
use crate::thread::{self, OnClick, Voice};

/// From this width the plan and the rest stand side by side.
const TWO_COLUMNS: f32 = 1100.;
/// The single column's widest.
const COLUMN: f32 = 720.;
/// The two columns' widest, and the plan's width in them.
const TWO_WIDEST: f32 = 1120.;
const PLAN: f32 = 400.;
/// The page's margin on each side.
const MARGIN: f32 = 24.;
/// The top bar's height.
pub const BAR: f32 = 46.;

/// Where the plan ends from the window's left edge, in a window `width` wide that sets
/// the plan beside the rest; none where it stands in one column.
pub fn plan_right(width: f32) -> Option<f32> {
    let body = TWO_WIDEST.min(width - 2. * MARGIN);
    (width >= TWO_COLUMNS).then(|| MARGIN + (width - 2. * MARGIN - body) / 2. + PLAN)
}

/// What a mouse press does.
pub type OnMouseDown = Box<dyn Fn(&MouseDownEvent, &mut Window, &mut App) + 'static>;

/// The sheet that stands beside the plan, between the top bar and the box to the dean,
/// and what a press on the page around it does: the box is not around it.
pub struct Aside {
    pub sheet: AnyElement,
    pub on_press_around: OnMouseDown,
}

pub struct Home<'a> {
    pub day: Option<&'a Day>,
    pub error: Option<&'a str>,
    pub now: DateTime<Local>,
    pub actions: Actions,
    pub left_off: Option<LeftOff>,
    /// The subjects whose folded notes the learner opened.
    pub notes_open: &'a HashSet<String>,
    pub on_note: OnKey,
    pub conversations: Conversations,
    pub on_conversation: OnKey,
    /// Unfolds or folds the ended conversations.
    pub on_earlier: OnClick,
    /// Lists more ended conversations.
    pub on_older: OnClick,
    /// Opens an ended conversation by its chapter's key.
    pub on_ended: OnKey,
    pub on_subjects: OnClick,
    pub on_settings: OnClick,
    /// Why the views could not be read, or that the learner channel is off.
    pub banner: Option<String>,
    /// A session is open, so the thread has a conversation to go back to.
    pub back: Option<String>,
    pub on_back: OnClick,
    pub on_theme: OnClick,
    pub theme_label: &'static str,
    pub dean: Dean<'a>,
    pub aside: Option<Aside>,
}

/// The box to the dean at the foot.
pub struct Dean<'a> {
    pub field: &'a Entity<TextareaState>,
    pub empty: bool,
    /// The files waiting to go; none from an opsi that cannot attach them.
    pub tray: Option<Tray>,
    pub focused: bool,
    pub sending: bool,
    /// What the last send or start said, a line each.
    pub notices: Vec<String>,
    /// The dean is not open and starts when the learner sends.
    pub starts: bool,
    pub hint: &'static str,
    pub on_send: OnClick,
}

pub fn draw(home: Home, width: Pixels, frame: &thread::Frame) -> Div {
    let p = frame.palette;
    let Home {
        day,
        error,
        now,
        actions,
        left_off,
        notes_open,
        on_note,
        conversations,
        on_conversation,
        on_earlier,
        on_older,
        on_ended,
        on_subjects,
        on_settings,
        banner,
        back,
        on_back,
        on_theme,
        theme_label,
        dean,
        aside,
    } = home;
    let two = width >= px(TWO_COLUMNS);

    let mut plan = v_flex().gap(px(22.)).child(
        v_flex()
            .child(heading("Today", p))
            .child(
                div()
                    .mt(px(2.))
                    .text_size(px(13.))
                    .text_color(p.muted)
                    .child(now.format("%A %-d %B").to_string()),
            )
            .child(
                day::chips(day, &actions.on_minutes, p)
                    .mt(px(12.))
                    .max_w(px(360.)),
            ),
    );
    if let Some(error) = error {
        plan = plan.child(
            div()
                .text_size(px(13.))
                .text_color(p.ink2)
                .child(format!("The plan could not be read: {error}")),
        );
    }
    if let Some(day) = day {
        plan = plan.child(
            v_flex()
                .child(day::label("In this order", p))
                .child(day::steps(day, &actions, p, true)),
        );
        if !day.more.is_empty() {
            plan = plan.child(
                v_flex()
                    .child(day::label("If you have more time", p))
                    .child(day::more(day, &actions, p, true)),
            );
        }
        if !day.coming.is_empty() {
            plan = plan.child(
                v_flex()
                    .child(day::label("Coming up", p))
                    .child(day::coming(&day.coming, p)),
            );
        }
    }

    let mut rest = v_flex().gap(px(26.));
    if let Some(card) = left_off {
        rest = rest.child(left_off_section(&card, notes_open, &on_note, frame));
    }
    let subjects = day.map(|d| d.subjects.as_slice()).unwrap_or_default();
    if !subjects.is_empty() {
        rest = rest.child(
            v_flex()
                .child(heading("Subjects", p).mb(px(8.)))
                .child(day::subject_list(subjects, &actions, now, p, true)),
        );
    }
    rest = rest.child(conversation_list(
        &conversations,
        Opens {
            open: &on_conversation,
            earlier: on_earlier,
            older: on_older,
            ended: &on_ended,
        },
        &actions.terminals,
        p,
    ));

    let body = if two {
        h_flex()
            .w_full()
            .max_w(px(TWO_WIDEST))
            .items_start()
            .gap(px(48.))
            .child(div().w(px(PLAN)).flex_none().child(plan))
            .child(div().flex_1().min_w_0().child(rest))
    } else {
        v_flex()
            .w_full()
            .max_w(px(COLUMN))
            .gap(px(30.))
            .child(plan)
            .child(rest)
    };

    let bar = h_flex()
        .h(px(BAR))
        .flex_none()
        .px(px(16.))
        .gap(px(10.))
        .items_center()
        .border_b_1()
        .border_color(p.rule)
        .bg(p.paper)
        .child(
            div()
                .text_size(px(13.5))
                .font_weight(FontWeight::MEDIUM)
                .child("Home"),
        )
        .child(thread::quiet_button("subjects", "Subjects", p).on_click(on_subjects))
        .child(thread::quiet_button("settings", "Settings", p).on_click(on_settings))
        .child(div().flex_1())
        .when_some(back, |el, back| {
            el.child(thread::quiet_button("back-to-thread", &back, p).on_click(on_back))
        });

    let (aside, on_press_around) = match aside {
        Some(aside) => (Some(aside.sheet), Some(aside.on_press_around)),
        None => (None, None),
    };
    let above_box = v_flex()
        .relative()
        .flex_1()
        .min_h_0()
        .when_some(on_press_around, |el, on_press| {
            el.capture_any_mouse_down(on_press)
        })
        .child(bar)
        .child(
            div()
                .id("home")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .child(
                    v_flex()
                        .w_full()
                        .items_center()
                        .px(px(MARGIN))
                        .pt(px(24.))
                        .pb(px(28.))
                        .when_some(banner, |el, banner| {
                            el.child(
                                div()
                                    .w_full()
                                    .max_w(px(if two { TWO_WIDEST } else { COLUMN }))
                                    .mb(px(20.))
                                    .px(px(14.))
                                    .py(px(10.))
                                    .rounded(px(9.))
                                    .border_1()
                                    .border_color(p.rule2)
                                    .text_size(px(13.))
                                    .text_color(p.ink2)
                                    .child(banner),
                            )
                        })
                        .child(body)
                        .child(
                            div()
                                .id("theme")
                                .mt(px(28.))
                                .px(px(6.))
                                .py(px(3.))
                                .rounded(px(5.))
                                .text_size(px(12.5))
                                .text_color(p.muted)
                                .cursor_pointer()
                                .hover(|el| el.bg(p.hover).text_color(p.ink))
                                .active(|el| el.bg(p.selected))
                                .on_click(on_theme)
                                .child(theme_label),
                        ),
                ),
        )
        .when_some(aside, |el, sheet| {
            el.child(
                div()
                    .absolute()
                    .top(px(BAR))
                    .right_0()
                    .bottom_0()
                    .child(sheet),
            )
        });
    v_flex()
        .size_full()
        .bg(p.paper)
        .text_color(p.ink)
        .font_family(SANS)
        .child(above_box)
        .child(dean_box(dean, two, p))
}

fn heading(text: &str, p: Palette) -> Div {
    div()
        .text_size(px(17.))
        .line_height(px(22.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(p.ink)
        .child(text.to_string())
}

/// The next step's subject's note, then a folded row for each other subject's, which
/// opens in place.
fn left_off_section(
    card: &LeftOff,
    open: &HashSet<String>,
    on_note: &OnKey,
    frame: &thread::Frame,
) -> Div {
    let p = frame.palette;
    let folded = card.others.iter().map(|note| {
        let shown = open.contains(&note.topic);
        let topic = note.topic.clone();
        let on_note = on_note.clone();
        v_flex()
            .child(
                h_flex()
                    .id(SharedString::from(format!("note-{}", note.topic)))
                    .gap(px(8.))
                    .items_center()
                    .px(px(10.))
                    .mx(px(-10.))
                    .py(px(7.))
                    .rounded(px(8.))
                    .cursor_pointer()
                    .hover(|el| el.bg(p.hover))
                    .active(|el| el.bg(p.selected))
                    .on_click(move |_, window, cx| on_note(&topic, window, cx))
                    .child(
                        div()
                            .flex_none()
                            .w(px(12.))
                            .text_size(px(12.))
                            .text_color(p.muted)
                            .child(if shown { "▾" } else { "▸" }),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(px(14.))
                            .font_weight(FontWeight::MEDIUM)
                            .child(note.subject.clone()),
                    )
                    .when_some(note.from.clone(), |el, from| {
                        el.child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(px(12.5))
                                .text_color(p.muted)
                                .child(from),
                        )
                    }),
            )
            .when(shown, |el| {
                el.child(div().pl(px(20.)).pb(px(6.)).child(note_lines(note, frame)))
            })
    });
    v_flex()
        .child(heading("Where you left off", p))
        .when_some(card.first.as_ref(), |el, note| {
            let byline = [Some(note.subject.clone()), note.from.clone()]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join(" · ");
            el.child(
                div()
                    .mt(px(2.))
                    .text_size(px(13.))
                    .text_color(p.muted)
                    .child(byline),
            )
            .child(div().mt(px(8.)).child(note_lines(note, frame)))
        })
        .when(!card.others.is_empty(), |el| {
            el.child(
                v_flex()
                    .mt(px(if card.first.is_some() { 10. } else { 6. }))
                    .children(folded),
            )
        })
}

pub fn note_lines(note: &Note, frame: &thread::Frame) -> Div {
    let p = frame.palette;
    let lines = note.lines.iter().enumerate().map(|(index, line)| {
        h_flex()
            .items_start()
            .gap(px(11.))
            .child(
                div()
                    .mt(px(10.))
                    .ml(px(2.))
                    .size(px(5.))
                    .flex_none()
                    .rounded_full()
                    .bg(p.faint),
            )
            .child(div().flex_1().min_w_0().child(thread::prose(
                &format!("home-note-{}-{index}", note.topic),
                line.clone(),
                Voice {
                    family: SANS,
                    size: 14.5,
                    line: 1.55,
                    ink: p.ink2,
                    code: p.sunk,
                },
                frame,
            )))
    });
    v_flex().gap(px(2.)).children(lines)
}

/// What the rows of the conversation list do.
struct Opens<'a> {
    open: &'a OnKey,
    earlier: OnClick,
    older: OnClick,
    ended: &'a OnKey,
}

/// The sessions open now, the one waiting for an answer first and marked as now, then a
/// row that unfolds the ended ones in place, newest first, with a row for older ones.
fn conversation_list(
    list: &Conversations,
    opens: Opens,
    terminals: &thread::Terminals,
    p: Palette,
) -> Div {
    let rows = list.open.iter().map(|c| {
        v_flex()
            .child(conversation_row(c, false, opens.open, p))
            .when_some(c.blocked.as_ref(), |el, blocked| {
                el.child(
                    div()
                        .mt(px(4.))
                        .mb(px(10.))
                        .ml(px(4.))
                        .child(terminals.note(blocked, px(560.), p)),
                )
            })
    });
    let unfolded = !list.ended.is_empty();
    let ended = list
        .ended
        .iter()
        .map(|c| conversation_row(c, true, opens.ended, p));
    v_flex()
        .child(heading("Conversations", p).mb(px(6.)))
        .when(list.open.is_empty(), |el| {
            el.child(
                div()
                    .py(px(4.))
                    .text_size(px(13.5))
                    .text_color(p.muted)
                    .child(if list.earlier {
                        "No conversation is open. Write to the dean below, or start a step."
                    } else {
                        "Nothing said yet. Write to the dean below to begin."
                    }),
            )
        })
        .children(rows)
        .when(list.earlier, |el| {
            el.child(
                row("earlier-conversations".into(), p)
                    .on_click(opens.earlier)
                    .child(
                        div()
                            .flex_none()
                            .w(px(12.))
                            .text_size(px(12.))
                            .text_color(p.muted)
                            .child(if unfolded { "▾" } else { "▸" }),
                    )
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(13.5))
                            .text_color(p.ink2)
                            .child("Earlier conversations"),
                    ),
            )
        })
        .when(unfolded, |el| {
            el.child(v_flex().pl(px(22.)).children(ended).when(list.older, |el| {
                el.child(
                    row("older-conversations".into(), p)
                        .on_click(opens.older)
                        .child(
                            div()
                                .flex_1()
                                .text_size(px(13.5))
                                .text_color(p.ink2)
                                .child("Older conversations"),
                        )
                        .child(chevron(p)),
                )
            }))
        })
}

/// One conversation: what it was, who and when, how much was said, and whether it waits
/// for the learner's answer; `ended` for one among the earlier conversations.
fn conversation_row(c: &Conversation, ended: bool, on_open: &OnKey, p: Palette) -> Stateful<Div> {
    let key = c.key.clone();
    let on_open = on_open.clone();
    let count = c.said(ended);
    row(SharedString::from(format!("conversation-{}", c.key)), p)
        .on_click(move |_, window, cx| on_open(&key, window, cx))
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .text_size(px(14.))
                        .font_weight(FontWeight::MEDIUM)
                        .truncate()
                        .child(c.what.clone()),
                )
                .child(
                    h_flex()
                        .min_w_0()
                        .gap(px(6.))
                        .text_size(px(12.5))
                        .text_color(p.muted)
                        .when(c.waiting, |el| {
                            el.child(div().flex_none().size(px(7.)).rounded_full().bg(p.accent))
                                .child(
                                    div()
                                        .flex_none()
                                        .text_color(p.accent)
                                        .child("now · waits for your answer ·"),
                                )
                        })
                        .child(div().min_w_0().truncate().child(c.who.clone())),
                ),
        )
        .child(
            h_flex()
                .flex_none()
                .gap(px(4.))
                .text_size(px(12.5))
                .text_color(p.muted)
                .when(c.draft, |el| {
                    el.child(div().text_color(p.ink2).child("draft")).child("·")
                })
                .child(count),
        )
        .child(chevron(p))
}

/// A row that opens something: the whole of it is the click, with the hover fill.
fn row(id: SharedString, p: Palette) -> Stateful<Div> {
    h_flex()
        .id(id)
        .gap(px(10.))
        .items_center()
        .px(px(10.))
        .mx(px(-10.))
        .py(px(8.))
        .rounded(px(8.))
        .cursor_pointer()
        .hover(|el| el.bg(p.hover))
        .active(|el| el.bg(p.selected))
}

fn chevron(p: Palette) -> Div {
    div()
        .flex_none()
        .text_size(px(15.))
        .text_color(p.faint)
        .child("›")
}

fn dean_box(dean: Dean, two: bool, p: Palette) -> Div {
    let Dean {
        field,
        empty,
        tray,
        focused,
        sending,
        notices,
        starts,
        hint,
        on_send,
    } = dean;
    let send = h_flex()
        .id("home-send")
        .flex_none()
        .h(px(files::CONTROL))
        .px(px(12.))
        .pt(px(files::LABEL_DROP))
        .rounded(px(7.))
        .text_size(px(13.))
        .line_height(px(13.))
        .font_weight(FontWeight::MEDIUM)
        .map(|el| {
            if empty || sending {
                el.text_color(p.muted)
            } else {
                el.bg(p.ink)
                    .text_color(p.paper)
                    .cursor_pointer()
                    .on_click(on_send)
            }
        })
        .child(if sending { "Sending…" } else { "Send" });
    h_flex()
        .flex_none()
        .w_full()
        .justify_center()
        .px(px(24.))
        .pt(px(10.))
        .pb(px(16.))
        .border_t_1()
        .border_color(p.rule)
        .bg(p.paper)
        .child(
            v_flex()
                .w_full()
                .max_w(px(if two { TWO_WIDEST } else { COLUMN }))
                .child(
                    h_flex()
                        .mb(px(8.))
                        .gap(px(6.))
                        .text_size(px(13.))
                        .text_color(p.muted)
                        .child("To")
                        .child(
                            div()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(p.ink)
                                .child("the dean"),
                        )
                        .when(starts, |el| el.child("· the dean starts when you send")),
                )
                .children(tray.as_ref().and_then(|tray| files::chips(tray, p)))
                .child({
                    let row = h_flex()
                        .items_end()
                        .gap(px(10.))
                        .min_h(px(48.))
                        .pl(px(if tray.is_some() { 10. } else { 16. }))
                        .pr(px(10.))
                        .py(px(9.))
                        .rounded(px(12.))
                        .border_1()
                        .border_color(if focused { p.accent } else { p.rule2 })
                        .bg(p.raised)
                        .children(tray.as_ref().map(|tray| {
                            let look = files::Look::reply(p);
                            files::beside_line(files::attach_button(tray, look), 1.)
                        }))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .pb(px(1.))
                                .text_size(px(15.))
                                .text_color(p.ink)
                                .child(Textarea::new(field).appearance(false)),
                        )
                        .child(files::beside_line(send, 1.));
                    match &tray {
                        Some(tray) => files::takes_drops(row, tray, p),
                        None => row,
                    }
                })
                .when(focused, |el| {
                    el.child(
                        div()
                            .mt(px(6.))
                            .px(px(4.))
                            .text_size(px(11.5))
                            .text_color(p.muted)
                            .child(hint),
                    )
                })
                .children(notices.into_iter().map(|notice| {
                    div()
                        .mt(px(8.))
                        .text_size(px(12.5))
                        .text_color(p.ink2)
                        .child(notice)
                })),
        )
}
