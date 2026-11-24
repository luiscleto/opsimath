//! Lays the window out: the exam room, Settings, the home page, or the day column, the
//! thread and the lab drawer, as the window's width allows. Also where focus goes on each
//! page, and the edges that resize the day column and the lab drawer.

use std::rc::Rc;

use chrono::Local;
use gpui_kit::component::input::Paste;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::drafts::Which;
use crate::files;
use crate::model::{self, Placement, Room};
use crate::settings;
use crate::theme::{Palette, SANS};
use crate::thread::{MEASURE, OnClick, WIDE};
use crate::{SwitchTheme, day, room};

use super::settings_page::remember;
use super::thread_pane::{CTRL_ENTER_SENDS, ENTER_SENDS};
use super::{Workspace, page_frame};

/// Below this width the day column folds into a button in the top bar, and the lab drawer
/// opens over the thread.
pub(super) const NARROW: f32 = 1000.;
/// The narrowest the thread gets beside the lab drawer.
const LEAST_THREAD: f32 = 560.;
/// How many pictures stay decoded before the window lets go of them all.
const KEPT_PICTURES: usize = 32;

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Each picture read stays decoded until let go of: past a few dozen, start again.
        self.images.update(cx, |images, cx| {
            if images.len() > KEPT_PICTURES {
                images.clear(window, cx);
            }
        });
        let viewer = self.viewing.as_ref().map(|path| {
            let entity = cx.entity();
            files::viewer(
                path,
                &self.images,
                Rc::new(move |_, cx| {
                    entity.update(cx, |this, cx| {
                        this.viewing = None;
                        cx.notify();
                    })
                }),
                Palette::get(cx),
            )
        });
        if let Some(room) = self.room() {
            // The exam ends on the thread, at its results, whatever page it began over.
            self.home = Some(false);
            self.settings = None;
            self.focus_room(&room, window, cx);
            return page_root(div(), cx)
                .track_focus(&self.room_focus)
                .child(self.room_view(&room, window, cx))
                .children(viewer)
                .into_any_element();
        }
        if let Some(settings) = self.settings.clone().filter(|_| self.home == Some(true)) {
            return page_root(div(), cx)
                .child(self.settings_view(&settings, cx))
                .into_any_element();
        }
        if self.home == Some(true) {
            self.focus_home(window, cx);
            return page_root(div(), cx)
                .child(self.home_view(window, cx))
                .into_any_element();
        }
        self.focus_thread(window, cx);
        self.thread_page(window, cx)
            .children(viewer)
            .into_any_element()
    }
}

impl Workspace {
    /// Focus goes to the answer field when a new question opens, and back to the room from
    /// a box of the thread or the home page, which would take keys meant for the room.
    fn focus_room(&mut self, room: &Room, window: &mut Window, cx: &mut Context<Self>) {
        let open = room
            .question
            .as_ref()
            .filter(|q| q.is_open_question())
            .map(|q| q.id.clone());
        if open.is_some() && open != self.focused_question {
            if self.focused_question.is_some() {
                for field in [&self.answer_box, &self.ask_box] {
                    field.update(cx, |state, cx| state.set_value("", window, cx));
                }
                // A file attached for one question is not sent with the next.
                self.clear_drafts(&[Which::Answer, Which::Ask], cx);
            }
            self.focused_question = open;
            self.answer_box
                .update(cx, |state, cx| state.focus(window, cx));
        } else if matches!(
            self.box_with_focus(window, cx),
            Some(Which::Thread | Which::Dean)
        ) || window.focused(cx).is_none()
            || (open.is_some() && self.room_focus.is_focused(window))
        {
            match open {
                Some(_) => self
                    .answer_box
                    .update(cx, |state, cx| state.focus(window, cx)),
                None => self.room_focus.focus(window, cx),
            }
        }
    }

    /// Focus goes to the box to the dean from a box of another view, from the room's own
    /// focus, or from nowhere.
    fn focus_home(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let elsewhere = matches!(
            self.box_with_focus(window, cx),
            Some(Which::Thread | Which::Answer | Which::Ask)
        );
        if elsewhere || window.focused(cx).is_none() || self.room_focus.is_focused(window) {
            self.dean_box
                .update(cx, |state, cx| state.focus(window, cx));
        }
    }

    /// The room's own focus, a click there, or a box of another view would take keys meant
    /// for the thread: focus goes to the reply box.
    fn focus_thread(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(
            self.box_with_focus(window, cx),
            Some(Which::Dean | Which::Answer | Which::Ask)
        ) || self.room_focus.is_focused(window)
        {
            self.focus_reply_box(window, cx);
        }
    }

    /// The day column, the thread's pane and the lab drawer, side by side where the window
    /// is wide enough and over the thread where it is not.
    fn thread_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let p = Palette::get(cx);
        let width = window.viewport_size().width;
        let narrow = width < px(NARROW);
        let recipient = self.recipient();
        let layout = model::layout(narrow, self.drawer_open(&recipient));
        let window_width = f32::from(width);
        // Beside the thread the drawer leaves the thread room for its column; over it, a
        // strip of the thread shows.
        let lab_width = match layout.drawer {
            Placement::Sheet => self.lab_width.min(window_width - 48.),
            _ => self.lab_width.min(window_width - LEAST_THREAD).max(0.),
        };
        let mut pane = width;
        if layout.day_column {
            pane -= px(self.day_width);
        }
        if layout.drawer == Placement::Beside {
            pane -= px(lab_width);
        }
        let measure = px(MEASURE).min(pane - px(48.));
        let wide = px(WIDE).min(pane - px(48.)).max(measure);

        let list = self.list(measure, wide, cx);
        let banner = self.banner().map(|text| {
            h_flex().w_full().justify_center().pt(px(14.)).child(
                div()
                    .w(measure)
                    .px(px(14.))
                    .py(px(10.))
                    .rounded(px(9.))
                    .border_1()
                    .border_color(p.rule2)
                    .text_size(px(13.))
                    .text_color(p.ink2)
                    .child(text),
            )
        });
        let foot = self.reply_box_view(&recipient, measure, window, cx);
        let sheet = self.sheet_overlay(cx);
        let pane_view = v_flex()
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .bg(p.paper)
            .child(self.top_bar(&recipient, narrow, !layout.day_column, cx))
            .children(banner)
            .child(div().flex_1().min_h_0().child(list))
            .child(foot)
            .children(sheet);

        let day_over = (!layout.day_column && self.day_open).then(|| {
            over_page(
                "scrim",
                Box::new(cx.listener(|this, _, _, cx| {
                    this.day_open = false;
                    cx.notify();
                })),
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .h_full()
                    .occlude()
                    .child(self.day_column(cx)),
                p,
            )
        });
        let day_edge = layout.day_column.then(|| self.day_edge(cx));
        let lab_beside = match layout.drawer {
            Placement::Beside => self.lab_drawer(lab_width, false, cx),
            _ => None,
        };
        let lab_edge = lab_beside
            .is_some()
            .then(|| self.lab_edge(window_width - lab_width, cx));
        let lab_over = match layout.drawer {
            Placement::Sheet => self.lab_drawer(lab_width, true, cx).map(|drawer| {
                over_page(
                    "lab-scrim",
                    Box::new(cx.listener(|this, _, _, cx| {
                        this.drawer_run = None;
                        cx.notify();
                    })),
                    div()
                        .absolute()
                        .top_0()
                        .right_0()
                        .h_full()
                        .occlude()
                        .child(drawer),
                    p,
                )
            }),
            _ => None,
        };
        page_root(h_flex(), cx)
            .relative()
            .bg(p.paper)
            .text_color(p.ink)
            .when(self.day_resizing, |el| {
                el.cursor_col_resize()
                    .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                        if event.pressed_button == Some(MouseButton::Left) {
                            this.drag_day_edge(event.position.x, cx);
                        } else {
                            this.keep_day_width(false, cx);
                        }
                    }))
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| this.keep_day_width(false, cx)),
                    )
            })
            .when(self.lab_resizing, |el| {
                el.cursor_col_resize()
                    .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, window, cx| {
                        if event.pressed_button == Some(MouseButton::Left) {
                            let right = window.viewport_size().width - event.position.x;
                            this.drag_lab_edge(f32::from(right), cx);
                        } else {
                            this.keep_lab_width(false, cx);
                        }
                    }))
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| this.keep_lab_width(false, cx)),
                    )
            })
            .when(layout.day_column, |el| el.child(self.day_column(cx)))
            .child(pane_view)
            .children(lab_beside)
            .children(day_over)
            .children(lab_over)
            .children(day_edge)
            .children(lab_edge)
    }

    fn room_view(&self, room: &Room, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let width = window.viewport_size().width;
        let frame = page_frame(Local::now(), self.shelf(cx), cx);
        room::draw(
            room::Parts {
                room,
                answer: &self.answer_box,
                ask: &self.ask_box,
                answer_empty: !self.has_draft(Which::Answer, cx),
                ask_empty: !self.has_draft(Which::Ask, cx),
                answer_tray: self.tray(Which::Answer, "answer-files", cx),
                ask_tray: self.tray(Which::Ask, "ask-files", cx),
                answer_hint: self.answer_focused.then_some(CTRL_ENTER_SENDS),
                ask_hint: self.ask_focused.then_some(ENTER_SENDS),
                sending: matches!(self.sending_box, Some(Which::Answer | Which::Ask)),
                notice: self.notice_text(&[Which::Answer, Which::Ask], false),
                on_stop: Box::new(cx.listener(|this, _, _, cx| {
                    this.left_room = model::room(this.views()).map(|r| r.examiner.run);
                    this.notice = None;
                    cx.notify();
                })),
                on_answer: Box::new(
                    cx.listener(|this, _, window, cx| this.answer_question(window, cx)),
                ),
                on_ask: Box::new(cx.listener(|this, _, window, cx| this.ask_examiner(window, cx))),
                terminals: self.terminals_view(cx),
            },
            &frame,
            width,
        )
    }

    fn day_column(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let p = Palette::get(cx);
        let day = self.day();
        let theme_entity = cx.entity();
        let actions = self.day_actions(cx);
        day::column(
            day.as_ref(),
            self.today.error.as_deref(),
            Local::now(),
            self.day_width,
            p,
            actions,
            Box::new(move |_, window, cx| {
                theme_entity.update(cx, |this, cx| this.switch_theme(window, cx))
            }),
            self.theme.label(),
        )
    }

    /// The day column's edge, which drags to resize the column and resets on a double
    /// click.
    fn day_edge(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        edge(
            "day-edge",
            self.day_width,
            self.day_resizing,
            Palette::get(cx),
        )
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, event: &MouseDownEvent, _, cx| {
                cx.stop_propagation();
                if event.click_count >= 2 {
                    this.keep_day_width(true, cx);
                } else {
                    this.day_resizing = true;
                    cx.notify();
                }
            }),
        )
    }

    /// Sets the day column's width while its edge is dragged.
    fn drag_day_edge(&mut self, x: Pixels, cx: &mut Context<Self>) {
        let width = settings::day_width(f32::from(x));
        if width != self.day_width {
            self.day_width = width;
            cx.notify();
        }
    }

    /// Keeps the day column's width for the next run; with `reset`, goes back to the
    /// usual width first.
    fn keep_day_width(&mut self, reset: bool, cx: &mut Context<Self>) {
        self.day_resizing = false;
        if reset {
            self.day_width = settings::DAY_WIDTH;
        }
        remember(
            "day-width",
            self.day_width.to_string(),
            "the day column's width",
            cx,
        );
        cx.notify();
    }
}

/// The root of every page: Ctrl+V with files attaches them to the box with focus, and the
/// theme's shortcut switches the theme.
fn page_root(root: Div, cx: &mut Context<Workspace>) -> Stateful<Div> {
    root.id("workspace")
        .capture_action(cx.listener(|this, _: &Paste, window, cx| {
            if this.paste_files(window, cx) {
                cx.stop_propagation();
            }
        }))
        .on_action(cx.listener(|this, _: &SwitchTheme, window, cx| this.switch_theme(window, cx)))
        .size_full()
        .font_family(SANS)
}

/// `panel` over the page, on a scrim that closes it when clicked.
pub(super) fn over_page(scrim: &'static str, on_close: OnClick, panel: Div, p: Palette) -> Div {
    div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .child(
            div()
                .id(scrim)
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .bg(p.scrim)
                .on_click(on_close),
        )
        .child(panel)
}

/// The strip at `left` that drags to resize a column; `dragging` while it does.
pub(super) fn edge(id: &'static str, left: f32, dragging: bool, p: Palette) -> Stateful<Div> {
    div()
        .id(id)
        .absolute()
        .top_0()
        .bottom_0()
        .left(px(left - 3.))
        .w(px(6.))
        .cursor_col_resize()
        .hover(|el| el.bg(p.rule2.opacity(0.5)))
        .when(dragging, |el| el.bg(p.rule2.opacity(0.5)))
}
