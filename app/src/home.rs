//! Draws the home page: today's plan with a Start on each step, where the learner left
//! off, compact one-line subjects, quiet earlier conversations, and a box to the dean at
//! the foot. Given room, the plan sits beside the rest, or beside an open reading sheet.

use std::collections::HashSet;

use chrono::{DateTime, Local};
use gpui_kit::component::input::{Textarea, TextareaState};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::controls;
use crate::day::{self, Actions};
use crate::files::{self, Tray};
use crate::model::{Conversation, Conversations, Day, LeftOff, Note};
use crate::subjects::OnKey;
use crate::theme::{Ground, Palette, SANS};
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

/// Where the plan ends from the window's left edge, in a window `width` wide that sets
/// the plan beside the rest; none where it stands in one column.
pub fn plan_right(width: f32) -> Option<f32> {
    let body = TWO_WIDEST.min(width - 2. * MARGIN);
    (width >= TWO_COLUMNS).then(|| MARGIN + (width - 2. * MARGIN - body) / 2. + PLAN)
}

/// What a mouse press does.
pub type OnMouseDown = Box<dyn Fn(&MouseDownEvent, &mut Window, &mut App) + 'static>;

/// The sheet that stands in the right column beside the plan, and what a press on the
/// page around it does: the box to the dean is not around it.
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
    pub bar: Div,
    /// Why the views could not be read, or that the learner channel is off.
    pub banner: Option<String>,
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
        bar,
        banner,
        dean,
        aside,
    } = home;
    let two = width >= px(TWO_COLUMNS);

    let today_head = if two {
        v_flex()
            .child(
                h_flex()
                    .flex_wrap()
                    .items_baseline()
                    .gap_x(px(10.))
                    .gap_y(px(2.))
                    .child(heading("Today", p))
                    .child(
                        div()
                            .text_size(px(13.))
                            .text_color(p.muted)
                            .child(now.format("%A %-d %B").to_string()),
                    ),
            )
            .child(day::time_today(day, &actions.on_minutes, p, true).mt(px(8.)))
    } else {
        h_flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_x(px(12.))
            .gap_y(px(6.))
            .child(
                h_flex()
                    .items_baseline()
                    .gap(px(10.))
                    .child(heading("Today", p))
                    .child(
                        div()
                            .text_size(px(13.))
                            .text_color(p.muted)
                            .child(now.format("%A %-d %B").to_string()),
                    ),
            )
            .child(day::time_today(day, &actions.on_minutes, p, true))
    };
    let mut plan = v_flex()
        .gap(px(if two { 18. } else { 10. }))
        .child(today_head);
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
                .child(day::label("In this order", p).mb(px(6.)))
                .child(day::steps(day, &actions, p, true)),
        );
        if !day.more.is_empty() {
            plan = plan.child(
                v_flex()
                    .child(day::label("If you have more time", p).mb(px(6.)))
                    .child(day::more(day, &actions, p, true)),
            );
        }
        if !day.coming.is_empty() {
            plan = plan.child(
                v_flex()
                    .child(day::label("Coming up", p).mb(px(6.)))
                    .child(day::coming(&day.coming, p)),
            );
        }
    }

    let mut rest = v_flex().gap(px(if two { 22. } else { 13. }));
    if let Some(card) = left_off {
        rest = rest.child(left_off_section(&card, notes_open, &on_note, frame));
    }
    let subjects = day.map(|d| d.subjects.as_slice()).unwrap_or_default();
    if !subjects.is_empty() {
        let target = day.and_then(Day::target_summary);
        rest = rest.child(
            v_flex()
                .child(
                    h_flex()
                        .flex_wrap()
                        .items_baseline()
                        .gap_x(px(10.))
                        .gap_y(px(2.))
                        .mb(px(4.))
                        .child(heading("Subjects", p))
                        .when_some(target.clone(), |el, target| {
                            el.child(
                                div()
                                    .text_size(px(12.5))
                                    .text_color(p.muted)
                                    .child(format!("lessons at {target}")),
                            )
                        }),
                )
                .child(day::home_subjects(subjects, target.is_some(), &actions, p)),
        );
    }
    if let Some(section) = conversation_list(
        &conversations,
        Opens {
            open: &on_conversation,
            earlier: on_earlier,
            older: on_older,
            ended: &on_ended,
        },
        &actions.terminals,
        p,
    ) {
        rest = rest.child(section);
    }

    let (aside, on_press_around) = match aside {
        Some(aside) => (Some(aside.sheet), Some(aside.on_press_around)),
        None => (None, None),
    };
    let body = if two {
        let right = match aside {
            Some(sheet) => sheet,
            None => rest.into_any_element(),
        };
        h_flex()
            .w_full()
            .max_w(px(TWO_WIDEST))
            .items_start()
            .gap(px(48.))
            .child(div().w(px(PLAN)).flex_none().child(plan))
            .child(div().flex_1().min_w_0().child(right))
    } else {
        v_flex()
            .w_full()
            .max_w(px(COLUMN))
            .gap(px(14.))
            .child(plan)
            .child(rest)
    };

    let scroll_content = v_flex()
        .w_full()
        .items_center()
        .px(px(MARGIN))
        .pt(px(if two { 22. } else { 12. }))
        .pb(px(if two { 24. } else { 12. }))
        .when_some(banner, |el, banner| {
            el.child(
                div()
                    .w_full()
                    .max_w(px(if two { TWO_WIDEST } else { COLUMN }))
                    .mb(px(16.))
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
        .child(body);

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
                .flex_1()
                .min_h_0()
                .child(day::vertical_scroll("home", scroll_content, p)),
        );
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

/// The next step's subject's note, then compact toggles for the other subjects' notes,
/// which open in place.
fn left_off_section(
    card: &LeftOff,
    open: &HashSet<String>,
    on_note: &OnKey,
    frame: &thread::Frame,
) -> Div {
    let p = frame.palette;
    let closed_chips = card
        .others
        .iter()
        .filter(|note| !open.contains(&note.topic))
        .map(|note| {
            let topic = note.topic.clone();
            let on_note = on_note.clone();
            controls::focusable(
                h_flex()
                    .id(SharedString::from(format!("note-{}", note.topic)))
                    .role(Role::Button)
                    .aria_expanded(false)
                    .gap(px(6.))
                    .items_center()
                    .px(px(8.))
                    .py(px(4.))
                    .rounded(px(7.))
                    .text_color(p.muted)
                    .cursor_pointer()
                    .hover(|el| el.bg(p.hover).text_color(p.ink2))
                    .active(|el| el.bg(p.selected).text_color(p.ink2))
                    .on_click(move |_, window, cx| on_note(&topic, window, cx))
                    .child(div().text_size(px(12.)).child("▸"))
                    .child(
                        div()
                            .text_size(px(13.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(p.ink2)
                            .child(note.subject.clone()),
                    ),
                false,
                p.accent,
            )
        })
        .collect::<Vec<_>>();
    let opened = card
        .others
        .iter()
        .filter(|note| open.contains(&note.topic))
        .map(|note| {
            let topic = note.topic.clone();
            let on_note = on_note.clone();
            let toggle = controls::focusable(
                h_flex()
                    .id(SharedString::from(format!("note-{}", note.topic)))
                    .role(Role::Button)
                    .aria_expanded(true)
                    .gap(px(8.))
                    .items_center()
                    .px(px(10.))
                    .mx(px(-10.))
                    .py(px(4.))
                    .rounded(px(7.))
                    .text_color(p.muted)
                    .cursor_pointer()
                    .hover(|el| el.bg(p.hover).text_color(p.ink2))
                    .active(|el| el.bg(p.selected).text_color(p.ink2))
                    .on_click(move |_, window, cx| on_note(&topic, window, cx))
                    .child(
                        div()
                            .flex_none()
                            .w(px(12.))
                            .text_size(px(12.))
                            .child("▾"),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(px(13.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(p.ink)
                            .child(note.subject.clone()),
                    )
                    .when_some(note.from.clone(), |el, from| {
                        el.child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(px(12.5))
                                .child(from),
                        )
                    }),
                false,
                p.accent,
            );
            v_flex()
                .child(toggle)
                .child(div().pl(px(20.)).pb(px(4.)).child(note_lines(note, frame)))
        })
        .collect::<Vec<_>>();
    let byline = card.first.as_ref().map(|note| {
        [Some(note.subject.clone()), note.from.clone()]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" · ")
    });
    v_flex()
        .child(
            h_flex()
                .flex_wrap()
                .items_baseline()
                .gap_x(px(10.))
                .gap_y(px(2.))
                .child(heading("Where you left off", p))
                .when_some(byline, |el, byline| {
                    el.child(div().text_size(px(12.5)).text_color(p.muted).child(byline))
                }),
        )
        .when_some(card.first.as_ref(), |el, note| {
            el.child(div().mt(px(5.)).child(note_lines(note, frame)))
        })
        .when(!opened.is_empty(), |el| {
            el.child(v_flex().mt(px(4.)).children(opened))
        })
        .when(!closed_chips.is_empty(), |el| {
            el.child(
                h_flex()
                    .flex_wrap()
                    .mt(px(4.))
                    .ml(px(-8.))
                    .gap_x(px(4.))
                    .gap_y(px(2.))
                    .children(closed_chips),
            )
        })
}

pub fn note_lines(note: &Note, frame: &thread::Frame) -> Div {
    let p = frame.palette;
    let lines = note.lines.iter().enumerate().map(|(index, line)| {
        h_flex()
            .items_start()
            .gap(px(10.))
            .child(
                div()
                    .mt(px(8.))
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
                    size: 14.,
                    line: 1.48,
                    ink: p.ink2,
                    code: p.sunk,
                    ground: Ground::Page,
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

/// The open sessions (when any are open), and one quiet line that unfolds the ended
/// conversations in place.
fn conversation_list(
    list: &Conversations,
    opens: Opens,
    terminals: &thread::Terminals,
    p: Palette,
) -> Option<Div> {
    let has_open = !list.open.is_empty();
    let unfolded = !list.ended.is_empty();
    if !has_open && !list.earlier {
        return Some(
            div()
                .text_size(px(13.))
                .text_color(p.muted)
                .child("Nothing said yet. Write to the dean below to begin."),
        );
    }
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
    let ended = list
        .ended
        .iter()
        .map(|c| conversation_row(c, true, opens.ended, p));
    Some(
        v_flex()
            .when(has_open, |el| {
                el.child(heading("Conversations", p).mb(px(6.)))
                    .children(rows)
            })
            .when(list.earlier, |el| {
                el.child(
                    row("earlier-conversations".into(), p)
                        .py(px(5.))
                        .aria_expanded(unfolded)
                        .on_click(opens.earlier)
                        .child(
                            div()
                                .flex_none()
                                .w(px(12.))
                                .text_size(px(12.))
                                .child(if unfolded { "▾" } else { "▸" }),
                        )
                        .child(
                            div()
                                .flex_1()
                                .text_size(px(13.5))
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
            }),
    )
}

/// One conversation: what it was, who and when, how much was said, and whether it waits
/// for the learner's answer; `ended` for one among the earlier conversations.
fn conversation_row(c: &Conversation, ended: bool, on_open: &OnKey, p: Palette) -> Stateful<Div> {
    let key = c.key.clone();
    let on_open = on_open.clone();
    let count = c.said(ended);
    let group = SharedString::from(format!("conversation-{}", c.key));
    row(group.clone(), p)
        .on_click(move |_, window, cx| on_open(&key, window, cx))
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .text_size(px(14.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(p.ink)
                        .truncate()
                        .child(c.what.clone()),
                )
                .child(
                    h_flex()
                        .min_w_0()
                        .gap(px(6.))
                        .text_size(px(12.5))
                        .when(c.waiting, |el| {
                            el.child(div().flex_none().size(px(7.)).rounded_full().bg(p.accent))
                                .child(
                                    div()
                                        .id(SharedString::from(format!("waiting-{}", c.key)))
                                        .flex_none()
                                        .text_color(p.accent)
                                        .group_hover(group.clone(), |el| el.text_color(p.ink))
                                        .group_active(group.clone(), |el| el.text_color(p.ink))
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
                .when(c.draft, |el| {
                    el.child(div().text_color(p.ink2).child("draft")).child("·")
                })
                .child(count),
        )
        .child(chevron(p).group_hover(group, |el| el.text_color(p.ink2)))
}

/// A row that opens something: the whole of it is the click, with Tab focus and the
/// shared focus ring.
fn row(id: SharedString, p: Palette) -> Stateful<Div> {
    controls::focusable(
        h_flex()
            .id(id.clone())
            .group(id)
            .role(Role::Button)
            .gap(px(10.))
            .items_center()
            .px(px(10.))
            .mx(px(-10.))
            .py(px(7.))
            .rounded(px(8.))
            .text_color(p.muted)
            .cursor_pointer()
            .hover(|el| el.bg(p.hover).text_color(p.ink2))
            .active(|el| el.bg(p.selected).text_color(p.ink2)),
        false,
        p.accent,
    )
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
    let send_disabled = empty || sending;
    let send = controls::primary_button(
        "home-send",
        if sending { "Sending…" } else { "Send" },
        send_disabled,
        p,
    )
    .h(px(files::CONTROL))
    .py_0()
    .flex()
    .items_center()
    .when(!send_disabled, |el| el.on_click(on_send));

    let header = if sending {
        h_flex()
            .mb(px(6.))
            .gap(px(8.))
            .items_center()
            .text_size(px(13.))
            .text_color(p.muted)
            .child(thread::writing_dots("home-sending-dots", p.muted))
            .child(if starts {
                "Starting the dean and sending your message…"
            } else {
                "Sending to the dean…"
            })
    } else {
        h_flex()
            .mb(px(6.))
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
            .when(starts, |el| el.child("· the dean starts when you send"))
    };

    h_flex()
        .flex_none()
        .w_full()
        .justify_center()
        .px(px(24.))
        .pt(px(10.))
        .pb(px(14.))
        .border_t_1()
        .border_color(p.rule)
        .bg(p.paper)
        .child(
            v_flex()
                .w_full()
                .max_w(px(if two { TWO_WIDEST } else { COLUMN }))
                .child(header)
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
                        .border_color(if focused && !sending { p.ink2 } else { p.rule2 })
                        .bg(p.raised)
                        .children(tray.as_ref().map(|tray| {
                            if sending {
                                files::beside_line(
                                    div()
                                        .flex_none()
                                        .size(px(files::CONTROL))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .rounded_full()
                                        .bg(p.sunk)
                                        .text_size(px(16.))
                                        .text_color(p.muted)
                                        .opacity(0.5)
                                        .child("+"),
                                    1.,
                                )
                            } else {
                                let look = files::Look::reply(p);
                                files::beside_line(files::attach_button(tray, look), 1.)
                            }
                        }))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .pb(px(1.))
                                .text_size(px(15.))
                                .text_color(if sending { p.muted } else { p.ink })
                                .child(Textarea::new(field).appearance(false).disabled(sending)),
                        )
                        .child(files::beside_line(send, 1.));
                    match &tray {
                        Some(tray) if !sending => files::takes_drops(row, tray, p),
                        _ => row,
                    }
                })
                .children(notices.into_iter().map(|notice| {
                    div()
                        .mt(px(8.))
                        .text_size(px(12.5))
                        .text_color(p.ink2)
                        .child(notice)
                }))
                .when(focused && !sending, |el| {
                    el.child(
                        div()
                            .mt(px(5.))
                            .px(px(4.))
                            .text_size(px(11.5))
                            .text_color(p.muted)
                            .child(hint),
                    )
                }),
        )
}
