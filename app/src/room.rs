//! Draws the exam room: the band, the question on its card with the answer field, and
//! under the card the learner's questions about it to the examiner.

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::component::Theme;
use gpui_kit::component::input::{Textarea, TextareaState};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::controls;
use crate::files::{self, ChipLook, Tray};
use crate::markdown::{self, Block};
use crate::model::{Blocked, BoxGate, Room};
use crate::theme::{Ground, Palette, SANS, SERIF};
use crate::thread::{self, Figure, Frame, NoteLook, OnClick, Voice};
use crate::views::{Kind, Message};

const COLUMN: f32 = 780.;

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
    /// Whether each field holds focus.
    pub answer_focused: bool,
    pub ask_focused: bool,
    /// The key-hint words for each field when it can send.
    pub answer_hint: &'static str,
    pub ask_hint: &'static str,
    /// Shared send/attach/lock gate for each field.
    pub answer_gate: BoxGate,
    pub ask_gate: BoxGate,
    /// What the last answer send or start said, a line each.
    pub answer_notices: Vec<String>,
    /// What the last clarifying-question send said, a line each.
    pub ask_notices: Vec<String>,
    pub on_stop: OnClick,
    pub on_answer: OnClick,
    pub on_ask: OnClick,
    /// For an examiner waiting on a prompt in its own terminal.
    pub terminals: thread::Terminals,
    pub terminal_focus: &'a FocusHandle,
    pub scroll: ScrollHandle,
    pub suppress_autoscroll: Rc<Cell<bool>>,
    pub reveal_answer: Rc<Cell<bool>>,
    pub reveal_ask: Rc<Cell<bool>>,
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
        answer_focused,
        ask_focused,
        answer_hint,
        ask_hint,
        answer_gate,
        ask_gate,
        answer_notices,
        ask_notices,
        on_stop,
        on_answer,
        on_ask,
        terminals,
        terminal_focus,
        scroll,
        suppress_autoscroll,
        reveal_answer,
        reveal_ask,
    } = parts;

    let stop = controls::quiet_button_state(
        "stop-for-now",
        "Stop for now",
        false,
        false,
        room_button_palette(frame.palette, x.ground_field, x.band_ink),
    )
    .py(px(7.))
    .on_click(on_stop);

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
                .child(room.kind.title())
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

    let answer = Field {
        state: answer,
        empty: answer_empty,
        focused: answer_focused,
        gate: answer_gate,
        hint: answer_hint,
        on_send: on_answer,
        tray: answer_tray,
    };
    let ask = Field {
        state: ask,
        empty: ask_empty,
        focused: ask_focused,
        gate: ask_gate,
        hint: ask_hint,
        on_send: on_ask,
        tray: ask_tray,
    };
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
                narrowest: column,
                widest: column,
            },
        };
        div().mb(px(18.)).child(thread::blocked_note(
            &blocked,
            &terminals,
            Some(terminal_focus),
            look,
            frame,
        ))
    });
    let answer_sending = answer.gate.is_locked();
    let card = card(room, answer, answer_notices, reveal_answer, frame, column);
    let aside = aside(
        room,
        ask,
        ask_notices,
        answer_sending,
        reveal_ask,
        frame,
        column,
    );
    let content = v_flex()
        .w(column)
        .mx_auto()
        .pt(px(22.))
        .pb(px(28.))
        .children(blocked)
        .child(card)
        .child(aside);
    v_flex()
        .size_full()
        .bg(x.ground)
        .text_color(x.ground_ink)
        .font_family(SANS)
        .child(band)
        .child(
            div().flex_1().min_h_0().w_full().child(
                controls::scroll_y("room", scroll, content)
                    .on(Ground::Room)
                    .suppress_autoscroll(suppress_autoscroll),
            ),
        )
}

/// A text field with its send button.
struct Field<'a> {
    state: &'a Entity<TextareaState>,
    empty: bool,
    focused: bool,
    gate: BoxGate,
    hint: &'static str,
    on_send: OnClick,
    tray: Option<Tray>,
}

fn room_button_palette(p: Palette, bg: Hsla, ink: Hsla) -> Palette {
    let x = p.room;
    Palette {
        rule: x.ground_rule,
        rule2: x.ground_rule,
        raised: bg,
        sunk: x.ground,
        hover: x.ground_rule,
        selected: x.ground_muted.opacity(0.35),
        ink,
        muted: x.ground_muted,
        accent: x.accent,
        ..p
    }
}

struct ThemeSwap<'a> {
    cx: &'a mut App,
    saved: (Hsla, Hsla, Hsla, Hsla),
}

impl Drop for ThemeSwap<'_> {
    fn drop(&mut self) {
        let theme = Theme::global_mut(self.cx);
        (
            theme.foreground,
            theme.muted_foreground,
            theme.selection,
            theme.caret,
        ) = self.saved;
    }
}

/// `gpui-kit`'s `Textarea` reads placeholder, selection and caret colours from the global
/// `Theme` during `request_layout`; swap those four fields around layout so the Ask box
/// stays readable on the exam room's dark ground in the light theme.
struct DarkGroundTextarea {
    inner: AnyElement,
    ink: Hsla,
    muted: Hsla,
    selection: Hsla,
}

impl Element for DarkGroundTextarea {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        if Palette::is_dark(cx) {
            return (self.inner.request_layout(window, cx), ());
        }
        let saved = {
            let theme = Theme::global_mut(cx);
            let prev = (
                theme.foreground,
                theme.muted_foreground,
                theme.selection,
                theme.caret,
            );
            theme.foreground = self.ink;
            theme.muted_foreground = self.muted;
            theme.selection = self.selection;
            theme.caret = self.ink;
            prev
        };
        let guard = ThemeSwap { cx, saved };
        (self.inner.request_layout(window, guard.cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.inner.prepaint(window, cx);
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.inner.paint(window, cx);
    }
}

fn card(
    room: &Room,
    field: Field,
    notices: Vec<String>,
    reveal_answer: Rc<Cell<bool>>,
    frame: &Frame,
    column: Pixels,
) -> Div {
    let p = frame.palette;
    let x = p.room;
    let Field {
        state: answer,
        empty,
        focused,
        gate,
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
            0 => room.kind.starting().to_string(),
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
    let open = room.answer_open(gate.is_locked());
    if !open {
        reveal_answer.set(false);
    }
    if open {
        let locked = gate.is_locked();
        let disabled = !gate.can_send(empty);
        let attach_disabled = !gate.can_attach();
        let send_palette = Palette {
            ink: x.action,
            paper: x.action_ink,
            rule: x.rule,
            sunk: x.soft,
            muted: x.muted,
            ..p
        };
        let send = controls::primary_button_on(
            "send-answer",
            room.send_answer_label(locked),
            disabled,
            x.card,
            send_palette,
        )
        .px(px(13.))
        .py(px(9.))
        .when(!disabled, |el| el.on_click(on_answer));

        let accent_focus = room.answer_takes_accent();
        let focus_border = if accent_focus { p.accent } else { x.muted };
        let halo = focus_border.opacity(if accent_focus { 0.16 } else { 0.12 });
        let field = controls::input_frame(
            v_flex().w_full().mt(px(16.)).rounded(px(12.)).bg(x.field),
            focused && !locked,
            x.rule,
            focus_border,
            halo,
        )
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
                .child(
                    Textarea::new(answer)
                        .appearance(false)
                        .text_color(if locked { x.muted } else { x.ink })
                        .disabled(locked),
                ),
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
                .child(files::attach_button(tray, look, attach_disabled))
        }));
        let field = match &tray {
            Some(tray) if !attach_disabled => {
                files::takes_drops(field, tray, p.accent, p.accent_soft)
            }
            _ => field,
        };
        let chip_look = ChipLook {
            bg: x.soft,
            border: x.rule,
            ink: x.ink,
            muted: x.muted,
            hover: x.rule,
            ring: p.accent,
            refused: x.ink,
            show_refused: true,
        };
        body = body.child(
            v_flex()
                .relative()
                .w_full()
                .child(field)
                .children(
                    tray.as_ref()
                        .and_then(|tray| files::chips(tray, locked, chip_look))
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
                            "You can edit this until you send it. Once sent, it cannot be changed.",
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
                        .when(gate.shows_send_hint(focused), |el| el.child(hint)),
                )
                .child(controls::reveal_in_scroll(reveal_answer)),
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
    } else if let Some(line) = room.waiting_line_while(gate.is_locked()) {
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
    answer_sending: bool,
    reveal_ask: Rc<Cell<bool>>,
    frame: &Frame,
    column: Pixels,
) -> Div {
    let p = frame.palette;
    let x = p.room;
    let Field {
        state: ask,
        empty,
        focused,
        gate,
        hint,
        on_send: on_ask,
        tray,
    } = field;
    let exchange = room.aside.iter().map(|message| {
        let refused = message.delivered == Some(false);
        let (who, mut voice) = if message.kind == Kind::Tell {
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
        if refused {
            voice.ink = x.ground_muted;
        }
        let words: Vec<AnyElement> = if message.kind == Kind::Tell {
            let shelf = frame.files.as_ref();
            let room_files_palette = Palette {
                raised: x.ground_field,
                sunk: x.ground_field,
                rule2: x.ground_rule,
                hover: x.ground_rule,
                selected: x.ground_rule,
                ink: x.ground_ink,
                ink2: x.ground_ink,
                muted: x.ground_muted,
                accent: x.accent,
                ..Palette::for_ground(true)
            };
            let files = shelf.and_then(|shelf| {
                files::attachments(&message.id, &message.attachments, shelf, room_files_palette)
            });
            let mut words = Vec::new();
            if message.has_words() {
                words.push(thread::typed(
                    &message.id,
                    message.text.clone(),
                    voice,
                    frame,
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
            said(message, voice, look, x.ground_muted, frame)
        };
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
                    .children(words)
                    .when(refused, |el| {
                        el.child(
                            div()
                                .mt(px(4.))
                                .text_size(px(12.5))
                                .text_color(x.ground_muted)
                                .child(format!(
                                    "Not delivered: {}",
                                    message.reason.as_deref().unwrap_or(crate::model::NO_REASON)
                                )),
                        )
                    }),
            )
    });
    let open = room.ask_open(answer_sending, gate.is_locked());
    if !open {
        reveal_ask.set(false);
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
    let locked = gate.is_locked();
    let disabled = !gate.can_send(empty);
    let attach_disabled = !gate.can_attach();
    let button = controls::quiet_button_state(
        "ask-examiner",
        room.ask_label(locked),
        false,
        disabled,
        room_button_palette(frame.palette, x.ground, x.ground_ink),
    )
    .h(px(files::CONTROL))
    .py_0()
    .flex()
    .items_center()
    .justify_center()
    .when(!disabled, |el| el.on_click(on_ask));
    let asking = controls::input_frame(
        h_flex()
            .mt(px(2.))
            .gap(px(10.))
            .items_end()
            .pl(px(if tray.is_some() { 8. } else { 14. }))
            .pr(px(8.))
            .py(px(8.))
            .rounded(px(10.))
            .bg(x.ground_field),
        focused && !locked,
        x.ground_rule,
        x.ground_ink,
        x.ground_ink.opacity(0.14),
    )
    .children(tray.as_ref().map(|tray| {
        let look = files::Look {
            fill: x.ground_rule,
            hover: x.ground_muted.opacity(0.45),
            ink: x.ground_ink,
            ring: x.accent,
        };
        files::beside_line(files::attach_button(tray, look, attach_disabled), 2.)
    }))
    .child(
        div()
            .flex_1()
            .min_w_0()
            .pb(px(2.))
            .text_size(px(14.5))
            .child(DarkGroundTextarea {
                inner: Textarea::new(ask)
                    .appearance(false)
                    .text_color(if locked { x.ground_muted } else { x.ground_ink })
                    .disabled(locked)
                    .into_any_element(),
                ink: x.ground_ink,
                muted: x.ground_muted,
                selection: p.selection_on(Ground::Room),
            }),
    )
    .child(files::beside_line(button, 2.));
    let asking = match &tray {
        Some(tray) if !attach_disabled => files::takes_drops(asking, tray, x.accent, x.accent_soft),
        _ => asking,
    };
    let chip_look = ChipLook {
        bg: x.ground_field,
        border: x.ground_rule,
        ink: x.ground_ink,
        muted: x.ground_muted,
        hover: x.ground_rule,
        ring: x.accent,
        refused: x.ground_ink,
        show_refused: true,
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
        .children(
            tray.as_ref()
                .and_then(|tray| files::chips(tray, locked, chip_look)),
        )
        .child(
            v_flex()
                .relative()
                .w_full()
                .child(asking)
                .child(
                    div()
                        .mt(px(6.))
                        .px(px(4.))
                        .min_h(px(17.))
                        .text_size(px(12.))
                        .line_height(px(17.))
                        .text_color(x.ground_muted)
                        .when(gate.shows_send_hint(focused), |el| el.child(hint)),
                )
                .children(notices.into_iter().map(|notice| {
                    div()
                        .mt(px(8.))
                        .px(px(4.))
                        .text_size(px(13.))
                        .text_color(x.ground_ink)
                        .child(notice)
                }))
                .child(controls::reveal_in_scroll(reveal_ask)),
        )
        .font_family(SANS)
        .text_color(x.ground_ink)
}
