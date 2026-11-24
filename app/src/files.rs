//! Draws files: the chips of what waits in a box, its attach button and drop target, the
//! files under a message in the thread, and a picture opened larger.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use gpui_kit::component::tooltip::Tooltip;

use crate::drafts::{self, Draft};
use crate::theme::{Palette, SANS};
use crate::views::Attachment;

pub type OnIndex = Rc<dyn Fn(usize, &mut Window, &mut App) + 'static>;
pub type OnPaths = Rc<dyn Fn(Vec<PathBuf>, &mut Window, &mut App) + 'static>;
pub type OnNothing = Rc<dyn Fn(&mut Window, &mut App) + 'static>;

/// One box's files and what can be done with them.
#[derive(Clone)]
pub struct Tray {
    /// Names the box's elements apart from another box's.
    pub id: &'static str,
    /// Where its pictures are kept once read: see `Shelf::images`.
    pub images: Entity<RetainAllImageCache>,
    pub draft: Draft,
    pub on_remove: OnIndex,
    pub on_pick: OnNothing,
    pub on_drop: OnPaths,
}

/// The files waiting in a box, each with its name, size and a remove button, a picture
/// shown small; and why the last one was refused. None for a box with neither.
pub fn chips(tray: &Tray, p: Palette) -> Option<Div> {
    let draft = &tray.draft;
    if draft.files.is_empty() && draft.refused.is_none() {
        return None;
    }
    let chips = draft.files.iter().enumerate().map(|(index, file)| {
        let on_remove = tray.on_remove.clone();
        h_flex()
            .max_w(px(260.))
            .gap(px(8.))
            .items_center()
            .pl(px(if file.image { 4. } else { 10. }))
            .pr(px(4.))
            .py(px(4.))
            .rounded(px(8.))
            .border_1()
            .border_color(p.rule2)
            .bg(p.raised)
            .when(file.image, |el| {
                el.child(
                    img(file.path.clone())
                        .image_cache(&tray.images)
                        .flex_none()
                        .size(px(32.))
                        .rounded(px(5.))
                        .object_fit(ObjectFit::Cover),
                )
            })
            .child(
                v_flex()
                    .min_w_0()
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(px(13.))
                            .line_height(px(16.))
                            .text_color(p.ink)
                            .child(file.name.clone()),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .line_height(px(14.))
                            .text_color(p.muted)
                            .child(drafts::size_words(file.size)),
                    ),
            )
            // A file on its way to opsi stays until the send is done.
            .when(!draft.sending(index), |el| {
                el.child(
                    div()
                        .id(SharedString::from(format!("{}-remove-{index}", tray.id)))
                        .flex_none()
                        .size(px(22.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(5.))
                        .text_size(px(14.))
                        .text_color(p.muted)
                        .cursor_pointer()
                        .hover(|el| el.bg(p.hover).text_color(p.ink))
                        .on_click(move |_, window, cx| {
                            cx.stop_propagation();
                            on_remove(index, window, cx)
                        })
                        .child("×"),
                )
            })
    });
    Some(
        v_flex()
            .mb(px(8.))
            .gap(px(6.))
            .child(h_flex().flex_wrap().gap(px(6.)).children(chips))
            .when_some(draft.refused.clone(), |el, why| {
                el.child(
                    div()
                        .text_size(px(12.5))
                        .line_height(relative(1.4))
                        .text_color(p.ink2)
                        .child(format!("Not attached: {why}")),
                )
            }),
    )
}

/// A one-line text field's height: the field's 20 px line with 8 px above and below.
/// A control beside a field stands in a slot this tall, centred on the field's first
/// line, and stays beside the last line as the field grows.
pub const LINE_SLOT: f32 = 36.;
/// How tall a box's controls are: the attach button and the send button.
pub const CONTROL: f32 = 30.;
/// How far a send button's 13 px label sits below the button's middle: centred, it
/// falls on a half pixel, and its baseline one pixel above the field's text beside it.
pub const LABEL_DROP: f32 = 1.;

/// `control` in a slot beside a text field's last line. `under` is the room the field
/// keeps below itself in its box.
pub fn beside_line(control: impl IntoElement, under: f32) -> Div {
    h_flex()
        .flex_none()
        .h(px(LINE_SLOT + under))
        .pb(px(under))
        .items_center()
        .child(control)
}

/// How the attach button looks on its box: its fill, its fill under the pointer, the
/// plus sign, and the ring the keyboard's focus draws.
#[derive(Clone, Copy)]
pub struct Look {
    pub fill: Hsla,
    pub hover: Hsla,
    pub ink: Hsla,
    pub ring: Hsla,
}

impl Look {
    /// On a reply box in the thread or on the home page.
    pub fn reply(p: Palette) -> Look {
        Look {
            fill: p.sunk,
            hover: p.hover,
            ink: p.ink2,
            ring: p.accent,
        }
    }
}

/// The round button that opens the system's file picker: a plus sign, named "Attach
/// files" in a tooltip and to assistive technology. It takes the keyboard's focus with
/// Tab, and Enter or Space opens the picker.
#[derive(IntoElement)]
pub struct AttachButton {
    id: SharedString,
    on_pick: OnNothing,
    look: Look,
}

pub fn attach_button(tray: &Tray, look: Look) -> AttachButton {
    AttachButton {
        id: SharedString::from(format!("{}-attach", tray.id)),
        on_pick: tray.on_pick.clone(),
        look,
    }
}

/// The plus sign's arms: how long, and how thick.
const ARM: f32 = 12.;
const STROKE: f32 = 2.;

impl RenderOnce for AttachButton {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let focus = window
            .use_keyed_state(self.id.clone(), cx, |_, cx| {
                cx.focus_handle().tab_stop(true)
            })
            .read(cx)
            .clone();
        let look = self.look;
        let arm = |wide: f32, high: f32| {
            div()
                .absolute()
                .left(px((CONTROL - wide) / 2.))
                .top(px((CONTROL - high) / 2.))
                .w(px(wide))
                .h(px(high))
                .rounded(px(1.))
                .bg(look.ink)
        };
        let on_click = self.on_pick.clone();
        let on_key = self.on_pick;
        div()
            .id(self.id)
            .role(Role::Button)
            .aria_label("Attach files")
            .tooltip(|window, cx| Tooltip::new("Attach files").build(window, cx))
            .track_focus(&focus)
            .relative()
            .flex_none()
            .size(px(CONTROL))
            .rounded_full()
            .bg(look.fill)
            .cursor_pointer()
            .hover(|el| el.bg(look.hover))
            .focus_visible(move |el| {
                el.shadow(vec![BoxShadow {
                    color: look.ring,
                    offset: point(px(0.), px(0.)),
                    blur_radius: px(0.),
                    spread_radius: px(2.),
                    inset: false,
                }])
            })
            // A click leaves the keyboard's focus in the box, so typing goes on there.
            .on_mouse_down(MouseButton::Left, |_, window, cx| {
                window.prevent_default();
                cx.stop_propagation();
            })
            .on_click(move |_, window, cx| on_click(window, cx))
            .on_key_down(move |event, window, cx| {
                if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                    cx.stop_propagation();
                    on_key(window, cx);
                }
            })
            .child(arm(ARM, STROKE))
            .child(arm(STROKE, ARM))
    }
}

/// Lets files be dropped on `el`, which shows the accent while they are over it.
pub fn takes_drops(el: Div, tray: &Tray, p: Palette) -> Div {
    let on_drop = tray.on_drop.clone();
    el.drag_over::<ExternalPaths>(move |style, _, _, _| {
        style.border_color(p.accent).bg(p.accent_soft)
    })
    .on_drop(move |paths: &ExternalPaths, window, cx| on_drop(paths.paths().to_vec(), window, cx))
}

/// What the thread needs to show a message's files: the vault the paths start from, and
/// how to open them.
#[derive(Clone)]
pub struct Shelf {
    /// Each message's files, by its id, in its order: where each really is, when it is a
    /// plain file in that message's folder of the vault, else none.
    pub files: Rc<HashMap<String, Vec<Option<PathBuf>>>>,
    /// Where pictures are kept once read, which the window empties when it holds many and
    /// lets go of with the vault, rather than GPUI's own store, which keeps every picture
    /// for good.
    pub images: Entity<RetainAllImageCache>,
    /// Opens a picture larger.
    pub on_view: OnPath,
    /// Opens a file with the system's opener.
    pub on_open: OnPath,
}

/// Acts on a file.
pub type OnPath = Rc<dyn Fn(&Path, &mut Window, &mut App) + 'static>;

/// A message's files under its text: pictures small, which open larger, and other files
/// as a row with name, type and size, which open with the system's opener. Only a file
/// found in its message's folder of the vault shows or opens; any other is a row that
/// opens nothing.
pub fn attachments(id: &str, files: &[Attachment], shelf: &Shelf, p: Palette) -> Option<Div> {
    if files.is_empty() {
        return None;
    }
    let found = shelf.files.get(id);
    let full = |index: usize| found.and_then(|paths| paths.get(index)).cloned().flatten();
    let picture = |(index, file): &(usize, &Attachment)| {
        file.media.starts_with("image/") && full(*index).is_some()
    };
    let pictures = files.iter().enumerate().filter(picture);
    let others = files.iter().enumerate().filter(|item| !picture(item));
    let pictures = pictures.filter_map(|(index, _)| {
        let path = full(index)?;
        let key = path.clone();
        let on_view = shelf.on_view.clone();
        Some(
            div()
                .id(SharedString::from(format!("{id}-picture-{index}")))
                .flex_none()
                .rounded(px(8.))
                .border_1()
                .border_color(p.rule2)
                .overflow_hidden()
                .cursor_pointer()
                .hover(|el| el.border_color(p.ink2))
                .on_click(move |_, window, cx| on_view(&key, window, cx))
                .bg(p.sunk)
                .child(
                    img(path)
                        .image_cache(&shelf.images)
                        .w(px(180.))
                        .h(px(120.))
                        .object_fit(ObjectFit::Contain),
                ),
        )
    });
    let rows = others.map(|(index, file)| {
        let path = full(index);
        let lost = path.is_none();
        let on_open = shelf.on_open.clone();
        let row = h_flex()
            .id(SharedString::from(format!("{id}-file-{index}")))
            .max_w(px(360.))
            .gap(px(10.))
            .items_center()
            .px(px(10.))
            .py(px(6.))
            .rounded(px(8.))
            .border_1()
            .border_color(p.rule2)
            .bg(p.raised)
            .font_family(SANS)
            .when_some(path, |el, path| {
                el.cursor_pointer()
                    .hover(|el| el.bg(p.hover))
                    .on_click(move |_, window, cx| on_open(&path, window, cx))
            })
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_size(px(13.))
                    .text_color(p.ink)
                    .child(file.name.clone()),
            )
            .child(
                div()
                    .flex_none()
                    .text_size(px(12.))
                    .text_color(p.muted)
                    .child(format!(
                        "{} · {}{}",
                        drafts::type_words(&file.media),
                        drafts::size_words(file.size),
                        if lost {
                            " · not found in the vault"
                        } else {
                            ""
                        }
                    )),
            );
        h_flex().child(row)
    });
    Some(
        v_flex()
            .mt(px(8.))
            .gap(px(6.))
            .child(h_flex().flex_wrap().gap(px(8.)).children(pictures))
            .children(rows),
    )
}

/// A picture opened larger over the window; a click anywhere closes it.
pub fn viewer(
    path: &Path,
    images: &Entity<RetainAllImageCache>,
    on_close: OnNothing,
    p: Palette,
) -> Stateful<Div> {
    div()
        .id("picture-viewer")
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .p(px(32.))
        .flex()
        .items_center()
        .justify_center()
        .bg(p.scrim)
        .occlude()
        .cursor_pointer()
        .on_click(move |_, window, cx| on_close(window, cx))
        .child(
            img(path.to_path_buf())
                .image_cache(images)
                .size_full()
                .object_fit(ObjectFit::Contain),
        )
}
