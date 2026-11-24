//! Draws first open and Settings: where the studies live, which agents run the
//! sessions, and, in Settings, the open vault's folder and the theme. What they send to
//! opsi is worked out in setup.rs. This file holds the form's pieces both pages share.

mod agents;
mod first_open;
mod settings;

pub use self::first_open::{Setup, SetupEvent};
pub use self::settings::{Settings, SettingsEvent, notification_choice, theme_choices};

use gpui_kit::component::input::{Input, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::theme::Palette;
use crate::views::Host;

fn field(placeholder: &str, window: &mut Window, cx: &mut App) -> Entity<InputState> {
    let placeholder = placeholder.to_string();
    cx.new(|cx| InputState::new(window, cx).placeholder(placeholder))
}

fn text_field(state: &Entity<InputState>, p: Palette) -> Div {
    div()
        .px(px(2.))
        .rounded(px(7.))
        .border_1()
        .border_color(p.rule2)
        .bg(p.raised)
        .text_size(px(13.5))
        .text_color(p.ink)
        .child(Input::new(state).appearance(false))
}

fn hint(text: &str, p: Palette) -> Div {
    div()
        .text_size(px(12.5))
        .line_height(relative(1.45))
        .text_color(p.muted)
        .child(text.to_string())
}

fn heading(text: &str, p: Palette) -> Div {
    div()
        .text_size(px(22.))
        .line_height(relative(1.25))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(p.ink)
        .child(text.to_string())
}

fn primary(id: &'static str, label: &str, busy: bool, p: Palette) -> Stateful<Div> {
    div()
        .id(id)
        .flex_none()
        .px(px(16.))
        .py(px(9.))
        .rounded(px(8.))
        .bg(p.ink)
        .text_color(p.paper)
        .text_size(px(14.))
        .line_height(px(16.))
        .font_weight(FontWeight::MEDIUM)
        .when(busy, |el| el.opacity(0.6))
        .when(!busy, |el| el.cursor_pointer())
        .child(label.to_string())
}

/// opsi's words when something failed.
fn failure(text: &str, p: Palette) -> Div {
    div()
        .mt(px(12.))
        .px(px(12.))
        .py(px(9.))
        .rounded(px(8.))
        .border_1()
        .border_color(p.rule2)
        .text_size(px(13.5))
        .line_height(relative(1.45))
        .text_color(p.ink2)
        .child(text.to_string())
}

/// What the app says about the session host when opsi finds it missing.
fn host_line(host: &Host, p: Palette) -> Option<Div> {
    if host.present {
        return None;
    }
    let missing = host.missing.as_deref().unwrap_or("the session host");
    Some(failure(
        &format!(
            "{missing} is not installed. Sessions cannot start until it is; you can still finish setting up."
        ),
        p,
    ))
}

/// The system's folder picker, for one folder.
fn one_folder() -> PathPromptOptions {
    PathPromptOptions {
        files: false,
        directories: true,
        multiple: false,
        prompt: Some("Choose".into()),
    }
}

/// One of a few choices, filled when it is the one chosen.
fn chip(
    id: (&'static str, &'static str),
    label: &'static str,
    on: bool,
    p: Palette,
) -> Stateful<Div> {
    div()
        .id(SharedString::from(format!("{}-{}", id.0, id.1)))
        .px(px(12.))
        .py(px(6.))
        .rounded(px(7.))
        .border_1()
        .border_color(if on { p.ink2 } else { p.rule2 })
        .text_size(px(13.))
        .text_color(p.ink)
        .when(on, |el| el.bg(p.selected))
        .when(!on, |el| el.cursor_pointer().hover(|el| el.bg(p.hover)))
        .child(label)
}
