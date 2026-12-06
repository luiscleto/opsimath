//! What sits beside a session's prose: callouts, a note, tip or warning in a box of its own
//! colour; and hints, closed until the learner opens one, and toggled open or closed in
//! place.

use std::collections::HashSet;

use gpui_kit::base::text::MarkdownExtensions;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::controls;
use crate::markdown::{Callout, Hint};
use crate::theme::{Callouts, Palette, SANS};

use super::Frame;
use super::figures::Figure;
use super::prose::{Voice, prose};

/// `extensions`, with a box for each kind of callout, coloured for a light or dark ground.
pub fn with_callouts(extensions: MarkdownExtensions, dark_ground: bool) -> MarkdownExtensions {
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
                    .bg(ink.opacity(Callouts::tint(dark_ground)))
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
    let callouts = Palette::for_ground(dark_ground).callouts;
    match kind {
        Callout::Note => callouts.note,
        Callout::Tip => callouts.tip,
        Callout::Warning => callouts.warning,
    }
}

/// The hints the learner has opened, by their element's id and their words. Ids repeat
/// across vaults and labs, and the words tell those hints apart.
#[derive(Default)]
struct OpenHints(HashSet<(SharedString, String)>);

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
            .is_some_and(|hints| hints.0.contains(&(self.id.clone(), self.hint.text.clone())));
        let focus = window
            .use_keyed_state(
                SharedString::from(format!("{}-focus", self.id)),
                cx,
                |_, cx| controls::tab_handle(cx),
            )
            .read(cx)
            .clone();
        let look = self.look;
        let ring = if look.ink.l > 0.5 && !self.frame.dark {
            self.frame.palette.room.accent
        } else {
            self.frame.palette.accent
        };
        let key = (self.id.clone(), self.hint.text.clone());
        let mark =
            |glyph: &'static str| div().w(px(10.)).flex_none().text_size(px(11.)).child(glyph);
        let head = div()
            .id(SharedString::from(format!("{}-head", self.id)))
            .role(Role::Button)
            .aria_label(self.hint.title())
            .aria_expanded(open)
            .rounded(px(7.))
            .font_family(SANS)
            .cursor_pointer();
        let head = if open {
            head.w_full()
                .mb(px(4.))
                .px(px(6.))
                .py(px(4.))
                .ml(px(-6.))
                .text_size(px(12.5))
                .line_height(px(16.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(look.label)
                .hover(move |el| el.bg(look.code).text_color(look.ink))
                .child(
                    h_flex()
                        .gap(px(8.))
                        .items_center()
                        .child(mark("▾"))
                        .child(self.hint.title()),
                )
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
                .hover(move |el| el.bg(look.code).text_color(look.ink))
                .child(
                    h_flex()
                        .gap(px(9.))
                        .items_center()
                        .child(mark("▸"))
                        .child(self.hint.opener()),
                )
        };
        let head = controls::focusable(head, false, ring)
            .track_focus(&focus)
            .on_click(move |_, window, cx| toggle_hint(key.clone(), window, cx));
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

fn toggle_set<T: Eq + std::hash::Hash>(open: &mut HashSet<T>, key: T) -> bool {
    if open.remove(&key) {
        false
    } else {
        open.insert(key);
        true
    }
}

fn toggle_hint(key: (SharedString, String), window: &mut Window, cx: &mut App) {
    toggle_set(&mut cx.default_global::<OpenHints>().0, key);
    window.refresh();
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::toggle_set;

    #[test]
    fn a_hint_opens_and_closes_again() {
        let mut open = HashSet::new();
        assert!(toggle_set(&mut open, ("h1", "body")));
        assert!(open.contains(&("h1", "body")));
        assert!(!toggle_set(&mut open, ("h1", "body")));
        assert!(!open.contains(&("h1", "body")));
        assert!(toggle_set(&mut open, ("h1", "body")));
    }
}
