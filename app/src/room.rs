//! Draws the exam room: the band, the question on its card with the answer field, and
//! under the card the learner's questions about it to the examiner.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::component::input::{Textarea, TextareaState};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::controls;
use crate::drafts::{self, Attached, Which};
use crate::files::{self, Tray};
use crate::markdown::{self, Block, Part};
use crate::model::{Blocked, Room, Terminal};
use crate::picture::{self, Kept, Kind as PictureKind, Stamp, Verdict};
use crate::theme::{Ground, Palette, SANS, SERIF};
#[allow(unused_imports)]
use crate::thread::blocked_note as _;
use crate::thread::{self, Figure, Frame, NoteLook, OnClick, Voice};
use crate::views::{Kind, Message, Time};

const COLUMN: f32 = 780.;
const NOTE_INSET: f32 = 16.;
const ARM: f32 = 12.;
const STROKE: f32 = 2.;

/// The room's state beside the room itself.
pub struct Parts<'a> {
    pub room: &'a Room,
    pub answer: &'a Entity<TextareaState>,
    pub ask: &'a Entity<TextareaState>,
    pub answer_empty: bool,
    pub ask_empty: bool,
    /// Each field's files; none from an opsi that cannot attach them.
    pub answer_tray: Option<Tray>,
    pub ask_tray: Option<Tray>,
    /// The keys each field takes, while it has focus.
    pub answer_hint: Option<&'static str>,
    pub ask_hint: Option<&'static str>,
    /// Which room box currently has a send in flight, if any.
    pub sending: Option<Which>,
    /// What the last answer send or start said, a line each.
    pub answer_notices: Vec<String>,
    /// What the last clarifying-question send said, a line each.
    pub ask_notices: Vec<String>,
    pub on_stop: OnClick,
    pub on_answer: OnClick,
    pub on_ask: OnClick,
    /// For an examiner waiting on a prompt in its own terminal.
    pub terminals: thread::Terminals,
}

pub fn draw(parts: Parts, frame: &Frame, width: Pixels) -> Div {
    let x = frame.palette.room;
    let column = px(COLUMN).min(width - px(32.));
    let Parts {
        room,
        answer,
        ask,
        answer_empty,
        ask_empty,
        answer_tray,
        ask_tray,
        answer_hint,
        ask_hint,
        sending,
        answer_notices,
        ask_notices,
        on_stop,
        on_answer,
        on_ask,
        terminals,
    } = parts;

    let stop = controls::focusable(
        div()
            .id("stop-for-now")
            .role(Role::Button)
            .flex_none()
            .px(px(12.))
            .py(px(7.))
            .rounded(px(7.))
            .border_1()
            .border_color(x.ground_rule)
            .bg(x.ground_field)
            .text_size(px(13.))
            .line_height(px(13.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(x.band_ink)
            .cursor_pointer()
            .hover(|el| el.bg(x.ground_rule))
            .active(|el| el.bg(x.ground_muted.opacity(0.35)))
            .child("Stop for now"),
        false,
        x.accent,
    )
    .on_click(move |event, window, cx| {
        drop_chip_pictures(window, cx);
        clear_blocked_focus();
        on_stop(event, window, cx);
    });

    let band = h_flex()
        .h(px(48.))
        .flex_none()
        .px(px(22.))
        .gap(px(12.))
        .items_center()
        .bg(x.band)
        .border_b_1()
        .border_color(x.ground_rule)
        .font_family(SANS)
        .child(h_flex().flex_1().min_w_0().items_center().child(stop))
        .child(
            h_flex()
                .flex_none()
                .justify_center()
                .gap(px(8.))
                .text_size(px(14.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(x.band_ink)
                .child("Exam")
                .child(div().text_color(x.band_muted).child("·"))
                .child("no hints")
                .child(div().text_color(x.band_muted).child("·"))
                .child("feedback at the end"),
        )
        .child(
            h_flex()
                .flex_1()
                .min_w_0()
                .justify_end()
                .items_center()
                .text_size(px(13.))
                .text_color(x.band_muted)
                .child("The examiner"),
        );

    let sending_any = sending.is_some();
    let answer = Field {
        state: answer,
        empty: answer_empty,
        sending_this: sending == Some(Which::Answer),
        sending_any,
        hint: answer_hint,
        on_send: on_answer,
        tray: answer_tray,
    };
    let ask = Field {
        state: ask,
        empty: ask_empty,
        sending_this: sending == Some(Which::Ask),
        sending_any,
        hint: ask_hint,
        on_send: on_ask,
        tray: ask_tray,
    };
    let focus_terminal = room.focus_terminal_on_entry();
    if !focus_terminal {
        clear_blocked_focus();
    }
    let examiner_run = room.examiner.run;
    let blocked = Blocked::of(&room.examiner).map(|blocked| {
        let look = NoteLook {
            ink: x.ground_ink,
            muted: x.ground_ink,
            accent: x.accent,
            accent_soft: x.accent_soft,
            figure: Figure {
                code: x.ground_field,
                output: x.ground_field,
                ink: x.ground_ink,
                output_ink: x.ground_ink,
                rule: x.ground_rule,
                label: x.ground_muted,
                ground: Ground::Room,
                narrowest: column - px(NOTE_INSET),
                widest: column - px(NOTE_INSET),
            },
        };
        div().mb(px(18.)).child(room_blocked_note(
            &blocked,
            examiner_run,
            focus_terminal,
            &terminals,
            look,
            frame,
        ))
    });
    let focused_field = if answer_hint.is_some() {
        Some(Which::Answer)
    } else if ask_hint.is_some() {
        Some(Which::Ask)
    } else {
        None
    };
    let answer_bounds: Rc<Cell<Option<Bounds<Pixels>>>> = Rc::new(Cell::new(None));
    let ask_bounds: Rc<Cell<Option<Bounds<Pixels>>>> = Rc::new(Cell::new(None));
    let has_ask_notice = !ask_notices.is_empty();
    let card = card(
        room,
        answer,
        answer_notices,
        answer_bounds.clone(),
        frame,
        column,
    );
    let aside = aside(room, ask, ask_notices, ask_bounds.clone(), frame, column);
    let content = v_flex()
        .w(column)
        .mx_auto()
        .pt(px(22.))
        .pb(px(28.))
        .children(blocked)
        .child(card)
        .child(aside);
    let question_id = room.question.as_ref().map(|q| q.id.clone());
    v_flex()
        .size_full()
        .bg(x.ground)
        .text_color(x.ground_ink)
        .font_family(SANS)
        .child(EndChipFrame)
        .child(band)
        .child(RoomScroll {
            question_id,
            focused: focused_field,
            has_ask_notice,
            answer_bounds,
            ask_bounds,
            content,
        })
}

fn bounds_probe(slot: Rc<Cell<Option<Bounds<Pixels>>>>) -> impl IntoElement {
    canvas(
        move |bounds, _, _| {
            slot.set(Some(bounds));
        },
        |_, _, _, _| {},
    )
    .absolute()
    .size_full()
}

struct RoomScrollState {
    scroll: ScrollHandle,
    question_id: Option<String>,
    initialized: bool,
    awaiting_entry_focus: bool,
    focused: Option<Which>,
    has_ask_notice: bool,
}

#[derive(IntoElement)]
struct RoomScroll {
    question_id: Option<String>,
    focused: Option<Which>,
    has_ask_notice: bool,
    answer_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    ask_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    content: Div,
}

impl RenderOnce for RoomScroll {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window.use_keyed_state("room-scroll", cx, |_, _| RoomScrollState {
            scroll: ScrollHandle::new(),
            question_id: None,
            initialized: false,
            awaiting_entry_focus: false,
            focused: None,
            has_ask_notice: false,
        });
        let (scroll, was_question, initialized, awaiting_entry, was_focused, had_ask_notice) = {
            let s = state.read(cx);
            (
                s.scroll.clone(),
                s.question_id.clone(),
                s.initialized,
                s.awaiting_entry_focus,
                s.focused,
                s.has_ask_notice,
            )
        };
        let new_question = !initialized || self.question_id != was_question;
        let next_awaiting = if new_question {
            self.focused != Some(Which::Answer)
        } else if self.focused.is_some() {
            false
        } else {
            awaiting_entry
        };
        let target = if new_question {
            if initialized {
                scroll.set_offset(point(px(0.), px(0.)));
            }
            None
        } else if awaiting_entry && self.focused == Some(Which::Answer) {
            None
        } else if self.focused != was_focused {
            self.focused
        } else if self.has_ask_notice && !had_ask_notice {
            Some(Which::Ask)
        } else {
            None
        };
        if new_question
            || next_awaiting != awaiting_entry
            || self.focused != was_focused
            || self.has_ask_notice != had_ask_notice
        {
            state.update(cx, |s, _| {
                s.question_id = self.question_id;
                s.initialized = true;
                s.awaiting_entry_focus = next_awaiting;
                s.focused = self.focused;
                s.has_ask_notice = self.has_ask_notice;
            });
        }
        if let Some(which) = target {
            let slot = match which {
                Which::Answer => Some(self.answer_bounds),
                Which::Ask => Some(self.ask_bounds),
                _ => None,
            };
            if let Some(slot) = slot {
                let scroll = scroll.clone();
                window.on_next_frame(move |window, _cx| {
                    let Some(bounds) = slot.get() else {
                        return;
                    };
                    let view = scroll.bounds();
                    let offset = scroll.offset();
                    let max = scroll.max_offset();
                    let next_y = Room::scroll_into_view(
                        f32::from(view.top()),
                        f32::from(view.bottom()),
                        f32::from(bounds.top()),
                        f32::from(bounds.bottom()),
                        f32::from(offset.y),
                        f32::from(max.y).abs(),
                        16.,
                    );
                    if (next_y - f32::from(offset.y)).abs() > 0.5 {
                        scroll.set_offset(point(offset.x, px(next_y)));
                        window.refresh();
                    }
                });
            }
        }
        div()
            .id("room")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&scroll)
            .child(self.content)
    }
}

/// A text field with its send button.
struct Field<'a> {
    state: &'a Entity<TextareaState>,
    empty: bool,
    sending_this: bool,
    sending_any: bool,
    hint: Option<&'static str>,
    on_send: OnClick,
    tray: Option<Tray>,
}

/// Outer focus ring for filled buttons, separated from the button fill by a thin gap
/// against `card` so focus stays unmistakable on light and dark fills alike.
fn outer_focus_ring(ring: Hsla, card: Hsla) -> Vec<BoxShadow> {
    vec![
        BoxShadow {
            color: ring,
            offset: point(px(0.), px(0.)),
            blur_radius: px(0.),
            spread_radius: px(4.),
            inset: false,
        },
        BoxShadow {
            color: card,
            offset: point(px(0.), px(0.)),
            blur_radius: px(0.),
            spread_radius: px(2.),
            inset: false,
        },
    ]
}

/// Focused field border: crisp 2 px border with zero layout shift plus a soft outer halo.
fn field_focus_shadow(border: Hsla, halo_alpha: f32) -> Vec<BoxShadow> {
    vec![
        BoxShadow {
            color: border,
            offset: point(px(0.), px(0.)),
            blur_radius: px(0.),
            spread_radius: px(1.),
            inset: true,
        },
        BoxShadow {
            color: border.opacity(halo_alpha),
            offset: point(px(0.), px(0.)),
            blur_radius: px(0.),
            spread_radius: px(3.),
            inset: false,
        },
    ]
}

/// A dark-ground copy of `frame` so syntax highlighting and selection inside code figures
/// on the room's dark ground stay legible in the light theme too.
fn dark_ground_frame(frame: &Frame) -> Frame {
    let dark = Palette::for_ground(true);
    let mut out = frame.clone();
    out.dark = true;
    out.palette.syntax = dark.syntax;
    out.palette.selection = dark.selection;
    out
}

thread_local! {
    static BLOCKED_FOCUSED: RefCell<Option<(String, Time)>> = const { RefCell::new(None) };
}

fn clear_blocked_focus() {
    BLOCKED_FOCUSED.with(|slot| *slot.borrow_mut() = None);
}

#[derive(IntoElement)]
struct ShowTerminalButton {
    id: String,
    run: Time,
    asking: bool,
    focus_on_entry: bool,
    accent: Hsla,
    accent_soft: Hsla,
    on_show: crate::subjects::OnKey,
}

impl RenderOnce for ShowTerminalButton {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let Self {
            id,
            run,
            asking,
            focus_on_entry,
            accent,
            accent_soft,
            on_show,
        } = self;
        let button_id = SharedString::from(format!("show-terminal-{id}"));
        let button = div()
            .id(button_id.clone())
            .role(Role::Button)
            .flex_none()
            .px(px(12.))
            .py(px(7.))
            .rounded(px(7.))
            .border_1()
            .border_color(accent)
            .text_size(px(13.))
            .line_height(px(15.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(accent)
            .map(|el| match asking {
                true => el.opacity(0.6).child("Showing its terminal…"),
                false => el
                    .cursor_pointer()
                    .hover(move |el| el.bg(accent_soft))
                    .active(move |el| el.bg(accent_soft))
                    .child("Show its terminal"),
            });
        let button = controls::focusable(button, asking, accent);
        if asking {
            return button;
        }
        let handle = window
            .use_keyed_state(
                SharedString::from(format!("{button_id}-handle")),
                cx,
                |_, cx| controls::tab_handle(cx),
            )
            .read(cx)
            .clone();
        if focus_on_entry {
            let key = (id.clone(), run);
            let should_focus = BLOCKED_FOCUSED.with(|slot| {
                let mut slot = slot.borrow_mut();
                if slot.as_ref() != Some(&key) {
                    *slot = Some(key);
                    true
                } else {
                    false
                }
            });
            if should_focus {
                window.focus(&handle, cx);
            }
        }
        button.track_focus(&handle).on_click(move |_, window, cx| {
            cx.stop_propagation();
            on_show(&id, window, cx)
        })
    }
}

/// Blocked-session notice on the room's dark ground, with keyboard-focusable action.
fn room_blocked_note(
    blocked: &Blocked,
    run: Time,
    focus_on_entry: bool,
    terminals: &thread::Terminals,
    look: NoteLook,
    frame: &Frame,
) -> Div {
    let state = terminals.states.get(&blocked.id);
    let asking = state == Some(&Terminal::Asking);
    let button = ShowTerminalButton {
        id: blocked.id.clone(),
        run,
        asking,
        focus_on_entry,
        accent: look.accent,
        accent_soft: look.accent_soft,
        on_show: terminals.on_show.clone(),
    };
    let said = |text: String| {
        div()
            .text_size(px(13.5))
            .line_height(relative(1.45))
            .text_color(look.ink)
            .child(text)
    };
    let dark_frame = dark_ground_frame(frame);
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
                .child(thread::code_figure(
                    &format!("attach-{}", blocked.id),
                    &[Part {
                        label: "bash".into(),
                        code: command.clone(),
                    }],
                    look.figure,
                    &dark_frame,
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

fn attach_button(tray: &Tray, look: files::Look, disabled: bool) -> Stateful<Div> {
    let arm = |wide: f32, high: f32| {
        div()
            .absolute()
            .left(px((files::CONTROL - wide) / 2.))
            .top(px((files::CONTROL - high) / 2.))
            .w(px(wide))
            .h(px(high))
            .rounded(px(1.))
            .bg(look.ink)
    };
    let on_pick = tray.on_pick.clone();
    let el = div()
        .id(SharedString::from(format!("{}-attach", tray.id)))
        .role(Role::Button)
        .aria_label("Attach files")
        .relative()
        .flex_none()
        .size(px(files::CONTROL))
        .rounded_full()
        .bg(look.fill)
        .map(|el| {
            if disabled {
                el.opacity(0.5)
            } else {
                el.cursor_pointer()
                    .hover(move |el| el.bg(look.hover))
                    .active(move |el| el.bg(look.hover))
            }
        })
        .child(arm(ARM, STROKE))
        .child(arm(STROKE, ARM));
    let el = controls::focusable(el, disabled, look.ring);
    controls::tooltip(el, "Attach files").when(!disabled, |el| {
        el.on_click(move |_, window, cx| {
            cx.stop_propagation();
            on_pick(window, cx)
        })
    })
}

#[derive(Clone, Copy)]
struct ChipLook {
    bg: Hsla,
    border: Hsla,
    ink: Hsla,
    muted: Hsla,
    hover: Hsla,
    ring: Hsla,
}

fn room_chips(tray: &Tray, look: ChipLook) -> Option<Div> {
    let draft = &tray.draft;
    if draft.files.is_empty() && draft.refused.is_none() {
        return None;
    }
    let chips = draft
        .files
        .iter()
        .enumerate()
        .map(|(index, file)| RoomChip {
            id: SharedString::from(format!("{}-remove-{index}", tray.id)),
            index,
            file: file.clone(),
            sending: draft.sending(index),
            on_remove: tray.on_remove.clone(),
            look,
        });
    Some(
        v_flex()
            .mb(px(8.))
            .gap(px(6.))
            .child(h_flex().flex_wrap().gap(px(6.)).children(chips))
            .when_some(draft.refused.clone(), |el, why| {
                el.child(
                    div()
                        .text_size(px(12.5))
                        .line_height(relative(1.4))
                        .text_color(look.ink)
                        .child(format!("Not attached: {why}")),
                )
            }),
    )
}

#[derive(IntoElement)]
struct RoomChip {
    id: SharedString,
    index: usize,
    file: Attached,
    sending: bool,
    on_remove: files::OnIndex,
    look: ChipLook,
}

impl RenderOnce for RoomChip {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let RoomChip {
            id,
            index,
            file,
            sending,
            on_remove,
            look,
        } = self;
        let picture = chip_picture(&file.path, window, cx);
        let remove = if sending {
            None
        } else {
            let label = format!("Remove {}", file.name);
            let el = div()
                .id(id)
                .role(Role::Button)
                .aria_label(label)
                .flex_none()
                .size(px(22.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(5.))
                .text_size(px(14.))
                .text_color(look.muted)
                .cursor_pointer()
                .hover(move |el| el.bg(look.hover).text_color(look.ink))
                .active(move |el| el.bg(look.hover).text_color(look.ink))
                .child("×");
            let el = controls::focusable(el, false, look.ring);
            Some(
                controls::tooltip(el, "Remove file").on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    on_remove(index, window, cx)
                }),
            )
        };
        h_flex()
            .max_w(px(260.))
            .gap(px(8.))
            .items_center()
            .pl(px(if picture.is_some() { 4. } else { 10. }))
            .pr(px(4.))
            .py(px(4.))
            .rounded(px(8.))
            .border_1()
            .border_color(look.border)
            .bg(look.bg)
            .when_some(picture, |el, image| {
                el.child(
                    img(image)
                        .flex_none()
                        .size(px(32.))
                        .rounded(px(5.))
                        .object_fit(ObjectFit::Cover),
                )
            })
            .child(
                v_flex()
                    .min_w_0()
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(px(13.))
                            .line_height(px(16.))
                            .text_color(look.ink)
                            .child(file.name),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .line_height(px(14.))
                            .text_color(look.muted)
                            .child(drafts::size_words(file.size)),
                    ),
            )
            .children(remove)
    }
}

type ChipRead = Result<Arc<RenderImage>, Verdict>;

const KEPT_CHIP_PICTURES: usize = 16;
const KEPT_CHIP_BYTES: u64 = 64 * 1024 * 1024;
const CHIP_LOOK_AGAIN: Duration = Duration::from_secs(1);

thread_local! {
    static CHIP_PICTURES: RefCell<Kept<PathBuf, (ChipRead, Option<Stamp>)>> =
        RefCell::new(Kept::new(KEPT_CHIP_PICTURES, KEPT_CHIP_BYTES));
    static CHIP_READING: RefCell<HashSet<PathBuf>> = RefCell::default();
    static CHIP_LOOKED: RefCell<HashMap<PathBuf, Instant>> = RefCell::default();
}

#[derive(IntoElement)]
struct EndChipFrame;

impl RenderOnce for EndChipFrame {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        end_chip_frame(window, cx);
        div()
    }
}

fn end_chip_frame(window: &mut Window, cx: &mut App) {
    if CHIP_PICTURES.with(|all| all.borrow_mut().frame_needs_ending()) {
        window.defer(cx, |window, cx| {
            let gone = CHIP_PICTURES.with(|all| all.borrow_mut().end_frame());
            for image in gone.into_iter().filter_map(|(read, _)| read.ok()) {
                cx.drop_image(image, Some(window));
            }
        });
    }
}

fn drop_chip_pictures(window: &mut Window, cx: &mut App) {
    let gone = CHIP_PICTURES.with(|all| {
        let mut all = all.borrow_mut();
        let _ = all.frame_needs_ending();
        all.end_frame()
    });
    for image in gone.into_iter().filter_map(|(read, _)| read.ok()) {
        cx.drop_image(image, Some(window));
    }
}

fn chip_picture(path: &Path, window: &mut Window, cx: &mut App) -> Option<Arc<RenderImage>> {
    end_chip_frame(window, cx);
    let key = path.to_path_buf();
    let cached = CHIP_PICTURES.with(|all| all.borrow_mut().get(&key));
    let image = match cached {
        Some((Ok(image), _)) => Some(image),
        Some((Err(_), _)) => None,
        None => {
            if CHIP_READING.with(|reading| reading.borrow_mut().insert(key.clone())) {
                let renderer = cx.svg_renderer();
                let path = key.clone();
                let read = cx
                    .background_executor()
                    .spawn(async move { decode_chip(&path, renderer) });
                window
                    .spawn(cx, async move |cx| {
                        let read = read.await;
                        let weight = read.0.as_ref().map_or(0, |image| {
                            (0..image.frame_count())
                                .filter_map(|f| image.as_bytes(f))
                                .map(|b| b.len() as u64)
                                .sum()
                        });
                        CHIP_READING.with(|reading| reading.borrow_mut().remove(&key));
                        CHIP_PICTURES.with(|all| all.borrow_mut().keep(key, read, weight));
                        let _ = cx.update(|window, _| window.refresh());
                    })
                    .detach();
            }
            return None;
        }
    };
    let now = Instant::now();
    let due = CHIP_LOOKED.with(|looked| {
        let mut looked = looked.borrow_mut();
        if looked
            .get(path)
            .is_some_and(|at| now.duration_since(*at) < CHIP_LOOK_AGAIN)
        {
            return false;
        }
        looked.retain(|_, at| now.duration_since(*at) < CHIP_LOOK_AGAIN);
        looked.insert(key.clone(), now);
        true
    });
    if due {
        let path = key.clone();
        let stamp = cx
            .background_executor()
            .spawn(async move { picture::stamp(&path) });
        window
            .spawn(cx, async move |cx| {
                let stamp = stamp.await;
                let _ = cx.update(|window, cx| {
                    let stale = CHIP_PICTURES.with(|all| {
                        let mut all = all.borrow_mut();
                        match all.get(&key) {
                            Some((_, kept)) if kept != stamp => all.forget(&key),
                            _ => None,
                        }
                    });
                    if let Some((read, _)) = stale {
                        if let Ok(image) = read {
                            cx.drop_image(image, Some(window));
                        }
                        window.refresh();
                    }
                });
            })
            .detach();
    }
    image
}

fn decode_chip(path: &Path, renderer: SvgRenderer) -> (ChipRead, Option<Stamp>) {
    let checked = picture::read(path);
    let stamp = checked.stamp;
    let read = (|| {
        let (kind, bytes) = checked.picture.ok_or(checked.verdict)?;
        let format = match kind {
            PictureKind::Png => ImageFormat::Png,
            PictureKind::Jpeg => ImageFormat::Jpeg,
            PictureKind::Gif => ImageFormat::Gif,
            PictureKind::Webp => ImageFormat::Webp,
        };
        let image = Image::from_bytes(format, bytes)
            .to_image_data(renderer)
            .map_err(|_| Verdict::Unreadable)?;
        let size = image.size(0);
        if size.width.0 <= 0 || size.height.0 <= 0 {
            return Err(Verdict::Unreadable);
        }
        Ok(image)
    })();
    (read, stamp)
}

fn card(
    room: &Room,
    field: Field,
    notices: Vec<String>,
    answer_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    frame: &Frame,
    column: Pixels,
) -> Div {
    let p = frame.palette;
    let x = p.room;
    let Field {
        state: answer,
        empty,
        sending_this,
        sending_any,
        hint,
        on_send: on_answer,
        tray,
    } = field;
    let inner = column - px(60.);
    let heading = div()
        .mb(px(8.))
        .text_size(px(13.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(x.muted)
        .child(match room.number {
            0 => "The exam is starting".to_string(),
            n => format!("Question {n}"),
        });
    let mut body = v_flex().w_full().min_w_0().child(heading);
    match &room.question {
        Some(question) => {
            let voice = Voice {
                family: SERIF,
                size: 20.,
                line: 1.5,
                ink: x.ink,
                code: x.soft,
                ground: Ground::Page,
            };
            let look = Figure {
                code: x.code,
                output: x.code,
                ink: x.ink,
                output_ink: x.ink,
                rule: x.rule,
                label: x.muted,
                ground: Ground::Page,
                narrowest: inner,
                widest: inner,
            };
            body = body.children(said(question, voice, look, x.muted, frame));
        }
        None => {
            body = body.child(
                div()
                    .font_family(SERIF)
                    .text_size(px(20.))
                    .line_height(relative(1.5))
                    .text_color(x.ink)
                    .child("The examiner is writing the first question."),
            );
        }
    }
    let open = room.open_question();
    if open {
        let disabled = !room.can_send(empty, sending_any);
        let attach_disabled = !room.can_attach(sending_any);
        let send = div()
            .id("send-answer")
            .role(Role::Button)
            .flex_none()
            .px(px(13.))
            .py(px(9.))
            .rounded(px(7.))
            .border_1()
            .text_size(px(13.))
            .line_height(px(13.))
            .font_weight(FontWeight::MEDIUM)
            .map(|el| {
                if disabled {
                    el.border_color(x.rule).text_color(x.muted).opacity(0.65)
                } else {
                    el.border_color(x.action)
                        .bg(x.action)
                        .text_color(x.action_ink)
                        .cursor_pointer()
                        .hover(|el| el.opacity(0.88))
                        .active(|el| el.opacity(0.76))
                }
            })
            .child(room.send_answer_label(sending_this));
        let send = controls::focusable(send, disabled, p.accent).when(!disabled, |el| {
            el.focus(move |style| style.shadow(outer_focus_ring(p.accent, x.card)))
                .on_click(on_answer)
        });

        let focused = hint.is_some();
        let accent_focus = room.answer_takes_accent();
        let border = if !focused {
            x.rule
        } else if accent_focus {
            p.accent
        } else {
            x.muted
        };
        let field = v_flex()
            .w_full()
            .mt(px(16.))
            .rounded(px(12.))
            .border_1()
            .border_color(border)
            .when(focused, |el| {
                el.shadow(field_focus_shadow(
                    border,
                    if accent_focus { 0.16 } else { 0.12 },
                ))
            })
            .bg(x.card)
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .min_h(px(if tray.is_some() { 108. } else { 132. }))
                    .px(px(4.))
                    .pt(px(8.))
                    .pb(px(6.))
                    .text_size(px(16.))
                    .line_height(relative(1.6))
                    .child(Textarea::new(answer).appearance(false).text_color(x.ink)),
            )
            .children(tray.as_ref().map(|tray| {
                let look = files::Look {
                    fill: x.soft,
                    hover: x.rule,
                    ink: x.ink,
                    ring: p.accent,
                };
                h_flex()
                    .w_full()
                    .items_center()
                    .px(px(12.))
                    .py(px(8.))
                    .border_t_1()
                    .border_color(x.rule)
                    .child(attach_button(tray, look, attach_disabled))
            }));
        let field = match &tray {
            Some(tray) => files::takes_drops(field, tray, p),
            None => field,
        };
        let chip_look = ChipLook {
            bg: x.soft,
            border: x.rule,
            ink: x.ink,
            muted: x.muted,
            hover: x.rule,
            ring: p.accent,
        };
        body =
            body.child(
                v_flex()
                    .relative()
                    .w_full()
                    .child(bounds_probe(answer_bounds))
                    .child(field)
                    .children(
                        tray.as_ref()
                            .and_then(|tray| room_chips(tray, chip_look))
                            .map(|chips| chips.mt(px(10.))),
                    )
                    .child(
                        h_flex()
                            .mt(px(14.))
                            .gap(px(14.))
                            .items_center()
                            .text_size(px(13.5))
                            .text_color(x.muted)
                            .child(div().flex_1().min_w_0().child(
                                "You can edit this until you send it. Once sent, it is graded.",
                            ))
                            .child(send),
                    )
                    .child(
                        div()
                            .mt(px(6.))
                            .min_h(px(17.))
                            .text_size(px(12.))
                            .line_height(px(17.))
                            .text_color(x.muted)
                            .when_some(hint, |el, hint| el.child(hint)),
                    ),
            );
    } else if let Some(answer) = &room.answer {
        body = body.child(
            v_flex()
                .mt(px(16.))
                .px(px(16.))
                .py(px(14.))
                .rounded(px(12.))
                .bg(x.soft)
                .child(
                    div()
                        .mb(px(4.))
                        .text_size(px(12.5))
                        .text_color(x.muted)
                        .child(if room.confirmed {
                            "Your answer, sent"
                        } else {
                            "Your answer. Could not confirm that it arrived."
                        }),
                )
                .when(answer.has_words(), |el| {
                    el.child(thread::typed(
                        &answer.id,
                        answer.text.clone(),
                        Voice {
                            family: SANS,
                            size: 16.,
                            line: 1.6,
                            ink: x.ink,
                            code: x.card,
                            ground: Ground::Page,
                        },
                        frame,
                    ))
                })
                .children(frame.files.as_ref().and_then(|shelf| {
                    files::attachments(&answer.id, &answer.attachments, shelf, frame.palette)
                })),
        );
    }
    if let Some(line) = room.working_line() {
        body = body.child(writing(line, x.muted));
    } else if let Some(line) = room.waiting_line() {
        body = body.child(
            div()
                .mt(px(14.))
                .text_size(px(13.))
                .text_color(x.muted)
                .child(line),
        );
    }
    for notice in notices {
        body = body.child(
            div()
                .mt(px(10.))
                .text_size(px(13.))
                .text_color(x.ink)
                .child(notice),
        );
    }
    v_flex()
        .w_full()
        .px(px(30.))
        .pt(px(22.))
        .pb(px(24.))
        .rounded(px(16.))
        .bg(x.card)
        .text_color(x.ink)
        .shadow(vec![
            BoxShadow {
                color: hsla(0., 0., 0., 0.1),
                offset: point(px(0.), px(2.)),
                blur_radius: px(0.),
                spread_radius: px(0.),
                inset: false,
            },
            BoxShadow {
                color: hsla(0., 0., 0., 0.28),
                offset: point(px(0.), px(18.)),
                blur_radius: px(44.),
                spread_radius: px(0.),
                inset: false,
            },
        ])
        .child(body)
}

fn writing(text: &str, color: Hsla) -> Div {
    h_flex()
        .mt(px(14.))
        .gap(px(10.))
        .items_center()
        .text_size(px(13.))
        .text_color(color)
        .child(thread::writing_dots("room-writing-dots", color))
        .child(text.to_string())
}

/// A session's message in the room: its prose, its code as figures, and its files where its
/// words place them, as wide as `look` lets a figure run.
fn said(
    message: &Message,
    voice: Voice,
    look: Figure,
    caption_ink: Hsla,
    frame: &Frame,
) -> Vec<AnyElement> {
    let widths = files::Widths {
        measure: look.widest,
        widest: look.widest,
    };
    let mut out = Vec::new();
    for (index, block) in markdown::message_blocks(message).into_iter().enumerate() {
        let id = format!("{}-{index}", message.id);
        match block {
            Block::Prose(text) => out.push(thread::prose(&id, text, voice, frame)),
            Block::Hint(words) => out.push(thread::hint(&id, &words, voice, look, frame)),
            Block::Code(parts) => out.push(
                div()
                    .my(px(14.))
                    .child(thread::code_figure(&id, &parts, look, frame))
                    .into_any_element(),
            ),
            Block::Math(formula) => out.push(
                h_flex()
                    .w_full()
                    .justify_center()
                    .my(px(14.))
                    .child(thread::formula_figure(&id, &formula, voice, look, frame))
                    .into_any_element(),
            ),
            Block::File { index, caption } => {
                if let (Some(shelf), Some(file)) = (&frame.files, message.attachments.get(index)) {
                    let shown = files::session_file(
                        &message.id,
                        index,
                        file,
                        caption,
                        caption_ink,
                        widths,
                        shelf,
                    );
                    out.push(shown.into_any_element());
                }
            }
        }
    }
    out
}

/// Under the card: what the learner asked about the question and the examiner's answers,
/// and, while the question is open, the box to ask. Otherwise only what was said.
fn aside(
    room: &Room,
    field: Field,
    notices: Vec<String>,
    ask_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    frame: &Frame,
    column: Pixels,
) -> Div {
    let p = frame.palette;
    let x = p.room;
    let dark_frame = dark_ground_frame(frame);
    let Field {
        state: ask,
        empty,
        sending_this,
        sending_any,
        hint,
        on_send: on_ask,
        tray,
    } = field;
    let exchange = room.aside.iter().map(|message| {
        let (who, voice) = if message.kind == Kind::Tell {
            (
                "You",
                Voice {
                    family: SANS,
                    size: 14.,
                    line: 1.5,
                    ink: x.ground_ink,
                    code: x.ground_field,
                    ground: Ground::Room,
                },
            )
        } else {
            (
                "Examiner",
                Voice {
                    family: SERIF,
                    size: 15.5,
                    line: 1.5,
                    ink: x.ground_ink,
                    code: x.ground_field,
                    ground: Ground::Room,
                },
            )
        };
        let words: Vec<AnyElement> = if message.kind == Kind::Tell {
            let shelf = frame.files.as_ref();
            let files = shelf.and_then(|shelf| {
                files::attachments(&message.id, &message.attachments, shelf, frame.palette)
            });
            let mut words = Vec::new();
            if message.has_words() {
                words.push(thread::typed(
                    &message.id,
                    message.text.clone(),
                    voice,
                    &dark_frame,
                ));
            }
            words.extend(files.map(IntoElement::into_any_element));
            words
        } else {
            let look = Figure {
                code: x.ground_field,
                output: x.ground_field,
                ink: x.ground_ink,
                output_ink: x.ground_ink,
                rule: x.ground_rule,
                label: x.ground_muted,
                ground: Ground::Room,
                narrowest: column - px(92.),
                widest: column - px(92.),
            };
            said(message, voice, look, x.ground_muted, &dark_frame)
        };
        let refused = message.delivered == Some(false);
        h_flex()
            .items_start()
            .gap(px(10.))
            .mb(px(10.))
            .child(
                div()
                    .w(px(82.))
                    .flex_none()
                    .pt(px(2.))
                    .text_size(px(13.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(x.ground_muted)
                    .child(who),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .when(refused, |el| el.opacity(0.7))
                    .children(words)
                    .when(refused, |el| {
                        el.child(
                            div()
                                .mt(px(4.))
                                .text_size(px(12.5))
                                .text_color(x.ground_muted)
                                .child(format!(
                                    "Not delivered: {}",
                                    message.reason.as_deref().unwrap_or("opsi gave no reason")
                                )),
                        )
                    }),
            )
    });
    let open = room.open_question();
    if !open {
        if room.aside.is_empty() {
            return div();
        }
        return v_flex()
            .mt(px(20.))
            .when_some(room.aside_heading(), |el, heading| {
                el.child(
                    div()
                        .mb(px(10.))
                        .text_size(px(13.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(x.ground_muted)
                        .child(heading),
                )
            })
            .children(exchange)
            .font_family(SANS)
            .text_color(x.ground_ink);
    }
    let disabled = !room.can_send(empty, sending_any);
    let attach_disabled = !room.can_attach(sending_any);
    let button = h_flex()
        .id("ask-examiner")
        .role(Role::Button)
        .flex_none()
        .h(px(files::CONTROL))
        .px(px(12.))
        .pt(px(files::LABEL_DROP))
        .rounded(px(7.))
        .border_1()
        .border_color(x.ground_rule)
        .text_size(px(13.))
        .line_height(px(13.))
        .font_weight(FontWeight::MEDIUM)
        .map(|el| {
            if disabled {
                el.text_color(x.ground_muted).opacity(0.65)
            } else {
                el.bg(x.ground)
                    .text_color(x.ground_ink)
                    .cursor_pointer()
                    .hover(|el| el.bg(x.ground_rule))
                    .active(|el| el.bg(x.ground_muted.opacity(0.35)))
            }
        })
        .child(room.ask_label(sending_this));
    let button =
        controls::focusable(button, disabled, x.accent).when(!disabled, |el| el.on_click(on_ask));
    let focused = hint.is_some();
    let asking = h_flex()
        .mt(px(2.))
        .gap(px(10.))
        .items_end()
        .pl(px(if tray.is_some() { 8. } else { 14. }))
        .pr(px(8.))
        .py(px(8.))
        .rounded(px(10.))
        .border_1()
        .border_color(if focused { x.ground_ink } else { x.ground_rule })
        .when(focused, |el| {
            el.shadow(field_focus_shadow(x.ground_ink, 0.14))
        })
        .bg(x.ground_field)
        .children(tray.as_ref().map(|tray| {
            let look = files::Look {
                fill: x.ground_rule,
                hover: x.ground_muted.opacity(0.45),
                ink: x.ground_ink,
                ring: x.accent,
            };
            files::beside_line(attach_button(tray, look, attach_disabled), 2.)
        }))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .pb(px(2.))
                .text_size(px(14.5))
                .child(
                    Textarea::new(ask)
                        .appearance(false)
                        .text_color(x.ground_ink),
                ),
        )
        .child(files::beside_line(button, 2.));
    let asking = match &tray {
        Some(tray) => files::takes_drops(asking, tray, p),
        None => asking,
    };
    let chip_look = ChipLook {
        bg: x.ground_field,
        border: x.ground_rule,
        ink: x.ground_ink,
        muted: x.ground_muted,
        hover: x.ground_rule,
        ring: x.accent,
    };
    v_flex()
        .mt(px(20.))
        .child(
            h_flex()
                .mb(px(10.))
                .justify_between()
                .items_baseline()
                .gap(px(12.))
                .flex_wrap()
                .child(
                    div()
                        .text_size(px(13.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(x.ground_ink)
                        .child("Ask the examiner about this question"),
                )
                .child(
                    div()
                        .text_size(px(13.))
                        .text_color(x.ground_muted)
                        .child("not an answer · the question stays open"),
                ),
        )
        .children(exchange)
        .children(tray.as_ref().and_then(|tray| room_chips(tray, chip_look)))
        .child(
            v_flex()
                .relative()
                .w_full()
                .child(bounds_probe(ask_bounds))
                .child(asking)
                .child(
                    div()
                        .mt(px(6.))
                        .px(px(4.))
                        .min_h(px(17.))
                        .text_size(px(12.))
                        .line_height(px(17.))
                        .text_color(x.ground_muted)
                        .when_some(hint, |el, hint| el.child(hint)),
                )
                .children(notices.into_iter().map(|notice| {
                    div()
                        .mt(px(8.))
                        .px(px(4.))
                        .text_size(px(13.))
                        .text_color(x.ground_ink)
                        .child(notice)
                })),
        )
        .font_family(SANS)
        .text_color(x.ground_ink)
}
