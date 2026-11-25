//! Draws files: the chips of what waits in a box, its attach button and drop target, the
//! files under the learner's message, a session's files where its words place them, and a
//! picture opened larger.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use gpui_kit::component::tooltip::Tooltip;

use crate::confine::{self, FoundFile};
use crate::drafts::{self, Draft};
use crate::model;
use crate::picture::Verdict;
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
    pub files: Rc<confine::Found>,
    /// Where pictures are kept once read, which the window empties when it holds many and
    /// lets go of with the vault, rather than GPUI's own store, which keeps every picture
    /// for good.
    pub images: Entity<RetainAllImageCache>,
    /// Opens a picture larger.
    pub on_view: OnView,
    /// Opens a file with the system's opener.
    pub on_open: OnPath,
}

/// Acts on a file.
pub type OnPath = Rc<dyn Fn(&Path, &mut Window, &mut App) + 'static>;
/// Opens a message's picture, at a path, larger.
pub type OnView = Rc<dyn Fn(&Path, &Attachment, &mut Window, &mut App) + 'static>;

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
    let drawn = |index: usize| full(index).is_some_and(|file| file.picture == Some(Verdict::Draw));
    let pictures = (0..files.len()).filter(|index| drawn(*index));
    let others = files.iter().enumerate().filter(|(index, _)| !drawn(*index));
    let pictures = pictures.filter_map(|index| {
        let path = full(index)?.path;
        let key = path.clone();
        let file = files.get(index)?.clone();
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
                .on_click(move |_, window, cx| on_view(&key, &file, window, cx))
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
        let found = full(index);
        let note = found
            .as_ref()
            .and_then(|found| not_shown(found.picture, &file.media));
        h_flex().child(file_row(
            id,
            index,
            file,
            found.map(|found| found.path),
            Some(&shelf.on_open),
            note,
            p,
        ))
    });
    Some(
        v_flex()
            .mt(px(8.))
            .gap(px(6.))
            .child(h_flex().flex_wrap().gap(px(8.)).children(pictures))
            .children(rows),
    )
}

/// Why a picture shows as a row, in words, by what the window found in its bytes and the
/// kind opsi logged it as.
fn not_shown(picture: Option<Verdict>, media: &str) -> Option<&'static str> {
    match picture? {
        Verdict::TooLarge => Some("too large to show here"),
        Verdict::Unreadable if media == "image/svg+xml" => {
            Some("pictures of this kind are not shown here")
        }
        Verdict::Draw | Verdict::Unreadable => Some("cannot be shown here"),
    }
}

/// A file that is not shown as a picture: a row with its name, type and size, and `note`,
/// which opens with `on_open` when it was found in the vault.
fn file_row(
    id: &str,
    index: usize,
    file: &Attachment,
    path: Option<PathBuf>,
    on_open: Option<&OnPath>,
    note: Option<&str>,
    p: Palette,
) -> Stateful<Div> {
    let lost = path.is_none();
    let opens = path.zip(on_open.cloned());
    h_flex()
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
        .when_some(opens, |el, (path, on_open)| {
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
                    match (lost, note) {
                        (true, _) => " · not found in the vault".to_string(),
                        (false, Some(note)) => format!(" · {note}"),
                        (false, None) => String::new(),
                    }
                )),
        )
}

/// How wide what a message shows may be: its text column, and how far a picture may run.
#[derive(Clone, Copy)]
pub struct Widths {
    pub measure: Pixels,
    pub widest: Pixels,
}

/// The plate's padding and border around a picture.
const PLATE_INSET: f32 = 9.;

/// What of the window's height is not the pane a picture is read in: the top bar, the
/// box below the thread, and room for a line of text above and below it.
const PANE_CHROME: f32 = 220.;
/// The shortest a picture's room gets, in a window too short for the rule above.
const SHORTEST: f32 = 160.;

/// One file of a session's message, at its place: a picture the window may draw as part of
/// what the session says, on a light plate, at its own size, made smaller to fit
/// `widths.widest` and the pane's height, opening larger only in the app's viewer; any
/// other file, or a picture it may not draw, as a row, which opens with the system's opener
/// only as audio, video or a PDF named so. The caption goes under it.
#[derive(IntoElement)]
pub struct SessionFile {
    id: String,
    index: usize,
    file: Attachment,
    found: Option<FoundFile>,
    caption: String,
    caption_ink: Hsla,
    widths: Widths,
    shelf: Shelf,
}

pub fn session_file(
    id: &str,
    index: usize,
    file: &Attachment,
    caption: String,
    caption_ink: Hsla,
    widths: Widths,
    shelf: &Shelf,
) -> SessionFile {
    let found = shelf
        .files
        .get(id)
        .and_then(|found| found.get(index))
        .cloned()
        .flatten();
    SessionFile {
        id: id.to_string(),
        index,
        file: file.clone(),
        found,
        caption,
        caption_ink,
        widths,
        shelf: shelf.clone(),
    }
}

/// A picture's size in pixels, once it is read. Only a picture whose verdict is `Draw`
/// comes here, since reading it decodes it.
fn picture_size(
    path: &Path,
    images: &Entity<RetainAllImageCache>,
    window: &mut Window,
    cx: &mut App,
) -> Option<Result<Size<f32>, ()>> {
    let resource = Resource::Path(Arc::from(path));
    let loaded = images.update(cx, |cache, cx| cache.load(&resource, window, cx))?;
    let Ok(image) = loaded else {
        return Some(Err(()));
    };
    let size = image.size(0);
    let (width, height) = (size.width.0 as f32, size.height.0 as f32);
    Some(if width > 0. && height > 0. {
        Ok(Size { width, height })
    } else {
        Err(())
    })
}

impl RenderOnce for SessionFile {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = Palette::get(cx);
        let room = (f32::from(self.widths.widest) - 2. * PLATE_INSET).max(0.);
        let size = match &self.found {
            Some(found) if found.picture == Some(Verdict::Draw) => {
                picture_size(&found.path, &self.shelf.images, window, cx)
            }
            _ => Some(Err(())),
        };
        let caption = (!self.caption.is_empty()).then(|| {
            div()
                .mt(px(7.))
                .max_w(self.widths.measure)
                .text_size(px(13.))
                .line_height(relative(1.45))
                .text_color(self.caption_ink)
                .child(self.caption.clone())
        });
        let path = self.found.as_ref().map(|found| found.path.clone());
        match (size, path) {
            (Some(Ok(size)), Some(path)) => {
                let tallest = f32::from(window.viewport_size().height) - PANE_CHROME;
                let (width, height) = model::fit(
                    self.file.drawn_size((size.width, size.height)),
                    (room, tallest.max(SHORTEST) - 2. * PLATE_INSET),
                );
                let key = path.clone();
                let file = self.file.clone();
                let on_view = self.shelf.on_view.clone();
                v_flex()
                    .w(self.widths.widest)
                    .my(px(14.))
                    .items_center()
                    .child(
                        div()
                            .id(SharedString::from(format!(
                                "{}-picture-{}",
                                self.id, self.index
                            )))
                            .p(px(PLATE_INSET - 1.))
                            .rounded(px(8.))
                            .border_1()
                            .border_color(p.rule2)
                            .bg(p.plate)
                            .cursor_pointer()
                            .hover(|el| el.border_color(p.ink2))
                            .on_click(move |_, window, cx| on_view(&key, &file, window, cx))
                            .child(
                                img(path)
                                    .image_cache(&self.shelf.images)
                                    .w(px(width))
                                    .h(px(height)),
                            ),
                    )
                    .children(caption.map(|caption| caption.text_center()))
            }
            // Still being read: as tall as a short picture, so the words below move little.
            (None, Some(_)) => v_flex()
                .w(self.widths.widest)
                .my(px(14.))
                .items_center()
                .child(
                    div()
                        .w(px(room.min(240.)))
                        .h(px(120.))
                        .rounded(px(8.))
                        .bg(p.sunk),
                ),
            (_, path) => {
                let opens = self.found.as_ref().is_some_and(|found| found.opens);
                let note = self
                    .found
                    .as_ref()
                    .and_then(|found| not_shown(found.picture, &self.file.media));
                v_flex()
                    .w(self.widths.widest)
                    .my(px(10.))
                    .items_center()
                    .child(
                        v_flex()
                            .w(self.widths.measure)
                            .items_start()
                            .child(file_row(
                                &self.id,
                                self.index,
                                &self.file,
                                path,
                                opens.then_some(&self.shelf.on_open),
                                note,
                                p,
                            ))
                            .children(caption),
                    )
            }
        }
    }
}

/// A picture opened larger over the window, on a light plate, up to its own size; a click
/// anywhere closes it. Only a picture the window may draw opens here.
#[derive(IntoElement)]
pub struct Viewer {
    path: PathBuf,
    file: Attachment,
    images: Entity<RetainAllImageCache>,
    on_close: OnNothing,
}

pub fn viewer(
    (path, file): &(PathBuf, Attachment),
    images: &Entity<RetainAllImageCache>,
    on_close: OnNothing,
) -> Viewer {
    Viewer {
        path: path.clone(),
        file: file.clone(),
        images: images.clone(),
        on_close,
    }
}

/// The viewer's margin around the plate.
const VIEWER_MARGIN: f32 = 32.;

impl RenderOnce for Viewer {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = Palette::get(cx);
        let viewport = window.viewport_size();
        let room_w = f32::from(viewport.width) - 2. * (VIEWER_MARGIN + PLATE_INSET);
        let room_h = f32::from(viewport.height) - 2. * (VIEWER_MARGIN + PLATE_INSET);
        let shown = match picture_size(&self.path, &self.images, window, cx) {
            Some(Ok(size)) => Some(model::fit(
                self.file.drawn_size((size.width, size.height)),
                (room_w, room_h),
            )),
            _ => None,
        };
        let on_close = self.on_close;
        div()
            .id("picture-viewer")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .p(px(VIEWER_MARGIN))
            .flex()
            .items_center()
            .justify_center()
            .bg(p.scrim)
            .occlude()
            .cursor_pointer()
            .on_click(move |_, window, cx| on_close(window, cx))
            .children(shown.map(|(width, height)| {
                div().p(px(PLATE_INSET)).rounded(px(8.)).bg(p.plate).child(
                    img(self.path.clone())
                        .image_cache(&self.images)
                        .w(px(width))
                        .h(px(height)),
                )
            }))
    }
}
