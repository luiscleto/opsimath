//! The Settings page, and the theme and notifications the app keeps between runs.

use std::rc::Rc;

use gpui_kit::component::v_flex;
use gpui_kit::*;

use crate::model::Event;
use crate::settings;
use crate::setup_view::{self, Settings, SettingsEvent};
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
        self.settings_focus_before = self
            .overlay_focus_before
            .take()
            .or_else(|| window.focused(cx));
        let opsi = self.opsi.clone();
        let settings = cx.new(|cx| Settings::new(opsi, window, cx));
        cx.subscribe(&settings, |_, _, event: &SettingsEvent, cx| match event {
            SettingsEvent::OpenAnother(dir, vault) => cx.emit(OpenVault(dir.clone(), *vault)),
        })
        .detach();
        self.settings = Some(settings);
        self.subjects = None;
        self.day_open = false;
        self.viewing = None;
        self.home_reading.open = None;
        self.go(Event::Settings, cx);
        window.focus(&self.settings_focus, cx);
    }

    /// Closes Settings and returns focus to where the learner came from.
    pub(super) fn close_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings.take().is_some() {
            let before = self.settings_focus_before.take();
            self.restore_focus(before, window, cx);
            cx.notify();
        }
    }

    /// The Settings page: the vault, its agents, the theme and notifications.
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
        v_flex()
            .relative()
            .size_full()
            .track_focus(&self.settings_focus)
            .bg(p.paper)
            .text_color(p.ink)
            .font_family(SANS)
            .child(self.page_bar(topbar::Current::Settings, width < px(NARROW), cx))
            .child(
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
                                    .child(notifications),
                            ),
                    ),
            )
            .children(self.overlay_subjects(cx))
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
