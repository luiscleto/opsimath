//! Draws first open and Settings: where the studies live, which agents run the
//! sessions, and, in Settings, the open vault's folder and the theme. What they send to
//! opsi is worked out in setup.rs. This file holds the form's pieces both pages share.

mod agents;
mod first_open;
mod settings;

pub use self::first_open::{Setup, SetupEvent};
pub use self::settings::{
    LeaveTo, Settings, SettingsEvent, leave_prompt, notification_choice, shortcuts_section,
    theme_choices,
};

use gpui_kit::component::h_flex;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::controls;
use crate::setup;
use crate::theme::{Callouts, Palette};
use crate::views::Host;

const FIRST_OPEN_PICKER_ERROR: &str =
    "Could not open the folder picker on this system. Type the folder's path instead.";

const SETTINGS_PICKER_ERROR: &str = "Could not open the folder picker on this system. Start opsimath with the study folder's path from a terminal, such as opsimath ~/path.";

fn field(placeholder: &str, window: &mut Window, cx: &mut App) -> Entity<InputState> {
    let placeholder = placeholder.to_string();
    cx.new(|cx| InputState::new(window, cx).placeholder(placeholder))
}

fn text_field(state: &Entity<InputState>, window: &Window, cx: &App, p: Palette) -> Div {
    let focused = state.read(cx).focus_handle(cx).is_focused(window);
    div()
        .px(px(2.))
        .rounded(px(7.))
        .border_1()
        .border_color(if focused { p.ink2 } else { p.rule2 })
        .when(focused, |el| el.shadow(controls::focus_ring(p.ink2)))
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

/// A problem or warning, set apart from plain instructions.
fn failure(text: &str, dark: bool, p: Palette) -> Div {
    let mark = p.callouts.warning;
    h_flex()
        .mt(px(12.))
        .rounded(px(8.))
        .border_1()
        .border_color(mark.opacity(0.35))
        .bg(mark.opacity(Callouts::tint(dark)))
        .overflow_hidden()
        .child(div().flex_none().w(px(3.)).self_stretch().bg(mark))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .px(px(12.))
                .py(px(9.))
                .text_size(px(13.5))
                .line_height(relative(1.45))
                .text_color(p.ink)
                .child(text.to_string()),
        )
}

/// What the app says about the session host when opsi finds it missing.
fn host_line(host: &Host, dark: bool, p: Palette) -> Option<Div> {
    if host.present {
        return None;
    }
    Some(failure(
        &setup::missing_host_message(host.missing.as_deref()),
        dark,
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
