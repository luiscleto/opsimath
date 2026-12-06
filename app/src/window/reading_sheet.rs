//! A lesson's reading from Home: the links on the lessons' steps, the sheet a link opens
//! with the reads it makes, and where the keyboard's focus goes while it covers Home.

use std::collections::HashMap;
use std::rc::Rc;

use chrono::Local;
use gpui_kit::base::FocusTrapElement as _;
use gpui_kit::*;

use crate::controls;
use crate::lesson_sheet::{self, Links};
use crate::model;
use crate::theme::Palette;
use crate::{home, thread};

use super::layout::over_page;
use super::{Workspace, page_frame};

pub(super) struct HomeReading {
    /// The lesson whose sheet is open, as `topic/node`.
    pub(super) open: Option<String>,
    /// Where the press that closed the sheet from outside it was, and its lesson: when
    /// that press lands on the lesson's own link, its click leaves the sheet closed.
    closed_at: Option<(model::Press, String)>,
    reads: model::SheetReads,
    scroll: ScrollHandle,
    /// The sheet's own focus, its Close button, and where keyboard focus was before it opened.
    pub(super) focus: FocusHandle,
    pub(super) close_focus: FocusHandle,
    pub(super) focus_before: Option<FocusHandle>,
}

impl HomeReading {
    pub(super) fn new(focus: FocusHandle, close_focus: FocusHandle) -> HomeReading {
        HomeReading {
            open: None,
            closed_at: None,
            reads: model::SheetReads::default(),
            scroll: ScrollHandle::new(),
            focus,
            close_focus,
            focus_before: None,
        }
    }
}

impl Workspace {
    /// The links on the day's lesson steps, worded from what the plan says each lesson has.
    pub(super) fn reading_links(&self, cx: &mut Context<Self>) -> Links {
        let words: HashMap<String, &'static str> = self
            .today
            .value
            .as_ref()
            .map(model::plan_links)
            .unwrap_or_default()
            .into_iter()
            .collect();
        let entity = cx.entity();
        Links {
            words: Rc::new(words),
            open: self.home_reading.open.clone(),
            on_press: Rc::new(move |key, at, window, cx| {
                entity.update(cx, |this, cx| this.press_reading(key, at, window, cx))
            }),
        }
    }

    /// A lesson's link was clicked: it opens the lesson's sheet in place of any other, or
    /// closes its own.
    fn press_reading(
        &mut self,
        key: &str,
        at: Option<Point<Pixels>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let closed = self.home_reading.closed_at.take();
        let open = model::pressed_link(
            self.home_reading.open.as_deref(),
            closed.as_ref().map(|(at, key)| (*at, key.as_str())),
            key,
            at.map(press),
        );
        if open.is_some() {
            if !self.home_reading.focus.contains_focused(window, cx)
                && !self.home_reading.close_focus.is_focused(window)
            {
                self.home_reading.focus_before = window.focused(cx);
            }
            self.home_reading.scroll.set_offset(point(px(0.), px(0.)));
            if home::is_two_columns(f32::from(window.viewport_size().width)) {
                self.home_scroll.set_offset(point(px(0.), px(0.)));
                controls::focus_layer(
                    Some(&self.home_reading.close_focus),
                    &self.home_reading.focus,
                    window,
                    cx,
                );
            }
            self.read_sheet(key, cx);
        }
        let closed = open.is_none();
        self.home_reading.open = open;
        if closed {
            self.move_reading_focus(false, false, window, cx);
        } else {
            self.keep_layers_focus(window, cx);
        }
        cx.notify();
    }

    /// Reads the lesson's sources for its sheet, and its lab unless the plan says it has
    /// none, each in the background.
    fn read_sheet(&mut self, key: &str, cx: &mut Context<Self>) {
        let with_lab = self
            .today
            .value
            .as_ref()
            .is_none_or(|today| model::lab_to_read(today, key));
        let asked = self.home_reading.reads.ask(key, with_lab);
        let (opsi, lesson) = (self.opsi.clone(), key.to_string());
        cx.spawn(async move |this, cx| {
            let sources = cx
                .background_executor()
                .spawn(async move { opsi.reading(&lesson) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.home_reading.reads.sources_read(asked, sources);
                cx.notify();
            });
        })
        .detach();
        if !with_lab {
            return;
        }
        let (opsi, lesson) = (self.opsi.clone(), key.to_string());
        cx.spawn(async move |this, cx| {
            let lab = cx
                .background_executor()
                .spawn(async move { opsi.lab(&lesson) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.home_reading.reads.lab_read(asked, lab);
                cx.notify();
            });
        })
        .detach();
    }

    /// Closes the sheet, and gives the focus back at once, so the next key already goes
    /// where it was.
    pub(super) fn close_reading(
        &mut self,
        at: Option<Point<Pixels>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(key) = self.home_reading.open.take() {
            self.home_reading.closed_at = at.map(|at| (press(at), key));
            self.move_reading_focus(false, false, window, cx);
            cx.notify();
        }
    }

    /// The open sheet's lesson, and whether it stands in the flow beside the plan (true)
    /// or covers the page (false); nothing when no sheet shows.
    pub(super) fn shown_sheet(&self, width: f32) -> Option<(&str, bool)> {
        let key = self.home_reading.open.as_deref()?;
        let today = self.today.value.as_ref()?;
        if !model::plan_links(today).iter().any(|(k, _)| k == key) {
            return None;
        }
        Some((key, home::is_two_columns(width)))
    }

    /// The sheet covers the home page, boxes and all.
    pub(super) fn reading_covers(&self, window: &Window) -> bool {
        let width = f32::from(window.viewport_size().width);
        self.home == Some(true)
            && self.settings.is_none()
            && self.subjects.is_none()
            && matches!(self.shown_sheet(width), Some((_, false)))
    }

    /// Moves the focus as `model::sheet_focus` says. While an in-flow sheet stays open,
    /// focus stays wherever the learner puts it and `focus_before` is kept for close.
    pub(super) fn move_reading_focus(
        &mut self,
        open: bool,
        covers: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if open && !covers {
            return;
        }
        let inside = self.home_reading.focus.contains_focused(window, cx)
            || self.home_reading.close_focus.is_focused(window);
        let nowhere = !self.page_focus.contains_focused(window, cx);
        let before = self.home_reading.focus_before.is_some();
        match model::sheet_focus(covers, inside, nowhere, before) {
            model::SheetFocus::Take => {
                if !before {
                    self.home_reading.focus_before = window.focused(cx);
                }
                controls::focus_layer(
                    Some(&self.home_reading.close_focus),
                    &self.home_reading.focus,
                    window,
                    cx,
                );
            }
            model::SheetFocus::Return => {
                let before = self.home_reading.focus_before.take();
                self.restore_focus(before, window, cx);
            }
            model::SheetFocus::Stay if !covers => self.home_reading.focus_before = None,
            model::SheetFocus::Stay => {}
        }
    }

    /// Home's page with the sheet open over it where the sheet covers the page. Beside the
    /// plan it stands in Home's middle: see `reading_beside`.
    pub(super) fn with_reading_sheet(
        &self,
        page: Div,
        width: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let Some((key, beside)) = self.shown_sheet(width) else {
            return page;
        };
        if beside {
            return page;
        }
        let p = Palette::get(cx);
        let reading_scroll = self.home_reading.scroll.clone();
        let blocked = self.layers(window, cx).blocks_page_scroll();
        let sheet = self.reading_sheet(key, Some(self.lab_width.min(width - 48.)), cx);
        page.child(over_page(
            "reading-scrim",
            Box::new(cx.listener(|this, _, window, cx| this.close_reading(None, window, cx))),
            div()
                .absolute()
                .top_0()
                .right_0()
                .h_full()
                .occlude()
                .on_key_down(move |event: &KeyDownEvent, window, cx| {
                    if !blocked && controls::scroll_by_key(&reading_scroll, event, window) {
                        cx.stop_propagation();
                    }
                })
                .child(sheet)
                .focus_trap("reading-trap", &self.home_reading.focus),
            p,
        ))
    }

    /// The sheet in Home's right column beside the plan, so nothing is covered or cut and
    /// every Start and the dean's box stay usable: a press on the page around it closes it,
    /// and one in the box leaves it open.
    pub(super) fn reading_beside(&self, width: f32, cx: &mut Context<Self>) -> Option<home::Aside> {
        let (key, beside) = self.shown_sheet(width)?;
        if !beside {
            return None;
        }
        let sheet = self.reading_sheet(key, None, cx);
        Some(home::Aside {
            sheet: div()
                .w_full()
                .block_mouse_except_scroll()
                .track_focus(&self.home_reading.focus)
                .child(sheet)
                .into_any_element(),
            on_press_around: Box::new(cx.listener(|this, event: &MouseDownEvent, window, cx| {
                this.close_reading(Some(event.position), window, cx)
            })),
        })
    }

    fn reading_sheet(
        &self,
        key: &str,
        width: Option<f32>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let now = Local::now();
        let title = self
            .today
            .value
            .as_ref()
            .map(|today| today.title(key))
            .unwrap_or(key);
        let read = self.home_reading.reads.of(key);
        let lab = read
            .and_then(|read| read.lab.as_ref())
            .filter(|lab| lab.has_lab())
            .map(|lab| model::lab_card(lab, now));
        let frame = page_frame(now, None, cx);
        lesson_sheet::sheet(
            lesson_sheet::Sheet {
                title,
                lab,
                readings: read
                    .and_then(|read| read.sources.as_deref())
                    .unwrap_or_default(),
                unread: read.is_some_and(|read| read.failed),
                width,
                scroll: self.home_reading.scroll.clone(),
                close_focus: self.home_reading.close_focus.clone(),
                on_link: Rc::new(|url, _, cx| thread::open_web(url, cx)),
                on_close: Box::new(
                    cx.listener(|this, _, window, cx| this.close_reading(None, window, cx)),
                ),
            },
            &frame,
        )
    }
}

fn press(at: Point<Pixels>) -> model::Press {
    (f32::from(at.x), f32::from(at.y))
}
