//! Files in the boxes: picking, dropping and pasting them, removing them, the app's own
//! copies of pasted pictures, and where the thread finds a message's files.

use std::path::PathBuf;
use std::rc::Rc;

use gpui_kit::*;

use crate::drafts::{self, Attached, Which};
use crate::files::{Shelf, Tray};

use super::Workspace;
use super::layout::NARROW;

impl Workspace {
    /// Where the thread finds a message's files, and how it opens them.
    pub(super) fn shelf(&self, cx: &mut Context<Self>) -> Option<Shelf> {
        self.opsi.vault()?;
        let viewer = cx.entity();
        Some(Shelf {
            files: self.attachment_files.clone(),
            images: self.images.clone(),
            on_view: Rc::new(move |path, file, _, cx| {
                viewer.update(cx, |this, cx| {
                    this.viewing = Some((path.to_path_buf(), file.clone()));
                    cx.notify();
                })
            }),
            on_open: Rc::new(|path, _, cx| cx.open_with_system(path)),
        })
    }

    /// A box's files and what can be done with them; none from an opsi that cannot
    /// attach files.
    pub(super) fn tray(
        &self,
        which: Which,
        id: &'static str,
        cx: &mut Context<Self>,
    ) -> Option<Tray> {
        self.limits?;
        let remove = cx.entity();
        let pick = cx.entity();
        let drop = cx.entity();
        Some(Tray {
            id,
            images: self.images.clone(),
            draft: self.drafts.get(&which).cloned().unwrap_or_default(),
            on_remove: Rc::new(move |index, _, cx| {
                remove.update(cx, |this, cx| this.remove_file(which, index, cx))
            }),
            on_pick: Rc::new(move |window, cx| {
                pick.update(cx, |this, cx| this.pick_files(which, window, cx))
            }),
            on_drop: Rc::new(move |paths, _, cx| {
                drop.update(cx, |this, cx| this.add_files(which, paths, cx))
            }),
        })
    }

    /// Files wait in the box.
    pub(super) fn has_files(&self, which: Which) -> bool {
        self.drafts
            .get(&which)
            .is_some_and(|draft| !draft.is_empty())
    }

    fn add_files(&mut self, which: Which, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        self.attach(which, paths, Vec::new(), cx);
    }

    /// Looks at the files and writes the pasted pictures away from the window, then puts
    /// each in the box, or says why it cannot go.
    fn attach(
        &mut self,
        which: Which,
        paths: Vec<PathBuf>,
        pictures: Vec<Image>,
        cx: &mut Context<Self>,
    ) {
        cx.spawn(async move |this, cx| {
            let found =
                cx.background_executor()
                    .spawn(async move {
                        let mut found: Vec<Result<Attached, String>> = pictures
                            .iter()
                            .map(|picture| {
                                keep_picture(picture).map_err(|error| {
                                    format!("the pasted picture could not be kept: {error:#}")
                                })
                            })
                            .collect();
                        found.extend(paths.into_iter().map(|path| {
                            match std::fs::metadata(&path) {
                                Ok(meta) if meta.is_file() => {
                                    Ok(Attached::new(path, meta.len(), false))
                                }
                                Ok(_) => Err(format!(
                                    "{} is a folder, not a file; attach the files in it",
                                    path.display()
                                )),
                                Err(error) => {
                                    Err(format!("{} cannot be read: {error}", path.display()))
                                }
                            }
                        }));
                        found
                    })
                    .await;
            let kept: Vec<Attached> = found.iter().flatten().cloned().collect();
            let added = this.update(cx, |this, cx| {
                let limits = this.limits;
                let unused = this.drafts.entry(which).or_default().add_all(found, limits);
                discard_later(unused, cx);
                if which == Which::Thread {
                    let text = this.reply_box.read(cx).value().to_string();
                    let now = this.recipient();
                    this.box_state(which).attached(&text, &now);
                }
                cx.notify();
            });
            // The window went away meanwhile: nothing holds the app's own copies now.
            if added.is_err() {
                kept.iter().for_each(drafts::discard);
            }
        })
        .detach();
    }

    /// Empties boxes of their files, removing the app's own copies.
    pub(super) fn clear_drafts(&mut self, boxes: &[Which], cx: &mut Context<Self>) {
        for which in boxes {
            let gone = self.drafts.entry(*which).or_default().clear();
            discard_later(gone, cx);
        }
    }

    /// Takes a file off, which changes the draft as typing does.
    fn remove_file(&mut self, which: Which, index: usize, cx: &mut Context<Self>) {
        if let Some(file) = self.drafts.entry(which).or_default().remove(index) {
            discard_later(vec![file], cx);
        }
        if which == Which::Thread {
            let text = self.reply_box.read(cx).value().to_string();
            let now = self.recipient();
            self.box_state(which).changed(&text, &now);
            self.rebuild(cx);
        } else {
            self.notices.wrote();
        }
        cx.notify();
    }

    fn pick_files(&mut self, which: Which, window: &mut Window, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("Attach".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let picked = picked.await;
            let _ = this.update(cx, |this, cx| match picked {
                Ok(Ok(Some(paths))) => this.add_files(which, paths, cx),
                Ok(Err(error)) => {
                    this.drafts.entry(which).or_default().refused = Some(format!(
                        "the file picker could not open: {}; drop the files on the box or paste them instead",
                        format!("{error:#}").trim_end_matches('.')
                    ));
                    cx.notify();
                }
                _ => {}
            });
        })
        .detach();
    }

    /// The box that has the keyboard's focus and shows; none while a sheet, the picture
    /// viewer or the folded day column covers the boxes.
    fn focused_box(&self, window: &Window, cx: &App) -> Option<Which> {
        if self.overlaid(window) {
            return None;
        }
        self.box_with_focus(window, cx)
    }

    /// Something covers the boxes of the view: Subjects, Settings, the picture viewer, or
    /// the day column open over the thread.
    fn overlaid(&self, window: &Window) -> bool {
        let narrow = window.viewport_size().width < px(NARROW);
        let folded = narrow || self.drawer_open(&self.recipient());
        let settings = self.settings.is_some() && self.home == Some(true);
        let day = self.day_open && folded && self.home != Some(true) && self.room().is_none();
        self.subjects.is_some() || settings || self.viewing.is_some() || day
    }

    /// The box that has the keyboard's focus, whether it shows or not.
    pub(super) fn box_with_focus(&self, window: &Window, cx: &App) -> Option<Which> {
        [Which::Thread, Which::Dean, Which::Answer, Which::Ask]
            .into_iter()
            .find(|which| {
                self.field(*which)
                    .read(cx)
                    .focus_handle(cx)
                    .is_focused(window)
            })
    }

    /// Ctrl+V with a picture or copied files on the clipboard attaches them to the
    /// focused box; with text, the box pastes the text as ever. True when it took them.
    pub(super) fn paste_files(&mut self, window: &Window, cx: &mut Context<Self>) -> bool {
        if self.limits.is_none() {
            return false;
        }
        let Some(which) = self.focused_box(window, cx) else {
            return false;
        };
        let Some(item) = cx.read_from_clipboard() else {
            return false;
        };
        let mut paths = Vec::new();
        let mut pictures = Vec::new();
        for entry in item.entries() {
            match entry {
                ClipboardEntry::Image(image) => pictures.push(image.clone()),
                ClipboardEntry::ExternalPaths(found) => paths.extend(found.paths().iter().cloned()),
                ClipboardEntry::String(text) => {
                    paths.extend(drafts::pasted_paths(text.text()).unwrap_or_default())
                }
            }
        }
        // A picture or files may come with words beside them, such as a file's name: the
        // files are what was copied. Words alone paste as words.
        if pictures.is_empty() && paths.is_empty() {
            return false;
        }
        self.attach(which, paths, pictures, cx);
        true
    }
}

/// Keeps a pasted picture for opsi to copy when it is sent: see `drafts::keep_picture`.
fn keep_picture(picture: &Image) -> anyhow::Result<Attached> {
    let extension = match picture.format {
        ImageFormat::Png => "png",
        ImageFormat::Jpeg => "jpg",
        ImageFormat::Webp => "webp",
        ImageFormat::Gif => "gif",
        ImageFormat::Svg => "svg",
        ImageFormat::Bmp => "bmp",
        ImageFormat::Tiff => "tiff",
        ImageFormat::Ico => "ico",
        ImageFormat::Pnm => "pnm",
    };
    drafts::keep_picture(&picture.bytes, extension, picture.id, &std::env::temp_dir())
}

/// Removes the app's own copies of pasted pictures, away from the window.
pub(super) fn discard_later(files: Vec<Attached>, cx: &App) {
    if files.iter().all(|file| !file.temporary) {
        return;
    }
    cx.background_executor()
        .spawn(async move { files.iter().for_each(drafts::discard) })
        .detach();
}
