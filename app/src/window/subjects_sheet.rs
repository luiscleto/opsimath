//! The Subjects sheet: the subject and lesson it shows, the subject's records, and the
//! sheet over the page.

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Instant;

use chrono::Local;
use gpui_kit::*;

use crate::controls;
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
/// Space between the Subjects sheet and the window edges.
const SHEET_INSET: f32 = 14.;

/// The Subjects sheet: the subject shown, its open lesson and its records.
pub(super) struct SubjectsSheet {
    pub(super) topic: String,
    open: Option<String>,
    showing_detail: bool,
    log: Loaded<Vec<LogEntry>>,
    tabs_scroll: ScrollHandle,
    list_scroll: ScrollHandle,
    detail_scroll: ScrollHandle,
    back_focus: FocusHandle,
    detail_focus: FocusHandle,
    pub(super) hold_toggle_focus: FocusHandle,
    tab_handles: HashMap<String, FocusHandle>,
    lesson_handles: HashMap<String, FocusHandle>,
    reveal_tab: Rc<Cell<bool>>,
    reveal_lesson: Rc<Cell<bool>>,
    last_width: Cell<Option<f32>>,
}

impl SubjectsSheet {
    pub(super) fn selected_tab_focus(&self) -> Option<FocusHandle> {
        self.tab_handles.get(&self.topic).cloned()
    }
}

impl Workspace {
    /// Whether focus is on a managed handle owned by the open Subjects sheet, including
    /// one that is about to mount on this frame.
    pub(super) fn subjects_control_focused(&self, window: &Window) -> bool {
        let Some(sheet) = &self.subjects else {
            return false;
        };
        sheet.back_focus.is_focused(window)
            || sheet.detail_focus.is_focused(window)
            || sheet.hold_toggle_focus.is_focused(window)
            || sheet.tab_handles.values().any(|h| h.is_focused(window))
            || sheet.lesson_handles.values().any(|h| h.is_focused(window))
    }

    /// The scroll handle of whichever pane is currently shown in Subjects, so PageDown and
    /// PageUp work immediately after opening the sheet.
    pub(super) fn subjects_active_scroll(&self, window: &Window) -> Option<ScrollHandle> {
        let sheet = self.subjects.as_ref()?;
        let one_column = model::single_column(self.subjects_sheet_width(window));
        Some(if one_column && sheet.showing_detail {
            sheet.detail_scroll.clone()
        } else {
            sheet.list_scroll.clone()
        })
    }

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
        self.select_subject(topic, false, None, cx);
    }

    fn select_subject(
        &mut self,
        topic: &str,
        focus_tab: bool,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        let now = Local::now();
        let views = self.views();
        let parts = views
            .map
            .iter()
            .find(|t| t.name == topic)
            .map(|t| model::parts(t, &views, now))
            .unwrap_or_default();
        let open = parts
            .iter()
            .flat_map(|part| part.lessons.iter())
            .find(|lesson| lesson.now)
            .or_else(|| parts.iter().flat_map(|part| part.lessons.iter()).next())
            .map(|lesson| lesson.key.clone());
        let (tabs_scroll, mut tab_handles, back_focus, detail_focus, hold_toggle_focus) =
            match self.subjects.take() {
                Some(existing) => (
                    existing.tabs_scroll,
                    existing.tab_handles,
                    existing.back_focus,
                    existing.detail_focus,
                    existing.hold_toggle_focus,
                ),
                None => (
                    ScrollHandle::new(),
                    HashMap::new(),
                    controls::tab_handle(cx),
                    controls::tab_handle(cx),
                    controls::tab_handle(cx),
                ),
            };
        let topic_names: Vec<String> = self.map().iter().map(|t| t.name.clone()).collect();
        for name in topic_names {
            tab_handles
                .entry(name)
                .or_insert_with(|| controls::tab_handle(cx));
        }
        let lesson_handles: HashMap<String, FocusHandle> = parts
            .iter()
            .flat_map(|part| part.lessons.iter())
            .map(|lesson| (lesson.key.clone(), controls::tab_handle(cx)))
            .collect();
        let tab_focus = focus_tab.then(|| tab_handles.get(topic).cloned()).flatten();
        self.subjects = Some(SubjectsSheet {
            topic: topic.to_string(),
            open: open.clone(),
            showing_detail: false,
            log: Loaded::default(),
            tabs_scroll,
            list_scroll: ScrollHandle::new(),
            detail_scroll: ScrollHandle::new(),
            back_focus,
            detail_focus,
            hold_toggle_focus,
            tab_handles,
            lesson_handles,
            reveal_tab: Rc::new(Cell::new(true)),
            reveal_lesson: Rc::new(Cell::new(true)),
            last_width: Cell::new(None),
        });
        self.holding = None;
        self.hold_error = None;
        if let (Some(handle), Some(window)) = (tab_focus, window) {
            controls::focus_for_input(&handle, window, cx);
        }
        if let Some(key) = open {
            self.want_reading(key, cx);
        }
        self.day_open = false;
        self.load_subject_log(cx);
        self.go(Event::Subjects, cx);
    }

    fn step_subject(&mut self, delta: isize, window: &mut Window, cx: &mut Context<Self>) {
        let current = self.subjects.as_ref().map(|s| s.topic.as_str());
        let topics = self.map();
        let index = current.and_then(|name| topics.iter().position(|t| t.name == name));
        let Some(next) = model::step_list(index, topics.len(), delta) else {
            return;
        };
        let next_name = topics[next].name.clone();
        self.select_subject(&next_name, true, Some(window), cx);
    }

    fn subjects_sheet_width(&self, window: &Window) -> f32 {
        model::sheet_width(f32::from(window.viewport_size().width), SHEET_INSET)
    }

    /// Shows one of the subject's lessons, with its reading.
    fn open_lesson(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let one_column = model::single_column(self.subjects_sheet_width(window));
        let back_focus = if let Some(sheet) = &mut self.subjects {
            if sheet.open.as_deref() != Some(key) {
                sheet.detail_scroll = ScrollHandle::new();
            }
            sheet.open = Some(key.to_string());
            sheet.showing_detail = true;
            one_column.then(|| sheet.back_focus.clone())
        } else {
            None
        };
        self.want_reading(key.to_string(), cx);
        if let Some(handle) = back_focus {
            controls::focus_for_input(&handle, window, cx);
        }
        cx.notify();
    }

    /// Moves keyboard selection to the previous or next lesson row without leaving the
    /// list in one-column mode.
    fn step_lesson(&mut self, delta: isize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(topic_name) = self.subjects.as_ref().map(|s| s.topic.clone()) else {
            return;
        };
        let views = self.views();
        let Some(topic) = views.map.iter().find(|t| t.name == topic_name) else {
            return;
        };
        let keys: Vec<String> = model::parts(topic, &views, Local::now())
            .into_iter()
            .flat_map(|part| part.lessons)
            .map(|lesson| lesson.key)
            .collect();
        let current = self
            .subjects
            .as_ref()
            .and_then(|s| s.open.as_deref())
            .and_then(|open| keys.iter().position(|k| k == open));
        let Some(next) = model::step_list(current, keys.len(), delta) else {
            return;
        };
        let next_key = keys[next].clone();
        let handle = self.subjects.as_mut().and_then(|sheet| {
            if sheet.open.as_deref() != Some(next_key.as_str()) {
                sheet.detail_scroll = ScrollHandle::new();
            }
            sheet.open = Some(next_key.clone());
            sheet.lesson_handles.get(&next_key).cloned()
        });
        self.want_reading(next_key, cx);
        if let Some(handle) = handle {
            controls::give_focus(&handle, window, cx);
        }
        cx.notify();
    }

    /// Returns from a lesson's detail to the lesson list in one-column mode.
    fn back_to_lessons(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let target = if let Some(sheet) = &mut self.subjects {
            sheet.showing_detail = false;
            sheet.reveal_lesson.set(true);
            sheet
                .open
                .as_deref()
                .and_then(|key| sheet.lesson_handles.get(key).cloned())
        } else {
            None
        };
        match target {
            Some(handle) => controls::focus_for_input(&handle, window, cx),
            None => window.focus(&self.subjects_focus, cx),
        }
        cx.notify();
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
    pub(super) fn sheet_overlay(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<Div> {
        let p = Palette::get(cx);
        let sheet = self.subjects_sheet(window, cx)?;
        Some(over_page(
            "subjects-scrim",
            Box::new(cx.listener(|this, _, window, cx| this.close_subjects(window, cx))),
            div()
                .absolute()
                .top(px(SHEET_INSET))
                .left(px(SHEET_INSET))
                .right(px(SHEET_INSET))
                .bottom_0()
                .occlude()
                .child(sheet),
            p,
        ))
    }

    fn subjects_sheet(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<Div> {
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
        let step_topic_entity = cx.entity();
        let lesson_entity = cx.entity();
        let step_lesson_entity = cx.entity();
        let start_entity = cx.entity();
        let views = self.views();
        let frame = page_frame(now, None, cx);
        let width = self.subjects_sheet_width(window);
        if sheet.last_width.replace(Some(width)) != Some(width) {
            sheet.reveal_tab.set(true);
        }
        let one_column = model::single_column(width);
        Some(subjects::draw(
            subjects::Sheet {
                topics,
                topic: &sheet.topic,
                parts: model::parts(topic, &views, now),
                no_lessons: model::no_lessons(topic, self.today.value.as_ref(), now),
                on_ask_dean: Box::new(cx.listener(|this, _, window, cx| {
                    if this.settings.is_some() {
                        this.try_leave_settings(LeaveTo::AskDean, window, cx);
                        return;
                    }
                    this.clear_subjects_state();
                    if this.home == Some(true) {
                        this.dean_box
                            .update(cx, |state, cx| state.focus(window, cx));
                        cx.notify();
                    } else {
                        this.ask_the_dean(false, window, cx);
                    }
                })),
                open: sheet.open.as_deref(),
                one_column,
                showing_detail: sheet.showing_detail,
                reveal_tab: sheet.reveal_tab.clone(),
                reveal_lesson: sheet.reveal_lesson.clone(),
                detail,
                reading,
                no_records: match (&sheet.log.value, &sheet.log.error) {
                    (_, Some(error)) => format!("The records could not be read: {error}"),
                    (None, None) => "Reading the records…".to_string(),
                    (Some(_), None) => "Nothing recorded yet.".to_string(),
                },
                tabs_scroll: sheet.tabs_scroll.clone(),
                list_scroll: sheet.list_scroll.clone(),
                detail_scroll: sheet.detail_scroll.clone(),
                back_focus: sheet.back_focus.clone(),
                detail_focus: sheet.detail_focus.clone(),
                tab_handles: &sheet.tab_handles,
                lesson_handles: &sheet.lesson_handles,
                on_topic: Rc::new(move |name, window, cx| {
                    topic_entity.update(cx, |this, cx| {
                        this.select_subject(name, true, Some(window), cx)
                    })
                }),
                on_step_topic: Rc::new(move |delta, window, cx| {
                    step_topic_entity.update(cx, |this, cx| this.step_subject(delta, window, cx))
                }),
                on_lesson: Rc::new(move |key, window, cx| {
                    lesson_entity.update(cx, |this, cx| this.open_lesson(key, window, cx))
                }),
                on_start: Rc::new(move |args, window, cx| {
                    let args = args.to_vec();
                    start_entity.update(cx, |this, cx| this.start_step(args, false, window, cx))
                }),
                starting: self.place.starting,
                on_step_lesson: Rc::new(move |delta, window, cx| {
                    step_lesson_entity.update(cx, |this, cx| this.step_lesson(delta, window, cx))
                }),
                on_back: Box::new(
                    cx.listener(|this, _, window, cx| this.back_to_lessons(window, cx)),
                ),
                on_link: Rc::new(|url, _, cx| thread::open_web(url, cx)),
                on_close: Box::new(
                    cx.listener(|this, _, window, cx| this.close_subjects(window, cx)),
                ),
                hold: self.subject_hold(&sheet.topic, sheet.hold_toggle_focus.clone(), now, cx),
            },
            &frame,
        ))
    }
}
