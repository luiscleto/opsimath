//! Where opsi names a file or folder the app reads or opens: its real place, links
//! followed, and only when that is inside the vault where it belongs. A vault is data
//! anyone may have shaped, and the system's opener runs whatever it is handed.

use std::collections::HashMap;
use std::fs::File;
use std::io::Read;
use std::path::{Component, Path, PathBuf};

use crate::views::{Attachment, Message};

/// The lab folder opsi named, as the system names it, when it is a folder inside the
/// vault.
pub fn lab_folder(vault: &Path, folder: &Path) -> Option<PathBuf> {
    let vault = vault.canonicalize().ok()?;
    let folder = folder.canonicalize().ok()?;
    let inside = folder.starts_with(&vault) && folder != vault;
    (inside && folder.is_dir()).then_some(folder)
}

/// The file of an attachment to the message `message`, as the system names it, when
/// opsi's `path`, from the vault's root, is a plain file in
/// `.opsimath/attachments/<message>/`. Nothing on the way may lead elsewhere.
fn attachment(vault: &Path, message: &str, path: &str) -> Option<PathBuf> {
    let plain = |text: &str| {
        let parts: Vec<Component> = Path::new(text).components().collect();
        !parts.is_empty() && parts.iter().all(|c| matches!(c, Component::Normal(_)))
    };
    if !plain(path) || !plain(message) || Path::new(message).components().count() != 1 {
        return None;
    }
    let vault = vault.canonicalize().ok()?;
    let folder = vault.join(".opsimath").join("attachments").join(message);
    let file = vault.join(path);
    if !file.starts_with(&folder) || file == folder {
        return None;
    }
    let real = file.canonicalize().ok()?;
    let regular = std::fs::metadata(&real).is_ok_and(|meta| meta.is_file());
    (real.starts_with(&folder) && regular).then_some(real)
}

/// Each message's files, by message id, where they are found: see `attachment`.
pub type Found = HashMap<String, Vec<Option<FoundFile>>>;

/// A message's file in its folder of the vault.
#[derive(Debug, Clone, PartialEq)]
pub struct FoundFile {
    /// Where it is, as the system names it.
    pub path: PathBuf,
    /// As a session's file, whether the system's opener may have it by its name: see
    /// `Attachment::system_may_open`. Its bytes are checked as it is opened.
    pub may_open: bool,
}

/// Whether the system's opener may have a session's file at `path`, where `found_files`
/// found it, now: it is still a plain file there, with no link on the way, and its name
/// and first bytes as they are when asked pass `Attachment::system_opens`.
pub fn system_opens(file: &Attachment, path: &Path) -> bool {
    let Ok(opened) = open_without_waiting(path) else {
        return false;
    };
    if !still_there(path, &opened) {
        return false;
    }
    let mut head = Vec::new();
    let read = (&opened).take(64).read_to_end(&mut head);
    read.is_ok() && file.system_opens(path, &head)
}

/// `O_NONBLOCK`, so that opening a FIFO put where a file was does not wait for a writer.
/// Reads of a regular file do not heed it.
#[cfg(target_os = "linux")]
const NONBLOCK: i32 = 0o4000;
#[cfg(not(target_os = "linux"))]
const NONBLOCK: i32 = 0x4;

#[cfg(unix)]
fn open_without_waiting(path: &Path) -> std::io::Result<File> {
    use std::os::unix::fs::OpenOptionsExt;
    std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(NONBLOCK)
        .open(path)
}

#[cfg(not(unix))]
fn open_without_waiting(path: &Path) -> std::io::Result<File> {
    File::open(path)
}

/// Whether `opened` is a plain file that `path`, with every link followed, still names as
/// itself.
#[cfg(unix)]
fn still_there(path: &Path, opened: &File) -> bool {
    use std::os::unix::fs::MetadataExt;
    let (Ok(opened), Ok(real)) = (opened.metadata(), path.canonicalize()) else {
        return false;
    };
    let same = std::fs::metadata(path)
        .is_ok_and(|there| there.dev() == opened.dev() && there.ino() == opened.ino());
    opened.is_file() && real == path && same
}

#[cfg(not(unix))]
fn still_there(path: &Path, opened: &File) -> bool {
    let real = path.canonicalize().is_ok_and(|real| real == path);
    real && opened.metadata().is_ok_and(|opened| opened.is_file())
}

/// Where the files of `messages` are, each only when it is a plain file in its message's
/// folder of the vault. Reads the disk, so it runs away from the window.
pub fn found_files(vault: Option<&Path>, messages: &anyhow::Result<Vec<Message>>) -> Found {
    let (Some(vault), Ok(messages)) = (vault, messages) else {
        return HashMap::new();
    };
    messages
        .iter()
        .filter(|message| !message.attachments.is_empty())
        .map(|message| {
            let paths = message.attachments.iter().map(|file| {
                let path = attachment(vault, &message.id, file.path.as_deref()?)?;
                let may_open = file.system_may_open(&path);
                Some(FoundFile { path, may_open })
            });
            (message.id.clone(), paths.collect())
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{attachment, lab_folder, system_opens};
    use crate::views::Attachment;
    use std::os::unix::fs::symlink;
    use std::path::PathBuf;

    /// A vault of its own under the system's temporary folder, with a message's file, a
    /// lab, and a folder outside it.
    fn vault(name: &str) -> (PathBuf, PathBuf) {
        let root =
            std::env::temp_dir().join(format!("opsimath-confine-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let vault = root.join("vault");
        let files = vault.join(".opsimath/attachments/m8");
        std::fs::create_dir_all(&files).unwrap();
        std::fs::write(files.join("shot.png"), "png").unwrap();
        std::fs::create_dir_all(vault.join("go/labs/g3.1")).unwrap();
        std::fs::create_dir_all(root.join("outside")).unwrap();
        std::fs::write(root.join("outside/evil.desktop"), "[Desktop Entry]").unwrap();
        (root, vault)
    }

    #[test]
    fn an_attachment_is_read_only_from_its_messages_folder() {
        let (root, vault) = vault("attachment");
        let real = vault.canonicalize().unwrap();
        assert_eq!(
            attachment(&vault, "m8", ".opsimath/attachments/m8/shot.png"),
            Some(real.join(".opsimath/attachments/m8/shot.png"))
        );
        let outside = root.join("outside/evil.desktop");
        for (message, path) in [
            ("m8", outside.to_str().unwrap()),
            ("m8", "../outside/evil.desktop"),
            (
                "m8",
                ".opsimath/attachments/m8/../../../../outside/evil.desktop",
            ),
            ("m8", "./.opsimath/attachments/m8/shot.png"),
            ("m9", ".opsimath/attachments/m8/shot.png"),
            ("m8", ".opsimath/attachments/m8"),
            ("m8", "go/labs/g3.1"),
            ("../m8", ".opsimath/attachments/m8/shot.png"),
            ("m8", ""),
            ("m8", ".opsimath/attachments/m8/missing.png"),
        ] {
            assert_eq!(attachment(&vault, message, path), None, "{message} {path}");
        }

        let files = vault.join(".opsimath/attachments/m8");
        symlink(&outside, files.join("link.png")).unwrap();
        assert_eq!(
            attachment(&vault, "m8", ".opsimath/attachments/m8/link.png"),
            None,
            "a link that leads out"
        );
        std::fs::create_dir_all(files.join("sub")).unwrap();
        assert_eq!(
            attachment(&vault, "m8", ".opsimath/attachments/m8/sub"),
            None,
            "a folder is no file"
        );
        symlink("/dev/zero", files.join("zero.png")).unwrap();
        assert_eq!(
            attachment(&vault, "m8", ".opsimath/attachments/m8/zero.png"),
            None,
            "a device is no file"
        );
        std::fs::remove_dir_all(files.join("sub")).unwrap();
        std::fs::remove_dir_all(&files).unwrap();
        symlink(root.join("outside"), &files).unwrap();
        assert_eq!(
            attachment(&vault, "m8", ".opsimath/attachments/m8/evil.desktop"),
            None,
            "the message's folder itself leads out"
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_files_bytes_are_checked_when_it_is_opened() {
        let (root, vault) = vault("opened");
        let path = vault.join(".opsimath/attachments/m8/notes.pdf");
        let file = Attachment {
            name: "notes.pdf".into(),
            path: None,
            size: 1,
            media: "application/pdf".into(),
            scale: None,
        };
        std::fs::write(&path, "%PDF-1.7\n").unwrap();
        assert!(system_opens(&file, &path));
        std::fs::write(&path, "#!/bin/sh\nrm -rf ~\n").unwrap();
        assert!(!system_opens(&file, &path), "the bytes as they are now");
        assert!(file.system_may_open(&path), "its name alone still may");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_file_is_opened_only_while_it_is_still_a_plain_file_in_its_folder() {
        let (root, vault) = vault("swapped");
        let files = vault.join(".opsimath/attachments/m8");
        std::fs::write(files.join("notes.pdf"), "%PDF-1.7\n").unwrap();
        let path = attachment(&vault, "m8", ".opsimath/attachments/m8/notes.pdf").unwrap();
        let file = Attachment {
            name: "notes.pdf".into(),
            path: None,
            size: 1,
            media: "application/pdf".into(),
            scale: None,
        };
        assert!(system_opens(&file, &path));

        std::fs::write(root.join("outside/notes.pdf"), "%PDF-1.7\n").unwrap();
        std::fs::remove_file(&path).unwrap();
        symlink(root.join("outside/notes.pdf"), &path).unwrap();
        assert!(!system_opens(&file, &path), "a link to a file outside");

        std::fs::remove_file(&path).unwrap();
        let made = std::process::Command::new("mkfifo")
            .arg(&path)
            .status()
            .unwrap();
        assert!(made.success());
        assert!(!system_opens(&file, &path), "a FIFO, read without waiting");

        std::fs::remove_file(&path).unwrap();
        let moved = files.with_file_name("m8-moved");
        std::fs::rename(&files, &moved).unwrap();
        symlink(root.join("outside"), &files).unwrap();
        assert!(!system_opens(&file, &path), "its folder now leads outside");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_lab_folder_opens_only_inside_the_vault() {
        let (root, vault) = vault("lab");
        let real = vault.canonicalize().unwrap();
        assert_eq!(
            lab_folder(&vault, &vault.join("go/labs/g3.1")),
            Some(real.join("go/labs/g3.1"))
        );
        assert_eq!(
            lab_folder(&vault, &vault.join("go/labs/../labs/g3.1")),
            Some(real.join("go/labs/g3.1"))
        );
        symlink(root.join("outside"), vault.join("go/labs/g3.2")).unwrap();
        assert_eq!(
            lab_folder(&vault, &vault.join("go/labs/g3.2")),
            None,
            "a link out"
        );
        std::fs::write(vault.join("go/labs/g3.3"), "not a folder").unwrap();
        assert_eq!(lab_folder(&vault, &vault.join("go/labs/g3.3")), None);
        assert_eq!(lab_folder(&vault, &root.join("outside")), None);
        assert_eq!(lab_folder(&vault, &vault), None, "the vault is no lab");
        assert_eq!(lab_folder(&vault, &vault.join("go/labs/none")), None);
        std::fs::remove_dir_all(root).unwrap();
    }
}
