//! What sits beside a session's prose: callouts, a note, tip or warning in a box of its own
//! colour; and hints, closed until the learner opens one, and open from then until the app
//! closes.

use std::collections::HashSet;

use gpui_kit::base::text::MarkdownExtensions;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::markdown::{Callout, Hint};
use crate::theme::SANS;

use super::Frame;
use super::figures::Figure;
use super::prose::{Voice, prose};

/// `extensions`, with a box for each kind of callout, coloured for the ground under `voice`.
pub fn with_callouts(extensions: MarkdownExtensions, voice: Voice) -> MarkdownExtensions {
    let dark_ground = voice.ink.l > 0.5;
    Callout::MARKERS
        .into_iter()
        .fold(extensions, |extensions, (marker, kind)| {
            let ink = callout_ink(kind, dark_ground);
            extensions.block_surface(marker, move |_, _| {
                div()
                    .px(px(16.))
                    .py(px(12.))
                    .my(px(4.))
                    .rounded(px(8.))
                    .border_1()
                    .border_color(ink.opacity(0.3))
                    .bg(ink.opacity(if dark_ground { 0.12 } else { 0.08 }))
                    .child(
                        div()
                            .mb(px(5.))
                            .font_family(SANS)
                            .text_size(px(12.5))
                            .line_height(px(16.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(ink)
                            .child(kind.title()),
                    )
            })
        })
}

fn callout_ink(kind: Callout, dark_ground: bool) -> Hsla {
    let colour = match (kind, dark_ground) {
        (Callout::Note, false) => 0x2C5C8F,
        (Callout::Note, true) => 0x8FB4E3,
        (Callout::Tip, false) => 0x3D7650,
        (Callout::Tip, true) => 0x8CC29C,
        (Callout::Warning, false) => 0x94590F,
        (Callout::Warning, true) => 0xE2B373,
    };
    rgb(colour).into()
}

/// The hints the learner has opened, by their element's id.
#[derive(Default)]
struct OpenHints(HashSet<SharedString>);

impl Global for OpenHints {}

/// A hint: a row that opens it, and once open, its words in `voice` under its title. `look`
/// gives the rule, label and fill of the figures beside it.
pub fn hint(id: &str, hint: &Hint, voice: Voice, look: Figure, frame: &Frame) -> AnyElement {
    HintBox {
        id: SharedString::from(id.to_string()),
        hint: hint.clone(),
        voice,
        look,
        frame: frame.clone(),
    }
    .into_any_element()
}

#[derive(IntoElement)]
struct HintBox {
    id: SharedString,
    hint: Hint,
    voice: Voice,
    look: Figure,
    frame: Frame,
}

impl RenderOnce for HintBox {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let open = cx
            .try_global::<OpenHints>()
            .is_some_and(|hints| hints.0.contains(&self.id));
        let focus = window
            .use_keyed_state(
                SharedString::from(format!("{}-focus", self.id)),
                cx,
                |_, cx| cx.focus_handle().tab_stop(true),
            )
            .read(cx)
            .clone();
        let look = self.look;
        let ring = self.frame.palette.accent;
        let key = self.id.clone();
        let on_key = self.id.clone();
        // Once open it stays a button, so the keyboard's focus stays where it was and a
        // screen reader can still hear that it is open.
        let head = div()
            .id(SharedString::from(format!("{}-head", self.id)))
            .role(Role::Button)
            .aria_label(self.hint.title())
            .aria_expanded(open)
            .track_focus(&focus)
            .rounded(px(7.))
            .font_family(SANS)
            .focus_visible(move |el| {
                el.shadow(vec![BoxShadow {
                    color: ring,
                    offset: point(px(0.), px(0.)),
                    blur_radius: px(0.),
                    spread_radius: px(2.),
                    inset: false,
                }])
            });
        let head = if open {
            head.mb(px(4.))
                .text_size(px(12.5))
                .line_height(px(16.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(look.label)
                .child(self.hint.title())
        } else {
            head.w_full()
                .px(px(14.))
                .py(px(10.))
                .border_1()
                .border_color(look.rule)
                .text_size(px(14.))
                .line_height(px(18.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(look.label)
                .cursor_pointer()
                .hover(move |el| el.bg(look.code))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(move |_, window, cx| open_hint(key.clone(), window, cx))
                .on_key_down(move |event, window, cx| {
                    if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                        cx.stop_propagation();
                        open_hint(on_key.clone(), window, cx);
                    }
                })
                .child(
                    h_flex()
                        .gap(px(9.))
                        .child(div().text_color(look.label).child("+"))
                        .child(self.hint.opener()),
                )
        };
        v_flex()
            .w_full()
            .my(px(10.))
            .when(open, |el| {
                el.px(px(16.))
                    .py(px(12.))
                    .rounded(px(8.))
                    .border_1()
                    .border_color(look.rule)
            })
            .child(head)
            .when(open, |el| {
                el.child(prose(
                    &format!("{}-body", self.id),
                    self.hint.text.clone(),
                    self.voice,
                    &self.frame,
                ))
            })
    }
}

fn open_hint(id: SharedString, window: &mut Window, cx: &mut App) {
    cx.default_global::<OpenHints>().0.insert(id);
    window.refresh();
}
