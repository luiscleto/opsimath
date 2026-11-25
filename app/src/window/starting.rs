//! The day's actions: starting a step, changing the day's minutes, and putting a subject
//! off or resuming it, for the day column, the home page and the thread's cards.

use std::rc::Rc;
use std::time::Instant;

use chrono::Local;
use gpui_kit::*;

use crate::day;
use crate::model::{self, Leave, Pick, Pin, Went};

use super::Workspace;

/// A subject whose putting-off choices are open in the day column.
pub(super) struct Holding {
    topic: String,
    /// The days to pick from are showing.
    picking: bool,
}

impl Workspace {
    /// Starts a step with `opsi start`; the box then writes to the session it started. Why
    /// it did not start, or what opsi warned of when it did, shows under the box on screen.
    pub(super) fn start(&mut self, args: Vec<String>, cx: &mut Context<Self>) {
        if self.starting {
            return;
        }
        self.starting = true;
        self.notices.start_pressed();
        self.leave(Leave::Start, cx);
        self.leave_home();
        self.rebuild(cx);
        self.land(None, cx);
        let opsi = self.opsi.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { opsi.start(&args) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.starting = false;
                this.went = true;
                if let Ok(started) = &result
                    && let Ok(Some(role)) = model::start_outcome(started)
                {
                    // An exam the learner started from the app opens in its room.
                    if role == crate::views::Role::Examiner
                        && let Some(id) = &started.id
                    {
                        this.exam = Some(Went::started(id, started.run));
                    }
                    let run = match (&started.id, started.run) {
                        (Some(id), Some(run)) => Some(Pin::Run {
                            id: id.clone(),
                            run,
                            role,
                        }),
                        _ => None,
                    };
                    this.pin = model::pin_after_step(this.pin.take(), run, this.sessions());
                    this.pick = Some(Pick {
                        role,
                        session: started.id.clone(),
                        after: this.messages().len(),
                    });
                }
                this.notices.start_ended(&result);
                this.rebuild(cx);
                this.land(None, cx);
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

    /// Puts a subject off with `opsi topic hold`, or resumes it.
    pub(super) fn hold(
        &mut self,
        topic: String,
        until: Option<Vec<String>>,
        cx: &mut Context<Self>,
    ) {
        if self.hold_busy.is_some() {
            return;
        }
        self.hold_busy = Some(topic.clone());
        self.hold_error = None;
        cx.notify();
        let opsi = self.opsi.clone();
        cx.spawn(async move |this, cx| {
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
            let _ = this.update(cx, |this, cx| {
                this.hold_busy = None;
                match result {
                    Ok(()) => this.holding = None,
                    Err(error) => this.hold_error = Some((topic, format!("{error:#}"))),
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

    /// What the day's buttons do, for the day column and the home page.
    pub(super) fn day_actions(&self, cx: &mut Context<Self>) -> day::Actions {
        let minutes = cx.entity();
        let start = cx.entity();
        let chapter = cx.entity();
        let subject = cx.entity();
        let choices = cx.entity();
        let pick = cx.entity();
        let hold = cx.entity();
        day::Actions {
            on_minutes: Rc::new(move |value, _, cx| {
                minutes.update(cx, |this, cx| this.set_minutes(value, cx))
            }),
            on_start: Rc::new(move |args, _, cx| {
                let args = args.to_vec();
                start.update(cx, |this, cx| this.start(args, cx))
            }),
            starting: self.starting,
            on_chapter: Rc::new(move |key, _, cx| {
                chapter.update(cx, |this, cx| this.open_chapter(key, cx))
            }),
            on_subject: Rc::new(move |topic, _, cx| {
                subject.update(cx, |this, cx| this.open_subjects(topic, cx))
            }),
            open_subject: self.subjects.as_ref().map(|s| s.topic.clone()),
            terminals: self.terminals_view(cx),
            hold: day::Hold {
                open: self.holding.as_ref().map(|h| (h.topic.clone(), h.picking)),
                busy: self.hold_busy.clone(),
                error: self.hold_error.clone(),
                on_choices: Rc::new(move |topic, _, cx| {
                    choices.update(cx, |this, cx| {
                        let same = this.holding.as_ref().is_some_and(|h| h.topic == topic);
                        this.holding = (!same).then(|| Holding {
                            topic: topic.to_string(),
                            picking: false,
                        });
                        this.hold_error = None;
                        cx.notify();
                    })
                }),
                on_pick: Rc::new(move |_, cx| {
                    pick.update(cx, |this, cx| {
                        if let Some(holding) = &mut this.holding {
                            holding.picking = !holding.picking;
                        }
                        cx.notify();
                    })
                }),
                on_hold: Rc::new(move |topic, until, _, cx| {
                    let topic = topic.to_string();
                    hold.update(cx, |this, cx| this.hold(topic, until, cx))
                }),
            },
        }
    }
}
