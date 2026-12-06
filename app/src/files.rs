//! Draws files: the chips of what waits in a box, its attach button and drop target, the
//! files under the learner's message, a session's files where its words place them, and a
//! picture opened larger. Every picture is drawn from the bytes `picture::read` judged.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::confine::{self, FoundFile};
use crate::controls;
use crate::drafts::{self, Attached, Draft};
use crate::model;
use crate::picture::{self, Kept, Kind, Stamp, Verdict};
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
    pub draft: Draft,
    pub on_remove: OnIndex,
    pub on_pick: OnNothing,
    pub on_drop: OnPaths,
}

/// How waiting file chips and their refusal line look on their ground.
#[derive(Clone, Copy)]
pub struct ChipLook {
    pub bg: Hsla,
    pub border: Hsla,
    pub ink: Hsla,
    pub muted: Hsla,
    pub hover: Hsla,
    pub ring: Hsla,
    pub refused: Hsla,
    pub show_refused: bool,
}

impl ChipLook {
    /// On the paper of the home page or the thread.
    pub fn paper(p: Palette) -> ChipLook {
        ChipLook {
            bg: p.raised,
            border: p.rule2,
            ink: p.ink,
            muted: p.muted,
            hover: p.hover,
            ring: p.accent,
            refused: p.ink2,
            show_refused: true,
        }
    }

    /// Leaves refusal notices for a separate notice stack below the box.
    pub fn without_refused(mut self) -> ChipLook {
        self.show_refused = false;
        self
    }
}

/// The files waiting in a box, each with its name, size and a focusable remove button, a
/// picture shown small; and why the last one was refused when `look.show_refused` is set.
/// None for a box with neither.
pub fn chips(tray: &Tray, disabled: bool, look: ChipLook) -> Option<Div> {
    let draft = &tray.draft;
    let refused = look.show_refused.then(|| draft.refused.clone()).flatten();
    if draft.files.is_empty() && refused.is_none() {
        return None;
    }
    let chips = draft
        .files
        .iter()
        .enumerate()
        .map(|(index, file)| DraftChip {
            id: SharedString::from(format!("{}-remove-{index}", tray.id)),
            index,
            file: file.clone(),
            sending: draft.sending(index),
            disabled,
            on_remove: tray.on_remove.clone(),
            look,
        });
    Some(
        v_flex()
            .mb(px(8.))
            .gap(px(6.))
            .when(!draft.files.is_empty(), |el| {
                el.child(h_flex().flex_wrap().gap(px(6.)).children(chips))
            })
            .when_some(refused, |el, why| {
                el.child(
                    div()
                        .text_size(px(12.5))
                        .line_height(relative(1.4))
                        .text_color(look.refused)
                        .child(format!("Not attached: {why}")),
                )
            }),
    )
}

/// One file waiting in a box: its name, size and a remove button, and a picture shown
/// small when the window may draw it.
#[derive(IntoElement)]
struct DraftChip {
    id: SharedString,
    index: usize,
    file: Attached,
    sending: bool,
    disabled: bool,
    on_remove: OnIndex,
    look: ChipLook,
}

impl RenderOnce for DraftChip {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let DraftChip {
            id,
            index,
            file,
            sending,
            disabled,
            on_remove,
            look,
        } = self;
        let picture = match current(&file.path, window, cx) {
            Shown::Drawn(image) => Some(image),
            Shown::Reading | Shown::Refused(_) => None,
        };
        h_flex()
            .max_w(px(260.))
            .gap(px(8.))
            .items_center()
            .pl(px(if picture.is_some() { 4. } else { 10. }))
            .pr(px(4.))
            .py(px(4.))
            .rounded(px(8.))
            .border_1()
            .border_color(look.border)
            .bg(look.bg)
            .when_some(picture, |el, image| {
                el.child(
                    img(image)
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
                            .text_color(look.ink)
                            .child(file.name.clone()),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .line_height(px(14.))
                            .text_color(look.muted)
                            .child(drafts::size_words(file.size)),
                    ),
            )
            // A file on its way to opsi stays until the send is done.
            .when(!sending, |el| {
                let remove = div()
                    .id(id)
                    .role(Role::Button)
                    .aria_label(format!("Remove {}", file.name))
                    .flex_none()
                    .size(px(22.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(5.))
                    .text_size(px(14.))
                    .line_height(px(14.))
                    .map(|el| {
                        if disabled {
                            el.text_color(look.muted).opacity(0.45)
                        } else {
                            el.text_color(look.muted)
                                .cursor_pointer()
                                .hover(move |el| el.bg(look.hover).text_color(look.ink))
                                .active(move |el| el.bg(look.hover).text_color(look.ink))
                        }
                    })
                    .child("×");
                let remove = controls::focusable(remove, disabled, look.ring);
                el.child(
                    controls::tooltip(remove, "Remove file").when(!disabled, |el| {
                        el.on_click(move |_, window, cx| {
                            cx.stop_propagation();
                            on_remove(index, window, cx)
                        })
                    }),
                )
            })
    }
}

/// A picture as the window draws it: still being read, refused with why, or decoded from
/// the very bytes that were judged.
enum Shown {
    Reading,
    Refused(Verdict),
    Drawn(Arc<RenderImage>),
}

/// A picture read and decoded, or why it is not drawn.
type Read = Result<Arc<RenderImage>, Verdict>;

/// How many pictures stay decoded once a frame draws fewer, and how many bytes of them.
const KEPT_PICTURES: usize = 32;
const KEPT_PICTURE_BYTES: u64 = 256 * 1024 * 1024;

thread_local! {
    static PICTURES: RefCell<Kept<PathBuf, (Read, Option<Stamp>)>> =
        RefCell::new(Kept::new(KEPT_PICTURES, KEPT_PICTURE_BYTES));
    static READING: RefCell<HashSet<PathBuf>> = RefCell::default();
    static LOOKED: RefCell<HashMap<PathBuf, Instant>> = RefCell::default();
}

/// The picture at `path` as the window draws it. Its file is read once, away from the
/// window, judged by `picture::read`, and decoded from those same bytes, which are kept
/// decoded while they are drawn. GPUI's own loaders read a path again when they decode it,
/// so a file changed after it was judged would be drawn unjudged.
fn shown(path: &Path, window: &mut Window, cx: &mut App) -> Shown {
    end_frame_once_drawn(window, cx);
    let key = path.to_path_buf();
    if let Some((read, _)) = PICTURES.with(|all| all.borrow_mut().get(&key)) {
        return match read {
            Ok(image) => Shown::Drawn(image),
            Err(verdict) => Shown::Refused(verdict),
        };
    }
    if READING.with(|reading| reading.borrow_mut().insert(key.clone())) {
        let renderer = cx.svg_renderer();
        let path = key.clone();
        let read = cx
            .background_executor()
            .spawn(async move { decoded(&path, renderer) });
        window
            .spawn(cx, async move |cx| {
                let read = read.await;
                let weight = read.0.as_ref().map_or(0, |image| decoded_bytes(image));
                READING.with(|reading| reading.borrow_mut().remove(&key));
                PICTURES.with(|all| all.borrow_mut().keep(key, read, weight));
                let _ = cx.update(|window, _| window.refresh());
            })
            .detach();
    }
    Shown::Reading
}

/// How long a file in a box is drawn before its stamp is read again.
const LOOK_AGAIN: Duration = Duration::from_secs(1);

/// The picture at `path` as `shown` gives it, for a file in a box, which the learner may
/// change before it is sent: at most once every `LOOK_AGAIN`, the file's stamp is read
/// again away from the window, and a picture whose file changed is read again.
fn current(path: &Path, window: &mut Window, cx: &mut App) -> Shown {
    let shown = shown(path, window, cx);
    let now = Instant::now();
    let due = LOOKED.with(|looked| {
        let mut looked = looked.borrow_mut();
        if looked
            .get(path)
            .is_some_and(|at| now.duration_since(*at) < LOOK_AGAIN)
        {
            return false;
        }
        looked.retain(|_, at| now.duration_since(*at) < LOOK_AGAIN);
        looked.insert(path.to_path_buf(), now);
        true
    });
    if !due || matches!(shown, Shown::Reading) {
        return shown;
    }
    let key = path.to_path_buf();
    let path = key.clone();
    let stamp = cx
        .background_executor()
        .spawn(async move { picture::stamp(&path) });
    window
        .spawn(cx, async move |cx| {
            let stamp = stamp.await;
            let _ = cx.update(|window, cx| {
                let stale = PICTURES.with(|all| {
                    let mut all = all.borrow_mut();
                    match all.get(&key) {
                        Some((_, kept)) if kept != stamp => all.forget(&key),
                        _ => None,
                    }
                });
                if let Some((read, _)) = stale {
                    if let Ok(image) = read {
                        cx.drop_image(image, Some(window));
                    }
                    window.refresh();
                }
            });
        })
        .detach();
    shown
}

/// The picture at `path` read and judged, and decoded from the bytes judged, with the
/// file's stamp as it was read.
fn decoded(path: &Path, renderer: SvgRenderer) -> (Read, Option<Stamp>) {
    let checked = picture::read(path);
    let stamp = checked.stamp;
    (decode(checked, renderer), stamp)
}

fn decode(checked: picture::Checked, renderer: SvgRenderer) -> Read {
    let (kind, bytes) = checked.picture.ok_or(checked.verdict)?;
    let format = match kind {
        Kind::Png => ImageFormat::Png,
        Kind::Jpeg => ImageFormat::Jpeg,
        Kind::Gif => ImageFormat::Gif,
        Kind::Webp => ImageFormat::Webp,
    };
    let image = Image::from_bytes(format, bytes)
        .to_image_data(renderer)
        .map_err(|_| Verdict::Unreadable)?;
    let size = image.size(0);
    if size.width.0 <= 0 || size.height.0 <= 0 {
        return Err(Verdict::Unreadable);
    }
    Ok(image)
}

/// How many bytes a decoded picture holds, all its frames together.
fn decoded_bytes(image: &RenderImage) -> u64 {
    (0..image.frame_count())
        .filter_map(|frame| image.as_bytes(frame))
        .map(|bytes| bytes.len() as u64)
        .sum()
}

/// Once the frame being drawn is done, lets go of the pictures no recent frame drew, or of
/// all when it drew none, and takes each out of the window's textures, where GPUI keeps it
/// until told. The window's root calls this on every frame, so a frame that draws no
/// picture is seen too.
pub fn end_frame_once_drawn(window: &mut Window, cx: &mut App) {
    if !PICTURES.with(|all| all.borrow_mut().frame_needs_ending()) {
        return;
    }
    window.defer(cx, |window, cx| {
        let gone = PICTURES.with(|all| all.borrow_mut().end_frame());
        for image in gone.into_iter().filter_map(|(read, _)| read.ok()) {
            cx.drop_image(image, Some(window));
        }
    });
}

/// A picture's size in pixels, as decoded.
fn pixels(image: &RenderImage) -> (f32, f32) {
    let size = image.size(0);
    (size.width.0 as f32, size.height.0 as f32)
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
    disabled: bool,
}

pub fn attach_button(tray: &Tray, look: Look, disabled: bool) -> AttachButton {
    AttachButton {
        id: SharedString::from(format!("{}-attach", tray.id)),
        on_pick: tray.on_pick.clone(),
        look,
        disabled,
    }
}

/// The plus sign's arms: how long, and how thick.
const ARM: f32 = 12.;
const STROKE: f32 = 2.;

impl RenderOnce for AttachButton {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let look = self.look;
        let disabled = self.disabled;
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
        let on_click = self.on_pick;
        let el = div()
            .id(self.id)
            .role(Role::Button)
            .aria_label("Attach files")
            .relative()
            .flex_none()
            .size(px(CONTROL))
            .rounded_full()
            .bg(look.fill)
            .map(|el| {
                if disabled {
                    el.opacity(0.45)
                } else {
                    el.cursor_pointer()
                        .hover(move |el| el.bg(look.hover))
                        .active(move |el| el.bg(look.hover))
                }
            })
            .child(arm(ARM, STROKE))
            .child(arm(STROKE, ARM));
        let el = controls::focusable(el, disabled, look.ring);
        controls::tooltip(el, "Attach files").when(!disabled, |el| {
            el.on_click(move |_, window, cx| {
                cx.stop_propagation();
                on_click(window, cx)
            })
        })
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
    let picture = |index: usize| {
        let file = files.get(index)?;
        let found = full(index)?;
        file.media.starts_with("image/").then(|| LearnerPicture {
            id: id.to_string(),
            index,
            path: found.path,
            file: file.clone(),
            shelf: shelf.clone(),
            p,
        })
    };
    let pictures = (0..files.len()).filter_map(picture);
    let others = files
        .iter()
        .enumerate()
        .filter(|(index, _)| picture(*index).is_none());
    let rows = others.map(|(index, file)| {
        let path = full(index).map(|found| found.path);
        h_flex().child(file_row(
            id,
            index,
            file,
            path,
            Some(shelf.on_open.clone()),
            None,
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

/// A picture under the learner's message: small, opening larger; a row that says why when
/// the window may not draw it.
#[derive(IntoElement)]
struct LearnerPicture {
    id: String,
    index: usize,
    path: PathBuf,
    file: Attachment,
    shelf: Shelf,
    p: Palette,
}

impl RenderOnce for LearnerPicture {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = self.p;
        let frame = div()
            .id(SharedString::from(format!(
                "{}-picture-{}",
                self.id, self.index
            )))
            .flex_none()
            .w(px(180.))
            .h(px(120.))
            .rounded(px(8.))
            .border_1()
            .border_color(p.rule2)
            .p(px(2.))
            .bg(p.sunk);
        match shown(&self.path, window, cx) {
            Shown::Drawn(image) => {
                let on_view = self.shelf.on_view.clone();
                let (path, file) = (self.path, self.file);
                let el = frame
                    .role(Role::Button)
                    .aria_label(format!("Open {}", file.name))
                    .cursor_pointer()
                    .hover(|el| el.border_color(p.ink2))
                    .child(
                        div()
                            .size_full()
                            .rounded(px(6.))
                            .overflow_hidden()
                            .child(img(image).size_full().object_fit(ObjectFit::Contain)),
                    );
                controls::focusable(el, false, p.accent)
                    .on_click(move |_, window, cx| on_view(&path, &file, window, cx))
                    .into_any_element()
            }
            Shown::Reading => frame.into_any_element(),
            Shown::Refused(verdict) => file_row(
                &self.id,
                self.index,
                &self.file,
                Some(self.path),
                Some(self.shelf.on_open.clone()),
                not_shown(verdict, &self.file.media),
                p,
            )
            .into_any_element(),
        }
    }
}

/// Why a picture shows as a row, in words, by what the window found in its bytes and the
/// kind opsi logged it as.
fn not_shown(verdict: Verdict, media: &str) -> Option<&'static str> {
    match verdict {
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
    on_open: Option<OnPath>,
    note: Option<&str>,
    p: Palette,
) -> Stateful<Div> {
    let lost = path.is_none();
    let opens = path.zip(on_open);
    let el = h_flex()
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
        .text_color(p.muted)
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_size(px(13.))
                .text_color(p.ink)
                .child(file.name.clone()),
        )
        .child(div().flex_none().text_size(px(12.)).child(format!(
            "{} · {}{}",
            drafts::type_words(&file.media),
            drafts::size_words(file.size),
            match (lost, note) {
                (true, _) => " · not found in the study folder".to_string(),
                (false, Some(note)) => format!(" · {note}"),
                (false, None) => String::new(),
            }
        )));
    match opens {
        Some((path, on_open)) => controls::focusable(
            el.role(Role::Button)
                .cursor_pointer()
                .hover(|el| el.bg(p.hover).text_color(p.ink2))
                .active(|el| el.bg(p.selected).text_color(p.ink2)),
            false,
            p.accent,
        )
        .on_click(move |_, window, cx| on_open(&path, window, cx)),
        None => el,
    }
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

impl RenderOnce for SessionFile {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = Palette::get(cx);
        let room = (f32::from(self.widths.widest) - 2. * PLATE_INSET).max(0.);
        let shown = match &self.found {
            Some(found) if self.file.media.starts_with("image/") => {
                Some(shown(&found.path, window, cx))
            }
            _ => None,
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
        match (shown, path) {
            (Some(Shown::Drawn(image)), Some(path)) => {
                let tallest = f32::from(window.viewport_size().height) - PANE_CHROME;
                let (width, height) = model::fit(
                    self.file.drawn_size(pixels(&image)),
                    (room, tallest.max(SHORTEST) - 2. * PLATE_INSET),
                );
                let file = self.file.clone();
                let on_view = self.shelf.on_view.clone();
                let picture = div()
                    .id(SharedString::from(format!(
                        "{}-picture-{}",
                        self.id, self.index
                    )))
                    .role(Role::Button)
                    .aria_label(format!("Open {}", file.name))
                    .p(px(PLATE_INSET - 1.))
                    .rounded(px(8.))
                    .border_1()
                    .border_color(p.rule2)
                    .bg(p.plate)
                    .cursor_pointer()
                    .hover(|el| el.border_color(p.ink2))
                    .child(img(image).w(px(width)).h(px(height)));
                v_flex()
                    .w(self.widths.widest)
                    .my(px(14.))
                    .items_center()
                    .child(
                        controls::focusable(picture, false, p.accent)
                            .on_click(move |_, window, cx| on_view(&path, &file, window, cx)),
                    )
                    .children(caption.map(|caption| caption.text_center()))
            }
            // Still being read: as tall as a short picture, so the words below move little.
            (Some(Shown::Reading), Some(_)) => v_flex()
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
            (shown, path) => {
                let may_open = self.found.as_ref().is_some_and(|found| found.may_open);
                let note = match shown {
                    Some(Shown::Refused(verdict)) => not_shown(verdict, &self.file.media),
                    _ => None,
                };
                let file = self.file.clone();
                let on_open = self.shelf.on_open.clone();
                // Its bytes are checked as it is opened, not when the thread was read.
                let opens: OnPath = Rc::new(move |path, window, cx| {
                    if confine::system_opens(&file, path) {
                        on_open(path, window, cx)
                    }
                });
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
                                may_open.then_some(opens),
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
    close_focus: FocusHandle,
    on_close: OnNothing,
}

pub fn viewer(
    (path, file): &(PathBuf, Attachment),
    close_focus: FocusHandle,
    on_close: OnNothing,
) -> Viewer {
    Viewer {
        path: path.clone(),
        file: file.clone(),
        close_focus,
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
        let shown = match shown(&self.path, window, cx) {
            Shown::Drawn(image) => {
                let size = model::fit(self.file.drawn_size(pixels(&image)), (room_w, room_h));
                Some((image, size))
            }
            Shown::Reading | Shown::Refused(_) => None,
        };
        let on_close = self.on_close;
        let on_button = on_close.clone();
        let close = controls::with_focus(
            controls::with_shortcut(
                controls::quiet_button("viewer-close", "Close", p),
                "Close",
                model::KEY_CLOSE,
            ),
            &self.close_focus,
            false,
        )
        .on_click(move |_, window, cx| {
            cx.stop_propagation();
            on_button(window, cx)
        });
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
            .child(div().absolute().top(px(16.)).right(px(16.)).child(close))
            .children(shown.map(|(image, (width, height))| {
                div()
                    .p(px(PLATE_INSET))
                    .rounded(px(8.))
                    .bg(p.plate)
                    .child(img(image).w(px(width)).h(px(height)))
            }))
    }
}
