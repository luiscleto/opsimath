//! The home page, and the ways off it: back to a conversation, or into the thread's past.

use std::rc::Rc;

use chrono::Local;
use gpui_kit::*;

use crate::drafts::Which;
use crate::home;
use crate::model::{self, Event};
use crate::views::Role;

use super::{ENTER_SENDS, Workspace, page_frame};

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
        let drafts = self
            .place
            .draft_keys(views, self.has_draft(Which::Thread, cx));
        let drafted = self.place.drafted(self.has_draft(Which::Thread, cx));
        let conversations = model::conversations(views, now, self.earlier_shown)
            .with_drafts(&drafts)
            .with_unsaid(model::unsaid(views, &drafted, now));
        let open = self.recipient().session().map(|s| s.role);
        let stepped_out =
            model::stepped_out(model::room(self.views()).as_ref(), self.place.exam.as_ref());
        let dean_open = self.sessions().iter().any(|s| s.role == Role::Dean);
        let frame = page_frame(now, None, cx);
        let conversation = cx.entity();
        let ended = cx.entity();
        let theme_entity = cx.entity();
        let note_entity = cx.entity();
        let mut actions = self.day_actions(cx);
        actions.reading = Some(self.reading_links(cx));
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
                on_earlier: Box::new(cx.listener(|this, _, _, cx| {
                    this.earlier_shown = match this.earlier_shown {
                        0 => model::ENDED_AT_ONCE,
                        _ => 0,
                    };
                    this.cover_past(true, cx);
                    cx.notify();
                })),
                on_older: Box::new(cx.listener(|this, _, _, cx| {
                    this.earlier_shown += model::ENDED_AT_ONCE;
                    this.cover_past(true, cx);
                    cx.notify();
                })),
                on_ended: Rc::new(move |key, window, cx| {
                    ended.update(cx, |this, cx| this.open_ended(key, window, cx))
                }),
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
                on_back: Box::new(cx.listener(move |this, _, window, cx| {
                    this.leave_home();
                    if stepped_out {
                        this.go(Event::EnterRoom, cx);
                    } else {
                        this.rebuild(cx);
                    }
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
                    notices: self.notice_text(&[Which::Dean], false),
                    starts: !dean_open,
                    hint: ENTER_SENDS,
                    on_send: Box::new(
                        cx.listener(|this, _, window, cx| this.send_home(window, cx)),
                    ),
                },
                aside: self.reading_beside(f32::from(width), cx),
            },
            width,
            &frame,
        );
        let page = div().relative().size_full().child(page);
        self.with_reading_sheet(page, f32::from(width), cx)
            .children(self.sheet_overlay(cx))
    }

    /// Shows the home page, with Settings, Subjects and the day column closed.
    pub(super) fn go_home(&mut self, cx: &mut Context<Self>) {
        self.home = Some(true);
        self.settings = None;
        self.subjects = None;
        self.day_open = false;
        self.go(Event::Home, cx);
    }

    /// Shows the thread or the exam room in place of the home page, with Settings,
    /// Subjects and the day column closed.
    pub(super) fn leave_home(&mut self) {
        self.home = Some(false);
        self.home_reading.open = None;
        self.settings = None;
        self.subjects = None;
        self.day_open = false;
    }

    /// Opens an open session's conversation: the box writes to it and the thread lands at
    /// its newest message.
    fn open_conversation(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.leave_home();
        // The examiner's conversation, while it examines, is its room.
        match model::conversation_session(self.sessions(), key).cloned() {
            Some(session) => self.go(Event::GoTo(session), cx),
            None => self.rebuild(cx),
        }
        self.land(None, cx);
        self.focus_reply_box(window, cx);
    }

    /// Opens an ended conversation unfolded at its last message, reaching back to its day.
    /// The box writes to whom it would anyway.
    fn open_ended(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.show_chapter(key, cx);
        let landing = model::last_said(&self.rows, key);
        self.land_at(landing, cx);
        self.focus_reply_box(window, cx);
    }
}
