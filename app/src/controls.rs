//! Shared interactive controls: quiet and filled buttons, links in text, icon buttons,
//! and choices in a group (chips and radio rows). Every enabled control is a Tab stop in
//! paint order, activates on Enter and Space through `on_click`, scrolls into view when
//! focused by Tab, and shows a 2 px accent focus ring on keyboard or app-given focus
//! (never on a pointer press).
//!
//! Never chain `.track_focus(&handle)` by hand onto a control returned by this module:
//! GPUI ignores `.tab_index` / disabled gating once `tracked_focus_handle` is set. Use
//! [`with_focus`] or [`focusable_with_handle`] instead.

use std::cell::RefCell;

use gpui_kit::component::h_flex;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::model;
use crate::theme::Palette;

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

/// The app's outset focus ring: 2 px solid in `accent`, drawn outside opaque filled
/// buttons against the page ground.
pub fn outer_focus_ring(accent: Hsla) -> Vec<BoxShadow> {
    vec![BoxShadow {
        color: accent,
        offset: point(px(0.), px(0.)),
        blur_radius: px(0.),
        spread_radius: px(2.),
        inset: false,
    }]
}

/// A `FocusHandle` that participates in Tab order. Attach it to a control with
/// [`with_focus`] or [`focusable_with_handle`] — never chain `.track_focus` by hand.
pub fn tab_handle(cx: &mut App) -> FocusHandle {
    cx.focus_handle().tab_stop(true)
}

/// Makes `el` a Tab stop in paint order with the 2 px inset `accent` focus ring, shown on
/// keyboard or app-given focus and never on a pointer press. A disabled control takes no
/// focus and stops left presses from reaching a row beneath it.
///
/// Do not chain `.track_focus` onto the returned element; use [`with_focus`] or
/// [`focusable_with_handle`] instead.
pub fn focusable(el: Stateful<Div>, disabled: bool, accent: Hsla) -> Stateful<Div> {
    focusable_inner(el, None, disabled, accent, false, px(7.))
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

/// Like [`focusable_with_handle`], controlling whether `handle` is a Tab stop. Used for
/// roving-focus groups (tabs, lesson lists) where Tab enters and leaves the group on the
/// active item and arrow keys move within it.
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
            accent,
            outer: false,
            radius: px(7.),
        })
}

/// Like [`focusable`], optionally tracking a persistent `handle` when enabled and keeping
/// the control out of the Tab order when disabled. Never chain `.track_focus` by hand.
#[allow(dead_code)]
pub fn focusable_with_handle(
    el: Stateful<Div>,
    handle: Option<&FocusHandle>,
    disabled: bool,
    accent: Hsla,
) -> Stateful<Div> {
    focusable_inner(el, handle, disabled, accent, false, px(7.))
}

fn focusable_inner(
    mut el: Stateful<Div>,
    handle: Option<&FocusHandle>,
    disabled: bool,
    accent: Hsla,
    outer: bool,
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
    let el = match handle {
        Some(handle) => {
            let handle = handle.clone().tab_stop(true);
            el.track_focus(&handle)
        }
        None => el.tab_index(0),
    };
    el.focus_visible(move |style| {
        style.shadow(if outer {
            outer_focus_ring(accent)
        } else {
            focus_ring(accent)
        })
    })
    .child(FocusReveal {
        accent,
        outer,
        radius,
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

/// Wraps a vertically scrollable container so any control inside it that takes focus by
/// Tab scrolls into view automatically.
pub fn scroll_y(id: impl Into<ElementId>, content: Stateful<Div>) -> ScrollY {
    ScrollY {
        key: ScrollKey::Id(id.into()),
        content,
    }
}

/// Wraps a vertically scrollable container tracked by `handle` so any control inside it
/// that takes focus by keyboard scrolls into view automatically.
pub fn scroll_y_with(handle: ScrollHandle, content: Stateful<Div>) -> ScrollY {
    ScrollY {
        key: ScrollKey::Handle(handle),
        content,
    }
}

/// Like [`scroll_y_with`], returning an `AnyElement`.
pub fn scroll_y_with_handle(handle: ScrollHandle, content: Stateful<Div>) -> AnyElement {
    scroll_y_with(handle, content).into_any_element()
}

/// Wraps a horizontally scrollable container tracked by `handle` so any control inside it
/// that takes focus by keyboard scrolls into view automatically.
pub fn scroll_x_with(handle: ScrollHandle, content: Stateful<Div>) -> ScrollX {
    ScrollX { handle, content }
}

/// Requests that the enclosing [`scroll_y_with`] or [`scroll_x_with`] container scroll
/// this element into view on the current frame.
pub fn reveal_in_scroll() -> impl IntoElement {
    RevealInScroll
}

/// Scrolls a vertically scrollable container by one step on PageDown or PageUp, refreshing
/// the window so the new offset paints immediately.
pub fn scroll_by_key(handle: &ScrollHandle, event: &KeyDownEvent, window: &mut Window) -> bool {
    if event.keystroke.modifiers.modified() {
        return false;
    }
    let step = match event.keystroke.key.as_str() {
        "pagedown" => -360.,
        "pageup" => 360.,
        _ => return false,
    };
    let offset = handle.offset();
    let max = handle.max_offset();
    let min_y = -f32::from(max.y).abs();
    let next_y = (f32::from(offset.y) + step).clamp(min_y, 0.);
    if (next_y - f32::from(offset.y)).abs() > 0.5 {
        handle.set_offset(point(offset.x, px(next_y)));
        window.refresh();
    }
    true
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
        "pagedown" => (0., -360.),
        "pageup" => (0., 360.),
        "down" => (0., -60.),
        "up" => (0., 60.),
        "right" => (-80., 0.),
        "left" => (80., 0.),
        _ => return false,
    };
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
    focusable_inner(el, None, disabled, p.accent, false, px(7.))
}

/// A filled primary button, used for the one action that stands out in a bar or card.
/// Its focus ring is drawn outside the fill against the page ground.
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
    focusable_inner(el, None, disabled, p.accent, true, px(7.))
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
    focusable_inner(el, None, disabled, p.accent, false, px(5.))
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
    focusable_inner(el, None, disabled, p.accent, false, px(6.))
}

/// A compact square button holding a short symbol or glyph, named by `label` in its
/// tooltip and for assistive technology. Keeps its tooltip when disabled.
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
        .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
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
                    .hover(|el| el.bg(p.hover).text_color(p.ink2))
                    .active(|el| el.bg(p.selected).text_color(p.ink2))
            }
        })
        .child(icon.to_string());
    focusable_inner(el, None, disabled, p.accent, false, px(6.))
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
    focusable_inner(el, None, disabled, p.accent, false, px(7.))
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
    focusable_inner(el, None, disabled, p.accent, false, px(8.))
}

/// Invisible zero-layout child attached to every focusable control: requests autoscroll
/// when its parent takes focus via Tab, and draws the focus ring when focus was given
/// programmatically by the app before any key press.
struct FocusReveal {
    accent: Hsla,
    outer: bool,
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
        let (probe, fresh) =
            window.with_element_state(global_id, |state: Option<FocusHandle>, _| match state {
                Some(handle) => ((handle.clone(), false), handle),
                None => {
                    let handle = cx.focus_handle();
                    ((handle.clone(), true), handle)
                }
            });
        window.set_focus_handle(&probe, cx);
        if !probe.within_focused(window, cx) {
            if fresh {
                let pending = (!keyboard
                    && cx
                        .try_global::<AppGivenFocus>()
                        .and_then(|g| g.0.as_ref())
                        .is_some())
                    || TAB_SCROLL.with(|state| state.borrow().pending);
                if pending {
                    window.refresh();
                }
            }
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
        if self.outer {
            window.paint_quad(PaintQuad {
                bounds: bounds.dilate(px(2.)),
                corner_radii: Corners::all(self.radius + px(2.)),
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

enum ScrollKey {
    Id(ElementId),
    Handle(ScrollHandle),
}

/// Vertically scrollable wrapper created by [`scroll_y`] or [`scroll_y_with`] that brings
/// keyboard-focused controls into view.
#[derive(IntoElement)]
pub struct ScrollY {
    key: ScrollKey,
    content: Stateful<Div>,
}

impl RenderOnce for ScrollY {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let handle = match self.key {
            ScrollKey::Handle(handle) => handle,
            ScrollKey::Id(id) => window
                .use_keyed_state(id, cx, |_, _| ScrollHandle::new())
                .read(cx)
                .clone(),
        };
        ScrollYElement {
            handle: handle.clone(),
            inner: self.content.track_scroll(&handle).into_any_element(),
        }
    }
}

struct ScrollYElement {
    handle: ScrollHandle,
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
            let offset = self.handle.offset();
            if let Some(new_y) = model::scroll_into_view(
                f32::from(offset.y),
                f32::from(bounds.top()),
                f32::from(bounds.bottom()),
                f32::from(target.top()),
                f32::from(target.bottom()),
            ) {
                self.handle.set_offset(point(offset.x, px(new_y)));
                window.refresh();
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

/// Horizontally scrollable wrapper created by [`scroll_x_with`] that brings
/// keyboard-focused controls into view.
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
                self.handle.set_offset(point(px(new_x), offset.y));
                window.refresh();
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
/// into view on this frame.
struct RevealInScroll;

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
        window.request_autoscroll(bounds.dilate(px(12.)));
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
