//! The Settings page, and the theme and notifications the app keeps between runs.

use std::rc::Rc;

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::*;

use crate::settings;
use crate::setup_view::{self, Settings, SettingsEvent};
use crate::theme::{self, Choice, Palette, SANS};
use crate::thread;

use super::{OpenVault, Workspace};

impl Workspace {
    /// Opens Settings in place of the home page, with its own reads of opsi.
    pub(super) fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let opsi = self.opsi.clone();
        let settings = cx.new(|cx| Settings::new(opsi, window, cx));
        cx.subscribe(&settings, |_, _, event: &SettingsEvent, cx| match event {
            SettingsEvent::OpenAnother(dir, vault) => cx.emit(OpenVault(dir.clone(), *vault)),
        })
        .detach();
        self.settings = Some(settings);
        self.subjects = None;
        cx.notify();
    }

    /// The Settings page: the vault, its agents, the theme and notifications.
    pub(super) fn settings_view(&self, settings: &Entity<Settings>, cx: &mut Context<Self>) -> Div {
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
            .size_full()
            .bg(p.paper)
            .text_color(p.ink)
            .font_family(SANS)
            .child(
                h_flex()
                    .h(px(46.))
                    .flex_none()
                    .px(px(16.))
                    .gap(px(10.))
                    .items_center()
                    .border_b_1()
                    .border_color(p.rule)
                    .child(
                        thread::quiet_button("settings-home", "Home", p)
                            .on_click(cx.listener(|this, _, _, cx| this.go_home(cx))),
                    )
                    .child(
                        div()
                            .text_size(px(13.5))
                            .font_weight(FontWeight::MEDIUM)
                            .child("Settings"),
                    ),
            )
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

/// Writes a setting for the next run, away from the window. `what` names it in the
/// message that says it will not be remembered.
pub(super) fn remember(name: &'static str, value: String, what: &'static str, cx: &App) {
    // Taken now, so a later choice's write wins over this one if they cross.
    let ticket = settings::ticket(name);
    cx.background_executor()
        .spawn(async move {
            if let Err(error) = settings::write(name, &value, ticket) {
                eprintln!("{what} will not be remembered: {error:#}");
            }
        })
        .detach();
}
