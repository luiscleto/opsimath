//! The day's actions: starting a step, changing the day's minutes, and putting a subject
//! off or resuming it in the Subjects sheet.

use std::rc::Rc;
use std::time::Instant;

use chrono::{DateTime, Local};
use gpui_kit::*;

use crate::confine;
use crate::controls;
use crate::day;
use crate::hold;
use crate::model::{self, Event, StartedRun};
use crate::send;

use super::Workspace;

/// A subject whose putting-off choices or calendar are open in the Subjects sheet.
pub(super) struct Holding {
    topic: String,
    /// The putting-off choices are open.
    pub(super) open: bool,
    /// The days to pick from are showing.
    picking: bool,
}

impl Workspace {
    /// Starts a step, or goes directly to the open tutor session when a lesson is already
    /// open.
    pub(super) fn start_step(
        &mut self,
        args: Vec<String>,
        takes: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(session) = model::open_lesson_session(self.sessions(), &args).cloned() {
            self.enter_thread();
            self.taking = takes;
            self.go(Event::GoTo(session), cx);
            self.land_at(model::Landing::End, cx);
            self.focus_reply_box(window, cx);
            return;
        }
        self.start(args, takes, cx);
    }

    /// Starts a step with `opsi start`; the box then writes to the session it started. Why
    /// it did not start, or what opsi warned of when it did, shows under the box on screen.
    /// `takes`: the learner pressed Start in the thread, with nothing over the box, so a
    /// draft for a session that closed goes to the one that starts.
    pub(super) fn start(&mut self, args: Vec<String>, takes: bool, cx: &mut Context<Self>) {
        if self.place.starting {
            return;
        }
        self.notices.start_pressed();
        self.enter_thread();
        self.taking = takes;
        self.go(Event::Start, cx);
        self.land_at(model::Landing::End, cx);
        let opsi = self.opsi.clone();
        cx.spawn(async move |this, cx| {
            // The sessions are read with a start that worked, so the box is never shown held
            // to a run the window has not read yet. One that failed gives the box back at
            // once; the views are read after.
            let (result, read) = cx
                .background_executor()
                .spawn(async move {
                    let result = opsi.start(&args);
                    let worked = send::start_worked(&result);
                    let read = worked.then(|| {
                        let began = Instant::now();
                        let messages = opsi.messages();
                        let files = confine::found_files(opsi.vault(), &messages);
                        (began, (messages, files), opsi.sessions())
                    });
                    (result, read)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if let Some((began, messages, sessions)) = read {
                    this.keep_messages(began, messages);
                    this.keep_sessions(began, sessions, cx);
                }
                let run = match &result {
                    Ok(started) => match (model::start_outcome(started), &started.id) {
                        (Ok(Some(role)), Some(id)) => Some(StartedRun {
                            id: id.clone(),
                            run: started.run,
                            role,
                        }),
                        _ => None,
                    },
                    Err(_) => None,
                };
                this.notices.start_ended(&result);
                this.go(Event::Started(run), cx);
                this.land_at(model::Landing::End, cx);
                this.refresh(cx);
            });
        })
        .detach();
    }

    /// Sets the day's minutes, one change at a time; a choice made meanwhile follows.
    fn set_minutes(&mut self, minutes: u32, cx: &mut Context<Self>) {
        if self.minutes_busy {
            self.minutes_next = Some(minutes);
            return;
        }
        self.minutes_busy = true;
        let opsi = self.opsi.clone();
        let began = Instant::now();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { opsi.set_minutes(minutes) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.minutes_busy = false;
                this.today.set_read(began, result);
                this.rebuild(cx);
                if let Some(next) = this.minutes_next.take() {
                    this.set_minutes(next, cx);
                }
            });
        })
        .detach();
    }

    /// Whether the hold choices or calendar are open for the subject currently shown.
    pub(super) fn hold_open(&self) -> bool {
        let Some(sheet) = &self.subjects else {
            return false;
        };
        self.holding
            .as_ref()
            .is_some_and(|h| h.open && h.topic == sheet.topic)
    }

    /// Puts a subject off with `opsi topic hold`, or resumes it.
    pub(super) fn hold(
        &mut self,
        topic: String,
        until: Option<Vec<String>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.hold_busy.is_some() {
            return;
        }
        self.hold_busy = Some(topic.clone());
        self.hold_error = None;
        cx.notify();
        let opsi = self.opsi.clone();
        cx.spawn_in(window, async move |this, cx| {
            let asked = topic.clone();
            let result = cx
                .background_executor()
                .spawn(async move {
                    match until {
                        Some(until) => opsi.hold(&asked, &until),
                        None => opsi.resume(&asked),
                    }
                })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.hold_busy = None;
                match result {
                    Ok(()) => {
                        this.holding = None;
                        if let Some(handle) = this
                            .subjects
                            .as_ref()
                            .filter(|sheet| sheet.topic == topic)
                            .map(|sheet| sheet.hold_toggle_focus.clone())
                        {
                            controls::focus_for_input(&handle, window, cx);
                        }
                    }
                    Err(error) => {
                        this.hold_error = Some((topic, format!("{error:#}")));
                        this.focus_check = true;
                    }
                }
                this.refresh(cx);
            });
        })
        .detach();
    }

    /// The day's steps, worked out from today's view.
    pub(super) fn day(&self) -> Option<model::Day> {
        let today = self.today.value.as_ref()?;
        Some(model::day(today, &self.views(), Local::now()))
    }

    /// The subject's hold control for the Subjects sheet head.
    pub(super) fn subject_hold(
        &self,
        topic: &str,
        toggle_focus: FocusHandle,
        now: DateTime<Local>,
        cx: &mut Context<Self>,
    ) -> hold::Control {
        let day = self.day();
        let subject = day
            .as_ref()
            .and_then(|d| d.subjects.iter().find(|s| s.topic == topic));
        let (held, status) = match subject {
            Some(subject) => (subject.held, subject.sheet_status()),
            None => (false, String::new()),
        };
        let choices = cx.entity();
        let pick = cx.entity();
        let hold = cx.entity();
        hold::Control {
            topic: topic.to_string(),
            status,
            held,
            choosing: self
                .holding
                .as_ref()
                .filter(|h| h.topic == topic && h.open)
                .map(|h| h.picking),
            busy: self.hold_busy.is_some(),
            error: self
                .hold_error
                .as_ref()
                .filter(|(t, _)| t == topic)
                .map(|(_, error)| error.clone()),
            toggle_focus,
            now,
            on_choices: Rc::new(move |topic, _, cx| {
                choices.update(cx, |this, cx| {
                    let same = this
                        .holding
                        .as_ref()
                        .is_some_and(|h| h.topic == topic && h.open);
                    this.holding = (!same).then(|| Holding {
                        topic: topic.to_string(),
                        open: true,
                        picking: false,
                    });
                    this.hold_error = None;
                    cx.notify();
                })
            }),
            on_pick: Rc::new(move |_, cx| {
                pick.update(cx, |this, cx| {
                    if let Some(holding) = &mut this.holding
                        && holding.open
                    {
                        holding.picking = !holding.picking;
                    }
                    cx.notify();
                })
            }),
            on_hold: Rc::new(move |topic, until, window, cx| {
                let topic = topic.to_string();
                hold.update(cx, |this, cx| this.hold(topic, until, window, cx))
            }),
        }
    }

    /// What the day's buttons do, for the day column and the home page.
    pub(super) fn day_actions(&self, cx: &mut Context<Self>) -> day::Actions {
        let minutes = cx.entity();
        let start = cx.entity();
        let chapter = cx.entity();
        let subject = cx.entity();
        day::Actions {
            on_minutes: Rc::new(move |value, _, cx| {
                minutes.update(cx, |this, cx| this.set_minutes(value, cx))
            }),
            on_start: Rc::new(move |args, window, cx| {
                let args = args.to_vec();
                start.update(cx, |this, cx| this.start_step(args, false, window, cx))
            }),
            starting: self.place.starting,
            on_chapter: Rc::new(move |key, _, cx| {
                chapter.update(cx, |this, cx| this.open_chapter(key, cx))
            }),
            on_subject: Rc::new(move |topic, window, cx| {
                subject.update(cx, |this, cx| {
                    this.open_subjects_layer(Some(topic), window, cx)
                })
            }),
            terminals: self.terminals_view(cx),
            reading: None,
            exam_open: model::room(self.views()).is_some(),
        }
    }
}
