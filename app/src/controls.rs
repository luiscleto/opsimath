//! Shared interactive controls: quiet and filled buttons, links in text, icon buttons,
//! and choices in a group (chips and radio rows). Every enabled control is a Tab stop in
//! paint order, activates on Enter and Space through `on_click`, and shows the same 2 px
//! accent focus ring on keyboard or programmatic focus, never on a pointer press.

use gpui_kit::component::h_flex;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::theme::Palette;

/// The app's single focus ring: 2 px solid in `accent`, inset so transparent controls
/// (tabs, links, icon buttons, radio rows) draw a crisp ring instead of a solid fill.
pub fn focus_ring(accent: Hsla) -> Vec<BoxShadow> {
    vec![BoxShadow {
        color: accent,
        offset: point(px(0.), px(0.)),
        blur_radius: px(0.),
        spread_radius: px(2.),
        inset: true,
    }]
}

/// A `FocusHandle` that participates in Tab order, for callers that track a control's
/// focus explicitly across renders.
pub fn tab_handle(cx: &mut App) -> FocusHandle {
    cx.focus_handle().tab_stop(true)
}

/// Makes `el` a Tab stop in paint order with the 2 px `accent` focus ring. Focus shows
/// when moved by the keyboard or given by the app, never from a pointer press. A disabled
/// control takes no focus.
pub fn focusable(el: Stateful<Div>, disabled: bool, accent: Hsla) -> Stateful<Div> {
    if disabled {
        return el;
    }
    el.tab_index(0)
        .focus(move |style| style.shadow(focus_ring(accent)))
        .on_any_mouse_down(|_, window, _| window.prevent_default())
}

/// Names `shortcut` in `el`'s tooltip and accessibility metadata.
pub fn with_shortcut(el: Stateful<Div>, label: &str, shortcut: &str) -> Stateful<Div> {
    let tip = SharedString::from(format!("{label} ({shortcut})"));
    el.aria_keyshortcuts(shortcut.to_string())
        .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
}

/// Attaches a plain text tooltip to `el`.
#[allow(dead_code)]
pub fn tooltip(el: Stateful<Div>, text: impl Into<SharedString>) -> Stateful<Div> {
    let text = text.into();
    el.tooltip(move |window, cx| Tooltip::new(text.clone()).build(window, cx))
}

/// A plain bordered button, such as "Appeal this result" or "Close".
pub fn quiet_button(id: impl Into<ElementId>, label: &str, p: Palette) -> Stateful<Div> {
    quiet_button_state(id, label, false, false, p)
}

/// A plain bordered button with `active` (pressed/open) and `disabled` states.
pub fn quiet_button_state(
    id: impl Into<ElementId>,
    label: &str,
    active: bool,
    disabled: bool,
    p: Palette,
) -> Stateful<Div> {
    let el = div()
        .id(id)
        .role(Role::Button)
        .flex_none()
        .px(px(12.))
        .py(px(8.))
        .rounded(px(7.))
        .border_1()
        .text_size(px(13.))
        .line_height(px(13.))
        .font_weight(FontWeight::MEDIUM)
        .map(|el| {
            if disabled {
                el.border_color(p.rule)
                    .bg(p.sunk)
                    .text_color(p.muted)
                    .opacity(0.65)
            } else {
                el.border_color(p.rule2)
                    .bg(if active { p.selected } else { p.raised })
                    .text_color(p.ink)
                    .cursor_pointer()
                    .hover(|el| el.bg(p.hover))
                    .active(|el| el.bg(p.selected))
            }
        })
        .child(label.to_string());
    focusable(el, disabled, p.accent)
}

/// A filled primary button, used for the one action that stands out in a bar or card.
pub fn primary_button(
    id: impl Into<ElementId>,
    label: &str,
    disabled: bool,
    p: Palette,
) -> Stateful<Div> {
    let el = div()
        .id(id)
        .role(Role::Button)
        .flex_none()
        .px(px(12.))
        .py(px(8.))
        .rounded(px(7.))
        .border_1()
        .text_size(px(13.))
        .line_height(px(13.))
        .font_weight(FontWeight::MEDIUM)
        .map(|el| {
            if disabled {
                el.border_color(p.rule)
                    .bg(p.sunk)
                    .text_color(p.muted)
                    .opacity(0.65)
            } else {
                el.border_color(p.ink)
                    .bg(p.ink)
                    .text_color(p.paper)
                    .cursor_pointer()
                    .hover(|el| el.opacity(0.88))
                    .active(|el| el.opacity(0.76))
            }
        })
        .child(label.to_string());
    focusable(el, disabled, p.accent)
}

/// A quiet link in text, underlined so it reads as clickable.
#[allow(dead_code)]
pub fn text_link(
    id: impl Into<ElementId>,
    label: &str,
    disabled: bool,
    p: Palette,
) -> Stateful<Div> {
    let el = div()
        .id(id)
        .role(Role::Link)
        .px(px(4.))
        .py(px(2.))
        .rounded(px(5.))
        .text_size(px(13.))
        .line_height(px(16.))
        .map(|el| {
            if disabled {
                el.text_color(p.muted).opacity(0.65)
            } else {
                el.text_color(p.ink2)
                    .underline()
                    .cursor_pointer()
                    .hover(|el| el.text_color(p.ink).bg(p.hover))
                    .active(|el| el.bg(p.selected))
            }
        })
        .child(label.to_string());
    focusable(el, disabled, p.accent)
}

/// An external link whose `↗` arrow sits in its own unshrinking slot so truncating a long
/// title never hides it.
pub fn external_link(
    id: impl Into<ElementId>,
    label: &str,
    disabled: bool,
    p: Palette,
) -> Stateful<Div> {
    let el = h_flex()
        .id(id)
        .role(Role::Link)
        .min_w_0()
        .items_center()
        .gap(px(4.))
        .px(px(7.))
        .py(px(6.))
        .rounded(px(6.))
        .text_size(px(13.))
        .line_height(px(15.))
        .font_weight(FontWeight::MEDIUM)
        .map(|el| {
            if disabled {
                el.text_color(p.muted).opacity(0.65)
            } else {
                el.text_color(p.ink2)
                    .cursor_pointer()
                    .hover(|el| el.bg(p.hover).text_color(p.ink).underline())
                    .active(|el| el.bg(p.selected))
            }
        })
        .child(div().min_w_0().truncate().child(label.to_string()))
        .child(div().flex_none().child("↗"));
    focusable(el, disabled, p.accent)
}

/// A compact square button holding a short symbol or glyph, named by `label` in its
/// tooltip and for assistive technology.
#[allow(dead_code)]
pub fn icon_button(
    id: impl Into<ElementId>,
    icon: &str,
    label: &str,
    disabled: bool,
    p: Palette,
) -> Stateful<Div> {
    let tip = SharedString::from(label.to_string());
    let el = div()
        .id(id)
        .role(Role::Button)
        .aria_label(label.to_string())
        .flex_none()
        .size(px(28.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(6.))
        .text_size(px(14.))
        .line_height(px(14.))
        .map(|el| {
            if disabled {
                el.text_color(p.faint).opacity(0.65)
            } else {
                el.text_color(p.muted)
                    .cursor_pointer()
                    .hover(|el| el.bg(p.hover).text_color(p.ink))
                    .active(|el| el.bg(p.selected))
                    .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
            }
        })
        .child(icon.to_string());
    focusable(el, disabled, p.accent)
}

/// One choice in a horizontal group of chips (such as today's minutes or theme choice).
#[allow(dead_code)]
pub fn choice_chip(
    id: impl Into<ElementId>,
    label: &str,
    selected: bool,
    disabled: bool,
    p: Palette,
) -> Stateful<Div> {
    let el = div()
        .id(id)
        .role(Role::RadioButton)
        .aria_selected(selected)
        .flex_none()
        .px(px(12.))
        .py(px(6.))
        .rounded(px(7.))
        .border_1()
        .text_size(px(13.))
        .line_height(px(16.))
        .map(|el| {
            if disabled {
                el.border_color(p.rule)
                    .bg(p.sunk)
                    .text_color(p.muted)
                    .opacity(0.65)
            } else if selected {
                el.border_color(p.ink2)
                    .bg(p.selected)
                    .text_color(p.ink)
                    .font_weight(FontWeight::MEDIUM)
                    .cursor_pointer()
            } else {
                el.border_color(p.rule2)
                    .bg(p.raised)
                    .text_color(p.ink)
                    .cursor_pointer()
                    .hover(|el| el.bg(p.hover))
                    .active(|el| el.bg(p.selected))
            }
        })
        .child(label.to_string());
    focusable(el, disabled, p.accent)
}

/// One choice in a vertical group of radio rows (such as an agent or a hold length).
#[allow(dead_code)]
pub fn radio_row(
    id: impl Into<ElementId>,
    label: &str,
    detail: Option<&str>,
    note: Option<&str>,
    selected: bool,
    disabled: bool,
    p: Palette,
) -> Stateful<Div> {
    let secondary = if selected { p.ink2 } else { p.muted };
    let el = h_flex()
        .id(id)
        .role(Role::RadioButton)
        .aria_selected(selected)
        .gap(px(10.))
        .items_center()
        .px(px(10.))
        .py(px(7.))
        .rounded(px(8.))
        .map(|el| {
            if disabled {
                el.opacity(0.75)
            } else if selected {
                el.bg(p.selected).cursor_pointer()
            } else {
                el.cursor_pointer()
                    .hover(|el| el.bg(p.hover))
                    .active(|el| el.bg(p.selected))
            }
        })
        .child(
            div()
                .flex_none()
                .size(px(14.))
                .rounded_full()
                .border_1()
                .border_color(if disabled { p.rule2 } else { p.ink2 })
                .flex()
                .items_center()
                .justify_center()
                .when(selected, |el| {
                    el.child(div().size(px(6.)).rounded_full().bg(p.ink))
                }),
        )
        .child(
            div()
                .min_w_0()
                .text_size(px(14.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(if disabled { p.muted } else { p.ink })
                .child(label.to_string()),
        )
        .when_some(detail, |el, detail| {
            el.child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_size(px(12.5))
                    .text_color(secondary)
                    .child(detail.to_string()),
            )
        })
        .child(div().flex_1())
        .when_some(note, |el, note| {
            el.child(
                div()
                    .flex_none()
                    .text_size(px(12.5))
                    .text_color(secondary)
                    .child(note.to_string()),
            )
        });
    focusable(el, disabled, p.accent)
}
