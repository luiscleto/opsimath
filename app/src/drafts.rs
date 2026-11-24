//! Files the learner attaches to a box before sending: the limits opsi gives, worded as
//! opsi words its refusals, and what stays when a send is refused. No GPUI here.

use std::path::{Path, PathBuf};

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
    /// A picture the chip can show small.
    pub image: bool,
    /// The app wrote it, from a pasted picture, and removes it once it is sent or taken
    /// off.
    pub temporary: bool,
}

impl Attached {
    pub fn new(path: PathBuf, size: u64, temporary: bool) -> Attached {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.display().to_string());
        Attached {
            image: is_image(&path),
            name,
            size,
            temporary,
            path,
        }
    }
}

/// By the extension alone, for the chip's thumbnail; opsi decides the type it records.
pub fn is_image(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| {
        matches!(
            e.to_ascii_lowercase().as_str(),
            "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp"
        )
    })
}

/// The files of one box, and why the last one was refused.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Draft {
    pub files: Vec<Attached>,
    pub refused: Option<String>,
}

impl Draft {
    /// Adds a file unless opsi's limits would refuse it, and says why then. With no
    /// limits known, opsi decides when the message is sent.
    pub fn add(&mut self, file: Attached, limits: Option<Limits>) -> bool {
        if let Some(why) = limits.and_then(|limits| refusal(&self.files, &file, limits)) {
            self.refused = Some(why);
            return false;
        }
        if self.files.iter().any(|f| f.path == file.path) {
            return false;
        }
        self.refused = None;
        self.files.push(file);
        true
    }

    /// Takes one file off; a temporary one is handed back to be removed.
    pub fn remove(&mut self, index: usize) -> Option<Attached> {
        self.refused = None;
        (index < self.files.len()).then(|| self.files.remove(index))
    }

    /// The `--attach` arguments a send passes to opsi, one per file.
    pub fn args(&self) -> Vec<String> {
        self.files
            .iter()
            .flat_map(|f| ["--attach".to_string(), f.path.display().to_string()])
            .collect()
    }

    /// After a send: delivered, the files go and the temporary ones are handed back to
    /// be removed; refused, they stay with the text for the learner to send again.
    pub fn sent(&mut self, delivered: bool) -> Vec<Attached> {
        if !delivered {
            return Vec::new();
        }
        self.refused = None;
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
        Some(("image", kind)) => format!("{} image", kind.to_ascii_uppercase()),
        Some(("text", _)) => "text".to_string(),
        Some(("application", "pdf")) => "PDF".to_string(),
        Some(("application", "octet-stream")) => "file".to_string(),
        _ => media.to_string(),
    }
}

/// The files a pasted text names, when every line of it is a `file://` address of a file
/// that exists: what a file manager puts on the clipboard when files are copied.
pub fn pasted_paths(text: &str, exists: impl Fn(&Path) -> bool) -> Option<Vec<PathBuf>> {
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#') && *l != "copy" && *l != "cut")
        .collect();
    if lines.is_empty() {
        return None;
    }
    let paths: Option<Vec<PathBuf>> = lines
        .iter()
        .map(|line| {
            line.strip_prefix("file://")
                .map(unescape)
                .map(PathBuf::from)
        })
        .collect();
    paths.filter(|paths| paths.iter().all(|p| exists(p)))
}

/// `%20` and the like in a file address, back to their characters.
fn unescape(text: &str) -> String {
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
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::{Attached, Draft, pasted_paths, size_words, type_words};
    use crate::views::Limits;
    use std::path::{Path, PathBuf};

    fn file(path: &str, size: u64) -> Attached {
        Attached::new(PathBuf::from(path), size, false)
    }

    const LIMITS: Limits = Limits {
        max_files: 2,
        max_mb: 1,
    };

    #[test]
    fn each_file_goes_to_opsi_as_its_own_attach() {
        let mut draft = Draft::default();
        assert!(draft.args().is_empty());
        draft.add(file("/tmp/a b.png", 10), Some(LIMITS));
        draft.add(file("/home/x/notes.txt", 10), Some(LIMITS));
        assert_eq!(
            draft.args(),
            ["--attach", "/tmp/a b.png", "--attach", "/home/x/notes.txt"]
        );
        assert!(draft.files[0].image && !draft.files[1].image);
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
        assert!(draft.add(file("/v/a", 1), Some(LIMITS)));
        assert_eq!(draft.refused, None, "a file that fits clears the refusal");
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
        assert!(draft.sent(false).is_empty());
        assert_eq!(
            draft.files.len(),
            2,
            "refused: the chips stay with the text"
        );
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
        assert_eq!(type_words("text/plain"), "text");
        assert_eq!(type_words("application/octet-stream"), "file");
        assert_eq!(type_words("application/zip"), "application/zip");
    }

    #[test]
    fn copied_files_paste_as_files() {
        let exists = |p: &Path| p.starts_with("/home");
        assert_eq!(
            pasted_paths("copy\nfile:///home/a/My%20notes.txt\n", exists),
            Some(vec![PathBuf::from("/home/a/My notes.txt")])
        );
        assert_eq!(pasted_paths("file:///etc/passwd", exists), None);
        assert_eq!(pasted_paths("just some words", exists), None);
        assert_eq!(pasted_paths("", exists), None);
    }
}
