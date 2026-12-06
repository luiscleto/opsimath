//! The Subjects sheet: the subject and lesson it shows, the subject's records, and the
//! sheet over the page.

use std::rc::Rc;
use std::time::Instant;

use chrono::Local;
use gpui_kit::*;

use crate::model::{self, Event};
use crate::setup_view::LeaveTo;
use crate::subjects;
use crate::theme::Palette;
use crate::thread;
use crate::views::{Loaded, LogEntry};

use super::layout::over_page;
use super::{Workspace, page_frame};

/// How many of a subject's records the Subjects sheet reads.
const SUBJECT_RECORDS: usize = 2000;

/// The Subjects sheet: the subject shown, its open lesson and its records.
pub(super) struct SubjectsSheet {
    pub(super) topic: String,
    open: Option<String>,
    showing_detail: bool,
    log: Loaded<Vec<LogEntry>>,
}

impl Workspace {
    /// Opens Subjects on the next step's subject, else the first.
    pub(super) fn open_any_subject(&mut self, cx: &mut Context<Self>) {
        let next = self
            .today
            .value
            .as_ref()
            .and_then(|today| model::next_step(today, &self.views(), Local::now()))
            .and_then(|next| next.step.topics.first().cloned());
        let topic = next.or_else(|| self.map().first().map(|t| t.name.clone()));
        if let Some(topic) = topic {
            self.open_subjects(&topic, cx);
        }
    }

    /// Opens Subjects on `topic`, at the lesson it is on now.
    pub(super) fn open_subjects(&mut self, topic: &str, cx: &mut Context<Self>) {
        let open = self.map().iter().find(|t| t.name == topic).and_then(|t| {
            model::parts(t, self.map(), Local::now())
                .into_iter()
                .flat_map(|part| part.lessons)
                .find(|lesson| lesson.now)
                .map(|lesson| lesson.key)
        });
        self.subjects = Some(SubjectsSheet {
            topic: topic.to_string(),
            open: open.clone(),
            showing_detail: false,
            log: Loaded::default(),
        });
        self.holding = None;
        self.hold_error = None;
        if let Some(key) = open {
            self.want_reading(key, cx);
        }
        self.day_open = false;
        self.load_subject_log(cx);
        self.go(Event::Subjects, cx);
    }

    fn subjects_room(&self) -> subjects::SheetRoom {
        subjects::SheetRoom {
            on_thread: self.home != Some(true) && self.settings.is_none(),
            drawer_open: self.drawer_open(&self.recipient()),
            day_width: self.day_width,
            lab_width: self.lab_width,
        }
    }

    /// Shows one of the subject's lessons, with its reading.
    fn open_lesson(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(sheet) = &mut self.subjects {
            sheet.open = Some(key.to_string());
            sheet.showing_detail = true;
        }
        self.want_reading(key.to_string(), cx);
        let sheet_width = self
            .subjects_room()
            .sheet_width(f32::from(window.viewport_size().width));
        if model::Part::single_column(sheet_width) {
            window.focus(&self.subjects_focus, cx);
        }
        cx.notify();
    }

    /// Returns from a lesson's detail to the lesson list in one-column mode.
    fn back_to_lessons(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(sheet) = &mut self.subjects {
            sheet.showing_detail = false;
            window.focus(&self.subjects_focus, cx);
            cx.notify();
        }
    }

    /// Reads the records of the subject shown, for its lessons' histories.
    pub(super) fn load_subject_log(&mut self, cx: &mut Context<Self>) {
        let Some(topic) = self.subjects.as_ref().map(|s| s.topic.clone()) else {
            return;
        };
        let opsi = self.opsi.clone();
        let began = Instant::now();
        cx.spawn(async move |this, cx| {
            let asked = topic.clone();
            let log = cx
                .background_executor()
                .spawn(async move { opsi.log(Some(&asked), SUBJECT_RECORDS) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if let Some(sheet) = this.subjects.as_mut().filter(|s| s.topic == topic) {
                    sheet.log.set_read(began, log);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// The Subjects sheet over the page, when it is open.
    pub(super) fn sheet_overlay(&self, cx: &mut Context<Self>) -> Option<Div> {
        let p = Palette::get(cx);
        let sheet = self.subjects_sheet(cx)?;
        Some(over_page(
            "subjects-scrim",
            Box::new(cx.listener(|this, _, window, cx| this.close_subjects(window, cx))),
            div()
                .absolute()
                .top(px(14.))
                .left(px(14.))
                .right(px(14.))
                .bottom_0()
                .occlude()
                .child(sheet),
            p,
        ))
    }

    fn subjects_sheet(&self, cx: &mut Context<Self>) -> Option<Div> {
        let sheet = self.subjects.as_ref()?;
        let topics = self.map();
        let topic = topics.iter().find(|t| t.name == sheet.topic)?;
        let now = Local::now();
        let log = sheet.log.value.as_deref().unwrap_or_default();
        let detail = sheet
            .open
            .as_deref()
            .and_then(|key| model::detail(topic, topics, key, log, now));
        let reading = sheet
            .open
            .as_ref()
            .and_then(|key| self.readings.get(key))
            .map(Vec::as_slice)
            .unwrap_or_default();
        let topic_entity = cx.entity();
        let lesson_entity = cx.entity();
        let frame = page_frame(now, None, cx);
        let name = sheet.topic.clone();
        let room = self.subjects_room();
        Some(subjects::draw(
            subjects::Sheet {
                topics,
                topic: &sheet.topic,
                parts: model::parts(topic, topics, now),
                no_lessons: model::no_lessons(topic, self.today.value.as_ref(), now),
                on_ask_dean: Box::new(cx.listener(|this, _, window, cx| {
                    if this.settings.is_some() {
                        this.try_leave_settings(LeaveTo::AskDean, window, cx);
                        return;
                    }
                    this.subjects = None;
                    if this.home == Some(true) {
                        this.dean_box
                            .update(cx, |state, cx| state.focus(window, cx));
                        cx.notify();
                    } else {
                        this.ask_the_dean(false, window, cx);
                    }
                })),
                on_resume: Box::new(
                    cx.listener(move |this, _, _, cx| this.hold(name.clone(), None, cx)),
                ),
                resuming: self.hold_busy.as_deref() == Some(sheet.topic.as_str()),
                resume_error: self
                    .hold_error
                    .as_ref()
                    .filter(|(topic, _)| *topic == sheet.topic)
                    .map(|(_, error)| error.clone()),
                open: sheet.open.as_deref(),
                showing_detail: sheet.showing_detail,
                detail,
                reading,
                no_records: match (&sheet.log.value, &sheet.log.error) {
                    (_, Some(error)) => format!("The records could not be read: {error}"),
                    (None, None) => "Reading the records…".to_string(),
                    (Some(_), None) => "Nothing recorded yet.".to_string(),
                },
                room,
                on_topic: Rc::new(move |name, _, cx| {
                    topic_entity.update(cx, |this, cx| this.open_subjects(name, cx))
                }),
                on_lesson: Rc::new(move |key, window, cx| {
                    lesson_entity.update(cx, |this, cx| this.open_lesson(key, window, cx))
                }),
                on_back: Box::new(
                    cx.listener(|this, _, window, cx| this.back_to_lessons(window, cx)),
                ),
                on_link: Rc::new(|url, _, cx| thread::open_web(url, cx)),
                on_close: Box::new(
                    cx.listener(|this, _, window, cx| this.close_subjects(window, cx)),
                ),
                hold: self.subject_hold(&sheet.topic, now, cx),
            },
            &frame,
        ))
    }
}
