//! A lesson's reading from Home: the sources and lab of each lesson of the day's plan,
//! read once, the links on the lessons' steps, and the sheet a link opens.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use chrono::Local;
use gpui_kit::*;

use crate::lesson_sheet::{self, Links};
use crate::model;
use crate::theme::Palette;
use crate::views::Lab;
use crate::{home, thread};

use super::layout::over_page;
use super::{Workspace, page_frame};

#[derive(Default)]
pub(super) struct HomeReading {
    /// The lesson whose sheet is open, as `topic/node`.
    pub(super) open: Option<String>,
    /// Where the press that closed the sheet from outside it was, and its lesson: when
    /// that press lands on the lesson's own link, its click leaves the sheet closed.
    closed_at: Option<(model::Press, String)>,
    /// Each lesson's lab by `topic/node`, read once, and the lessons asked for.
    labs: HashMap<String, Lab>,
    lab_asked: HashSet<String>,
}

impl Workspace {
    /// Reads the sources and the lab of each lesson of the day's plan that has not been
    /// read: once each, not on every refresh.
    pub(super) fn want_plan_reading(&mut self, cx: &mut Context<Self>) {
        let lessons = self
            .today
            .value
            .as_ref()
            .map(model::plan_lessons)
            .unwrap_or_default();
        for key in lessons {
            self.want_reading(key.clone(), cx);
            self.want_lesson_lab(key, false, cx);
        }
    }

    /// Reads the labs again as the plan's next read asks for them, keeping what shows
    /// until then: a subject's graph says whether a lesson has a lab.
    pub(super) fn forget_plan_labs(&mut self) {
        self.home_reading.lab_asked.clear();
    }

    /// Reads a lesson's lab with `opsi lab`, unless it was asked for already; `again`
    /// reads it anyway.
    fn want_lesson_lab(&mut self, key: String, again: bool, cx: &mut Context<Self>) {
        if !self.home_reading.lab_asked.insert(key.clone()) && !again {
            return;
        }
        let opsi = self.opsi.clone();
        cx.spawn(async move |this, cx| {
            let asked = key.clone();
            let lab = cx
                .background_executor()
                .spawn(async move { opsi.lab(&asked) })
                .await;
            let _ = this.update(cx, |this, cx| {
                match lab {
                    Ok(lab) => {
                        this.home_reading.labs.insert(key, lab);
                    }
                    Err(_) => {
                        this.home_reading.lab_asked.remove(&key);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The links on the day's lesson steps.
    pub(super) fn reading_links(&self, cx: &mut Context<Self>) -> Links {
        let lessons = self
            .today
            .value
            .as_ref()
            .map(model::plan_lessons)
            .unwrap_or_default();
        let words = lessons
            .into_iter()
            .filter_map(|key| {
                let sources = self.readings.get(&key).map(Vec::as_slice);
                let has_lab = self.home_reading.labs.get(&key).map(Lab::has_lab);
                model::reading_link(sources, has_lab).map(|words| (key, words))
            })
            .collect();
        let entity = cx.entity();
        Links {
            words: Rc::new(words),
            open: self.home_reading.open.clone(),
            on_press: Rc::new(move |key, at, _, cx| {
                entity.update(cx, |this, cx| this.press_reading(key, at, cx))
            }),
        }
    }

    /// A lesson's link was clicked: it opens the lesson's sheet in place of any other, or
    /// closes its own.
    fn press_reading(&mut self, key: &str, at: Option<Point<Pixels>>, cx: &mut Context<Self>) {
        let closed = self.home_reading.closed_at.take();
        let open = model::pressed_link(
            self.home_reading.open.as_deref(),
            closed.as_ref().map(|(at, key)| (*at, key.as_str())),
            key,
            at.map(press),
        );
        if open.is_some() {
            // Opened, it shows the lab as it is now, the task the builder may have written
            // since the plan's read.
            self.want_lesson_lab(key.to_string(), true, cx);
        }
        self.home_reading.open = open;
        cx.notify();
    }

    fn close_reading(&mut self, at: Option<Point<Pixels>>, cx: &mut Context<Self>) {
        if let Some(key) = self.home_reading.open.take() {
            self.home_reading.closed_at = at.map(|at| (press(at), key));
            cx.notify();
        }
    }

    /// Home's page with the sheet open over it, and Escape to close it: beside the plan,
    /// so every Start stays in sight and works, or over the page where the window has no
    /// room for both.
    pub(super) fn with_reading_sheet(&self, page: Div, width: f32, cx: &mut Context<Self>) -> Div {
        let Some(sheet) = self.reading_sheet(width, cx) else {
            return page;
        };
        page.child(sheet)
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape" {
                    cx.stop_propagation();
                    this.close_reading(None, cx);
                }
            }))
    }

    fn reading_sheet(&self, width: f32, cx: &mut Context<Self>) -> Option<Div> {
        let key = self.home_reading.open.as_deref()?;
        let today = self.today.value.as_ref()?;
        // Subjects covers the page, and stands alone.
        if self.subjects.is_some() || !model::plan_lessons(today).iter().any(|k| k == key) {
            return None;
        }
        let p = Palette::get(cx);
        let now = Local::now();
        let lab = self
            .home_reading
            .labs
            .get(key)
            .filter(|lab| lab.has_lab())
            .map(|lab| model::lab_card(lab, now));
        let beside = model::sheet_beside(width, home::plan_right(width), self.lab_width);
        let frame = page_frame(now, None, cx);
        let sheet = lesson_sheet::sheet(
            lesson_sheet::Sheet {
                title: today.title(key),
                lab,
                readings: self
                    .readings
                    .get(key)
                    .map(Vec::as_slice)
                    .unwrap_or_default(),
                width: beside.unwrap_or(self.lab_width.min(width - 48.)),
                on_link: Rc::new(|url, _, cx| thread::open_web(url, cx)),
                on_close: Box::new(cx.listener(|this, _, _, cx| this.close_reading(None, cx))),
            },
            &frame,
        );
        let placed = div().absolute().right_0().bottom_0().occlude().child(sheet);
        Some(match beside {
            Some(_) => placed.top(px(home::BAR)).on_mouse_down_out(cx.listener(
                |this, event: &MouseDownEvent, _, cx| this.close_reading(Some(event.position), cx),
            )),
            None => over_page(
                "reading-scrim",
                Box::new(cx.listener(|this, _, _, cx| this.close_reading(None, cx))),
                placed.top_0(),
                p,
            ),
        })
    }
}

fn press(at: Point<Pixels>) -> model::Press {
    (f32::from(at.x), f32::from(at.y))
}
