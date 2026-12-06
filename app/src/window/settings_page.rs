//! The Settings page, and the theme and notifications the app keeps between runs.

use std::rc::Rc;

use gpui_kit::component::v_flex;
use gpui_kit::*;

use crate::GoHome;
use crate::controls;
use crate::model::{self, Event};
use crate::settings;
use crate::setup_view::{self, LeaveTo, Settings, SettingsEvent};
use crate::theme::{self, Choice, Palette, SANS};
use crate::topbar;

use super::layout::NARROW;
use super::{OpenVault, Workspace, remember};

impl Workspace {
    /// Opens Settings from Home or the thread, remembering where focus was so Escape
    /// returns there.
    pub(super) fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings.is_some() {
            if self.subjects.is_some() {
                self.close_subjects(window, cx);
            }
            return;
        }
        self.settings_before = self
            .take_sheet_focus_before()
            .or_else(|| window.focused(cx));
        let opsi = self.opsi.clone();
        let settings = cx.new(|cx| Settings::new(opsi, window, cx));
        cx.observe(&settings, |_, _, cx| cx.notify()).detach();
        cx.subscribe(&settings, |_, _, event: &SettingsEvent, cx| match event {
            SettingsEvent::OpenAnother(dir, vault) => cx.emit(OpenVault(dir.clone(), *vault)),
        })
        .detach();
        self.settings = Some(settings);
        self.subjects = None;
        self.day_open = false;
        self.viewing = None;
        self.go(Event::Settings, cx);
        window.focus(&self.settings_focus, cx);
    }

    /// Closes Settings and returns focus to where the learner came from, asking first
    /// when agent changes are unsaved.
    pub(super) fn close_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(settings) = self.settings.clone() else {
            return;
        };
        if settings.read(cx).pending_leave().is_some() {
            settings.update(cx, |s, cx| s.cancel_leave(cx));
            window.focus(&self.settings_focus, cx);
            cx.notify();
            return;
        }
        if settings.read(cx).has_unsaved_changes(cx) {
            settings.update(cx, |s, cx| s.ask_to_leave(LeaveTo::Back, window, cx));
            cx.notify();
            return;
        }
        self.finish_leave_settings(LeaveTo::Back, window, cx);
    }

    /// Leaves Settings for `to`, asking first when agent changes are unsaved.
    fn try_leave_settings(&mut self, to: LeaveTo, window: &mut Window, cx: &mut Context<Self>) {
        if self.subjects.is_some() {
            self.close_subjects(window, cx);
        }
        let Some(settings) = self.settings.clone() else {
            return;
        };
        if settings.read(cx).has_unsaved_changes(cx) {
            settings.update(cx, |s, cx| s.ask_to_leave(to, window, cx));
            cx.notify();
            return;
        }
        self.finish_leave_settings(to, window, cx);
    }

    fn finish_leave_settings(&mut self, to: LeaveTo, window: &mut Window, cx: &mut Context<Self>) {
        match to {
            LeaveTo::Back => {
                if self.settings.take().is_some() {
                    let before = self.settings_before.take();
                    self.restore_focus(before, window, cx);
                    cx.notify();
                }
            }
            LeaveTo::Home => self.go_home(cx),
            LeaveTo::Thread => {
                self.leave_home();
                self.rebuild(cx);
                self.land(None, cx);
                self.focus_reply_box(window, cx);
            }
            LeaveTo::ExamRoom => {
                self.notices.sent = None;
                self.leave_home();
                self.go(Event::EnterRoom, cx);
            }
            LeaveTo::AnotherVault(dir, vault) => {
                self.settings = None;
                self.settings_before = None;
                cx.emit(OpenVault(dir, vault));
            }
        }
    }

    /// The shared top bar on Settings, routing exits through the unsaved-changes check.
    fn settings_bar(&self, narrow: bool, cx: &mut Context<Self>) -> Div {
        let p = Palette::get(cx);
        let current = if self.subjects.is_some() {
            topbar::Current::Subjects
        } else {
            topbar::Current::Settings
        };
        let open_role = self.recipient().session().map(|s| s.role);
        let open_room = model::room(self.views()).filter(|_| self.room().is_none());
        let stepped_out = model::stepped_out(open_room.as_ref(), self.place.exam.as_ref());
        let (exam, back) = match model::back_action(open_role, open_room.is_some(), stepped_out) {
            Some(action) if action.enters_exam => (
                Some(topbar::Action {
                    label: action.label,
                    active: false,
                    on_click: Box::new(cx.listener(|this, _, window, cx| {
                        this.try_leave_settings(LeaveTo::ExamRoom, window, cx);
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
                        this.try_leave_settings(LeaveTo::Thread, window, cx);
                    })),
                }),
            ),
            None => (None, None),
        };
        topbar::draw(
            topbar::TopBar {
                current,
                narrow,
                focus: &self.bar_focus,
                on_home: Box::new(cx.listener(|this, _, window, cx| {
                    this.try_leave_settings(LeaveTo::Home, window, cx);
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

    /// The Settings page: the vault, its agents, the theme, notifications and shortcuts.
    pub(super) fn settings_view(
        &self,
        settings: &Entity<Settings>,
        width: Pixels,
        cx: &mut Context<Self>,
    ) -> Div {
        let p = Palette::get(cx);
        let theme_entity = cx.entity();
        let themes = setup_view::theme_choices(
            self.theme,
            Rc::new(move |choice, window, cx| {
                theme_entity.update(cx, |this, cx| this.set_theme(choice, window, cx))
            }),
            p,
        );
        let notify_entity = cx.entity();
        let notifications = setup_view::notification_choice(
            self.notifications,
            Rc::new(move |on, _, cx| {
                notify_entity.update(cx, |this, cx| this.set_notifications(on, cx))
            }),
            p,
        );
        let shortcuts = setup_view::shortcuts_section(p);
        let scroll = settings.read(cx).scroll();
        let scroll_for_keys = scroll.clone();
        let leave_overlay = settings.read(cx).pending_leave().is_some().then(|| {
            let prompt_focus = settings.read(cx).prompt_focus().clone();
            let stay_settings = settings.clone();
            let stay_backdrop = settings.clone();
            let discard_settings = settings.clone();
            div()
                .id("settings-leave-backdrop")
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .bg(p.scrim)
                .occlude()
                .flex()
                .items_center()
                .justify_center()
                .px(px(24.))
                .on_click(cx.listener(move |this, _, window, cx| {
                    stay_backdrop.update(cx, |s, cx| s.cancel_leave(cx));
                    window.focus(&this.settings_focus, cx);
                    cx.notify();
                }))
                .child(
                    div()
                        .id("settings-leave-card")
                        .track_focus(&prompt_focus)
                        .occlude()
                        .on_click(|_, _, cx| cx.stop_propagation())
                        .on_key_down(|event: &KeyDownEvent, window, cx| {
                            if event.keystroke.modifiers.modified() {
                                return;
                            }
                            match event.keystroke.key.as_str() {
                                "left" | "up" => {
                                    cx.stop_propagation();
                                    window.focus_prev(cx);
                                }
                                "right" | "down" => {
                                    cx.stop_propagation();
                                    window.focus_next(cx);
                                }
                                _ => {}
                            }
                        })
                        .child(setup_view::leave_prompt(
                            Box::new(cx.listener(move |this, _, window, cx| {
                                stay_settings.update(cx, |s, cx| s.cancel_leave(cx));
                                window.focus(&this.settings_focus, cx);
                                cx.notify();
                            })),
                            Box::new(cx.listener(move |this, _, window, cx| {
                                let target =
                                    discard_settings.update(cx, |s, cx| s.confirm_leave(cx));
                                if let Some(to) = target {
                                    this.finish_leave_settings(to, window, cx);
                                }
                            })),
                            p,
                        )),
                )
        });
        v_flex()
            .relative()
            .size_full()
            .on_action(cx.listener(|this, _: &GoHome, window, cx| {
                this.try_leave_settings(LeaveTo::Home, window, cx);
            }))
            .on_key_down(move |event: &KeyDownEvent, _, cx| {
                if setup_view::scroll_by_key(&scroll_for_keys, event) {
                    cx.stop_propagation();
                }
            })
            .bg(p.paper)
            .text_color(p.ink)
            .font_family(SANS)
            .child(self.settings_bar(width < px(NARROW), cx))
            .child(controls::scroll_y(
                "settings-scroll",
                div()
                    .id("settings-page")
                    .track_scroll(&scroll)
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(
                        v_flex()
                            .w_full()
                            .items_center()
                            .px(px(24.))
                            .pt(px(28.))
                            .pb(px(40.))
                            .child(
                                v_flex()
                                    .w_full()
                                    .max_w(px(620.))
                                    .child(settings.clone())
                                    .child(themes)
                                    .child(notifications)
                                    .child(shortcuts),
                            ),
                    ),
            ))
            .children(leave_overlay)
    }

    /// Moves to the next theme, and keeps it.
    pub(super) fn switch_theme(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.set_theme(self.theme.next(), window, cx);
    }

    /// Applies one theme and keeps it, written once.
    fn set_theme(&mut self, choice: Choice, window: &mut Window, cx: &mut Context<Self>) {
        self.theme = choice;
        theme::choose(choice, window, cx);
        cx.notify();
    }

    /// Turns notifications on or off, and keeps the choice.
    fn set_notifications(&mut self, on: bool, cx: &mut Context<Self>) {
        self.notifications = on;
        remember(
            "notifications",
            settings::notifications_word(on).to_string(),
            "the notifications setting",
            cx,
        );
        cx.notify();
    }
}
