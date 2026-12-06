//! Lays the window out: the exam room, the home page, or the day column, the thread and
//! the lab drawer, as the window's width allows, with Settings, Subjects and the picture
//! viewer as layers above them. Also holds the shared top bar, Escape and global
//! shortcuts, focus management, and the edges that resize the day column and lab drawer.

use std::rc::Rc;

use chrono::Local;
use gpui_kit::base::FocusTrapElement as _;
use gpui_kit::component::input::Paste;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::controls;
use crate::drafts::Which;
use crate::files;
use crate::model::{
    self, Close, Effect, Event, FocusLayer, KeyAction, Layers, Placement, Room, RoomFocus,
    RoomFocusState, SettingsBack, ShortcutContext, Terminal,
};
use crate::settings;
use crate::setup_view::LeaveTo;
use crate::theme::{Palette, SANS};
use crate::thread::{MEASURE, OnClick, WIDE};
use crate::topbar;
use crate::{GoHome, SwitchTheme, ToggleLab, ToggleSettings, ToggleSubjects, day, room};

use super::{CTRL_ENTER_SENDS, ENTER_SENDS, Workspace, page_frame, remember};

/// Below this width the day column folds into a button in the top bar, and the lab drawer
/// opens over the thread.
pub(super) const NARROW: f32 = 1000.;
/// The narrowest the thread gets beside the lab drawer.
pub(super) const LEAST_THREAD: f32 = 560.;

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let width = window.viewport_size().width;
        let narrow = width < px(NARROW);
        let crossed_narrow = self
            .last_narrow
            .replace(narrow)
            .is_some_and(|w| w != narrow);
        // The box's line and "Jump to latest" read where the list is before it lays out
        // this frame; once it has, they read again. Focus restoration and width crossings
        // also check one frame later so focus never rests on an unmounted control.
        if std::mem::take(&mut self.relayout)
            || std::mem::take(&mut self.focus_check)
            || crossed_narrow
        {
            cx.on_next_frame(window, |_, _, cx| cx.notify());
        }
        let room = self.room();
        if room.is_some() {
            if !self.in_exam_room {
                self.in_exam_room = true;
                // The exam ends on the thread, at its results, whatever page it began over.
                self.home = Some(false);
                self.drawer_run = None;
                self.day_open = false;
                self.home_reading.open = None;
                self.home_reading.focus_before = None;
                self.clear_subjects_state();
                self.viewing = None;
                self.viewer_before = None;
                self.subjects_before = None;
                self.lab_before = None;
                self.day_before = None;
            }
            if !self.settings_has_unsaved_changes(cx) {
                self.settings = None;
                self.settings_before = None;
            }
        } else {
            self.in_exam_room = false;
            self.room_scroll_state.leave();
            self.room_suppress_autoscroll.set(false);
            self.room_reveal_answer.set(false);
            self.room_reveal_ask.set(false);
        }
        let viewer = self.viewing.as_ref().map(|viewing| {
            let entity = cx.entity();
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .child(files::viewer(
                    viewing,
                    self.viewer_close_focus.clone(),
                    Rc::new(move |window, cx| {
                        entity.update(cx, |this, cx| {
                            this.viewing = None;
                            this.keep_layers_focus(window, cx);
                            cx.notify();
                        })
                    }),
                ))
                .focus_trap("viewer-trap", &self.viewer_focus)
        });
        self.show_box_text(window, cx);
        self.keep_layers_focus(window, cx);
        if let Some(room) = room {
            let room_scroll = self.room_scroll.clone();
            let room_scroll_blocked = self.layers(window, cx).blocks_page_scroll();
            if self.settings.is_none() {
                self.focus_room(&room, window, cx);
                return page_root(div(), cx)
                    .track_focus(&self.page_focus)
                    .child(
                        div()
                            .size_full()
                            .track_focus(&self.room_focus)
                            .on_key_down(move |event: &KeyDownEvent, window, cx| {
                                if !room_scroll_blocked
                                    && controls::scroll_by_key(&room_scroll, event, window)
                                {
                                    cx.stop_propagation();
                                }
                            })
                            .child(self.room_view(&room, window, cx)),
                    )
                    .children(viewer)
                    .into_any_element();
            }
            let settings_layer = self.settings_layer(window, width, cx);
            return page_root(div(), cx)
                .track_focus(&self.page_focus)
                .child(
                    div()
                        .size_full()
                        .track_focus(&self.room_focus)
                        .child(self.room_view(&room, window, cx)),
                )
                .children(settings_layer)
                .children(viewer)
                .into_any_element();
        }
        if self.settings.is_none() {
            self.room_blocked_auto = None;
            if self.home == Some(true) {
                self.focus_home(window, cx);
            } else {
                self.focus_thread(window, cx);
            }
        }
        let base = if self.home == Some(true) {
            self.home_view(window, cx).into_any_element()
        } else {
            self.thread_page(window, cx).into_any_element()
        };
        let settings_layer = self.settings_layer(window, width, cx);
        let subjects_layer = self.overlay_subjects(window, cx);
        page_root(div(), cx)
            .track_focus(&self.page_focus)
            .child(base)
            .children(settings_layer)
            .children(subjects_layer)
            .children(viewer)
            .into_any_element()
    }
}

impl Workspace {
    /// Focus goes to the answer field (or "Show its terminal" when blocked) when entering
    /// the room or when a new question opens, never resting on a control outside the room.
    fn focus_room(&mut self, room: &Room, window: &mut Window, cx: &mut Context<Self>) {
        let _ = self.drop_exam_focus(window);
        if self.viewing.is_some() {
            return;
        }
        let open = room
            .question
            .as_ref()
            .filter(|q| q.is_open_question())
            .map(|q| q.id.clone());
        let new_question = open.is_some() && open != self.focused_question;
        if new_question {
            if self.focused_question.is_some() {
                for field in [&self.answer_box, &self.ask_box] {
                    field.update(cx, |state, cx| state.set_value("", window, cx));
                }
                // A file attached for one question is not sent with the next.
                self.clear_drafts(&[Which::Answer, Which::Ask], cx);
            }
            self.focused_question = open;
        }
        let blocked_key = (room.examiner.id.clone(), room.examiner.run);
        let terminal_asking = self.terminals.get(&room.examiner.id) == Some(&Terminal::Asking);
        let terminal_already_focused = self.room_blocked_auto.as_ref() == Some(&blocked_key);
        let terminal_was_focused = self.room_terminal_focus.is_focused(window);
        if !room.examiner.blocked() {
            self.room_blocked_auto = None;
        }
        let target = room.focus_target(RoomFocusState {
            in_room: self.room_focus.contains_focused(window, cx),
            room_shell_focused: self.room_focus.is_focused(window),
            new_question,
            terminal_asking,
            terminal_already_focused,
            terminal_was_focused,
            has_draft: self.has_draft(Which::Answer, cx) || self.has_draft(Which::Ask, cx),
        });
        let question_id = room.question.as_ref().map(|q| q.id.as_str());
        let scroll_effect = self
            .room_scroll_state
            .sync_question(question_id, target == RoomFocus::Answer);
        if scroll_effect.reset_top {
            self.room_scroll.set_offset(point(px(0.), px(0.)));
            self.room_reveal_answer.set(false);
            self.room_reveal_ask.set(false);
        }
        if scroll_effect.suppress_autoscroll {
            self.room_suppress_autoscroll.set(true);
        }
        match target {
            RoomFocus::Stay => {}
            RoomFocus::Terminal => {
                self.room_blocked_auto = Some(blocked_key);
                controls::give_focus(&self.room_terminal_focus, window, cx);
            }
            RoomFocus::Answer => {
                self.answer_box
                    .update(cx, |state, cx| state.focus(window, cx));
            }
            RoomFocus::Room => self.room_focus.focus(window, cx),
        }
    }

    /// Focus goes to the box to the dean from a box of another view, from the room's or
    /// Settings' own focus, or from an unmounted handle.
    fn focus_home(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.layers(window, cx).any_covering() {
            return;
        }
        let elsewhere = matches!(
            self.box_with_focus(window, cx),
            Some(Which::Thread | Which::Answer | Which::Ask)
        );
        let unmounted = !self.page_focus.contains_focused(window, cx);
        if elsewhere
            || unmounted
            || self.room_focus.is_focused(window)
            || self.settings_focus.is_focused(window)
        {
            self.dean_box
                .update(cx, |state, cx| state.focus(window, cx));
        }
    }

    /// The room's or Settings' own focus, a box of another view, or an unmounted handle
    /// would take or drop keys meant for the thread: focus goes to the reply box.
    fn focus_thread(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.layers(window, cx).any_covering() {
            return;
        }
        if self.drawer_open(&self.recipient()) && self.lab_control_focused(window) {
            return;
        }
        let unmounted = !self.page_focus.contains_focused(window, cx);
        if unmounted && self.place.stay.is_some() && !self.has_draft(Which::Thread, cx) {
            controls::give_focus(&self.handoff_focus, window, cx);
            return;
        }
        if matches!(
            self.box_with_focus(window, cx),
            Some(Which::Dean | Which::Answer | Which::Ask)
        ) || self.room_focus.is_focused(window)
            || self.settings_focus.is_focused(window)
            || unmounted
        {
            self.focus_reply_box(window, cx);
        }
    }

    /// The Subjects sheet is open and its topic exists to paint.
    fn subjects_shown(&self) -> bool {
        self.room().is_none()
            && self
                .subjects
                .as_ref()
                .is_some_and(|sheet| self.map().iter().any(|t| t.name == sheet.topic))
    }

    /// The lab drawer is open as a sheet covering the thread (not beside it).
    pub(super) fn lab_sheet_covers(&self, window: &Window) -> bool {
        if self.home == Some(true) || self.room().is_some() {
            return false;
        }
        let narrow = window.viewport_size().width < px(NARROW);
        model::layout(narrow, self.drawer_open(&self.recipient())).drawer == Placement::Sheet
    }

    /// The day column is open over the thread (not beside it).
    fn day_sheet_covers(&self, window: &Window) -> bool {
        if self.home == Some(true) || self.room().is_some() {
            return false;
        }
        let narrow = window.viewport_size().width < px(NARROW);
        let layout = model::layout(narrow, self.drawer_open(&self.recipient()));
        !layout.day_column && self.day_open
    }

    /// Clears Subjects and any open hold choices or error beneath it.
    pub(super) fn clear_subjects_state(&mut self) {
        self.subjects = None;
        self.holding = None;
        self.hold_error = None;
    }

    /// Clears saved pre-overlay focus targets when navigating to a different page, and
    /// schedules a next-frame focus check in case the active control unmounted.
    pub(super) fn clear_overlay_focus(&mut self) {
        self.viewer_before = None;
        self.subjects_before = None;
        self.settings_before = None;
        self.lab_before = None;
        self.day_before = None;
        self.home_reading.focus_before = None;
        self.focus_check = true;
    }

    /// Takes any saved focus handle from a temporary sheet (viewer, Subjects, lab, day,
    /// reading) that is being closed as Settings opens.
    pub(super) fn take_sheet_focus_before(&mut self) -> Option<FocusHandle> {
        self.viewer_before
            .take()
            .or_else(|| self.subjects_before.take())
            .or_else(|| self.lab_before.take())
            .or_else(|| self.day_before.take())
            .or_else(|| self.home_reading.focus_before.take())
    }

    /// Moves focus onto the topmost active covering layer in the order `model::FocusLayer`
    /// defines and restores it once that layer closes, leaving lower stacked layers' saved
    /// focus untouched.
    pub(super) fn keep_layers_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let layers = self.layers(window, cx);
        for layer in FocusLayer::ALL {
            let covers = layers.covers(layer);
            match layer {
                FocusLayer::LeavePrompt => {
                    if covers && let Some(settings) = &self.settings {
                        let s = settings.read(cx);
                        let trap = s.prompt_trap_focus().clone();
                        let stay = s.stay_focus().clone();
                        let discard = s.discard_focus().clone();
                        if !trap.contains_focused(window, cx)
                            && !stay.is_focused(window)
                            && !discard.is_focused(window)
                        {
                            controls::focus_layer(Some(&stay), &trap, window, cx);
                        }
                        return;
                    }
                }
                FocusLayer::ReadingSheet => {
                    self.move_reading_focus(layers.reading, covers, window, cx);
                    if covers {
                        return;
                    }
                }
                FocusLayer::Viewer
                | FocusLayer::Subjects
                | FocusLayer::Settings
                | FocusLayer::LabSheet
                | FocusLayer::DaySheet => {
                    let (trap, first, extra_inside) = match layer {
                        FocusLayer::Viewer => (
                            self.viewer_focus.clone(),
                            Some(self.viewer_close_focus.clone()),
                            false,
                        ),
                        FocusLayer::Subjects => (
                            self.subjects_focus.clone(),
                            self.subjects
                                .as_ref()
                                .and_then(super::subjects_sheet::SubjectsSheet::selected_tab_focus),
                            self.subjects_control_focused(window),
                        ),
                        FocusLayer::Settings => (
                            self.settings_focus.clone(),
                            self.settings
                                .as_ref()
                                .map(|s| s.read(cx).first_focus().clone()),
                            false,
                        ),
                        FocusLayer::LabSheet => (
                            self.lab_focus.clone(),
                            Some(self.lab_close_focus.clone()),
                            self.lab_control_focused(window),
                        ),
                        FocusLayer::DaySheet => (
                            self.day_focus.clone(),
                            Some(self.day_first_focus.clone()),
                            false,
                        ),
                        FocusLayer::LeavePrompt | FocusLayer::ReadingSheet => continue,
                    };
                    let inside = trap.contains_focused(window, cx)
                        || first.as_ref().is_some_and(|h| h.is_focused(window))
                        || extra_inside;
                    let nowhere = !self.page_focus.contains_focused(window, cx);
                    let has_before = self.layer_before_mut(layer).is_some();
                    match model::sheet_focus(covers, inside, nowhere, has_before) {
                        model::SheetFocus::Take => {
                            if !has_before {
                                let before = self
                                    .closed_layer_before(layers)
                                    .or_else(|| window.focused(cx));
                                *self.layer_before_mut(layer) = before;
                            }
                            controls::focus_layer(first.as_ref(), &trap, window, cx);
                        }
                        model::SheetFocus::Return => {
                            let before = self.layer_before_mut(layer).take();
                            self.restore_focus(before, window, cx);
                        }
                        model::SheetFocus::Stay if !covers => *self.layer_before_mut(layer) = None,
                        model::SheetFocus::Stay => {}
                    }
                    if covers {
                        return;
                    }
                }
            }
        }
    }

    fn closed_layer_before(&mut self, layers: Layers) -> Option<FocusHandle> {
        (!layers.viewer)
            .then(|| self.viewer_before.take())
            .flatten()
            .or_else(|| {
                (!layers.subjects)
                    .then(|| self.subjects_before.take())
                    .flatten()
            })
            .or_else(|| {
                (!layers.lab_sheet)
                    .then(|| self.lab_before.take())
                    .flatten()
            })
            .or_else(|| {
                (!layers.day_sheet)
                    .then(|| self.day_before.take())
                    .flatten()
            })
            .or_else(|| {
                (!layers.reading_covers)
                    .then(|| self.home_reading.focus_before.take())
                    .flatten()
            })
    }

    fn layer_before_mut(&mut self, layer: FocusLayer) -> &mut Option<FocusHandle> {
        match layer {
            FocusLayer::Viewer => &mut self.viewer_before,
            FocusLayer::Subjects => &mut self.subjects_before,
            FocusLayer::Settings => &mut self.settings_before,
            FocusLayer::LabSheet => &mut self.lab_before,
            FocusLayer::DaySheet => &mut self.day_before,
            FocusLayer::LeavePrompt | FocusLayer::ReadingSheet => &mut self.day_before,
        }
    }

    /// Gives focus back to `before`, showing a ring only when returning by keyboard, and
    /// schedules a next-frame check so an unmounted handle is recovered automatically.
    pub(super) fn restore_focus(
        &mut self,
        before: Option<FocusHandle>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.focus_check = true;
        let Some(before) = before else {
            return;
        };
        let field = [
            self.reply_box.clone(),
            self.dean_box.clone(),
            self.answer_box.clone(),
            self.ask_box.clone(),
        ]
        .into_iter()
        .find(|field| field.read(cx).focus_handle(cx) == before);
        match field {
            Some(field) => field.update(cx, |state, cx| state.focus(window, cx)),
            None => controls::focus_for_input(&before, window, cx),
        }
    }

    /// Opens or closes the Subjects sheet, closing any covering sheet beneath it and
    /// restoring focus when closing it.
    pub(super) fn toggle_subjects(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.subjects.is_some() {
            self.close_subjects(window, cx);
        } else {
            self.open_subjects_layer(None, window, cx);
        }
    }

    /// Opens Subjects as the sole covering sheet, clearing the viewer, day sheet, narrow
    /// lab sheet and narrow reading sheet.
    pub(super) fn open_subjects_layer(
        &mut self,
        topic: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.room().is_some() {
            return;
        }
        self.viewing = None;
        self.day_open = false;
        if self.lab_sheet_covers(window) {
            self.drawer_run = None;
        }
        if self.reading_covers(window) {
            self.home_reading.open = None;
        }
        match topic {
            Some(topic) => self.open_subjects(topic, cx),
            None => self.open_any_subject(cx),
        }
        self.keep_layers_focus(window, cx);
    }

    /// Closes the Subjects sheet and gives focus back immediately.
    pub(super) fn close_subjects(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.subjects.is_some() {
            self.clear_subjects_state();
            self.keep_layers_focus(window, cx);
            cx.notify();
        }
    }

    /// The Settings page overlay wrapped in its own focus trap and PageUp/PageDown
    /// scroll handler.
    fn settings_layer(
        &self,
        window: &Window,
        width: Pixels,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let settings = self.settings.clone()?;
        let scroll = settings.read(cx).scroll();
        let blocked = self.layers(window, cx).blocks_page_scroll();
        Some(
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .occlude()
                .on_key_down(move |event: &KeyDownEvent, window, cx| {
                    if !blocked && controls::scroll_by_key(&scroll, event, window) {
                        cx.stop_propagation();
                    }
                })
                .child(self.settings_view(&settings, width, cx))
                .focus_trap("settings-trap", &self.settings_focus)
                .into_any_element(),
        )
    }

    /// The Subjects sheet overlay wrapped in its own focus trap so Tab stays inside it and
    /// focus returns when it closes.
    fn overlay_subjects(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let sheet = self.sheet_overlay(window, cx)?;
        let active_scroll = self.subjects_active_scroll(window);
        let blocked = self.layers(window, cx).blocks_page_scroll();
        Some(
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .when_some(active_scroll, |el, scroll| {
                    el.on_key_down(move |event: &KeyDownEvent, window, cx| {
                        if !blocked && controls::scroll_by_key(&scroll, event, window) {
                            cx.stop_propagation();
                        }
                    })
                })
                .child(sheet)
                .focus_trap("subjects-trap", &self.subjects_focus)
                .into_any_element(),
        )
    }

    /// The top bar shared by Home and Settings.
    pub(super) fn page_bar(
        &self,
        place: topbar::Current,
        narrow: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let p = Palette::get(cx);
        let current = if self.subjects.is_some() {
            topbar::Current::Subjects
        } else {
            place
        };
        let focus = if place == topbar::Current::Settings {
            &self.settings_bar_focus
        } else {
            &self.bar_focus
        };
        let open_role = self.recipient().session().map(|s| s.role);
        let open_room = model::room(self.views())
            .filter(|_| place == topbar::Current::Settings || self.room().is_none());
        let stepped_out = model::stepped_out(open_room.as_ref(), self.place.exam.as_ref());
        let (exam, back) = if place == topbar::Current::Settings {
            match model::settings_back(
                self.home == Some(false),
                open_role,
                open_room.is_some(),
                stepped_out,
            ) {
                Some(SettingsBack::Exam(label)) => (
                    Some(topbar::Action {
                        label,
                        active: false,
                        on_click: Box::new(cx.listener(|this, _, window, cx| {
                            this.try_leave_settings(LeaveTo::ExamRoom, window, cx);
                        })),
                    }),
                    None,
                ),
                Some(SettingsBack::Conversation(label)) => (
                    None,
                    Some(topbar::Action {
                        label,
                        active: false,
                        on_click: Box::new(cx.listener(|this, _, window, cx| {
                            this.try_leave_settings(LeaveTo::Thread, window, cx);
                        })),
                    }),
                ),
                Some(SettingsBack::Back) => (
                    None,
                    Some(topbar::Action {
                        label: "Back".into(),
                        active: false,
                        on_click: Box::new(
                            cx.listener(|this, _, window, cx| this.close_settings(window, cx)),
                        ),
                    }),
                ),
                None => (None, None),
            }
        } else {
            match model::back_action(open_role, open_room.is_some(), stepped_out) {
                Some(action) if action.enters_exam => (
                    Some(topbar::Action {
                        label: action.label,
                        active: false,
                        on_click: Box::new(cx.listener(|this, _, _, cx| {
                            this.notices.sent = None;
                            this.leave_home();
                            this.go(Event::EnterRoom, cx);
                        })),
                    }),
                    None,
                ),
                Some(action) => (
                    None,
                    Some(topbar::Action {
                        label: action.label,
                        active: false,
                        on_click: Box::new(cx.listener(|this, _, window, cx| {
                            this.leave_home();
                            this.rebuild(cx);
                            this.land_at(model::Landing::End, cx);
                            this.focus_reply_box(window, cx);
                        })),
                    }),
                ),
                None => (None, None),
            }
        };
        topbar::draw(
            topbar::TopBar {
                current,
                narrow,
                focus,
                on_home: Box::new(cx.listener(move |this, _, window, cx| {
                    if place == topbar::Current::Settings {
                        this.try_leave_settings(LeaveTo::Home, window, cx);
                    } else if place == topbar::Current::Home && this.subjects.is_none() {
                        this.close_reading(None, window, cx);
                    } else {
                        this.go_home(cx);
                    }
                })),
                on_subjects: Box::new(
                    cx.listener(|this, _, window, cx| this.toggle_subjects(window, cx)),
                ),
                on_settings: Box::new(
                    cx.listener(|this, _, window, cx| this.open_settings(window, cx)),
                ),
                heading: None,
                exam,
                lab: None,
                reading: None,
                today: None,
                ask_dean: None,
                back,
            },
            p,
        )
    }

    pub(super) fn layers(&self, window: &Window, cx: &App) -> Layers {
        let in_room = self.room().is_some();
        let settings = self.settings.is_some();
        if in_room && !settings {
            return Layers {
                in_room: true,
                viewer: self.viewing.is_some(),
                ..Layers::default()
            };
        }
        let width = f32::from(window.viewport_size().width);
        let reading = self.home == Some(true) && !settings && self.shown_sheet(width).is_some();
        let subjects = self.subjects_shown();
        Layers {
            in_room,
            viewer: self.viewing.is_some(),
            leave_prompt: self.settings_leave_open(cx),
            holding: subjects && self.hold_open(),
            reading,
            reading_covers: self.reading_covers(window),
            lab_sheet: self.lab_sheet_covers(window),
            day_sheet: self.day_sheet_covers(window),
            subjects,
            settings,
        }
    }

    fn shortcut_context(&self, window: &Window, cx: &App) -> ShortcutContext {
        let recipient = self.recipient();
        ShortcutContext::from_layers(
            self.home,
            self.layers(window, cx),
            self.current_lab().is_some(),
            self.drawer_open(&recipient),
        )
    }

    /// Closes the topmost open layer on Escape, returning true when something closed.
    fn handle_escape(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(close) = model::on_escape(self.layers(window, cx)) else {
            return false;
        };
        match close {
            Close::Viewer => {
                self.viewing = None;
                self.keep_layers_focus(window, cx);
                cx.notify();
            }
            Close::LeavePrompt => self.cancel_settings_leave(window, cx),
            Close::Hold => {
                self.holding = None;
                self.hold_error = None;
                if let Some(handle) = self
                    .subjects
                    .as_ref()
                    .map(|sheet| sheet.hold_toggle_focus.clone())
                {
                    controls::focus_for_input(&handle, window, cx);
                }
                cx.notify();
            }
            Close::LabSheet => {
                self.drawer_run = None;
                self.keep_layers_focus(window, cx);
                cx.notify();
            }
            Close::DaySheet => {
                self.day_open = false;
                self.keep_layers_focus(window, cx);
                cx.notify();
            }
            Close::Subjects => self.close_subjects(window, cx),
            Close::Reading => self.close_reading(None, window, cx),
            Close::Settings => self.close_settings(window, cx),
        }
        true
    }

    fn handle_shortcut(&mut self, action: KeyAction, window: &mut Window, cx: &mut Context<Self>) {
        let Some(effect) = model::on_shortcut(action, self.shortcut_context(window, cx)) else {
            return;
        };
        match effect {
            Effect::GoHome => {
                if self.settings.is_some() {
                    self.try_leave_settings(LeaveTo::Home, window, cx);
                } else {
                    self.go_home(cx);
                }
            }
            Effect::CloseReading => self.close_reading(None, window, cx),
            Effect::OpenSubjects => self.open_subjects_layer(None, window, cx),
            Effect::CloseSubjects => self.close_subjects(window, cx),
            Effect::OpenLab => {
                let recipient = self.recipient();
                self.viewing = None;
                self.day_open = false;
                self.drawer_run = recipient.run();
                self.keep_layers_focus(window, cx);
                cx.notify();
            }
            Effect::CloseLab => {
                self.viewing = None;
                self.drawer_run = None;
                self.focus_check = true;
                self.keep_layers_focus(window, cx);
                cx.notify();
            }
            Effect::OpenSettings => self.open_settings(window, cx),
            Effect::CloseSettings => self.close_settings(window, cx),
            Effect::SwitchTheme => self.switch_theme(window, cx),
        }
    }

    /// The day column, the thread's pane and the lab drawer, side by side where the window
    /// is wide enough and over the thread where it is not.
    fn thread_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let p = Palette::get(cx);
        let width = window.viewport_size().width;
        let narrow = width < px(NARROW);
        let recipient = self.recipient();
        let layout = model::layout(narrow, self.drawer_open(&recipient));
        let window_width = f32::from(width);
        // Beside the thread the drawer leaves the thread room for its column; over it, a
        // strip of the thread shows.
        let lab_width = match layout.drawer {
            Placement::Sheet => self.lab_width.min(window_width - 48.),
            _ => self.lab_width.min(window_width - LEAST_THREAD).max(0.),
        };
        let mut pane = width;
        if layout.day_column {
            pane -= px(self.day_width);
        }
        if layout.drawer == Placement::Beside {
            pane -= px(lab_width);
        }
        let measure = px(MEASURE).min(pane - px(48.));
        let wide = px(WIDE).min(pane - px(48.)).max(measure);

        let foot = self.reply_box_view(&recipient, measure, window, cx);
        let list = self.list(measure, wide, cx);
        let banner = self.banner().map(|text| {
            h_flex().w_full().justify_center().pt(px(14.)).child(
                div()
                    .w(measure)
                    .px(px(14.))
                    .py(px(10.))
                    .rounded(px(9.))
                    .border_1()
                    .border_color(p.rule2)
                    .text_size(px(13.))
                    .text_color(p.ink2)
                    .child(text),
            )
        });
        let blocked = self.layers(window, cx).blocks_page_scroll();
        let pane_view = v_flex()
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .bg(p.paper)
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                if !blocked && this.scroll_thread_by_key(event, window, cx) {
                    cx.stop_propagation();
                }
            }))
            .child(self.top_bar(&recipient, pane < px(NARROW), !layout.day_column, cx))
            .children(banner)
            .child(div().flex_1().min_h_0().child(list))
            .child(foot);

        let day_over = (!layout.day_column && self.day_open).then(|| {
            let day_scroll = self.day_scroll.clone();
            over_page(
                "scrim",
                Box::new(cx.listener(|this, _, window, cx| {
                    this.day_open = false;
                    this.keep_layers_focus(window, cx);
                    cx.notify();
                })),
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .h_full()
                    .occlude()
                    .on_key_down(move |event: &KeyDownEvent, window, cx| {
                        if !blocked && controls::scroll_by_key(&day_scroll, event, window) {
                            cx.stop_propagation();
                        }
                    })
                    .child(self.day_column(false, cx))
                    .focus_trap("day-trap", &self.day_focus),
                p,
            )
        });
        let day_edge = layout.day_column.then(|| self.day_edge(cx));
        let lab_beside = match layout.drawer {
            Placement::Beside => self.lab_drawer(lab_width, false, cx).map(|drawer| {
                let drawer_scroll = self.lab_drawer_scroll();
                div()
                    .h_full()
                    .flex_none()
                    .when_some(drawer_scroll, |el, scroll| {
                        el.on_key_down(move |event: &KeyDownEvent, window, cx| {
                            if !blocked && controls::scroll_by_key(&scroll, event, window) {
                                cx.stop_propagation();
                            }
                        })
                    })
                    .child(drawer)
            }),
            _ => None,
        };
        let lab_edge = lab_beside
            .is_some()
            .then(|| self.lab_edge(window_width - lab_width, cx));
        let lab_over = match layout.drawer {
            Placement::Sheet => self.lab_drawer(lab_width, true, cx).map(|drawer| {
                let drawer_scroll = self.lab_drawer_scroll();
                over_page(
                    "lab-scrim",
                    Box::new(cx.listener(|this, _, window, cx| {
                        this.drawer_run = None;
                        this.keep_layers_focus(window, cx);
                        cx.notify();
                    })),
                    div()
                        .absolute()
                        .top_0()
                        .right_0()
                        .h_full()
                        .occlude()
                        .when_some(drawer_scroll, |el, scroll| {
                            el.on_key_down(move |event: &KeyDownEvent, window, cx| {
                                if !blocked && controls::scroll_by_key(&scroll, event, window) {
                                    cx.stop_propagation();
                                }
                            })
                        })
                        .child(drawer)
                        .focus_trap("lab-trap", &self.lab_focus),
                    p,
                )
            }),
            _ => None,
        };
        h_flex()
            .relative()
            .size_full()
            .bg(p.paper)
            .text_color(p.ink)
            .when(self.day_resizing, |el| {
                el.cursor_col_resize()
                    .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                        if event.pressed_button == Some(MouseButton::Left) {
                            this.drag_day_edge(event.position.x, cx);
                        } else {
                            this.keep_day_width(false, cx);
                        }
                    }))
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| this.keep_day_width(false, cx)),
                    )
            })
            .when(self.lab_resizing, |el| {
                el.cursor_col_resize()
                    .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, window, cx| {
                        if event.pressed_button == Some(MouseButton::Left) {
                            let right = window.viewport_size().width - event.position.x;
                            this.drag_lab_edge(f32::from(right), cx);
                        } else {
                            this.keep_lab_width(false, cx);
                        }
                    }))
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| this.keep_lab_width(false, cx)),
                    )
            })
            .when(layout.day_column, |el| el.child(self.day_column(true, cx)))
            .child(pane_view)
            .children(lab_beside)
            .children(day_over)
            .children(lab_over)
            .children(day_edge)
            .children(lab_edge)
    }

    fn room_view(&mut self, room: &Room, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let width = window.viewport_size().width;
        let frame = page_frame(Local::now(), self.shelf(cx), cx);
        let ask_notices: Vec<String> = self
            .notices
            .sent
            .iter()
            .filter(|(_, which)| *which == Which::Ask)
            .filter_map(|(notice, _)| crate::send::notice_under(notice, None, false))
            .collect();
        if self
            .room_scroll_state
            .sync_ask_notice(!ask_notices.is_empty())
            .is_some()
        {
            self.room_suppress_autoscroll.set(false);
            self.room_reveal_ask.set(true);
        }
        room::draw(
            room::Parts {
                room,
                answer: &self.answer_box,
                ask: &self.ask_box,
                answer_empty: !self.has_draft(Which::Answer, cx),
                ask_empty: !self.has_draft(Which::Ask, cx),
                answer_tray: self.tray(Which::Answer, "answer-files", cx),
                ask_tray: self.tray(Which::Ask, "ask-files", cx),
                answer_hint: self.answer_focused.then_some(CTRL_ENTER_SENDS),
                ask_hint: self.ask_focused.then_some(ENTER_SENDS),
                sending: self
                    .sending_box
                    .filter(|box_kind| matches!(box_kind, Which::Answer | Which::Ask)),
                answer_notices: self.notice_text(&[Which::Answer], false),
                ask_notices,
                on_stop: Box::new(cx.listener(|this, _, _, cx| {
                    this.notices.sent = None;
                    this.room_blocked_auto = None;
                    this.focus_check = true;
                    this.go(Event::StepOut, cx);
                })),
                on_answer: Box::new(
                    cx.listener(|this, _, window, cx| this.answer_question(window, cx)),
                ),
                on_ask: Box::new(cx.listener(|this, _, window, cx| this.ask_examiner(window, cx))),
                terminals: self.terminals_view(cx),
                terminal_focus: &self.room_terminal_focus,
                scroll: self.room_scroll.clone(),
                suppress_autoscroll: self.room_suppress_autoscroll.clone(),
                reveal_answer: self.room_reveal_answer.clone(),
                reveal_ask: self.room_reveal_ask.clone(),
            },
            &frame,
            width,
        )
    }

    fn day_column(&self, handle_keys: bool, cx: &mut Context<Self>) -> Stateful<Div> {
        let p = Palette::get(cx);
        let day = self.day();
        let theme_entity = cx.entity();
        let actions = self.day_actions(cx);
        day::column(
            day.as_ref(),
            self.today.error.as_deref(),
            Local::now(),
            self.day_width,
            p,
            actions,
            self.day_scroll.clone(),
            handle_keys,
            Some(&self.day_first_focus),
            Box::new(move |_, window, cx| {
                theme_entity.update(cx, |this, cx| this.switch_theme(window, cx))
            }),
            self.theme.label(),
        )
    }

    /// The day column's edge, which drags to resize the column and resets on a double
    /// click.
    fn day_edge(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        edge(
            "day-edge",
            self.day_width,
            self.day_resizing,
            Palette::get(cx),
        )
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, event: &MouseDownEvent, _, cx| {
                cx.stop_propagation();
                if event.click_count >= 2 {
                    this.keep_day_width(true, cx);
                } else {
                    this.day_resizing = true;
                    cx.notify();
                }
            }),
        )
    }

    /// Sets the day column's width while its edge is dragged.
    fn drag_day_edge(&mut self, x: Pixels, cx: &mut Context<Self>) {
        let width = settings::day_width(f32::from(x));
        if width != self.day_width {
            self.day_width = width;
            cx.notify();
        }
    }

    /// Keeps the day column's width for the next run; with `reset`, goes back to the
    /// usual width first.
    fn keep_day_width(&mut self, reset: bool, cx: &mut Context<Self>) {
        self.day_resizing = false;
        if reset {
            self.day_width = settings::DAY_WIDTH;
        }
        remember(
            "day-width",
            self.day_width.to_string(),
            "the day column's width",
            cx,
        );
        cx.notify();
    }
}

/// The root of every page: Ctrl+V with files attaches them to the box with focus, Escape
/// bubbles from controls and text boxes to close what is on top, and the global shortcuts
/// act outside the exam room.
fn page_root(root: Div, cx: &mut Context<Workspace>) -> Stateful<Div> {
    root.id("workspace")
        .relative()
        .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
            if event.keystroke.key == "escape"
                && !event.keystroke.modifiers.modified()
                && this.handle_escape(window, cx)
            {
                cx.stop_propagation();
            }
        }))
        .capture_action(cx.listener(|this, _: &Paste, window, cx| {
            if this.paste_files(window, cx) {
                cx.stop_propagation();
            }
        }))
        .on_action(cx.listener(|this, _: &GoHome, window, cx| {
            this.handle_shortcut(KeyAction::Home, window, cx)
        }))
        .on_action(cx.listener(|this, _: &ToggleSubjects, window, cx| {
            this.handle_shortcut(KeyAction::Subjects, window, cx)
        }))
        .on_action(cx.listener(|this, _: &ToggleLab, window, cx| {
            this.handle_shortcut(KeyAction::Lab, window, cx)
        }))
        .on_action(cx.listener(|this, _: &ToggleSettings, window, cx| {
            this.handle_shortcut(KeyAction::Settings, window, cx)
        }))
        .on_action(cx.listener(|this, _: &SwitchTheme, window, cx| {
            this.handle_shortcut(KeyAction::SwitchTheme, window, cx)
        }))
        .size_full()
        .font_family(SANS)
}

/// `panel` over the page, on a scrim that closes it when clicked. The scrim takes the press
/// itself: nothing it covers is pressed.
pub(super) fn over_page(
    scrim: &'static str,
    on_close: OnClick,
    panel: impl IntoElement,
    p: Palette,
) -> Div {
    div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .child(
            div()
                .id(scrim)
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .bg(p.scrim)
                .occlude()
                .on_click(on_close),
        )
        .child(panel)
}

/// The strip at `left` that drags to resize a column; `dragging` while it does.
pub(super) fn edge(id: &'static str, left: f32, dragging: bool, p: Palette) -> Stateful<Div> {
    div()
        .id(id)
        .absolute()
        .top_0()
        .bottom_0()
        .left(px(left - 3.))
        .w(px(6.))
        .cursor_col_resize()
        .hover(|el| el.bg(p.rule2.opacity(0.5)))
        .when(dragging, |el| el.bg(p.rule2.opacity(0.5)))
}
