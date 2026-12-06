//! The Settings page, and the theme and notifications the app keeps between runs.

use std::rc::Rc;

use gpui_kit::base::FocusTrapElement as _;
use gpui_kit::component::v_flex;
use gpui_kit::*;

use crate::controls;
use crate::model::Event;
use crate::settings;
use crate::setup_view::{self, LeaveTo, Settings, SettingsEvent};
use crate::theme::{self, Choice, Palette, SANS};
use crate::topbar;

use super::layout::NARROW;
use super::{OpenVault, Workspace, remember};

impl Workspace {
    /// Whether Settings is open with unsaved edits to the agents form.
    pub(super) fn settings_has_unsaved_changes(&self, cx: &App) -> bool {
        self.settings
            .as_ref()
            .is_some_and(|s| s.read(cx).has_unsaved_changes(cx))
    }

    /// Whether the "Leave without saving?" confirmation over Settings is open.
    pub(super) fn settings_leave_open(&self, cx: &App) -> bool {
        self.settings
            .as_ref()
            .is_some_and(|s| s.read(cx).pending_leave().is_some())
    }

    /// Blocks closing the window when Settings has unsaved edits, asking the learner first.
    pub fn should_close_window(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.settings_has_unsaved_changes(cx) {
            self.try_leave_settings(LeaveTo::CloseWindow, window, cx);
            false
        } else {
            true
        }
    }

    /// Dismisses "Leave without saving?" and puts focus back in Settings.
    pub(super) fn cancel_settings_leave(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(settings) = self.settings.clone() else {
            return;
        };
        let before = settings.update(cx, |s, cx| s.cancel_leave(cx));
        match before {
            Some(handle) => controls::focus_for_input(&handle, window, cx),
            None => {
                controls::clear_app_focus(cx);
                window.focus(&self.settings_focus, cx);
            }
        }
        cx.notify();
    }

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
        cx.subscribe(
            &settings,
            |this, _, event: &SettingsEvent, cx| match event {
                SettingsEvent::OpenAnother(dir, vault) => {
                    this.settings = None;
                    this.settings_before = None;
                    cx.emit(OpenVault(dir.clone(), *vault));
                }
            },
        )
        .detach();
        let first_focus = settings.read(cx).first_focus().clone();
        self.settings = Some(settings);
        self.clear_subjects_state();
        self.day_open = false;
        self.viewing = None;
        if self.lab_sheet_covers(window) {
            self.drawer_run = None;
        }
        if self.reading_covers(window) {
            self.home_reading.open = None;
        }
        self.go(Event::Settings, cx);
        controls::focus_layer(Some(&first_focus), &self.settings_focus, window, cx);
    }

    /// Closes Settings and returns focus to where the learner came from, asking first
    /// when agent changes are unsaved.
    pub(super) fn close_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(settings) = self.settings.clone() else {
            return;
        };
        if settings.read(cx).pending_leave().is_some() {
            self.cancel_settings_leave(window, cx);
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
    pub(super) fn try_leave_settings(
        &mut self,
        to: LeaveTo,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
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
            LeaveTo::Home => {
                if self.room().is_some() {
                    self.notices.sent = None;
                    self.room_blocked_auto = None;
                    self.go(Event::StepOut, cx);
                }
                self.go_home(cx);
            }
            LeaveTo::Thread => {
                self.leave_home();
                self.rebuild(cx);
                self.land_at(crate::model::Landing::End, cx);
                self.focus_reply_box(window, cx);
            }
            LeaveTo::ExamRoom => {
                self.notices.sent = None;
                self.leave_home();
                self.go(Event::EnterRoom, cx);
            }
            LeaveTo::AskDean => {
                self.settings = None;
                self.settings_before = None;
                self.clear_subjects_state();
                self.day_open = false;
                self.viewing = None;
                self.home_reading.open = None;
                self.home_reading.focus_before = None;
                if self.lab_sheet_covers(window) {
                    self.drawer_run = None;
                }
                if self.home == Some(true) {
                    self.dean_box
                        .update(cx, |state, cx| state.focus(window, cx));
                    cx.notify();
                } else {
                    self.ask_the_dean(false, window, cx);
                }
            }
            LeaveTo::AnotherFolder(dir) => {
                if let Some(settings) = self.settings.clone() {
                    settings.update(cx, |s, cx| s.ready_and_open_folder(dir, window, cx));
                }
            }
            LeaveTo::CloseWindow => {
                self.settings = None;
                self.settings_before = None;
                window.remove_window();
            }
        }
    }

    /// The Settings page: the study folder, its agents, the theme, notifications and shortcuts.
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
        let leave_overlay = settings.read(cx).pending_leave().is_some().then(|| {
            let prompt_trap_focus = settings.read(cx).prompt_trap_focus().clone();
            let stay_focus = settings.read(cx).stay_focus().clone();
            let discard_focus = settings.read(cx).discard_focus().clone();
            let stay_for_keys = stay_focus.clone();
            let discard_for_keys = discard_focus.clone();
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
                .on_click(cx.listener(|this, _, window, cx| {
                    this.cancel_settings_leave(window, cx);
                }))
                .child(
                    div()
                        .id("settings-leave-card")
                        .occlude()
                        .on_click(|_, _, cx| cx.stop_propagation())
                        .on_key_down(move |event: &KeyDownEvent, window, cx| {
                            if event.keystroke.modifiers.modified() {
                                return;
                            }
                            match event.keystroke.key.as_str() {
                                "left" | "up" => {
                                    cx.stop_propagation();
                                    let target = if stay_for_keys.is_focused(window) {
                                        &discard_for_keys
                                    } else {
                                        &stay_for_keys
                                    };
                                    controls::give_focus(target, window, cx);
                                }
                                "right" | "down" => {
                                    cx.stop_propagation();
                                    let target = if discard_for_keys.is_focused(window) {
                                        &stay_for_keys
                                    } else {
                                        &discard_for_keys
                                    };
                                    controls::give_focus(target, window, cx);
                                }
                                _ => {}
                            }
                        })
                        .child(setup_view::leave_prompt(
                            &discard_focus,
                            &stay_focus,
                            Box::new(cx.listener(|this, _, window, cx| {
                                this.cancel_settings_leave(window, cx);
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
                .focus_trap("settings-leave-trap", &prompt_trap_focus)
        });
        v_flex()
            .relative()
            .size_full()
            .bg(p.paper)
            .text_color(p.ink)
            .font_family(SANS)
            .child(self.page_bar(topbar::Current::Settings, width < px(NARROW), cx))
            .child(controls::scroll_y(
                scroll,
                div()
                    .id("settings-page")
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
