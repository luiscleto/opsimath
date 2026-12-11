//! What the boxes send: the thread's reply box, the home page's box to the dean, the exam
//! room's answer and question fields, and appeals; and the notice a box shows when a send
//! did not simply arrive.

use std::time::Instant;

use chrono::Local;
use gpui_kit::component::input::{InputEvent, TextareaState};
use gpui_kit::*;

use crate::confine;
use crate::controls;
use crate::drafts::Which;
use crate::model::{self, Appealed, Back, Event, Landed, Landing, Pin, Recipient, ReplyBox, Sent};
use crate::send::{self, Notice};
use crate::views::{Delivery, Kind, Message, Role, Time};

use super::attachments::discard_later;
use super::{Sending, Workspace, scrolled_up};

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
                let text = self.reply_box.read(cx).value().to_string();
                let unheld = self.place.pin.is_none();
                let now = self.recipient();
                self.box_state(Which::Thread).changed(&text, &now);
                if let Some(draft) = self.drafts.get_mut(&Which::Thread) {
                    draft.refused = None;
                }
                let empty = !self.has_draft(Which::Thread, cx);
                if empty || unheld {
                    if !empty && self.reading_back(cx) {
                        self.scroller
                            .update(cx, |state, cx| state.scroll_to_end(cx));
                    }
                    self.rebuild(cx);
                }
            }
            _ => {}
        }
        cx.notify();
    }

    /// Turns the reply box to the dean, and lands the thread at its end. `takes`: the
    /// learner pressed it in the thread, with nothing over the box, so a draft for a
    /// session that closed goes along.
    pub(super) fn ask_the_dean(
        &mut self,
        takes: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.notices.sent = None;
        self.taking = takes;
        self.go(Event::AskDean, cx);
        self.land_at(Landing::End, cx);
        self.focus_reply_box(window, cx);
    }

    /// Puts an appeal's first words in the box, after anything typed, addressed to the
    /// examiner if one is open, else to the dean, who files it once the learner sends it.
    /// An appeal joined to one already in the box goes where that one goes.
    pub(super) fn appeal(&mut self, draft: &str, window: &mut Window, cx: &mut Context<Self>) {
        // Like typing, an appeal waits for a start on its way.
        if self.place.starting {
            return;
        }
        self.show_box_text(window, cx);
        let typed = self.reply_box.read(cx).value().to_string();
        let to = model::appeal_to(self.views());
        let (text, first) = match self.box_state(Which::Thread).appeal(&typed, draft, &to) {
            Appealed::Occupied => {
                self.notices.sent =
                    Some((Notice::Occupied(self.recipient().role()), Which::Thread));
                self.focus_reply_box(window, cx);
                cx.notify();
                return;
            }
            Appealed::First(text) => (text, true),
            Appealed::Joined(text) => (text, false),
        };
        self.notices.started = None;
        if let Some(draft) = self.drafts.get_mut(&Which::Thread) {
            draft.refused = None;
        }
        let end = text.len();
        self.reply_box.update(cx, |state, cx| {
            state.set_value(text, window, cx);
            state.set_selected_range(end..end, cx);
        });
        self.go(Event::Appeal { first }, cx);
        self.land_at(model::Landing::End, cx);
        self.focus_reply_box(window, cx);
    }

    /// The single source of truth for whether `which` is free, editable-but-held, or locked
    /// during its own send.
    pub(super) fn box_gate(&self, which: Which, window: &Window, cx: &App) -> model::BoxGate {
        let recipient = (which == Which::Thread).then(|| self.recipient());
        let blocked = match which {
            Which::Thread => recipient
                .as_ref()
                .and_then(Recipient::session)
                .is_some_and(crate::views::Session::blocked),
            Which::Dean => self
                .sessions()
                .iter()
                .any(|s| s.role == Role::Dean && s.blocked()),
            Which::Answer | Which::Ask => self.room().is_some_and(|room| room.examiner.blocked()),
        };
        let closed = matches!(recipient, Some(Recipient::Closed(_)));
        let starting = match which {
            Which::Thread | Which::Dean => self.place.starting,
            Which::Answer | Which::Ask => false,
        };
        let sending_this = self.sending.as_ref().is_some_and(|s| s.which == which);
        let sending_other = self.sending.is_some() && !sending_this;
        model::BoxGate {
            blocked,
            closed,
            sending_this,
            sending_other,
            starting,
            covered: self.layers(window, cx).any_covering(),
        }
    }

    pub(super) fn can_send(&self, which: Which, window: &Window, cx: &App) -> bool {
        self.box_gate(which, window, cx)
            .can_send(!self.has_draft(which, cx))
    }

    pub(super) fn can_attach(&self, which: Which, window: &Window, cx: &App) -> bool {
        self.box_gate(which, window, cx).can_attach()
    }

    /// Answers the open question the box names, or tells its session. With no dean open,
    /// asking the dean starts one first.
    pub(super) fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_send(Which::Thread, window, cx) {
            return;
        }
        self.show_box_text(window, cx);
        let recipient = self.recipient();
        let examining = model::room(self.views()).map(|room| room.examiner.id);
        let question = model::answers(&recipient, examining.as_deref(), !self.appealing.is_empty());
        self.deliver(Which::Thread, recipient, question, window, cx);
    }

    /// Sends the home page's box to the dean, starting one if none is open. The thread
    /// opens on the dean's chapter once it arrives; until then the text stays on the page.
    pub(super) fn send_home(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_send(Which::Dean, window, cx) {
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
        if !self.can_send(Which::Answer, window, cx) {
            return;
        }
        let Some(room) = self.room() else { return };
        let Some(question) = room.question.filter(Message::is_open_question) else {
            return;
        };
        let recipient = Recipient::Session(room.examiner);
        self.deliver(Which::Answer, recipient, Some(question.id), window, cx);
    }

    /// Tells the examiner what the learner asks about the question, which stays open.
    pub(super) fn ask_examiner(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_send(Which::Ask, window, cx) {
            return;
        }
        let Some(room) = self.room() else { return };
        let recipient = Recipient::Session(room.examiner);
        self.deliver(Which::Ask, recipient, None, window, cx);
    }

    /// Sends what the box holds. What opsi did not confirm is looked up in the log. The
    /// thread's box hands its draft to the model, which keeps it as the send on its way and
    /// puts what did not arrive back in that conversation's draft; another box keeps text
    /// that did not arrive.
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
        let Some(to) = Pin::from(&recipient) else {
            return;
        };
        let field = self.field(which).clone();
        let (text, files) = if which == Which::Thread {
            self.step(Event::Send, cx);
            self.show_box_text(window, cx);
            let Some(way) = &self.place.on_the_way else {
                cx.notify();
                return;
            };
            let files = way.sent.draft.files.iter().map(|f| f.path.clone());
            (send::as_sent(&way.sent.text).to_string(), files.collect())
        } else {
            let text = send::as_sent(&field.read(cx).value()).to_string();
            (text, self.box_state(which).sending())
        };
        let role = recipient.role();
        let run = recipient.run();
        let mark = self.raw_messages().last().map(|m| m.id.clone());
        let since = (Local::now() - chrono::Duration::seconds(1)).fixed_offset();
        let kind = if question.is_some() {
            Kind::Reply
        } else {
            Kind::Tell
        };
        let file_names: Vec<String> = files
            .iter()
            .map(|path| {
                path.file_name()
                    .unwrap_or(path.as_os_str())
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        self.sending = Some(Sending {
            which,
            sent: Sent {
                after: mark.clone(),
                since,
                to,
                question: question.clone(),
                kind,
                text: text.clone(),
                files: file_names,
            },
        });
        self.sync_shown_messages();
        if !field.read(cx).focus_handle(cx).is_focused(window) {
            controls::clear_app_focus(cx);
            field.update(cx, |state, cx| state.focus(window, cx));
        }
        self.notices.wrote();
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
                this.show_box_text(window, cx);
                this.sending = None;
                this.keep_messages(began, messages);
                this.keep_sessions(began, sessions, cx);
                let send::Handed {
                    delivery: outcome,
                    started,
                    warnings,
                } = handed;
                let sent_to = run.clone().or_else(|| started.clone());
                let delivered = matches!(
                    outcome,
                    Some(Delivery {
                        delivered: true,
                        ..
                    })
                );
                if which == Which::Thread {
                    let landed = Landed {
                        delivered,
                        started: started.clone(),
                    };
                    this.step(Event::Landed(landed), cx);
                    this.show_box_text(window, cx);
                } else {
                    let back = Back {
                        text: &text,
                        delivered,
                    };
                    let current = field.read(cx).value().to_string();
                    let settled = this.box_state(which).sent_back(&back, &current);
                    discard_later(settled.discard, cx);
                    if let Some(rest) = settled.text {
                        field.update(cx, |state, cx| state.set_value(rest, window, cx));
                    }
                }
                // A sent home box goes on in the thread's box, so a notice for it shows there.
                let notice_box = if which == Which::Dean && delivered {
                    Which::Thread
                } else {
                    which
                };
                let notice = match outcome {
                    Some(Delivery {
                        delivered: true, ..
                    }) => {
                        if which == Which::Dean {
                            let behind_settings = this.settings.is_some();
                            this.enter_thread_keeping_settings(behind_settings);
                            this.go(Event::SentHome, cx);
                            this.land_at(model::Landing::End, cx);
                            if !behind_settings {
                                this.focus_reply_box(window, cx);
                            }
                        }
                        send::warned(Role::Dean, warnings)
                    }
                    Some(Delivery { reason, .. }) => {
                        let reason = reason.unwrap_or_else(|| model::NO_REASON.into());
                        // The run has closed whether or not the reload of sessions says so.
                        if model::says_closed(&reason, role)
                            && let Some((id, run)) = sent_to.as_ref()
                        {
                            this.forget_run(id, *run);
                        }
                        Some(Notice::Refused { role, reason })
                    }
                    None => Some(Notice::Unconfirmed(role)),
                };
                this.notices.sent = notice.map(|notice| (notice, notice_box));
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

    /// What the window keeps for a box beside its words, with the thread box's pin, appeals
    /// and the notices, for the model to change.
    pub(super) fn box_state(&mut self, which: Which) -> ReplyBox<'_> {
        ReplyBox {
            pin: &mut self.place.pin,
            stay: self.place.stay.as_ref(),
            appealing: &mut self.appealing,
            notices: &mut self.notices,
            draft: self.drafts.entry(which).or_default(),
        }
    }

    /// The box holds words or files.
    pub(super) fn has_draft(&self, which: Which, cx: &App) -> bool {
        let words = match which {
            Which::Thread => !self.thread_text(cx).trim().is_empty(),
            _ => !self.field(which).read(cx).value().trim().is_empty(),
        };
        words || self.has_files(which)
    }

    /// The thread box's words, as they are or as it takes them at the next frame.
    pub(super) fn thread_text(&self, cx: &App) -> String {
        match &self.box_text {
            Some(text) => text.clone(),
            None => self.reply_box.read(cx).value().to_string(),
        }
    }

    /// Gives the thread's box the words it is to take, now that the window can.
    pub(super) fn show_box_text(&mut self, window: &mut Window, cx: &mut App) {
        let Some(text) = self.box_text.take() else {
            return;
        };
        let end = text.len();
        self.reply_box.update(cx, |state, cx| {
            state.set_value(text, window, cx);
            state.set_selected_range(end..end, cx);
        });
    }

    /// An older chapter is in view, so the box's text is not a reply to what shows.
    pub(super) fn reading_back(&self, cx: &App) -> bool {
        let state = self.scroller.read(cx);
        model::new_message(
            &self.rows,
            state.logical_scroll_top().item_ix,
            scrolled_up(state),
        )
    }

    /// The notices under the box on screen, `boxes`, in words.
    pub(super) fn notice_text(&self, boxes: &[Which], in_thread: bool) -> Vec<String> {
        let recipient = self.recipient();
        let thread = in_thread.then_some(&recipient);
        self.notices.under(boxes, thread)
    }

    /// The thread's active send notice when it is shown under the reply box, so the matching
    /// failed message row does not repeat it.
    pub(super) fn shown_thread_send_notice(&self) -> Option<&Notice> {
        let (notice, which) = self.notices.sent.as_ref()?;
        if *which != Which::Thread {
            return None;
        }
        let closed_above = match self.recipient() {
            Recipient::Closed(role) => Some(role),
            _ => None,
        };
        send::shown(notice, closed_above).then_some(notice)
    }
}
