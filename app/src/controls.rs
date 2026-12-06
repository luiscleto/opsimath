//! Shared interactive controls: quiet and filled buttons, links in text, and choices in
//! a group (chips and radio rows). Every enabled control is a Tab stop in paint order,
//! activates on Enter and Space through `on_click`, scrolls into view when focused by Tab,
//! and shows a 2 px accent focus ring on keyboard or app-given focus (never on a pointer
//! press).
//!
//! Never chain `.track_focus(&handle)` by hand onto a control returned by this module:
//! GPUI ignores `.tab_index` / disabled gating once `tracked_focus_handle` is set. Use
//! [`with_focus`] or [`focusable_roving`] instead.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gpui_kit::component::h_flex;
use gpui_kit::component::input::{MovePageDown, MovePageUp, TextareaState};
use gpui_kit::component::scroll::{Scrollbar, ScrollbarMode};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::model;
use crate::theme::{Ground, Palette, Room};

/// A click handler keyed by a string identifier (chapter key, subject, link, session id).
pub type OnKey = Rc<dyn Fn(&str, &mut Window, &mut App) + 'static>;

/// The small triangle that marks a disclosure row as open or closed.
pub fn disclosure_mark(open: bool) -> Div {
    div()
        .flex_none()
        .w(px(12.))
        .text_size(px(12.))
        .child(if open { "▾" } else { "▸" })
}

/// The handle most recently given focus programmatically by the app, cleared on any
/// pointer press so the focus ring shows for keyboard or app-given focus only.
#[derive(Default)]
struct AppGivenFocus(Option<FocusHandle>);

impl Global for AppGivenFocus {}

thread_local! {
    static TAB_SCROLL: RefCell<TabScroll> = RefCell::new(TabScroll::default());
    static APP_RING_TARGET: RefCell<Option<GlobalElementId>> = const { RefCell::new(None) };
}

#[derive(Default)]
struct TabScroll {
    last_focused: Option<FocusHandle>,
    pending: bool,
}

/// Focuses `handle` programmatically and marks it so its focus ring shows even when no
/// key has been pressed yet.
pub fn give_focus(handle: &FocusHandle, window: &mut Window, cx: &mut App) {
    cx.default_global::<AppGivenFocus>().0 = Some(handle.clone());
    window.focus(handle, cx);
}

/// Focuses `handle`, showing its focus ring only when the learner used the keyboard.
pub fn focus_for_input(handle: &FocusHandle, window: &mut Window, cx: &mut App) {
    if window.last_input_was_keyboard() {
        give_focus(handle, window, cx);
    } else {
        clear_app_focus(cx);
        window.focus(handle, cx);
    }
}

/// Moves focus into a newly opened layer: onto its first control with a ring when opened
/// by keyboard, or onto its focus trap with no ring when opened by pointer.
pub fn focus_layer(
    first: Option<&FocusHandle>,
    trap: &FocusHandle,
    window: &mut Window,
    cx: &mut App,
) {
    if window.last_input_was_keyboard() {
        give_focus(first.unwrap_or(trap), window, cx);
    } else {
        clear_app_focus(cx);
        window.focus(trap, cx);
    }
}

/// Clears any remembered app-given focus ring, called on pointer presses at the window
/// root.
pub fn clear_app_focus(cx: &mut App) {
    if cx.has_global::<AppGivenFocus>() {
        cx.global_mut::<AppGivenFocus>().0 = None;
    }
}

/// Resets per-frame focus ring tracking at the start of each frame.
pub fn begin_frame() {
    APP_RING_TARGET.with(|target| *target.borrow_mut() = None);
}

/// The app's inset focus ring: 2 px solid in `accent`, for transparent or bordered
/// controls.
pub fn focus_ring(accent: Hsla) -> Vec<BoxShadow> {
    vec![BoxShadow {
        color: accent,
        offset: point(px(0.), px(0.)),
        blur_radius: px(0.),
        spread_radius: px(2.),
        inset: true,
    }]
}

/// The app's outset focus ring: a 2 px gap in `gap` separating a filled button from a
/// 2 px solid ring in `accent`.
pub fn outer_focus_ring(accent: Hsla, gap: Hsla) -> Vec<BoxShadow> {
    vec![
        BoxShadow {
            color: accent,
            offset: point(px(0.), px(0.)),
            blur_radius: px(0.),
            spread_radius: px(4.),
            inset: false,
        },
        BoxShadow {
            color: gap,
            offset: point(px(0.), px(0.)),
            blur_radius: px(0.),
            spread_radius: px(2.),
            inset: false,
        },
    ]
}

/// A `FocusHandle` that participates in Tab order. Attach it to a control with
/// [`with_focus`] or [`focusable_roving`] — never chain `.track_focus` by hand.
pub fn tab_handle(cx: &mut App) -> FocusHandle {
    cx.focus_handle().tab_stop(true)
}

/// Makes `el` a Tab stop in paint order with the 2 px inset `accent` focus ring, shown on
/// keyboard or app-given focus and never on a pointer press. A disabled control takes no
/// focus and stops left presses from reaching a row beneath it.
///
/// Do not chain `.track_focus` onto the returned element; use [`with_focus`] or
/// [`focusable_roving`] instead.
pub fn focusable(el: Stateful<Div>, disabled: bool, accent: Hsla) -> Stateful<Div> {
    focusable_inner(el, disabled, accent, None, px(7.))
}

/// Makes a scrollable or keyboard-operated region (such as lab output, a lesson pane or
/// the hold calendar grid) a Tab stop with the shared inset focus ring and Tab autoscroll.
pub fn focusable_region(
    mut el: Stateful<Div>,
    handle: &FocusHandle,
    disabled: bool,
    accent: Hsla,
    radius: Pixels,
) -> Stateful<Div> {
    if disabled {
        return el;
    }
    if el.style().position.is_none() {
        el.style().position = Some(Position::Relative);
    }
    let handle = handle.clone().tab_stop(true);
    el.track_focus(&handle)
        .focus_visible(move |style| style.shadow(focus_ring(accent)))
        .child(FocusReveal {
            parent: Some(handle),
            accent,
            outer_gap: None,
            radius,
        })
}

/// Attaches a persistent `handle` to a control returned by this module while keeping it a
/// Tab stop when enabled and out of the Tab order when disabled. Never chain
/// `.track_focus` by hand on a control.
pub fn with_focus(el: Stateful<Div>, handle: &FocusHandle, disabled: bool) -> Stateful<Div> {
    if disabled {
        return el;
    }
    let handle = handle.clone().tab_stop(true);
    el.track_focus(&handle)
}

/// Like [`focusable`], tracking a persistent `handle` and controlling whether it is a Tab
/// stop. Used for roving-focus groups (tabs, lesson lists) where Tab enters and leaves the
/// group on the active item and arrow keys move within it.
pub fn focusable_roving(
    mut el: Stateful<Div>,
    handle: &FocusHandle,
    tab_stop: bool,
    accent: Hsla,
) -> Stateful<Div> {
    if el.style().position.is_none() {
        el.style().position = Some(Position::Relative);
    }
    let handle = handle.clone().tab_stop(tab_stop);
    el.track_focus(&handle)
        .focus_visible(move |style| style.shadow(focus_ring(accent)))
        .child(FocusReveal {
            parent: Some(handle),
            accent,
            outer_gap: None,
            radius: px(7.),
        })
}

fn focusable_inner(
    mut el: Stateful<Div>,
    disabled: bool,
    accent: Hsla,
    outer_gap: Option<Hsla>,
    radius: Pixels,
) -> Stateful<Div> {
    if disabled {
        return el
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_up(MouseButton::Left, |_, _, cx| cx.stop_propagation());
    }
    if el.style().position.is_none() {
        el.style().position = Some(Position::Relative);
    }
    el.tab_index(0)
        .focus_visible(move |style| {
            style.shadow(match outer_gap {
                Some(gap) => outer_focus_ring(accent, gap),
                None => focus_ring(accent),
            })
        })
        .child(FocusReveal {
            parent: None,
            accent,
            outer_gap,
            radius,
        })
}

/// Shared border and focus treatment for all text input boxes: a 2 px crisp focused edge
/// (with zero layout shift) and a subtle outer halo.
pub fn input_frame(el: Div, focused: bool, border: Hsla, focus_border: Hsla, halo: Hsla) -> Div {
    el.border_1()
        .border_color(if focused { focus_border } else { border })
        .when(focused, |el| {
            el.shadow(vec![
                BoxShadow {
                    color: focus_border,
                    offset: point(px(0.), px(0.)),
                    blur_radius: px(0.),
                    spread_radius: px(1.),
                    inset: true,
                },
                BoxShadow {
                    color: halo,
                    offset: point(px(0.), px(0.)),
                    blur_radius: px(0.),
                    spread_radius: px(3.),
                    inset: false,
                },
            ])
        })
}

/// Names `shortcut` in `el`'s tooltip and accessibility metadata.
pub fn with_shortcut(el: Stateful<Div>, label: &str, shortcut: &str) -> Stateful<Div> {
    let tip = SharedString::from(format!("{label} ({shortcut})"));
    el.aria_keyshortcuts(shortcut.to_string())
        .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
}

/// Attaches a plain text tooltip to `el`.
pub fn tooltip(el: Stateful<Div>, text: impl Into<SharedString>) -> Stateful<Div> {
    let text = text.into();
    el.tooltip(move |window, cx| Tooltip::new(text.clone()).build(window, cx))
}

/// Wraps `content` in a vertically scrollable container tracked by `handle` with a
/// persistent scrollbar, scrolling keyboard-focused controls and [`reveal_in_scroll`]
/// targets into view.
pub fn scroll_y(
    id: impl Into<SharedString>,
    handle: ScrollHandle,
    content: impl IntoElement,
) -> ScrollY {
    ScrollY {
        id: id.into(),
        handle,
        content: content.into_any_element(),
        on: Ground::Page,
        suppress_autoscroll: None,
    }
}

/// Wraps a horizontally scrollable container tracked by `handle` so any control inside it
/// that takes focus by keyboard or requests [`reveal_in_scroll`] scrolls into view.
pub fn scroll_x(handle: ScrollHandle, content: Stateful<Div>) -> ScrollX {
    ScrollX { handle, content }
}

/// Requests that the enclosing [`scroll_y`] or [`scroll_x`] container scroll this element
/// into view when `pending` is true, clearing `pending` in `prepaint`.
pub fn reveal_in_scroll(pending: Rc<Cell<bool>>) -> impl IntoElement {
    RevealInScroll { pending }
}

/// Wraps a scrollable element tracked by `handle` and scrolls it to the bottom once laid
/// out whenever `pending` is true, clearing `pending` in `prepaint`.
pub fn scroll_to_bottom(
    handle: ScrollHandle,
    pending: Rc<Cell<bool>>,
    content: impl IntoElement,
) -> impl IntoElement {
    ScrollToBottom {
        handle,
        pending,
        inner: content.into_any_element(),
    }
}

fn scroll_by(handle: &ScrollHandle, dx: f32, dy: f32, window: &mut Window) {
    let offset = handle.offset();
    let max = handle.max_offset();
    let min_x = -f32::from(max.x).abs();
    let min_y = -f32::from(max.y).abs();
    let next_x = (f32::from(offset.x) + dx).clamp(min_x, 0.);
    let next_y = (f32::from(offset.y) + dy).clamp(min_y, 0.);
    if (next_x - f32::from(offset.x)).abs() > 0.5 || (next_y - f32::from(offset.y)).abs() > 0.5 {
        handle.set_offset(point(px(next_x), px(next_y)));
        window.refresh();
    }
}

/// Pixels moved by one PageUp or PageDown step.
pub const PAGE_STEP: f32 = 360.;

/// Whether any focused text box in `boxes` overflows its visible height and therefore owns
/// PageUp/PageDown for caret movement.
fn focused_box_overflows(boxes: &[Entity<TextareaState>], window: &Window, cx: &App) -> bool {
    boxes.iter().any(|field| {
        let state = field.read(cx);
        state.focus_handle(cx).is_focused(window)
            && model::box_takes_page_key(
                state.content_height_f64() as f32,
                f32::from(state.input_bounds().size.height),
            )
    })
}

/// Attaches PageUp and PageDown scrolling (`scroll(down, window, cx)`) to `el` when
/// `enabled`, yielding to any focused text box in `boxes` whose text overflows its box.
pub fn on_page_scroll_with<E: InteractiveElement>(
    el: E,
    enabled: bool,
    boxes: Vec<Entity<TextareaState>>,
    scroll: impl Fn(bool, &mut Window, &mut App) + Clone + 'static,
) -> E {
    if !enabled {
        return el;
    }
    let up_boxes = boxes.clone();
    let up_scroll = scroll.clone();
    let down_boxes = boxes;
    let down_scroll = scroll.clone();
    el.capture_action(move |_: &MovePageUp, window, cx| {
        if !focused_box_overflows(&up_boxes, window, cx) {
            up_scroll(false, window, cx);
            cx.stop_propagation();
        }
    })
    .capture_action(move |_: &MovePageDown, window, cx| {
        if !focused_box_overflows(&down_boxes, window, cx) {
            down_scroll(true, window, cx);
            cx.stop_propagation();
        }
    })
    .on_key_down(move |event: &KeyDownEvent, window, cx| {
        if event.keystroke.modifiers.modified() {
            return;
        }
        let down = match event.keystroke.key.as_str() {
            "pagedown" => true,
            "pageup" => false,
            _ => return,
        };
        scroll(down, window, cx);
        cx.stop_propagation();
    })
}

/// Attaches PageUp and PageDown scrolling for `handle` to `el` when `enabled`.
pub fn on_page_scroll<E: InteractiveElement>(el: E, handle: ScrollHandle, enabled: bool) -> E {
    on_page_scroll_boxes(el, handle, Vec::new(), enabled)
}

/// Attaches PageUp and PageDown scrolling for `handle` to `el` when `enabled`, yielding
/// to any focused text box in `boxes` whose text overflows its visible viewport.
pub fn on_page_scroll_boxes<E: InteractiveElement>(
    el: E,
    handle: ScrollHandle,
    boxes: Vec<Entity<TextareaState>>,
    enabled: bool,
) -> E {
    on_page_scroll_with(el, enabled, boxes, move |down, window, _| {
        let dy = if down { -PAGE_STEP } else { PAGE_STEP };
        scroll_by(&handle, 0., dy, window);
    })
}

/// Scrolls a focused scrollable region on PageDown, PageUp, and arrow keys, refreshing
/// the window when the offset moves.
pub fn scroll_area_by_key(
    handle: &ScrollHandle,
    event: &KeyDownEvent,
    window: &mut Window,
) -> bool {
    if event.keystroke.modifiers.modified() {
        return false;
    }
    let (dx, dy) = match event.keystroke.key.as_str() {
        "pagedown" => (0., -PAGE_STEP),
        "pageup" => (0., PAGE_STEP),
        "down" => (0., -60.),
        "up" => (0., 60.),
        "right" => (-80., 0.),
        "left" => (80., 0.),
        _ => return false,
    };
    scroll_by(handle, dx, dy, window);
    true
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
    focusable_inner(el, disabled, p.accent, None, px(7.))
}

/// A bordered button on the exam room's dark ground (such as "Stop for now" or "Ask").
pub fn room_button(
    id: impl Into<ElementId>,
    label: &str,
    bg: Hsla,
    ink: Hsla,
    disabled: bool,
    x: Room,
) -> Stateful<Div> {
    let el = h_flex()
        .id(id)
        .role(Role::Button)
        .flex_none()
        .items_center()
        .justify_center()
        .px(px(12.))
        .py(px(7.))
        .rounded(px(7.))
        .border_1()
        .border_color(x.ground_rule)
        .text_size(px(13.))
        .line_height(px(13.))
        .font_weight(FontWeight::MEDIUM)
        .map(|el| {
            if disabled {
                el.text_color(x.ground_muted).opacity(0.65)
            } else {
                el.bg(bg)
                    .text_color(ink)
                    .cursor_pointer()
                    .hover(move |el| el.bg(x.ground_rule))
                    .active(move |el| el.bg(x.ground_muted.opacity(0.35)))
            }
        })
        .child(label.to_string());
    focusable_inner(el, disabled, x.accent, None, px(7.))
}

/// A small icon-only button (such as attach `+` or chip remove `×`) with an accessible
/// name, Tab stop, and shared focus ring.
pub fn icon_button(
    id: impl Into<ElementId>,
    aria_label: impl Into<SharedString>,
    disabled: bool,
    ring: Hsla,
    radius: Pixels,
) -> Stateful<Div> {
    let el = div()
        .id(id)
        .role(Role::Button)
        .aria_label(aria_label.into())
        .relative()
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(radius);
    focusable_inner(el, disabled, ring, None, radius)
}

/// A compact borderless button on `ground`, such as a code figure's "Copy" button.
pub fn subtle_button(
    id: impl Into<ElementId>,
    label: &str,
    ground: Hsla,
    ink: Hsla,
    hover: Hsla,
    ring: Hsla,
) -> Stateful<Div> {
    let el = div()
        .id(id)
        .role(Role::Button)
        .flex_none()
        .text_center()
        .px(px(6.))
        .py(px(3.))
        .rounded(px(4.))
        .bg(ground)
        .cursor_pointer()
        .hover(move |style| style.bg(hover).text_color(ink))
        .active(move |style| style.bg(hover))
        .child(label.to_string());
    focusable_inner(el, false, ring, None, px(4.))
}

/// A filled primary button, used for the one action that stands out in a bar or card.
/// Its focus ring is drawn outside the fill, separated by a 2 px gap in `p.paper`.
pub fn primary_button(
    id: impl Into<ElementId>,
    label: &str,
    disabled: bool,
    p: Palette,
) -> Stateful<Div> {
    primary_button_on(id, label, disabled, p.paper, p)
}

/// Like [`primary_button`], separating the outer focus ring from the fill with a 2 px gap
/// in `gap` (the colour of the ground behind the button).
pub fn primary_button_on(
    id: impl Into<ElementId>,
    label: &str,
    disabled: bool,
    gap: Hsla,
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
    focusable_inner(el, disabled, p.accent, Some(gap), px(7.))
}

/// A quiet link in text, underlined so it reads as clickable.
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
    focusable_inner(el, disabled, p.accent, None, px(5.))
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
                    .active(|el| el.bg(p.selected).text_color(p.ink))
            }
        })
        .child(div().min_w_0().truncate().child(label.to_string()))
        .child(div().flex_none().child("↗"));
    focusable_inner(el, disabled, p.accent, None, px(6.))
}

/// One choice in a horizontal group of chips (such as today's minutes or theme choice).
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
    focusable_inner(el, disabled, p.accent, None, px(7.))
}

/// One choice in a vertical group of radio rows (such as an agent).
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
        .text_color(secondary)
        .map(|el| {
            if disabled {
                el.opacity(0.75)
            } else if selected {
                el.bg(p.selected).cursor_pointer()
            } else {
                el.cursor_pointer()
                    .hover(|el| el.bg(p.hover).text_color(p.ink2))
                    .active(|el| el.bg(p.selected).text_color(p.ink2))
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
                    .child(detail.to_string()),
            )
        })
        .child(div().flex_1())
        .when_some(note, |el, note| {
            el.child(
                div()
                    .flex_none()
                    .text_size(px(12.5))
                    .child(note.to_string()),
            )
        });
    focusable_inner(el, disabled, p.accent, None, px(8.))
}

/// Invisible zero-layout child attached to every focusable control: requests autoscroll
/// when its parent takes focus via Tab, and draws the focus ring when focus was given
/// programmatically by the app before any key press.
struct FocusReveal {
    parent: Option<FocusHandle>,
    accent: Hsla,
    outer_gap: Option<Hsla>,
    radius: Pixels,
}

impl Element for FocusReveal {
    type RequestLayoutState = ();
    type PrepaintState = Option<GlobalElementId>;

    fn id(&self) -> Option<ElementId> {
        Some(ElementId::Name("focus-reveal".into()))
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let style = Style {
            position: Position::Absolute,
            inset: Edges::all(Length::Definite(px(0.).into())),
            ..Default::default()
        };
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        global_id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Option<GlobalElementId> {
        let global_id = global_id?;
        let current = window.focused(cx);
        let keyboard = window.last_input_was_keyboard();
        TAB_SCROLL.with(|state| {
            let mut state = state.borrow_mut();
            if state.last_focused != current {
                state.last_focused = current.clone();
                state.pending = keyboard && current.is_some();
            } else if !keyboard {
                state.pending = false;
            }
        });
        let focused = match &self.parent {
            Some(parent) => parent.is_focused(window),
            None => {
                let probe = window.with_element_state(
                    global_id,
                    |state: Option<FocusHandle>, _| match state {
                        Some(handle) => (handle.clone(), handle),
                        None => {
                            let handle = cx.focus_handle();
                            (handle.clone(), handle)
                        }
                    },
                );
                window.set_focus_handle(&probe, cx);
                probe.within_focused(window, cx)
            }
        };
        if !focused {
            return None;
        }
        if keyboard {
            let should_scroll = TAB_SCROLL.with(|state| {
                let mut state = state.borrow_mut();
                if state.pending {
                    state.pending = false;
                    true
                } else {
                    false
                }
            });
            if should_scroll {
                window.request_autoscroll(bounds.dilate(px(12.)));
            }
        }
        let app_given = !window.last_input_was_keyboard()
            && cx
                .try_global::<AppGivenFocus>()
                .and_then(|g| g.0.as_ref())
                .is_some_and(|handle| handle.is_focused(window));
        if app_given {
            APP_RING_TARGET.with(|target| *target.borrow_mut() = Some(global_id.clone()));
            return Some(global_id.clone());
        }
        None
    }

    fn paint(
        &mut self,
        _global_id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        matched: &mut Option<GlobalElementId>,
        window: &mut Window,
        _cx: &mut App,
    ) {
        let Some(id) = matched.as_ref() else {
            return;
        };
        let is_target = APP_RING_TARGET.with(|target| target.borrow().as_ref() == Some(id));
        if !is_target {
            return;
        }
        if let Some(gap) = self.outer_gap {
            window.paint_quad(PaintQuad {
                bounds: bounds.dilate(px(2.)),
                corner_radii: Corners::all(self.radius + px(2.)),
                background: Hsla::transparent_black().into(),
                border_widths: Edges::all(px(2.)),
                border_color: gap,
                border_style: BorderStyle::Solid,
            });
            window.paint_quad(PaintQuad {
                bounds: bounds.dilate(px(4.)),
                corner_radii: Corners::all(self.radius + px(4.)),
                background: Hsla::transparent_black().into(),
                border_widths: Edges::all(px(2.)),
                border_color: self.accent,
                border_style: BorderStyle::Solid,
            });
        } else {
            window.paint_inset_shadows(bounds, Corners::all(self.radius), &focus_ring(self.accent));
        }
    }
}

/// Vertically scrollable wrapper created by [`scroll_y`] with a persistent scrollbar,
/// bringing keyboard-focused controls and [`reveal_in_scroll`] targets into view.
#[derive(IntoElement)]
pub struct ScrollY {
    id: SharedString,
    handle: ScrollHandle,
    content: AnyElement,
    on: Ground,
    suppress_autoscroll: Option<Rc<Cell<bool>>>,
}

impl ScrollY {
    /// Picks the scrollbar's contrast palette for the surface it sits on.
    pub fn on(mut self, ground: Ground) -> Self {
        self.on = ground;
        self
    }

    /// Discards the next child autoscroll request while `flag` is true (clearing `flag`
    /// once consumed), so entering a long exam question stays at line 1.
    pub fn suppress_autoscroll(mut self, flag: Rc<Cell<bool>>) -> Self {
        self.suppress_autoscroll = Some(flag);
        self
    }
}

impl RenderOnce for ScrollY {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = Palette::get(cx);
        let (thumb, thumb_hover, thumb_active) = match self.on {
            Ground::Page => (p.muted, p.ink2, p.ink),
            Ground::Room => (p.room.ground_muted, p.room.ground_ink, p.room.ground_ink),
        };
        let handle = self.handle;
        let id = self.id;
        div()
            .relative()
            .size_full()
            .overflow_hidden()
            .child(ScrollYElement {
                handle: handle.clone(),
                suppress_autoscroll: self.suppress_autoscroll,
                inner: div()
                    .id(id.clone())
                    .size_full()
                    .flex()
                    .flex_col()
                    .overflow_y_scroll()
                    .track_scroll(&handle)
                    .child(div().flex_none().w_full().min_h_full().child(self.content))
                    .into_any_element(),
            })
            .child(
                div().absolute().inset_0().child(
                    Scrollbar::vertical(&handle)
                        .id(SharedString::from(format!("{id}-scrollbar")))
                        .mode(ScrollbarMode::Always)
                        .viewport_from_layout()
                        .styles(move |styles| {
                            styles
                                .track(|s| s.bg(transparent_black()))
                                .thumb(|s| s.bg(thumb).width(px(6.)).inset(px(3.)).radius(px(3.)))
                                .thumb_hover(|s| {
                                    s.bg(thumb_hover)
                                        .width(px(7.))
                                        .inset(px(3.))
                                        .radius(px(3.5))
                                })
                                .thumb_active(|s| {
                                    s.bg(thumb_active)
                                        .width(px(7.))
                                        .inset(px(3.))
                                        .radius(px(3.5))
                                })
                        }),
                ),
            )
    }
}

struct ScrollYElement {
    handle: ScrollHandle,
    suppress_autoscroll: Option<Rc<Cell<bool>>>,
    inner: AnyElement,
}

impl Element for ScrollYElement {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.inner.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let prior = window.take_autoscroll();
        self.inner.prepaint(window, cx);
        if let Some(target) = window.take_autoscroll() {
            let suppressed = self
                .suppress_autoscroll
                .as_ref()
                .is_some_and(|flag| flag.replace(false));
            if !suppressed {
                let offset = self.handle.offset();
                if let Some(new_y) = model::scroll_into_view(
                    f32::from(offset.y),
                    f32::from(bounds.top()),
                    f32::from(bounds.bottom()),
                    f32::from(target.top()),
                    f32::from(target.bottom()),
                ) {
                    let min_y = -f32::from(self.handle.max_offset().y).abs();
                    let clamped = new_y.clamp(min_y, 0.);
                    if (clamped - f32::from(offset.y)).abs() >= 0.5 {
                        self.handle.set_offset(point(offset.x, px(clamped)));
                        window.refresh();
                    }
                }
            }
        }
        if let Some(prior) = prior {
            window.request_autoscroll(prior);
        }
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.inner.paint(window, cx);
    }
}

/// Horizontally scrollable wrapper created by [`scroll_x`] that brings keyboard-focused
/// controls and [`reveal_in_scroll`] targets into view.
#[derive(IntoElement)]
pub struct ScrollX {
    handle: ScrollHandle,
    content: Stateful<Div>,
}

impl RenderOnce for ScrollX {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        ScrollXElement {
            handle: self.handle.clone(),
            inner: self.content.track_scroll(&self.handle).into_any_element(),
        }
    }
}

struct ScrollXElement {
    handle: ScrollHandle,
    inner: AnyElement,
}

impl Element for ScrollXElement {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.inner.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let prior = window.take_autoscroll();
        self.inner.prepaint(window, cx);
        if let Some(target) = window.take_autoscroll() {
            let offset = self.handle.offset();
            if let Some(new_x) = model::scroll_into_view(
                f32::from(offset.x),
                f32::from(bounds.left()),
                f32::from(bounds.right()),
                f32::from(target.left()),
                f32::from(target.right()),
            ) {
                let min_x = -f32::from(self.handle.max_offset().x).abs();
                let clamped = new_x.clamp(min_x, 0.);
                if (clamped - f32::from(offset.x)).abs() >= 0.5 {
                    self.handle.set_offset(point(px(clamped), offset.y));
                    window.refresh();
                }
            }
        }
        if let Some(prior) = prior {
            window.request_autoscroll(prior);
        }
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.inner.paint(window, cx);
    }
}

/// Zero-size marker that requests the enclosing scroll wrapper to bring its parent bounds
/// into view when `pending` is true, clearing `pending` in `prepaint`.
struct RevealInScroll {
    pending: Rc<Cell<bool>>,
}

impl Element for RevealInScroll {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let style = Style {
            position: Position::Absolute,
            inset: Edges::all(Length::Definite(px(0.).into())),
            ..Default::default()
        };
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        _cx: &mut App,
    ) {
        if self.pending.replace(false) {
            let expanded = Bounds::from_corners(
                point(bounds.origin.x - px(16.), bounds.origin.y - px(12.)),
                point(
                    bounds.origin.x + bounds.size.width + px(32.),
                    bounds.origin.y + bounds.size.height + px(12.),
                ),
            );
            window.request_autoscroll(expanded);
        }
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        _window: &mut Window,
        _cx: &mut App,
    ) {
    }
}

/// Scrolls `handle` to the bottom once its inner scrollable content has laid out.
struct ScrollToBottom {
    handle: ScrollHandle,
    pending: Rc<Cell<bool>>,
    inner: AnyElement,
}

impl Element for ScrollToBottom {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.inner.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.inner.prepaint(window, cx);
        if self.pending.get() && f32::from(self.handle.max_offset().y).abs() > 0.5 {
            self.pending.set(false);
            self.handle.scroll_to_bottom();
            window.refresh();
        }
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.inner.paint(window, cx);
    }
}
