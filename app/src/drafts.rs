//! Files the learner attaches to a box before sending: the limits opsi gives, worded as
//! opsi words its refusals, what stays when a send is refused, and the app's own copies
//! of pasted pictures. No GPUI here.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use anyhow::{Context as _, Result};

use crate::picture::{self, Verdict};
use crate::views::Limits;

/// A box that sends to a session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Which {
    /// The thread's reply box.
    Thread,
    /// The home page's box to the dean.
    Dean,
    /// The exam room's answer field.
    Answer,
    /// The exam room's field for asking about a question.
    Ask,
}

/// One file waiting in a box.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attached {
    pub path: PathBuf,
    /// The name the chip shows: the file's own.
    pub name: String,
    pub size: u64,
    /// A picture the chip can show small: one the window may draw, by its bytes. Reading
    /// them is why a file is put in a box away from the window.
    pub image: bool,
    /// The app wrote it, from a pasted picture, and removes it once it is sent or taken
    /// off.
    pub temporary: bool,
    /// What a pasted picture holds, so the same one pasted again is one file.
    pub content: Option<u64>,
}

impl Attached {
    pub fn new(path: PathBuf, size: u64, temporary: bool) -> Attached {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.display().to_string());
        Attached {
            image: picture::verdict(&path) == Verdict::Draw,
            name,
            size,
            temporary,
            content: None,
            path,
        }
    }
}

/// Names each pasted picture's folder apart from every other this run.
static PASTED: AtomicU64 = AtomicU64::new(0);

/// Keeps a pasted picture's `bytes` in a folder of its own under `root`, only the learner
/// able to read it, for opsi to copy when it is sent. `content` tells it from another.
pub fn keep_picture(bytes: &[u8], extension: &str, content: u64, root: &Path) -> Result<Attached> {
    let count = PASTED.fetch_add(1, Ordering::Relaxed);
    let folder = root.join(format!("opsimath-{}-{count}", std::process::id()));
    let mut builder = std::fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder
        .create(&folder)
        .with_context(|| format!("creating {}", folder.display()))?;
    let path = folder.join(format!("pasted-image.{extension}"));
    std::fs::write(&path, bytes).with_context(|| format!("writing {}", path.display()))?;
    let mut file = Attached::new(path, bytes.len() as u64, true);
    file.content = Some(content);
    Ok(file)
}

/// Removes the app's own copy of a pasted picture, and its folder; a file the learner
/// chose is left alone.
pub fn discard(file: &Attached) {
    if !file.temporary {
        return;
    }
    let _ = std::fs::remove_file(&file.path);
    if let Some(folder) = file.path.parent() {
        let _ = std::fs::remove_dir(folder);
    }
}

/// The files of one box, why the last one was refused, and those a send is taking.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Draft {
    pub files: Vec<Attached>,
    pub refused: Option<String>,
    /// The files of the send on its way: they stay until it is done.
    on_the_way: Vec<PathBuf>,
}

impl Draft {
    /// Adds a file unless it is in the box already, or opsi's limits would refuse it, and
    /// says why then. With no limits known, opsi decides when the message is sent.
    pub fn add(&mut self, file: Attached, limits: Option<Limits>) -> bool {
        let same = |f: &Attached| {
            f.path == file.path || (f.content.is_some() && f.content == file.content)
        };
        if self.files.iter().any(same) {
            return false;
        }
        if let Some(why) = limits.and_then(|limits| refusal(&self.files, &file, limits)) {
            self.refused = Some(why);
            return false;
        }
        self.files.push(file);
        true
    }

    /// Adds one batch of files, dropped, pasted or picked together, keeping why any of
    /// them could not go. Hands back those that did not go in, for the app's own to be
    /// removed.
    pub fn add_all(
        &mut self,
        found: Vec<Result<Attached, String>>,
        limits: Option<Limits>,
    ) -> Vec<Attached> {
        self.refused = None;
        let mut why = None;
        let mut unused = Vec::new();
        for file in found {
            match file {
                Ok(file) => {
                    if !self.add(file.clone(), limits) {
                        why = why.or(self.refused.take());
                        unused.push(file);
                    }
                }
                Err(reason) => why = why.or(Some(reason)),
            }
        }
        self.refused = why;
        unused
    }

    /// Takes one file off; a temporary one is handed back to be removed. A file on its
    /// way to opsi stays.
    pub fn remove(&mut self, index: usize) -> Option<Attached> {
        if self.sending(index) {
            return None;
        }
        self.refused = None;
        (index < self.files.len()).then(|| self.files.remove(index))
    }

    /// The file at `index` is on its way to opsi.
    pub fn sending(&self, index: usize) -> bool {
        self.files
            .get(index)
            .is_some_and(|f| self.on_the_way.contains(&f.path))
    }

    /// Starts a send: the files it passes to opsi, which stay until it is done.
    pub fn begin_send(&mut self) -> Vec<PathBuf> {
        self.on_the_way = self.files.iter().map(|f| f.path.clone()).collect();
        self.on_the_way.clone()
    }

    /// After a send: delivered, the files it took go and the temporary ones are handed
    /// back to be removed; refused, they stay with the text for the learner to send
    /// again. Files attached meanwhile stay for the next message.
    pub fn sent(&mut self, delivered: bool) -> Vec<Attached> {
        let taken = std::mem::take(&mut self.on_the_way);
        if !delivered {
            return Vec::new();
        }
        self.refused = None;
        let (gone, kept) = std::mem::take(&mut self.files)
            .into_iter()
            .partition(|f| taken.contains(&f.path));
        self.files = kept;
        gone.into_iter()
            .filter(|f: &Attached| f.temporary)
            .collect()
    }

    /// Empties the box, handing back the temporary files to be removed.
    pub fn clear(&mut self) -> Vec<Attached> {
        self.refused = None;
        self.on_the_way.clear();
        std::mem::take(&mut self.files)
            .into_iter()
            .filter(|f| f.temporary)
            .collect()
    }

    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }
}

/// Why opsi would refuse `file` beside `files`, in opsi's words.
fn refusal(files: &[Attached], file: &Attached, limits: Limits) -> Option<String> {
    let count = files.len() + 1;
    if count > limits.max_files {
        return Some(format!(
            "a message takes at most {} attached files and this one has {count}; send the rest in \
             another message, or raise max_attachments under [learner] in opsimath.toml",
            limits.max_files
        ));
    }
    if file.size > limits.max_mb.saturating_mul(1_000_000) {
        return Some(format!(
            "{} is {}, over the limit of {} MB a file; send a smaller file, or raise \
             max_attachment_mb under [learner] in opsimath.toml",
            file.name,
            size_past(file.size, limits.max_mb),
            limits.max_mb
        ));
    }
    None
}

/// A size in megabytes with as few decimals as show it is over `max_mb`, as opsi gives it.
fn size_past(bytes: u64, max_mb: u64) -> String {
    let megabytes = bytes as f64 / 1_000_000.0;
    for decimals in 0..6 {
        let text = format!("{megabytes:.decimals$}");
        if text.parse::<f64>().is_ok_and(|shown| shown > max_mb as f64) {
            return format!("{text} MB");
        }
    }
    format!("{megabytes:.6} MB")
}

/// A file's size for a chip or a row: bytes, kB or MB of 1,000, as opsi counts them.
pub fn size_words(bytes: u64) -> String {
    match bytes {
        0..1_000 => format!("{bytes} B"),
        1_000..1_000_000 => format!("{:.0} kB", bytes as f64 / 1_000.0),
        _ => {
            let megabytes = bytes as f64 / 1_000_000.0;
            if megabytes < 10.0 {
                format!("{megabytes:.1} MB")
            } else {
                format!("{megabytes:.0} MB")
            }
        }
    }
}

/// A media type in the learner's words: "PNG image", "text", or the type itself.
pub fn type_words(media: &str) -> String {
    match media.split_once('/') {
        Some(("image", "svg+xml")) => "SVG image".to_string(),
        Some(("image", kind)) => format!("{} image", kind.to_ascii_uppercase()),
        Some(("text", _)) => "text".to_string(),
        Some(("application", "pdf")) => "PDF".to_string(),
        Some(("application", "octet-stream")) => "file".to_string(),
        _ => media.to_string(),
    }
}

/// The files a pasted text names, when every line of it is a `file://` address on this
/// machine: what a file manager puts on the clipboard when files are copied. Whether
/// each is a file is for the background to find out.
pub fn pasted_paths(text: &str) -> Option<Vec<PathBuf>> {
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#') && *l != "copy" && *l != "cut")
        .collect();
    if lines.is_empty() {
        return None;
    }
    lines
        .iter()
        .map(|line| {
            let rest = line.strip_prefix("file://")?;
            let rest = rest.strip_prefix("localhost").unwrap_or(rest);
            rest.starts_with('/')
                .then(|| path_from_bytes(unescape(rest)))
        })
        .collect()
}

/// A path from its bytes: as they are on Unix, where a name need not be UTF-8.
fn path_from_bytes(bytes: Vec<u8>) -> PathBuf {
    #[cfg(unix)]
    {
        PathBuf::from(<std::ffi::OsString as std::os::unix::ffi::OsStringExt>::from_vec(bytes))
    }
    #[cfg(not(unix))]
    {
        PathBuf::from(String::from_utf8_lossy(&bytes).into_owned())
    }
}

/// `%20` and the like in a file address, back to their bytes.
fn unescape(text: &str) -> Vec<u8> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        let hex = bytes
            .get(index + 1..index + 3)
            .and_then(|h| std::str::from_utf8(h).ok())
            .and_then(|h| u8::from_str_radix(h, 16).ok());
        match (bytes[index], hex) {
            (b'%', Some(byte)) => {
                out.push(byte);
                index += 3;
            }
            (byte, _) => {
                out.push(byte);
                index += 1;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{Attached, Draft, discard, keep_picture, pasted_paths, size_words, type_words};
    use crate::views::Limits;
    use std::path::PathBuf;

    fn file(path: &str, size: u64) -> Attached {
        Attached::new(PathBuf::from(path), size, false)
    }

    const LIMITS: Limits = Limits {
        max_files: 2,
        max_mb: 1,
    };

    #[test]
    fn a_chip_shows_a_picture_only_when_its_bytes_make_one_the_window_may_draw() {
        let dir = std::env::temp_dir().join(format!("opsimath-chips-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let png = |width: u32, height: u32| {
            let mut bytes = b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR".to_vec();
            bytes.extend_from_slice(&width.to_be_bytes());
            bytes.extend_from_slice(&height.to_be_bytes());
            bytes
        };
        let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="9" height="9"><image href="/etc/passwd"/></svg>"#;
        for (name, bytes, shown) in [
            ("shot.png", png(800, 600), true),
            ("panorama.png", png(20_000, 1_000), false),
            ("screenshot", png(800, 600), true),
            ("linked.png", svg.to_vec(), false),
            ("notes.png", b"just words".to_vec(), false),
        ] {
            let path = dir.join(name);
            std::fs::write(&path, bytes).unwrap();
            assert_eq!(Attached::new(path, 1, false).image, shown, "{name}");
        }
    }

    #[test]
    fn each_file_goes_to_opsi_as_it_is() {
        let mut draft = Draft::default();
        assert!(draft.begin_send().is_empty());
        draft.add(file("/tmp/a b.png", 10), Some(LIMITS));
        draft.add(file("/home/x/notes.txt", 10), Some(LIMITS));
        assert_eq!(
            draft.begin_send(),
            [
                PathBuf::from("/tmp/a b.png"),
                PathBuf::from("/home/x/notes.txt")
            ]
        );
        assert!(
            !draft.files[0].image,
            "a file that cannot be read shows no picture"
        );
        assert!(
            !draft.add(file("/tmp/a b.png", 10), None),
            "the same file twice is one file"
        );
    }

    #[test]
    fn a_file_over_opsis_limits_is_refused_at_once_in_opsis_words() {
        let mut draft = Draft::default();
        assert!(!draft.add(file("/v/big.mp4", 1_040_000), Some(LIMITS)));
        assert_eq!(
            draft.refused.as_deref(),
            Some(
                "big.mp4 is 1.04 MB, over the limit of 1 MB a file; send a smaller file, or raise \
                 max_attachment_mb under [learner] in opsimath.toml"
            )
        );
        draft.add_all(vec![Ok(file("/v/a", 1))], Some(LIMITS));
        assert_eq!(
            draft.refused, None,
            "the next files that fit clear the refusal"
        );
        assert!(draft.add(file("/v/b", 1), Some(LIMITS)));
        assert!(!draft.add(file("/v/c", 1), Some(LIMITS)));
        assert!(
            draft
                .refused
                .as_deref()
                .unwrap()
                .starts_with("a message takes at most 2 attached files and this one has 3; ")
        );
        assert_eq!(draft.files.len(), 2);

        let mut open = Draft::default();
        assert!(
            open.add(file("/v/big.mp4", 9_000_000_000), None),
            "with no limits known, opsi decides on sending"
        );
    }

    #[test]
    fn a_refused_send_keeps_the_files_and_a_delivered_one_clears_them() {
        let mut draft = Draft::default();
        draft.add(file("/v/a.txt", 1), None);
        draft.add(
            Attached::new(PathBuf::from("/tmp/opsimath-1/pasted-image.png"), 5, true),
            None,
        );
        draft.begin_send();
        assert!(draft.sent(false).is_empty());
        assert_eq!(
            draft.files.len(),
            2,
            "refused: the chips stay with the text"
        );
        draft.begin_send();
        let gone = draft.sent(true);
        assert!(draft.is_empty());
        assert_eq!(
            gone.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(),
            ["pasted-image.png"],
            "only the app's own copy of a pasted picture is removed"
        );
    }

    #[test]
    fn taking_a_file_off_hands_back_a_temporary_one() {
        let mut draft = Draft::default();
        draft.add(Attached::new(PathBuf::from("/tmp/p.png"), 5, true), None);
        assert!(draft.remove(3).is_none());
        assert!(draft.remove(0).unwrap().temporary);
        assert!(draft.is_empty());
    }

    #[test]
    fn sizes_and_types_read_plainly() {
        assert_eq!(size_words(303), "303 B");
        assert_eq!(size_words(48_200), "48 kB");
        assert_eq!(size_words(2_450_000), "2.5 MB");
        assert_eq!(size_words(20_000_000), "20 MB");
        assert_eq!(type_words("image/png"), "PNG image");
        assert_eq!(type_words("image/svg+xml"), "SVG image");
        assert_eq!(type_words("text/plain"), "text");
        assert_eq!(type_words("application/octet-stream"), "file");
        assert_eq!(type_words("application/zip"), "application/zip");
    }

    #[test]
    fn copied_files_paste_as_files_without_reading_the_disk() {
        assert_eq!(
            pasted_paths("copy\nfile:///home/a/My%20notes.txt\n"),
            Some(vec![PathBuf::from("/home/a/My notes.txt")])
        );
        assert_eq!(
            pasted_paths("file://localhost/home/a/b.png"),
            Some(vec![PathBuf::from("/home/a/b.png")]),
            "a file address that names this machine"
        );
        assert_eq!(pasted_paths("file://elsewhere/home/a/b.png"), None);
        assert_eq!(pasted_paths("file:///a\njust some words"), None);
        assert_eq!(pasted_paths("just some words"), None);
        assert_eq!(pasted_paths(""), None);
    }

    #[test]
    #[cfg(unix)]
    fn a_copied_files_name_that_is_not_utf8_stays_as_it_is() {
        use std::os::unix::ffi::OsStringExt;
        assert_eq!(
            pasted_paths("file:///tmp/caf%E9.png"),
            Some(vec![PathBuf::from(std::ffi::OsString::from_vec(
                b"/tmp/caf\xe9.png".to_vec()
            ))])
        );
    }

    #[test]
    fn a_file_already_in_the_box_is_ignored_before_any_limit() {
        let mut draft = Draft::default();
        draft.add(file("/v/a.txt", 1), Some(LIMITS));
        draft.add(file("/v/b.txt", 1), Some(LIMITS));
        assert!(!draft.add(file("/v/a.txt", 1), Some(LIMITS)));
        assert_eq!(draft.refused, None, "the same file again is no third file");
    }

    #[test]
    fn a_refusal_in_a_batch_stays_when_the_files_after_it_go_in() {
        let mut draft = Draft::default();
        let unused = draft.add_all(
            vec![
                Ok(file("/v/big.mp4", 5_000_000)),
                Err("/v/folder is a folder, not a file; attach the files in it".into()),
                Ok(file("/v/small.txt", 1)),
            ],
            Some(LIMITS),
        );
        assert_eq!(draft.files.len(), 1);
        assert!(
            draft
                .refused
                .as_deref()
                .unwrap()
                .starts_with("big.mp4 is 5 MB"),
            "{:?}",
            draft.refused
        );
        assert_eq!(
            unused.len(),
            1,
            "the file that did not go in, to remove if the app's"
        );
        draft.add_all(vec![Ok(file("/v/c.txt", 1))], Some(LIMITS));
        assert_eq!(draft.refused, None, "a new batch starts clean");
    }

    #[test]
    fn the_same_picture_pasted_twice_is_one_file_and_each_paste_its_own() {
        let root = std::env::temp_dir().join(format!("opsimath-pictures-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let first = keep_picture(b"png", "png", 7, &root).unwrap();
        let again = keep_picture(b"png", "png", 7, &root).unwrap();
        assert_ne!(first.path, again.path, "a folder of its own each time");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(first.path.parent().unwrap())
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o700, "only the learner may read it");
        }
        let mut draft = Draft::default();
        assert!(draft.add(first.clone(), None));
        assert!(!draft.add(again.clone(), None), "the same picture again");
        discard(&again);
        assert!(first.path.exists(), "the chip's own file stays");
        assert!(!again.path.exists() && !again.path.parent().unwrap().exists());
        discard(&first);
        assert!(!first.path.exists());
        discard(&file("/v/kept.txt", 1));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn files_on_their_way_stay_and_only_they_go_once_delivered() {
        let mut draft = Draft::default();
        draft.add(
            Attached::new(PathBuf::from("/tmp/o-1/p.png"), 5, true),
            None,
        );
        let sending = draft.begin_send();
        assert_eq!(sending, [PathBuf::from("/tmp/o-1/p.png")]);
        assert!(draft.sending(0));
        assert!(draft.remove(0).is_none(), "opsi still reads it");
        draft.add(
            Attached::new(PathBuf::from("/tmp/o-2/q.png"), 5, true),
            None,
        );
        let gone = draft.sent(true);
        assert_eq!(
            gone.iter().map(|f| f.path.clone()).collect::<Vec<_>>(),
            [PathBuf::from("/tmp/o-1/p.png")]
        );
        assert_eq!(
            draft
                .files
                .iter()
                .map(|f| f.path.clone())
                .collect::<Vec<_>>(),
            [PathBuf::from("/tmp/o-2/q.png")],
            "the file attached meanwhile waits for the next message"
        );
        assert!(!draft.sending(0));
        draft.begin_send();
        assert!(draft.sent(false).is_empty());
        assert_eq!(draft.files.len(), 1);
        assert!(draft.remove(0).is_some(), "refused: it may come off again");
    }
}
