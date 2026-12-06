//! The home page, and the ways off it: back to a conversation, or into the thread's past.

use std::rc::Rc;

use chrono::Local;
use gpui_kit::*;

use crate::controls;
use crate::drafts::Which;
use crate::home;
use crate::model::{self, Event};
use crate::topbar;
use crate::views::Role;

use super::layout::NARROW;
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
        let dean_open = self.sessions().iter().any(|s| s.role == Role::Dean);
        let dean_blocked = self
            .sessions()
            .iter()
            .any(|s| s.role == Role::Dean && s.blocked());
        let dean_gate = model::BoxGate {
            blocked: dean_blocked,
            sending: self.sending.is_some(),
            starting: self.place.starting,
            covered: false,
        };
        let frame = page_frame(now, None, cx);
        let conversation = cx.entity();
        let ended = cx.entity();
        let note_entity = cx.entity();
        let mut actions = self.day_actions(cx);
        actions.reading = Some(self.reading_links(cx));
        let bar = self.page_bar(topbar::Current::Home, width < px(NARROW), cx);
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
                bar,
                banner: self.banner(),
                dean: home::Dean {
                    field: &self.dean_box,
                    empty: !self.has_draft(Which::Dean, cx),
                    tray: self.tray(Which::Dean, "dean-files", cx),
                    focused: self.dean_focused,
                    sending: self.sending_box == Some(Which::Dean),
                    gate: dean_gate,
                    notices: self.notice_text(&[Which::Dean], false),
                    starts: !dean_open,
                    hint: ENTER_SENDS,
                    on_send: Box::new(
                        cx.listener(|this, _, window, cx| this.send_home(window, cx)),
                    ),
                },
                aside: self.reading_beside(f32::from(width), cx),
                scroll: self.home_scroll.clone(),
            },
            width,
            &frame,
        );
        let home_scroll = self.home_scroll.clone();
        let blocked = self.layers(window, cx).blocks_page_scroll() || self.reading_covers(window);
        let page = div()
            .relative()
            .size_full()
            .on_key_down(move |event: &KeyDownEvent, window, cx| {
                if !blocked && controls::scroll_by_key(&home_scroll, event, window) {
                    cx.stop_propagation();
                }
            })
            .child(page);
        self.with_reading_sheet(page, f32::from(width), window, cx)
    }

    /// Shows the home page, with Settings, Subjects, the day column and any reading sheet closed.
    pub(super) fn go_home(&mut self, cx: &mut Context<Self>) {
        self.home = Some(true);
        self.home_reading.open = None;
        self.settings = None;
        self.clear_subjects_state();
        self.day_open = false;
        self.viewing = None;
        self.clear_overlay_focus();
        self.go(Event::Home, cx);
    }

    /// Shows the thread or the exam room in place of the home page, with Settings,
    /// Subjects and the day column closed.
    pub(super) fn enter_thread(&mut self) {
        self.enter_thread_keeping_settings(false);
    }

    /// Shows the thread or the exam room, optionally keeping Settings open over it.
    pub(super) fn enter_thread_keeping_settings(&mut self, keep_settings: bool) {
        self.home = Some(false);
        self.home_reading.open = None;
        if !keep_settings {
            self.settings = None;
            self.clear_overlay_focus();
        }
        self.clear_subjects_state();
        self.day_open = false;
        self.viewing = None;
    }

    /// Opens an open session's conversation: the box writes to it and the thread lands at
    /// its newest message.
    fn open_conversation(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.enter_thread();
        // The examiner's conversation, while it examines, is its room.
        match model::conversation_session(self.sessions(), key).cloned() {
            Some(session) => self.go(Event::GoTo(session), cx),
            None => self.rebuild(cx),
        }
        self.land_at(model::Landing::End, cx);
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
