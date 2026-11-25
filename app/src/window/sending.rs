//! What the boxes send: the thread's reply box, the home page's box to the dean, the exam
//! room's answer and question fields, and appeals; and the notice a box shows when a send
//! did not simply arrive.

use std::time::Instant;

use gpui_kit::component::input::{InputEvent, TextareaState};
use gpui_kit::*;

use crate::confine;
use crate::drafts::Which;
use crate::model::{self, Pick, Pin, Recipient, Row};
use crate::send::{self, Notice};
use crate::views::{Delivery, Message, Role, Time};

use super::Workspace;
use super::attachments::discard_later;

impl Workspace {
    /// What the reply box's keys and changes do.
    pub(super) fn on_input(
        &mut self,
        _: &Entity<TextareaState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            InputEvent::PressEnter { shift: false, .. } => self.send(window, cx),
            InputEvent::Focus => self.reply_focused = true,
            InputEvent::Blur => self.reply_focused = false,
            InputEvent::Change => {
                self.notice = None;
                let text = self.reply_box.read(cx).value().to_string();
                let empty = !self.has_draft(Which::Thread, cx);
                if self
                    .appealing
                    .as_ref()
                    .is_some_and(|draft| !model::still_appealing(&text, draft))
                {
                    self.appealing = None;
                }
                if empty || self.pin.is_none() {
                    if !empty && self.reading_back(cx) {
                        self.scroller
                            .update(cx, |state, cx| state.scroll_to_end(cx));
                    }
                    self.hold_box(cx);
                    self.rebuild(cx);
                }
            }
            _ => {}
        }
        cx.notify();
    }

    /// Turns the reply box to the dean, and lands the thread at its end.
    pub(super) fn ask_the_dean(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.pick = Some(Pick {
            role: Role::Dean,
            session: None,
            after: self.messages().len(),
        });
        self.pin = None;
        self.pin_box(cx);
        self.notice = None;
        self.rebuild(cx);
        self.land(None, cx);
        self.focus_reply_box(window, cx);
    }

    /// Puts an appeal's first words in the box, after anything typed, addressed to the
    /// examiner if one is open, else to the dean, who files it once the learner sends it.
    pub(super) fn appeal(&mut self, draft: &str, window: &mut Window, cx: &mut Context<Self>) {
        let typed = self.reply_box.read(cx).value().to_string();
        let files = self.has_files(Which::Thread);
        let Some(text) = model::appeal_text(&typed, files, draft, self.appealing.is_some()) else {
            self.notice = Some(Notice::Occupied(self.recipient().role()));
            self.notice_box = Which::Thread;
            self.focus_reply_box(window, cx);
            cx.notify();
            return;
        };
        let end = text.len();
        self.reply_box.update(cx, |state, cx| {
            state.set_value(text, window, cx);
            state.set_selected_range(end..end, cx);
        });
        let examining = model::room(self.views()).is_some();
        let examiner = self.sessions().iter().any(|s| s.role == Role::Examiner);
        self.pick = Some(Pick {
            role: if examiner && !examining {
                Role::Examiner
            } else {
                Role::Dean
            },
            session: None,
            after: self.messages().len(),
        });
        self.appealing = Some(draft.to_string());
        self.pin = None;
        self.pin_box(cx);
        self.notice = None;
        self.rebuild(cx);
        self.land(None, cx);
        self.focus_reply_box(window, cx);
    }

    /// Answers the open question the box names, or tells its session. With no dean open,
    /// asking the dean starts one first.
    pub(super) fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Enter in a box behind the Subjects sheet sends nothing the learner cannot see.
        if self.subjects.is_some() {
            return;
        }
        let recipient = self.recipient();
        if let Recipient::Closed(role) = recipient {
            self.notice = Some(Notice::Refused {
                role,
                reason: "it has closed".into(),
            });
            self.notice_box = Which::Thread;
            cx.notify();
            return;
        }
        let examining = model::room(self.views()).map(|room| room.examiner.id);
        let question = model::answers(&recipient, examining.as_deref(), self.appealing.is_some());
        self.deliver(Which::Thread, recipient, question, window, cx);
    }

    /// Sends the home page's box to the dean, starting one if none is open. The thread
    /// opens on the dean's chapter once it arrives; until then the text stays on the page.
    pub(super) fn send_home(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.subjects.is_some() || self.settings.is_some() {
            return;
        }
        if self.sending.is_some() || !self.has_draft(Which::Dean, cx) {
            return;
        }
        let recipient = match self.sessions().iter().find(|s| s.role == Role::Dean) {
            Some(dean) => Recipient::Session(dean.clone()),
            None => Recipient::NewDean,
        };
        self.deliver(Which::Dean, recipient, None, window, cx);
    }

    /// Sends the room's answer field as the answer to the open question.
    pub(super) fn answer_question(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(room) = self.room() else { return };
        let Some(question) = room.question.filter(Message::is_open_question) else {
            return;
        };
        let recipient = Recipient::Session(room.examiner);
        self.deliver(Which::Answer, recipient, Some(question.id), window, cx);
    }

    /// Tells the examiner what the learner asks about the question, which stays open.
    pub(super) fn ask_examiner(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(room) = self.room() else { return };
        let recipient = Recipient::Session(room.examiner);
        self.deliver(Which::Ask, recipient, None, window, cx);
    }

    /// Sends what the box holds. What opsi did not confirm is looked up in the log; text
    /// that did not arrive stays in the box.
    fn deliver(
        &mut self,
        which: Which,
        recipient: Recipient,
        question: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.sending.is_some() || self.viewing.is_some() || !self.has_draft(which, cx) {
            return;
        }
        let field = self.field(which).clone();
        let text = field.read(cx).value().trim().to_string();
        let files = self.drafts.entry(which).or_default().begin_send();
        let role = recipient.role();
        let run = recipient.run();
        let mark = self.messages().last().map(|m| m.id.clone());
        self.sending = Some(role);
        self.sending_box = Some(which);
        self.notice = None;
        self.rebuild(cx);
        self.scroller
            .update(cx, |state, cx| state.scroll_to_end(cx));
        let opsi = self.opsi.clone();
        cx.spawn_in(window, async move |this, cx| {
            let sent = text.clone();
            let (handed, began, messages, sessions) = cx
                .background_executor()
                .spawn(async move {
                    let handed = send::hand_over(
                        &opsi,
                        &recipient,
                        question,
                        &sent,
                        &files,
                        mark.as_deref(),
                    );
                    let began = Instant::now();
                    let messages = opsi.messages();
                    let files = confine::found_files(opsi.vault(), &messages);
                    (handed, began, (messages, files), opsi.sessions())
                })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.sending = None;
                this.sending_box = None;
                this.keep_messages(began, messages);
                this.keep_sessions(began, sessions, cx);
                let send::Handed {
                    delivery: outcome,
                    started,
                    warnings,
                } = handed;
                if which == Which::Thread {
                    this.pin = model::pin_after_start(this.pin.take(), started.as_ref());
                }
                let sent_to = run.clone().or_else(|| started.clone());
                let delivered = matches!(
                    outcome,
                    Some(Delivery {
                        delivered: true,
                        ..
                    })
                );
                let gone = this.drafts.entry(which).or_default().sent(delivered);
                discard_later(gone, cx);
                // A sent home box goes on in the thread's box, so a notice for it shows there.
                this.notice_box = if which == Which::Dean && delivered {
                    Which::Thread
                } else {
                    which
                };
                match outcome {
                    Some(Delivery {
                        delivered: true, ..
                    }) => {
                        // The thread's box may have been moved to another session, or emptied
                        // and written to another, while the send was on its way.
                        let held = which != Which::Thread
                            || model::held_to(this.pin.as_ref(), sent_to.as_ref(), role);
                        let current = field.read(cx).value().to_string();
                        if held && let Some(rest) = model::after_send(&current, &text) {
                            field.update(cx, |state, cx| state.set_value(rest, window, cx));
                        }
                        this.notice = send::warned(Role::Dean, warnings);
                        if which == Which::Dean {
                            this.pick = Some(Pick {
                                role: Role::Dean,
                                session: None,
                                after: this.messages().len(),
                            });
                            this.leave_home();
                            this.rebuild(cx);
                            this.land(None, cx);
                            this.focus_reply_box(window, cx);
                        } else if which == Which::Thread && held {
                            let rest = field.read(cx).value().to_string();
                            if rest.trim().is_empty() {
                                this.appealing = None;
                            }
                            let files = this.has_files(Which::Thread);
                            this.pin = model::pin_after_send(&rest, files, this.pin.take());
                        }
                    }
                    Some(Delivery { reason, .. }) => {
                        let reason = reason.unwrap_or_else(|| "opsi gave no reason".into());
                        // The run has closed whether or not the reload of sessions says so.
                        if model::says_closed(&reason, role)
                            && let Some((id, run)) = sent_to.as_ref()
                        {
                            this.forget_run(id, *run);
                        }
                        this.notice = Some(Notice::Refused { role, reason });
                    }
                    None => this.notice = Some(Notice::Unconfirmed(role)),
                }
                this.refresh(cx);
                this.rebuild(cx);
            });
        })
        .detach();
    }

    /// Takes a run opsi said has closed out of the open sessions, until the next read of them.
    fn forget_run(&mut self, id: &str, run: Time) {
        if let Some(sessions) = &mut self.sessions.value {
            sessions.retain(|s| !(s.id == id && s.run == run));
        }
    }

    /// Holds the box as its draft changed, by typing or by a file: an unheld draft holds to
    /// whom the box names now, an empty box follows again, and a held draft stays held.
    pub(super) fn hold_box(&mut self, cx: &App) {
        let draft = self.has_draft(Which::Thread, cx);
        let held = self.pin.take();
        self.pin = model::pin_after_change(held, draft, &self.recipient());
    }

    /// Holds the box to whom it names now if it has text, else lets it follow again: the
    /// learner chose whom it writes to.
    pub(super) fn pin_box(&mut self, cx: &App) {
        self.pin = None;
        if self.has_draft(Which::Thread, cx) {
            self.pin = Pin::from(&self.recipient());
        }
    }

    /// The box holds words or files.
    pub(super) fn has_draft(&self, which: Which, cx: &App) -> bool {
        !self.field(which).read(cx).value().trim().is_empty() || self.has_files(which)
    }

    /// An older chapter is in view, so the box's text is not a reply to what shows.
    pub(super) fn reading_back(&self, cx: &App) -> bool {
        let state = self.scroller.read(cx);
        model::new_message(
            &self.rows,
            state.logical_scroll_top().item_ix,
            state.is_scrolled_up(),
        )
    }

    /// The notice in words, if it shows. In the thread, a refusal the thread already shows
    /// under the message leaves its reason out; elsewhere the notice is all the learner sees.
    pub(super) fn notice_text(&self, boxes: &[Which], in_thread: bool) -> Option<String> {
        if !boxes.contains(&self.notice_box) {
            return None;
        }
        let closed_above = in_thread && matches!(self.recipient(), Recipient::Closed(_));
        let notice = self.notice.as_ref()?;
        if !send::shown(notice, closed_above) {
            return None;
        }
        let shown = match notice {
            Notice::Refused { reason, .. } => in_thread && self.thread_shows(reason),
            Notice::Unconfirmed(_) | Notice::Occupied(_) | Notice::Warned { .. } => false,
        };
        Some(send::notice_words(notice, shown))
    }

    /// The last thing the learner sent is in the thread with this reason under it.
    fn thread_shows(&self, reason: &str) -> bool {
        self.rows.iter().rev().find_map(|row| match row {
            Row::Message(m) if m.kind.by_learner() => Some(m.reason.as_deref() == Some(reason)),
            _ => None,
        }) == Some(true)
    }
}
