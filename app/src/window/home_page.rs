//! The home page, and the ways off it: back to a conversation, or into the thread's past.

use std::rc::Rc;

use chrono::Local;
use gpui_kit::*;

use crate::drafts::Which;
use crate::home;
use crate::model::{self, Pick};
use crate::views::Role;

use super::thread_pane::ENTER_SENDS;
use super::{Workspace, page_frame};

impl Workspace {
    pub(super) fn home_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let width = window.viewport_size().width;
        let now = Local::now();
        let day = self.day();
        let views = self.views();
        let left_off = self
            .today
            .value
            .as_ref()
            .and_then(|today| model::left_off(today, &views, now));
        let conversations = model::conversations(views, now);
        let open = self.recipient().session().map(|s| s.role);
        let stepped_out = self.left_room.is_some() && model::room(self.views()).is_some();
        let dean_open = self.sessions().iter().any(|s| s.role == Role::Dean);
        let frame = page_frame(now, None, cx);
        let conversation = cx.entity();
        let theme_entity = cx.entity();
        let note_entity = cx.entity();
        let actions = self.day_actions(cx);
        let page = home::draw(
            home::Home {
                day: day.as_ref(),
                error: self.today.error.as_deref(),
                now,
                actions,
                left_off,
                notes_open: &self.notes_open,
                on_note: Rc::new(move |topic, _, cx| {
                    note_entity.update(cx, |this, cx| {
                        if !this.notes_open.remove(topic) {
                            this.notes_open.insert(topic.to_string());
                        }
                        cx.notify();
                    })
                }),
                conversations,
                on_conversation: Rc::new(move |key, window, cx| {
                    conversation.update(cx, |this, cx| this.open_conversation(key, window, cx))
                }),
                on_earlier: Box::new(
                    cx.listener(|this, _, window, cx| this.open_earlier(window, cx)),
                ),
                on_subjects: Box::new(cx.listener(|this, _, _, cx| this.open_any_subject(cx))),
                banner: self.banner(),
                on_settings: Box::new(
                    cx.listener(|this, _, window, cx| this.open_settings(window, cx)),
                ),
                back: Some(match (open, stepped_out) {
                    (_, true) => "Back to the exam".to_string(),
                    (Some(role), false) => format!("Back to the {}", role.name()),
                    (None, false) => "Conversation".to_string(),
                }),
                on_back: Box::new(cx.listener(|this, _, window, cx| {
                    this.left_room = None;
                    this.leave_home();
                    this.rebuild(cx);
                    this.land(None, cx);
                    this.focus_reply_box(window, cx);
                })),
                on_theme: Box::new(move |_, window, cx| {
                    theme_entity.update(cx, |this, cx| this.switch_theme(window, cx))
                }),
                theme_label: self.theme.label(),
                dean: home::Dean {
                    field: &self.dean_box,
                    empty: !self.has_draft(Which::Dean, cx),
                    tray: self.tray(Which::Dean, "dean-files", cx),
                    focused: self.dean_focused,
                    sending: self.sending_box == Some(Which::Dean),
                    notice: self.notice_text(&[Which::Dean], false),
                    starts: !dean_open,
                    hint: ENTER_SENDS,
                    on_send: Box::new(
                        cx.listener(|this, _, window, cx| this.send_home(window, cx)),
                    ),
                },
            },
            width,
            &frame,
        );
        div()
            .relative()
            .size_full()
            .child(page)
            .children(self.sheet_overlay(cx))
    }

    /// Shows the home page, with Settings, Subjects and the day column closed.
    pub(super) fn go_home(&mut self, cx: &mut Context<Self>) {
        self.home = Some(true);
        self.settings = None;
        self.subjects = None;
        self.day_open = false;
        cx.notify();
    }

    /// Shows the thread or the exam room in place of the home page, with Settings,
    /// Subjects and the day column closed.
    pub(super) fn leave_home(&mut self) {
        self.home = Some(false);
        self.settings = None;
        self.subjects = None;
        self.day_open = false;
    }

    /// Opens an open session's conversation: the box writes to it and the thread lands at
    /// its newest message.
    fn open_conversation(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.leave_home();
        let chosen = model::conversation_session(self.sessions(), key)
            .map(|session| (session.role, session.id.clone()));
        // The examiner's conversation is the exam: it opens in the room again.
        if chosen
            .as_ref()
            .is_some_and(|(role, _)| *role == Role::Examiner)
        {
            self.left_room = None;
        }
        if let Some((role, id)) = chosen {
            self.pick = Some(Pick {
                role,
                session: Some(id),
                after: self.messages().len(),
            });
            // What waits in the box goes to the session it was written for.
            if !self.has_draft(Which::Thread, cx) {
                self.pin = None;
            }
        }
        self.rebuild(cx);
        self.land(None, cx);
        self.focus_reply_box(window, cx);
    }

    /// Opens the thread at its end with the latest closed chapters folded above the box's,
    /// reaching back to the day of the last of them, so the learner scrolls up into the
    /// past.
    fn open_earlier(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.leave_home();
        self.rebuild(cx);
        let days = self.days_back;
        while self.days_back < self.most_days_back && !model::shows_past(&self.rows) {
            self.days_back += 1;
            self.rebuild(cx);
        }
        self.land(None, cx);
        self.focus_reply_box(window, cx);
        if self.days_back > days && self.more_past_runs() {
            self.refresh(cx);
        }
    }
}
