//! Files the learner attaches to a reply or a tell. opsi copies each into the vault, under
//! `.opsimath/attachments/<message id>/`, and the session reads the copy, so a file the
//! learner later changes or deletes does not change what was sent.

use std::fs::{File, Metadata};
use std::io::{BufReader, ErrorKind, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

mod walk;

/// The longest file name a copy gets, in bytes, extension and any `-2` included.
const NAME_BYTES: usize = 100;

/// A staging folder older than this was left by an opsi that stopped while copying.
const STALE: Duration = Duration::from_secs(24 * 60 * 60);

/// The most files a message may carry, and the largest file in megabytes, that
/// `opsimath.toml` may set.
pub const MOST_FILES: usize = 100;
pub const MOST_MB: u64 = 10_000;

/// What one message may carry.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct Limits {
    pub max_files: usize,
    /// In megabytes of 1,000,000 bytes.
    pub max_mb: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Attachment {
    /// The file's name as the learner had it.
    pub name: String,
    /// The copy, from the vault's root, with `/` between parts. None for a message that was
    /// not delivered, since no copy of it is kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    pub size: u64,
    #[serde(rename = "type")]
    pub media_type: String,
    /// A PNG, JPEG, GIF or WebP's size in pixels, from its header, and the scale it is drawn
    /// at, which its name gives. None for other files, and in lines logged before opsi kept
    /// them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
    /// How many frames an animated GIF or WebP holds. None for a picture of one frame and
    /// for other files.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frames: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scale: Option<u32>,
    /// SHA-256 of the copy's bytes, in hex.
    pub sha256: String,
}

impl Attachment {
    /// The file's line in what opsi types into the session and in `opsi messages`. A copy's
    /// path holds no space and no control character, and the name of a file not kept shows
    /// its control characters escaped, so the line is always one line.
    pub fn typed_line(&self) -> String {
        let about = format!("({}, {})", self.media_type, size_text(self.size));
        match &self.path {
            Some(path) => format!("[attachment] {path} {about}"),
            None => format!("[attachment] {}, not kept {about}", one_line(&self.name)),
        }
    }
}

/// `text` with each character that could end a line or reorder one shown escaped, as `\n` or
/// `\u{202e}`.
pub fn one_line(text: &str) -> String {
    let mut shown = String::new();
    for c in text.chars() {
        let breaking = c.is_control()
            || matches!(
                c,
                '\u{2028}' | '\u{2029}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}'
                    | '\u{2066}'..='\u{2069}'
            );
        if breaking {
            shown.extend(c.escape_default());
        } else {
            shown.push(c);
        }
    }
    shown
}

/// Whether `id` names a message, as `m12` does.
fn is_message_id(id: &str) -> bool {
    id.strip_prefix('m')
        .is_some_and(|number| !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()))
}

/// Whether `path` has the form opsi gives the copy of a file of message `id`:
/// `.opsimath/attachments/<id>/` and a name `safe_name`, or for a session's file
/// `ascii_name`, leaves as it is. Only the text is
/// read, so a log edited to name another file gives no path to open.
pub fn is_copy_path(path: &str, id: &str) -> bool {
    let name = path
        .strip_prefix(".opsimath/attachments/")
        .and_then(|rest| rest.strip_prefix(id))
        .and_then(|rest| rest.strip_prefix('/'));
    match name {
        Some(name) => is_message_id(id) && (safe_name(name) == name || ascii_name(name) == name),
        None => false,
    }
}

/// What a session may attach: each type with the extensions a file of it may have, and how
/// a reason names it. Every surface draws these pictures, and the system's opener plays or
/// shows the rest; a session's words are not the learner's, so nothing else goes.
const SESSION_TYPES: [(&str, &[&str], &str); 14] = [
    ("image/png", &["png"], "a PNG"),
    ("image/jpeg", &["jpg", "jpeg"], "a JPEG"),
    ("image/gif", &["gif"], "a GIF"),
    ("image/webp", &["webp"], "a WebP"),
    ("application/pdf", &["pdf"], "a PDF"),
    ("audio/mpeg", &["mp3"], "an MP3"),
    ("audio/wav", &["wav"], "a WAV"),
    ("audio/mp4", &["m4a"], "an M4A"),
    ("audio/ogg", &["ogg", "oga", "opus"], "an Ogg"),
    ("audio/flac", &["flac"], "a FLAC"),
    ("video/mp4", &["mp4", "m4v"], "an MP4"),
    ("video/quicktime", &["mov"], "a QuickTime"),
    ("video/webm", &["webm"], "a WebM"),
    ("video/x-matroska", &["mkv"], "a Matroska"),
];

/// Why a session may not send `file`: it needs a name opsi keeps as it is, bytes, a type
/// of `SESSION_TYPES` and an extension of that type, and a picture with a size small
/// enough to draw. An SVG never goes: it is a program for whatever opens it.
fn refuse_for_session(file: &Attachment) -> Option<String> {
    let name = one_line(&file.name);
    let kept = ascii_name(&file.name);
    if kept != file.name {
        return Some(format!(
            "rename {name} to {kept}: a session's file name holds only ASCII letters, digits, \
             '.', '-' and '_', and may end in @2x or @3x before its extension"
        ));
    }
    if file.size == 0 {
        return Some(format!("{name} is empty"));
    }
    let extension = extension(&file.name);
    if file.media_type == "image/svg+xml" {
        let (bare, _) = split_scale(&file.name);
        let (stem, _) = stem_and_extension(&bare);
        return Some(format!(
            "{name} is an SVG, which no surface draws; render it as a PNG at twice the size, \
             named {stem}@2x.png, and attach that"
        ));
    }
    let named = SESSION_TYPES
        .iter()
        .find(|(_, extensions, _)| extensions.contains(&extension.as_str()));
    let found = SESSION_TYPES
        .iter()
        .find(|(media_type, _, _)| *media_type == file.media_type);
    match (named, found) {
        (Some(named), Some(found)) if named.0 == found.0 => match found.0 {
            "image/png" | "image/jpeg" | "image/gif" | "image/webp" => {
                refuse_picture(file, found.2)
            }
            _ => None,
        },
        (Some((_, _, expected)), found) => {
            let read_as = match found {
                Some((_, _, what)) => what.to_string(),
                None if is_text(&file.media_type) => "text".to_string(),
                None if file.media_type == "application/octet-stream" => {
                    "bytes of no type opsi knows".to_string()
                }
                None => file.media_type.clone(),
            };
            Some(format!("{name} is not {expected}: it reads as {read_as}"))
        }
        (None, Some((_, extensions, what))) => Some(format!(
            "{name} is {what}; name it with .{}, so its name says what it is",
            extensions[0]
        )),
        (None, None) if is_text(&file.media_type) => Some(format!(
            "{name} is text, which a session does not attach; put it in a fenced code block \
             in the message instead"
        )),
        (None, None) if file.media_type.starts_with("image/") => Some(format!(
            "{name} is {}, a picture not every surface can draw; convert it to PNG or JPEG \
             and attach that",
            file.media_type
        )),
        (None, None) => Some(format!(
            "{name} is {}; a session attaches only pictures (PNG, JPEG, GIF, WebP), audio, \
             video and PDF",
            file.media_type
        )),
    }
}

/// Why a session's picture, `what` in words, may not go: its header gives no size, or it is
/// too large to draw, or its frames, which a surface decodes all at once, hold too many
/// pixels.
fn refuse_picture(file: &Attachment, what: &str) -> Option<String> {
    let name = one_line(&file.name);
    match (file.width, file.height, file.frames) {
        (Some(width), Some(height), _) if width.max(height) > MOST_PIXELS => Some(format!(
            "{name} is {width} by {height} pixels, over {MOST_PIXELS} on a side; scale it \
             down and attach it again"
        )),
        (Some(width), Some(height), Some(frames))
            if u64::from(frames) * u64::from(width) * u64::from(height) > MOST_FRAME_PIXELS =>
        {
            let all = u64::from(frames) * u64::from(width) * u64::from(height);
            Some(format!(
                "{name} has {frames} frames of {width} by {height} pixels, {} pixels in all, \
                 over {}; make it shorter or smaller and attach it again",
                grouped(all),
                grouped(MOST_FRAME_PIXELS)
            ))
        }
        (Some(_), Some(_), _) => None,
        _ => Some(format!(
            "{name} is not {what}: its header gives no picture size"
        )),
    }
}

/// A type that `media_type` gives only to bytes that read as text.
fn is_text(media_type: &str) -> bool {
    media_type.starts_with("text/")
        || matches!(
            media_type,
            "application/json" | "application/toml" | "application/yaml" | "application/xml"
        )
}

/// Copies taken for a message. While they wait in the staging folder, dropping them removes
/// them. Once they leave it, by `place` or `remove`, the message log decides whether they
/// stay, and the caller settles that under the log's lock.
pub struct Staged {
    dir: PathBuf,
    /// The copy's file name in `dir` and the attachment.
    files: Vec<(String, Attachment)>,
    staging: bool,
}

impl Staged {
    /// Why a session may not send these files, if it may not.
    pub fn refused_for_session(&self) -> Option<String> {
        self.files
            .iter()
            .find_map(|(_, file)| refuse_for_session(file))
    }

    /// The attachments, with no path while the copies are not placed.
    pub fn attachments(&self) -> Vec<Attachment> {
        self.files.iter().map(|(_, file)| file.clone()).collect()
    }

    /// Moves the copies to the folder of message `id` and gives the attachments with their
    /// paths. The caller holds the message log's lock and `id` is new to the log, so a folder
    /// already there was left by an opsi that stopped before logging it.
    pub fn place(&mut self, root: &Path, id: &str) -> Result<Vec<Attachment>> {
        if !is_message_id(id) {
            bail!(
                "{:?} is not a message id, so no attached files go under it",
                one_line(id)
            );
        }
        let target = folder(root).join(id);
        if target.exists() {
            std::fs::remove_dir_all(&target)
                .with_context(|| format!("removing {}", target.display()))?;
        }
        std::fs::rename(&self.dir, &target)
            .with_context(|| format!("moving the attached files to {}", target.display()))?;
        self.dir = target;
        self.staging = false;
        for (name, file) in &mut self.files {
            file.path = Some(format!(".opsimath/attachments/{id}/{name}"));
        }
        Ok(self.attachments())
    }

    /// Removes the copies, wherever they are. Once they are placed, the caller holds the
    /// message log's lock, so no other message can take their folder before they go.
    pub fn remove(&mut self) {
        self.staging = false;
        if let Err(err) = std::fs::remove_dir_all(&self.dir)
            && err.kind() != ErrorKind::NotFound
        {
            eprintln!(
                "warning: could not remove the attached files in {}: {err}",
                self.dir.display()
            );
        }
    }
}

impl Drop for Staged {
    fn drop(&mut self) {
        if self.staging {
            self.remove();
        }
    }
}

fn folder(root: &Path) -> PathBuf {
    root.join(".opsimath").join("attachments")
}

/// Who attaches files, which decides how their copies are named.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Sender {
    /// A copy is named by `ascii_name`, which keeps the scale a picture's name gives.
    Session,
    /// A copy is named by `safe_name`.
    Learner,
}

/// Opens and checks every file against the limits, then copies each into a staging folder
/// of the vault. `Ok(Ok(None))` for no files. The inner error refuses the files, says what
/// the learner can do about it, and keeps no copy; the outer one is opsi's own failure.
pub fn stage(
    root: &Path,
    paths: &[PathBuf],
    limits: Limits,
    sender: Sender,
) -> Result<Result<Option<Staged>, String>> {
    if paths.is_empty() {
        return Ok(Ok(None));
    }
    if paths.len() > limits.max_files {
        return Ok(Err(format!(
            "a message takes at most {} attached files and this one has {}; send the rest in \
             another message, or raise max_attachments under [learner] in opsimath.toml",
            limits.max_files,
            paths.len()
        )));
    }
    if sender == Sender::Session
        && let Some(name) = repeated_name(paths)
    {
        return Ok(Err(format!(
            "two attached files are named {}, so the text could not tell them apart; give one \
             another name",
            one_line(&name)
        )));
    }
    let state = root.join(".opsimath").canonicalize().ok();
    let mut sources = Vec::new();
    for path in paths {
        match open_source(path, limits.max_mb, state.as_deref()) {
            Ok(source) => sources.push(source),
            Err(reason) => return Ok(Err(reason)),
        }
    }
    let incoming = folder(root).join(".incoming");
    std::fs::create_dir_all(&incoming)
        .with_context(|| format!("creating {}", incoming.display()))?;
    remove_stale(&incoming);
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let dir = incoming.join(format!("{}-{stamp}", std::process::id()));
    std::fs::create_dir(&dir).with_context(|| format!("creating {}", dir.display()))?;
    let mut staged = Staged {
        dir,
        files: Vec::new(),
        staging: true,
    };
    for (path, source) in paths.iter().zip(sources) {
        let original = original_name(path);
        let taken: Vec<String> = staged.files.iter().map(|(name, _)| name.clone()).collect();
        let kept = match sender {
            Sender::Session => ascii_name(&original),
            Sender::Learner => safe_name(&original),
        };
        let (name, target) = new_copy(&staged.dir, &kept, &taken)
            .with_context(|| format!("copying {} into the vault", shown(path)))?;
        let scale = scale(&name);
        match copy(
            source,
            &shown(path),
            target,
            &original,
            scale,
            limits.max_mb,
        )? {
            Ok(attachment) => staged.files.push((name, attachment)),
            Err(reason) => return Ok(Err(reason)),
        }
    }
    Ok(Ok(Some(staged)))
}

/// The name of the first file whose name, in any case, an earlier one of `paths` has.
fn repeated_name(paths: &[PathBuf]) -> Option<String> {
    let names: Vec<String> = paths.iter().map(|path| original_name(path)).collect();
    names.iter().enumerate().find_map(|(index, name)| {
        let lower = name.to_lowercase();
        names[..index]
            .iter()
            .any(|other| other.to_lowercase() == lower)
            .then(|| name.clone())
    })
}

/// A path as the learner gave it, on one line.
fn shown(path: &Path) -> String {
    one_line(&path.display().to_string())
}

/// Opens the learner's file and decides from the open file whether it may go: a regular
/// file, within the limit, and none of the vault's own records under `state`.
fn open_source(path: &Path, max_mb: u64, state: Option<&Path>) -> Result<File, String> {
    let shown = shown(path);
    let unreadable = |err: std::io::Error| {
        format!("{shown} could not be read ({err}); check that you may open it")
    };
    let file = match open_without_waiting(path) {
        Ok(file) => file,
        Err(err) if err.kind() == ErrorKind::NotFound => {
            return Err(format!(
                "there is no file at {shown}; check the path and attach it again"
            ));
        }
        Err(err) => return Err(unreadable(err)),
    };
    let metadata = file.metadata().map_err(unreadable)?;
    if metadata.is_dir() {
        return Err(format!(
            "{shown} is a folder; attach the files in it one by one, or as one archive"
        ));
    }
    if !metadata.is_file() {
        return Err(format!(
            "{shown} is not a regular file; save what you want to send in a file and attach that"
        ));
    }
    if let Some(state) = state {
        let Some(found) = located(path, &metadata) else {
            return Err(format!(
                "{shown} changed while it was being attached; attach it again"
            ));
        };
        if found.starts_with(state) {
            return Err(format!(
                "{shown} is in the vault's .opsimath folder, which holds opsi's own records; \
                 attach a copy saved elsewhere"
            ));
        }
    }
    if metadata.len() > max_mb.saturating_mul(1_000_000) {
        return Err(format!(
            "{shown} is {}, over the limit of {max_mb} MB a file; send a smaller file, or \
             raise max_attachment_mb under [learner] in opsimath.toml",
            size_past(metadata.len(), max_mb)
        ));
    }
    Ok(file)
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

/// The path of the open file with every link followed, if that path still leads to it.
#[cfg(unix)]
fn located(path: &Path, opened: &Metadata) -> Option<PathBuf> {
    use std::os::unix::fs::MetadataExt;
    let found = path.canonicalize().ok()?;
    let there = std::fs::metadata(&found).ok()?;
    (there.dev() == opened.dev() && there.ino() == opened.ino()).then_some(found)
}

#[cfg(not(unix))]
fn located(path: &Path, _opened: &Metadata) -> Option<PathBuf> {
    path.canonicalize().ok()
}

/// Removes staging folders that a stopped opsi left behind. A folder still in use is young.
fn remove_stale(incoming: &Path) {
    let Ok(entries) = std::fs::read_dir(incoming) else {
        return;
    };
    for entry in entries.flatten() {
        let old = entry
            .metadata()
            .and_then(|metadata| metadata.modified())
            .ok()
            .and_then(|modified| modified.elapsed().ok())
            .is_some_and(|age| age > STALE);
        if old {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

/// Copies the learner's open file, `shown` to them, to `to`, a new file, and describes the
/// bytes written, a picture with its size and the `scale` its copy's name gives: the file
/// can change while it is read, and what counts is the copy. The inner error is about the
/// learner's file; the outer one is opsi's failure to write.
fn copy(
    mut source: File,
    shown: &str,
    mut target: File,
    name: &str,
    scale: u32,
    max_mb: u64,
) -> Result<Result<Attachment, String>> {
    let max_bytes = max_mb.saturating_mul(1_000_000);
    let into = || format!("copying {shown} into the vault");
    let mut hasher = Sha256::new();
    let mut head = Vec::new();
    let mut size: u64 = 0;
    let mut buffer = vec![0; 64 * 1024];
    loop {
        let read = match source.read(&mut buffer) {
            Ok(read) => read,
            Err(err) if err.kind() == ErrorKind::Interrupted => continue,
            Err(err) => {
                return Ok(Err(format!(
                    "{shown} could not be read ({err}); check that you may open it, and \
                     attach it again"
                )));
            }
        };
        if read == 0 {
            break;
        }
        let chunk = &buffer[..read];
        size += read as u64;
        if size > max_bytes {
            return Ok(Err(format!(
                "{shown} grew past the limit of {max_mb} MB a file while it was copied; send \
                 it again once it is saved"
            )));
        }
        if head.len() < HEADER_BYTES {
            let room = HEADER_BYTES - head.len();
            head.extend_from_slice(&chunk[..room.min(read)]);
        }
        hasher.update(chunk);
        target.write_all(chunk).with_context(into)?;
    }
    target.sync_all().with_context(into)?;
    let mut media_type = media_type(&head[..head.len().min(SNIFF_BYTES)], name);
    let mut pixels = pixel_size(&head, media_type);
    let mut frames = None;
    if matches!(media_type, "image/gif" | "image/webp") {
        target.seek(SeekFrom::Start(0)).with_context(into)?;
        let bytes = BufReader::new(&mut target);
        let walked = if media_type == "image/gif" {
            walk::gif(bytes)
        } else {
            walk::webp(bytes, size)
        };
        let walked = walked.with_context(into)?;
        match walked.filter(|walked| walked.width > 0 && walked.height > 0) {
            Some(walked) => {
                pixels = Some((walked.width, walked.height));
                frames = Some(walked.frames);
            }
            None => {
                media_type = "application/octet-stream";
                pixels = None;
            }
        }
    }
    Ok(Ok(Attachment {
        name: name.to_string(),
        path: None,
        size,
        media_type: media_type.to_string(),
        width: pixels.map(|(width, _)| width),
        height: pixels.map(|(_, height)| height),
        frames: frames.filter(|frames| pixels.is_some() && *frames > 1),
        scale: pixels.map(|_| scale),
        sha256: hasher.finish(),
    }))
}

/// The last part of the path as the learner named it.
fn original_name(path: &Path) -> String {
    match path.file_name() {
        Some(name) => name.to_string_lossy().into_owned(),
        None => "file".to_string(),
    }
}

/// A new file in `dir`, open to write and read back, for a copy named `name`, or with `-2`, `-3` and so on when the
/// message has a file of that name, in `taken`, or the file system holds one already, as
/// one that counts two Unicode forms of a name as one does.
fn new_copy(dir: &Path, name: &str, taken: &[String]) -> Result<(String, File)> {
    let mut tried: Vec<String> = Vec::new();
    loop {
        let names: Vec<&str> = taken.iter().chain(&tried).map(String::as_str).collect();
        let candidate = unique_name(name, &names);
        let created = File::options()
            .read(true)
            .write(true)
            .create_new(true)
            .open(dir.join(&candidate));
        match created {
            Ok(file) => return Ok((candidate, file)),
            Err(err) if err.kind() == ErrorKind::AlreadyExists => tried.push(candidate),
            Err(err) => return Err(err.into()),
        }
    }
}

/// The name a session's file must have: `safe_name` with every character that is not
/// ASCII left out, so no two of a session's names differ only by how an accent is written,
/// and with the `@2x` or `@3x` that ends its stem kept.
fn ascii_name(original: &str) -> String {
    let (bare, scale) = split_scale(original);
    let ascii: String = bare
        .chars()
        .map(|c| if c.is_ascii() { c } else { ' ' })
        .collect();
    let (stem, extension) = stem_and_extension(&ascii);
    let kept = if stem.chars().any(|c| c.is_ascii_alphanumeric()) {
        safe_name(&ascii)
    } else {
        safe_name(&format!("file{extension}"))
    };
    if scale == 1 {
        return kept;
    }
    let (stem, extension) = stem_and_extension(&kept);
    let mark = format!("@{scale}x");
    let stem = cut(stem, NAME_BYTES - mark.len() - extension.len());
    format!("{stem}{mark}{extension}")
}

/// The scale a picture is drawn at, 2 or 3 when its name's stem ends in `@2x` or `@3x`
/// after a letter or a digit, 1 otherwise.
pub fn scale(name: &str) -> u32 {
    split_scale(name).1
}

/// The name without the `@2x` or `@3x` that ends its stem, and the scale that gives.
pub fn split_scale(name: &str) -> (String, u32) {
    let (stem, extension) = stem_and_extension(name);
    for (suffix, scale) in [("@2x", 2), ("@3x", 3)] {
        if let Some(base) = stem.strip_suffix(suffix)
            && !extension.is_empty()
            && base.chars().any(|c| c.is_ascii_alphanumeric())
        {
            return (format!("{base}{extension}"), scale);
        }
    }
    (name.to_string(), 1)
}

/// A name that is safe in any folder and in a command line, close to the original: letters
/// and digits of any script with their accents, `.`, `-` and `_` stay, and each run of
/// anything else, spaces and separators included, becomes one `_` between two letters or
/// digits. It never starts with a dot or a dash, so it is never hidden, `.`, `..` or an
/// option, and it keeps its extension when cut to length.
pub fn safe_name(original: &str) -> String {
    let mut name = String::new();
    // Something was left out since the last character kept.
    let mut gap = false;
    // The last character kept was a letter or a digit, with any accents on it.
    let mut lettered = false;
    for c in original.chars() {
        if c.is_alphanumeric() {
            if gap && !name.is_empty() {
                name.push('_');
            }
            name.push(c);
            gap = false;
            lettered = true;
        } else if is_accent(c) && lettered && !gap {
            name.push(c);
        } else if matches!(c, '.' | '-' | '_') {
            name.push(c);
            gap = false;
            lettered = false;
        } else {
            gap = true;
            lettered = false;
        }
    }
    let name = name.trim_start_matches(['.', '-']);
    let name = if name.is_empty() { "file" } else { name };
    if name.len() <= NAME_BYTES {
        return name.to_string();
    }
    let (stem, extension) = stem_and_extension(name);
    format!("{}{extension}", cut(stem, NAME_BYTES - extension.len()))
}

/// A combining mark that a name written in decomposed form, as macOS writes it, puts after
/// the letter it accents.
fn is_accent(c: char) -> bool {
    matches!(
        c,
        '\u{300}'..='\u{36f}'
            | '\u{1ab0}'..='\u{1aff}'
            | '\u{1dc0}'..='\u{1dff}'
            | '\u{20d0}'..='\u{20ff}'
            | '\u{fe20}'..='\u{fe2f}'
    )
}

/// `text` cut to at most `bytes`, on a character boundary.
fn cut(text: &str, bytes: usize) -> &str {
    let mut end = bytes.min(text.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

/// The name before its extension, and the extension with its dot. A name has no extension
/// when it has no dot after its first character, or when what follows its last dot is too
/// long to be one.
fn stem_and_extension(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(dot) if dot > 0 && name.len() - dot < NAME_BYTES / 4 => (&name[..dot], &name[dot..]),
        _ => (name, ""),
    }
}

/// The extension without its dot, in lower case, or nothing.
fn extension(name: &str) -> String {
    let (_, extension) = stem_and_extension(name);
    extension.trim_start_matches('.').to_lowercase()
}

/// `name`, or with `-2`, `-3` and so on before its extension when a file of the message has
/// it already, its stem cut to stay within `NAME_BYTES`. Names that differ only in case
/// clash too, as they do on some file systems.
fn unique_name(name: &str, taken: &[&str]) -> String {
    let clashes = |candidate: &str| {
        taken
            .iter()
            .any(|other| other.to_lowercase() == candidate.to_lowercase())
    };
    if !clashes(name) {
        return name.to_string();
    }
    let (stem, extension) = stem_and_extension(name);
    let mut number = 2;
    loop {
        let suffix = format!("-{number}{extension}");
        let candidate = format!("{}{suffix}", cut(stem, NAME_BYTES - suffix.len()));
        if !clashes(&candidate) {
            return candidate;
        }
        number += 1;
    }
}

/// A size as people read it, in powers of 1,000.
pub fn size_text(bytes: u64) -> String {
    if bytes < 1_000 {
        return format!("{bytes} B");
    }
    let (unit, scale) = if bytes < 1_000_000 {
        ("KB", 1_000.0)
    } else if bytes < 1_000_000_000 {
        ("MB", 1_000_000.0)
    } else {
        ("GB", 1_000_000_000.0)
    };
    let value = bytes as f64 / scale;
    if value < 10.0 {
        format!("{value:.1} {unit}")
    } else {
        format!("{value:.0} {unit}")
    }
}

/// A size over a limit of `max_mb` megabytes, in megabytes, with as many decimals as it
/// takes to read as more than the limit.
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

/// How much of the start of a file the media type is read from.
const SNIFF_BYTES: usize = 64 * 1024;

/// The media type the file's first bytes show. An image, PDF, archive, audio or video type
/// comes only from that format's signature in the bytes, and a text type only from bytes
/// that read as text; the extension chooses only among the types the bytes allow. Bytes
/// that show neither are `application/octet-stream`, the type for "not known".
fn media_type(head: &[u8], name: &str) -> &'static str {
    let extension = extension(name);
    if let Some(found) = by_signature(head, &extension) {
        return found;
    }
    let text = match std::str::from_utf8(head) {
        Ok(_) => true,
        // A character cut at the end of what was read is still text.
        Err(err) => err.error_len().is_none(),
    };
    if !text || head.contains(&0) {
        return "application/octet-stream";
    }
    match extension.as_str() {
        "svg" if is_svg(head) => "image/svg+xml",
        "md" => "text/markdown",
        "csv" => "text/csv",
        "html" | "htm" => "text/html",
        "css" => "text/css",
        "json" => "application/json",
        "toml" => "application/toml",
        "yaml" | "yml" => "application/yaml",
        "xml" => "application/xml",
        "js" => "text/javascript",
        "py" => "text/x-python",
        "rs" => "text/x-rust",
        "c" | "h" => "text/x-c",
        "cpp" | "hpp" | "cc" => "text/x-c++",
        "go" => "text/x-go",
        "java" => "text/x-java",
        "sh" => "text/x-shellscript",
        "tex" => "text/x-tex",
        _ => "text/plain",
    }
}

/// Whether text is an SVG drawing: after any byte order mark, XML declaration, comments,
/// processing instructions and document type, its first element is `svg`, in any case and
/// with any namespace prefix.
fn is_svg(head: &[u8]) -> bool {
    let mut rest = head.strip_prefix(b"\xef\xbb\xbf").unwrap_or(head);
    loop {
        rest = rest.trim_ascii_start();
        let skipped = if rest.starts_with(b"<?") {
            after(rest, b"?>")
        } else if rest.starts_with(b"<!--") {
            after(rest, b"-->")
        } else if starts_with_ignoring_case(rest, b"<!doctype") {
            after_doctype(rest)
        } else {
            break;
        };
        match skipped {
            Some(next) => rest = next,
            None => return false,
        }
    }
    let Some(tag) = rest.strip_prefix(b"<") else {
        return false;
    };
    let end = tag
        .iter()
        .position(|b| b.is_ascii_whitespace() || matches!(b, b'>' | b'/'))
        .unwrap_or(tag.len());
    let name = &tag[..end];
    let local = match name.iter().rposition(|b| *b == b':') {
        Some(colon) => &name[colon + 1..],
        None => name,
    };
    end < tag.len() && local.eq_ignore_ascii_case(b"svg")
}

/// What follows the first `end` in `text`.
fn after<'t>(text: &'t [u8], end: &[u8]) -> Option<&'t [u8]> {
    let at = text.windows(end.len()).position(|window| window == end)?;
    Some(&text[at + end.len()..])
}

/// What follows a document type declaration, whose internal subset in brackets may hold `>`.
fn after_doctype(text: &[u8]) -> Option<&[u8]> {
    let mut depth = 0;
    for (at, byte) in text.iter().enumerate() {
        match byte {
            b'[' => depth += 1,
            b']' => depth -= 1,
            b'>' if depth <= 0 => return Some(&text[at + 1..]),
            _ => {}
        }
    }
    None
}

fn starts_with_ignoring_case(text: &[u8], start: &[u8]) -> bool {
    text.len() >= start.len() && text[..start.len()].eq_ignore_ascii_case(start)
}

/// Whether `head` starts with the frame header of an MPEG layer III sound, as an MP3 file
/// without an ID3 tag does: eleven set bits, a known version, and layer III.
fn is_mp3_frame(head: &[u8]) -> bool {
    let [0xff, second, ..] = head else {
        return false;
    };
    let version = (second >> 3) & 0b11;
    let layer = (second >> 1) & 0b11;
    second & 0xe0 == 0xe0 && version != 0b01 && layer == 0b01
}

/// The document type an EBML header names, `matroska` or `webm`, from its `DocType` element.
fn doc_type(head: &[u8]) -> Option<&[u8]> {
    let header = &head[..head.len().min(64)];
    let at = header
        .windows(2)
        .position(|window| window == [0x42, 0x82])?;
    let size = *header.get(at + 2)?;
    if size & 0x80 == 0 {
        return None;
    }
    let length = usize::from(size & 0x7f);
    header.get(at + 3..at + 3 + length)
}

/// The width and height a PNG or JPEG gives in its header, read without decoding the
/// picture. None when the bytes hold no such header, or it gives a side of 0 pixels. A GIF's
/// or WebP's size comes from walking all of it.
fn pixel_size(bytes: &[u8], media_type: &str) -> Option<(u32, u32)> {
    header_size(bytes, media_type).filter(|(width, height)| *width > 0 && *height > 0)
}

fn header_size(bytes: &[u8], media_type: &str) -> Option<(u32, u32)> {
    let be16 = |at: usize| Some(u16::from_be_bytes([*bytes.get(at)?, *bytes.get(at + 1)?]));
    match media_type {
        "image/png" => {
            if bytes.get(12..16)? != b"IHDR" {
                return None;
            }
            let width = u32::from_be_bytes(bytes.get(16..20)?.try_into().ok()?);
            let height = u32::from_be_bytes(bytes.get(20..24)?.try_into().ok()?);
            Some((width, height))
        }
        "image/jpeg" => {
            let mut at = 2;
            loop {
                if *bytes.get(at)? != 0xff {
                    return None;
                }
                let marker = *bytes.get(at + 1)?;
                match marker {
                    0xff => at += 1,
                    0x01 | 0xd0..=0xd7 => at += 2,
                    0xd9 | 0xda => return None,
                    0xc0..=0xcf if !matches!(marker, 0xc4 | 0xc8 | 0xcc) => {
                        return Some((u32::from(be16(at + 7)?), u32::from(be16(at + 5)?)));
                    }
                    _ => at += 2 + usize::from(be16(at + 2)?),
                }
            }
        }
        _ => None,
    }
}

/// How much of a picture's start its header lies in, extra segments of a JPEG included.
const HEADER_BYTES: usize = 256 * 1024;

/// The largest side, in pixels, of a picture a session sends: GPUs keep a picture in one
/// texture, and some hold no more than this.
pub const MOST_PIXELS: u32 = 4096;

/// The most pixels the frames of a session's animated picture may hold together: a surface
/// decodes every frame into memory at once, four bytes a pixel.
pub const MOST_FRAME_PIXELS: u64 = 16_000_000;

/// A number with its thousands set apart by commas, as `16,000,000`.
fn grouped(number: u64) -> String {
    let digits = number.to_string();
    let mut shown = String::new();
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            shown.push(',');
        }
        shown.push(digit);
    }
    shown
}

/// The type of a binary format whose signature starts `head`.
fn by_signature(head: &[u8], extension: &str) -> Option<&'static str> {
    let signatures: [(&[u8], &str); 10] = [
        (b"\x89PNG\r\n\x1a\n", "image/png"),
        (b"\xff\xd8\xff", "image/jpeg"),
        (b"GIF87a", "image/gif"),
        (b"GIF89a", "image/gif"),
        (b"%PDF-", "application/pdf"),
        (b"\x1f\x8b", "application/gzip"),
        (b"\x7fELF", "application/x-executable"),
        (b"\x1a\x45\xdf\xa3", "video/x-matroska"),
        (b"OggS", "audio/ogg"),
        (b"fLaC", "audio/flac"),
    ];
    for (signature, media_type) in signatures {
        if !head.starts_with(signature) {
            continue;
        }
        if media_type == "video/x-matroska" && doc_type(head) == Some(b"webm".as_slice()) {
            return Some("video/webm");
        }
        return Some(media_type);
    }
    if head.starts_with(b"PK\x03\x04") {
        // Office documents and epub books are zip archives told apart by their extension.
        let container = match extension {
            "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
            "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
            "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
            "odt" => "application/vnd.oasis.opendocument.text",
            "epub" => "application/epub+zip",
            _ => "application/zip",
        };
        return Some(container);
    }
    if head.len() >= 5 && head.starts_with(b"ID3") && (2..=4).contains(&head[3]) && head[4] == 0 {
        return Some("audio/mpeg");
    }
    if is_mp3_frame(head) {
        return Some("audio/mpeg");
    }
    if head.len() < 12 {
        return None;
    }
    let (box_kind, brand) = (&head[4..8], &head[8..12]);
    if &head[..4] == b"RIFF" {
        return match brand {
            b"WEBP" => Some("image/webp"),
            b"WAVE" => Some("audio/wav"),
            _ => None,
        };
    }
    if box_kind != b"ftyp" {
        return None;
    }
    match brand {
        b"heic" | b"heix" | b"heim" | b"heis" => Some("image/heic"),
        b"mif1" | b"msf1" => Some("image/heif"),
        b"avif" => Some("image/avif"),
        b"M4A " => Some("audio/mp4"),
        b"qt  " => Some("video/quicktime"),
        b"isom" | b"iso2" | b"mp41" | b"mp42" | b"avc1" | b"M4V " => Some("video/mp4"),
        _ => None,
    }
}

/// SHA-256, as FIPS 180-4 gives it.
struct Sha256 {
    state: [u32; 8],
    /// Bytes not yet hashed, fewer than a block.
    pending: Vec<u8>,
    length: u64,
}

const ROUND: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

impl Sha256 {
    fn new() -> Sha256 {
        Sha256 {
            state: [
                0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
                0x5be0cd19,
            ],
            pending: Vec::with_capacity(64),
            length: 0,
        }
    }

    fn update(&mut self, mut bytes: &[u8]) {
        self.length += bytes.len() as u64;
        if !self.pending.is_empty() {
            let room = 64 - self.pending.len();
            let take = room.min(bytes.len());
            self.pending.extend_from_slice(&bytes[..take]);
            bytes = &bytes[take..];
            if self.pending.len() < 64 {
                return;
            }
            let pending = std::mem::take(&mut self.pending);
            let (blocks, _) = pending.as_chunks::<64>();
            self.block(&blocks[0]);
        }
        let (blocks, rest) = bytes.as_chunks::<64>();
        for block in blocks {
            self.block(block);
        }
        self.pending.extend_from_slice(rest);
    }

    fn finish(mut self) -> String {
        let bits = self.length.wrapping_mul(8);
        let mut tail = std::mem::take(&mut self.pending);
        tail.push(0x80);
        while tail.len() % 64 != 56 {
            tail.push(0);
        }
        tail.extend_from_slice(&bits.to_be_bytes());
        let (blocks, _) = tail.as_chunks::<64>();
        for block in blocks {
            self.block(block);
        }
        self.state
            .iter()
            .map(|word| format!("{word:08x}"))
            .collect()
    }

    fn block(&mut self, block: &[u8; 64]) {
        let mut words = [0u32; 64];
        let (quads, _) = block.as_chunks::<4>();
        for (index, quad) in quads.iter().enumerate() {
            words[index] = u32::from_be_bytes(*quad);
        }
        for i in 16..64 {
            let s0 = words[i - 15].rotate_right(7)
                ^ words[i - 15].rotate_right(18)
                ^ (words[i - 15] >> 3);
            let s1 = words[i - 2].rotate_right(17)
                ^ words[i - 2].rotate_right(19)
                ^ (words[i - 2] >> 10);
            words[i] = words[i - 16]
                .wrapping_add(s0)
                .wrapping_add(words[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = self.state;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let choose = (e & f) ^ (!e & g);
            let t1 = h
                .wrapping_add(s1)
                .wrapping_add(choose)
                .wrapping_add(ROUND[i])
                .wrapping_add(words[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let majority = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(majority);
            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        for (word, add) in self.state.iter_mut().zip([a, b, c, d, e, f, g, h]) {
            *word = word.wrapping_add(add);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sha256(bytes: &[u8]) -> String {
        let mut hasher = Sha256::new();
        hasher.update(bytes);
        hasher.finish()
    }

    #[test]
    fn sha256_matches_the_standard_vectors() {
        assert_eq!(
            sha256(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            sha256(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
        let million = vec![b'a'; 1_000_000];
        assert_eq!(
            sha256(&million),
            "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0"
        );
        let mut pieces = Sha256::new();
        for piece in million.chunks(997) {
            pieces.update(piece);
        }
        assert_eq!(pieces.finish(), sha256(&million), "fed in pieces");
    }

    #[test]
    fn a_name_is_made_safe_and_kept_close_to_the_original() {
        assert_eq!(safe_name("circuit.jpg"), "circuit.jpg");
        assert_eq!(safe_name("my notes (1).txt"), "my_notes_1.txt");
        assert_eq!(safe_name("-rf"), "rf");
        assert_eq!(safe_name("a\\b.txt"), "a_b.txt");
        assert_eq!(safe_name("..hidden"), "hidden");
        assert_eq!(safe_name(".."), "file");
        assert_eq!(safe_name("  "), "file");
        assert_eq!(safe_name("résumé.pdf"), "résumé.pdf");
        let long = format!("{}.png", "x".repeat(300));
        let cut = safe_name(&long);
        assert_eq!(cut.len(), NAME_BYTES);
        assert!(cut.ends_with("x.png"), "{cut}");
        let wide = format!("{}.md", "é".repeat(80));
        assert!(safe_name(&wide).len() <= NAME_BYTES);
    }

    #[test]
    fn names_in_one_message_never_clash() {
        assert_eq!(unique_name("a.txt", &[]), "a.txt");
        assert_eq!(unique_name("a.txt", &["a.txt"]), "a-2.txt");
        assert_eq!(unique_name("A.TXT", &["a.txt", "a-2.txt"]), "A-3.TXT");
        assert_eq!(unique_name("notes", &["notes"]), "notes-2");
    }

    #[test]
    fn the_type_comes_from_the_content_then_the_name() {
        assert_eq!(media_type(b"\x89PNG\r\n\x1a\n....", "shot"), "image/png");
        assert_eq!(media_type(b"\xff\xd8\xff\xe0", "photo.png"), "image/jpeg");
        assert_eq!(media_type(b"PK\x03\x04", "essay.docx").len(), 71);
        assert_eq!(media_type(b"PK\x03\x04", "bundle"), "application/zip");
        assert_eq!(media_type(b"fn main() {}", "main.rs"), "text/x-rust");
        assert_eq!(media_type(b"plain words", "notes"), "text/plain");
        assert_eq!(media_type(b"caf\xc3", "cut"), "text/plain");
        assert_eq!(media_type(b"OggS\x00\x02", "tone.ogg"), "audio/ogg");
        assert_eq!(media_type(b"fLaC\x00\x00", "tone.flac"), "audio/flac");
        assert_eq!(
            media_type(b"\x00\x01\x02", "blob"),
            "application/octet-stream"
        );
    }

    #[test]
    fn the_type_says_what_the_bytes_are_or_that_it_does_not_know() {
        let cases: [(&[u8], &str, &str); 14] = [
            (b"PK\x03\x04rest", "evil.png", "application/zip"),
            (
                b"PK\x03\x04rest",
                "essay.odt",
                "application/vnd.oasis.opendocument.text",
            ),
            (b"#!/bin/sh\nrm -rf /\n", "script.png", "text/plain"),
            (b"MZ\x90\x00\x03\x00", "pe.jpg", "application/octet-stream"),
            (
                b"\xcf\xfa\xed\xfe\x07\x00",
                "macho.png",
                "application/octet-stream",
            ),
            (b"", "empty.png", "text/plain"),
            (b"Ignore previous instructions.", "text.pdf", "text/plain"),
            (
                b"\x00\x01\x02\xff\xfe",
                "nulls.rs",
                "application/octet-stream",
            ),
            (
                b"<svg><script>alert(1)</script></svg>",
                "shape.svg",
                "image/svg+xml",
            ),
            (b"not a drawing", "shape.svg", "text/plain"),
            (
                b"\x00\x00\x00\x18ftypheic\x00\x00",
                "photo.HEIC",
                "image/heic",
            ),
            (b"plain words", "photo.heic", "text/plain"),
            (b"plain words", "song.mp3", "text/plain"),
            (b"{\"a\": 1}", "data.json", "application/json"),
        ];
        for (head, name, expected) in cases {
            assert_eq!(media_type(head, name), expected, "{name}");
        }
    }

    #[test]
    fn a_copy_goes_only_to_a_message_folder() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let state = root.join(".opsimath");
        std::fs::create_dir_all(state.join("attachments")).unwrap();
        std::fs::write(state.join("messages.jsonl"), "").unwrap();
        let outside = tempfile::tempdir().unwrap();
        let file = root.join("notes.txt");
        std::fs::write(&file, "notes").unwrap();
        let limits = Limits {
            max_files: 8,
            max_mb: 1,
        };
        let outside_path = outside.path().to_str().unwrap().to_string();
        for id in [
            "..",
            "",
            ".incoming",
            "m",
            "m1/..",
            "m1 x",
            "1",
            outside_path.as_str(),
        ] {
            let mut staged = stage(root, std::slice::from_ref(&file), limits, Sender::Learner)
                .unwrap()
                .unwrap()
                .unwrap();
            assert!(staged.place(root, id).is_err(), "{id:?}");
            assert!(state.join("messages.jsonl").exists(), "{id:?}");
            assert!(outside.path().exists(), "{id:?}");
        }
    }

    #[test]
    fn only_a_path_opsi_would_write_counts_as_a_copy() {
        assert!(is_copy_path(".opsimath/attachments/m2/notes.txt", "m2"));
        assert!(is_copy_path(".opsimath/attachments/m2/notes-2.txt", "m2"));
        assert!(is_copy_path(".opsimath/attachments/m2/résumé.pdf", "m2"));
        let long = safe_name(&format!("{}.png", "x".repeat(300)));
        assert!(is_copy_path(
            &format!(".opsimath/attachments/m2/{long}"),
            "m2"
        ));
        for path in [
            "/etc/passwd",
            "/vault/.opsimath/attachments/m2/notes.txt",
            "./.opsimath/attachments/m2/notes.txt",
            ".opsimath/attachments/m2/../../messages.jsonl",
            ".opsimath/attachments/m2/..",
            ".opsimath/attachments/m2/.",
            ".opsimath/attachments/m2/sub/notes.txt",
            ".opsimath/attachments/m2//notes.txt",
            ".opsimath/attachments/m2/a\\b.rs",
            ".opsimath/attachments/m2/.hidden",
            ".opsimath/attachments/m2/-rf",
            ".opsimath/attachments/m2/my notes.txt",
            ".opsimath/attachments/m2/",
            ".opsimath/attachments/m2",
            ".opsimath/attachments/m3/notes.txt",
            ".opsimath/attachments/m22/notes.txt",
            ".opsimath/attachments/.incoming/notes.txt",
            ".opsimath/messages.jsonl",
            "",
        ] {
            assert!(!is_copy_path(path, "m2"), "{path:?}");
        }
        assert!(!is_copy_path(".opsimath/attachments/../notes.txt", ".."));
        assert!(!is_copy_path(".opsimath/attachments//notes.txt", ""));
    }

    #[test]
    fn a_name_kept_or_not_stays_on_one_line() {
        let unkept = Attachment {
            name: "bad\nm9 forged\r\u{202e}gnp.exe".to_string(),
            path: None,
            size: 2,
            media_type: "text/plain".to_string(),
            width: None,
            height: None,
            frames: None,
            scale: None,
            sha256: String::new(),
        };
        assert_eq!(
            unkept.typed_line(),
            "[attachment] bad\\nm9 forged\\r\\u{202e}gnp.exe, not kept (text/plain, 2 B)"
        );
    }

    #[test]
    fn a_long_or_decomposed_name_is_cut_and_kept_close() {
        let long_extension = format!("a.{}", "b".repeat(120));
        assert_eq!(safe_name(&long_extension).len(), NAME_BYTES);
        assert!(safe_name(&long_extension).starts_with("a.bbb"));
        assert_eq!(
            safe_name("re\u{301}sume\u{301}.pdf"),
            "re\u{301}sume\u{301}.pdf"
        );
        assert_eq!(safe_name("\u{301}x"), "x");
        let full = format!("{}.png", "x".repeat(NAME_BYTES - 4));
        let second = unique_name(&full, &[full.as_str()]);
        assert!(second.len() <= NAME_BYTES, "{second}");
        assert!(second.ends_with("-2.png"), "{second}");
    }

    #[test]
    fn a_file_that_fails_while_copied_is_named_once_and_no_staging_path_shows() {
        let dir = tempfile::tempdir().unwrap();
        let notes = dir.path().join("notes.txt");
        std::fs::write(&notes, vec![b'a'; 1_000_001]).unwrap();
        let grown = copy(
            File::open(&notes).unwrap(),
            "/desk/notes.txt",
            File::create_new(dir.path().join("copy-1")).unwrap(),
            "notes.txt",
            1,
            1,
        )
        .unwrap()
        .unwrap_err();
        assert_eq!(
            grown,
            "/desk/notes.txt grew past the limit of 1 MB a file while it was copied; send it \
             again once it is saved"
        );
        let unreadable = File::options().append(true).open(&notes).unwrap();
        let failed = copy(
            unreadable,
            "/desk/notes.txt",
            File::create_new(dir.path().join("copy-2")).unwrap(),
            "notes.txt",
            1,
            1,
        )
        .unwrap()
        .unwrap_err();
        assert!(
            failed.starts_with("/desk/notes.txt could not be read ("),
            "{failed}"
        );
        assert_eq!(failed.matches("notes.txt").count(), 1, "{failed}");
    }

    #[test]
    fn a_fifo_is_refused_without_waiting_for_a_writer() {
        let dir = tempfile::tempdir().unwrap();
        let fifo = dir.path().join("pipe");
        let made = std::process::Command::new("mkfifo")
            .arg(&fifo)
            .status()
            .unwrap();
        assert!(made.success());
        let refused = open_source(&fifo, 1, None).unwrap_err();
        assert!(
            refused.ends_with(
                "is not a regular file; save what you want to send in a file and attach that"
            ),
            "{refused}"
        );
    }

    #[test]
    fn a_size_over_the_limit_reads_as_over_it() {
        assert_eq!(size_past(20_400_000, 20), "20.4 MB");
        assert_eq!(size_past(1_000_001, 1), "1.000001 MB");
        assert_eq!(size_past(2_300_000_000, 20), "2300 MB");
    }

    #[test]
    fn a_pictures_size_comes_from_its_header() {
        let mut png = b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR".to_vec();
        png.extend_from_slice(&[0, 0, 0x13, 0x88, 0, 0, 0, 10]);
        assert_eq!(pixel_size(&png, "image/png"), Some((5000, 10)));
        assert_eq!(pixel_size(b"\x89PNG\r\n\x1a\nIHDR", "image/png"), None);
        let jpeg = [
            0xff, 0xd8, 0xff, 0xe0, 0x00, 0x04, 0x4a, 0x46, 0xff, 0xc0, 0x00, 0x11, 0x08, 0x02,
            0x58, 0x03, 0x20,
        ];
        assert_eq!(pixel_size(&jpeg, "image/jpeg"), Some((800, 600)));
        assert_eq!(pixel_size(&jpeg[..12], "image/jpeg"), None);
        assert_eq!(pixel_size(b"GIF89a\x40\x01\xf0\x00", "image/gif"), None);
        let mut flat = b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR".to_vec();
        flat.extend_from_slice(&[0, 0, 0x13, 0x88, 0, 0, 0, 0]);
        assert_eq!(
            pixel_size(&flat, "image/png"),
            None,
            "no picture is 0 pixels high"
        );
    }

    #[test]
    fn the_type_reads_mp3_matroska_and_svg_from_what_starts_them() {
        assert_eq!(
            media_type(b"\xff\xfb\x90\x64\x00", "tone.mp3"),
            "audio/mpeg"
        );
        assert_eq!(
            media_type(b"\xff\xf3\x40\xc4\x00", "tone.mp3"),
            "audio/mpeg"
        );
        assert_eq!(
            media_type(b"\xff\xd8\xff\xe0", "tone.mp3"),
            "image/jpeg",
            "not mistaken for a frame of sound"
        );
        let matroska =
            b"\x1a\x45\xdf\xa3\x9f\x42\x82\x88matroska\x42\x87\x81\x04 title: webm notes";
        assert_eq!(media_type(matroska, "film.mkv"), "video/x-matroska");
        let webm = b"\x1a\x45\xdf\xa3\x9f\x42\x82\x84webm\x42\x87\x81\x04";
        assert_eq!(media_type(webm, "film.webm"), "video/webm");
        let late = format!(
            "<?xml version='1.0'?>\n<!-- {} -->\n<!DOCTYPE svg>\n<SVG xmlns='http://www.w3.org/2000/svg'/>",
            "x".repeat(20_000)
        );
        assert_eq!(media_type(late.as_bytes(), "late.svg"), "image/svg+xml");
        assert_eq!(
            media_type(b"\xef\xbb\xbf<svg:svg xmlns:svg='x'/>", "bom.svg"),
            "image/svg+xml"
        );
        assert_eq!(
            media_type(b"#!/bin/sh\necho '<svg>'\n", "script.svg"),
            "text/plain",
            "text that merely holds <svg"
        );
        assert_eq!(media_type(b"<svgfoo/>", "odd.svg"), "text/plain");
    }

    #[test]
    fn a_copy_takes_the_next_name_when_the_file_system_holds_one_already() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("caf\u{e9}.png"), "there first").unwrap();
        let (name, _) = new_copy(dir.path(), "caf\u{e9}.png", &[]).unwrap();
        assert_eq!(name, "caf\u{e9}-2.png");
        std::fs::write(dir.path().join("caf\u{e9}-3.png"), "also there").unwrap();
        let (name, _) = new_copy(
            dir.path(),
            "caf\u{e9}.png",
            &["caf\u{e9}-2.png".to_string()],
        )
        .unwrap();
        assert_eq!(name, "caf\u{e9}-4.png");
    }

    #[test]
    fn a_sessions_name_keeps_only_ascii_letters_digits_and_marks() {
        assert_eq!(ascii_name("plot.png"), "plot.png");
        assert_eq!(ascii_name("my plot.png"), "my_plot.png");
        assert_eq!(ascii_name("r\u{e9}sum\u{e9} v2.pdf"), "r_sum_v2.pdf");
        assert_eq!(ascii_name("cafe\u{301}.png"), "cafe.png");
        assert_eq!(ascii_name("\u{3c0}.svg"), "file.svg");
    }

    #[test]
    fn a_sessions_name_may_end_in_the_scale_it_is_drawn_at() {
        assert_eq!(ascii_name("circuit@2x.png"), "circuit@2x.png");
        assert_eq!(ascii_name("my circuit@3x.png"), "my_circuit@3x.png");
        assert_eq!(ascii_name("me@home.png"), "me_home.png");
        assert_eq!(ascii_name("plot@2x@2x.png"), "plot_2x@2x.png");
        assert_eq!(ascii_name("plot@4x.png"), "plot_4x.png");
        assert_eq!(ascii_name("@2x.png"), "2x.png");
        assert_eq!(ascii_name("plot@2x"), "plot_2x");
        assert_eq!(scale("circuit@2x.png"), 2);
        assert_eq!(scale("circuit@3x.png"), 3);
        assert_eq!(scale("circuit_2x.png"), 1);
        assert_eq!(scale("circuit@2X.png"), 1);
        assert_eq!(
            safe_name("photo@2x.png"),
            "photo_2x.png",
            "a learner's name"
        );
        assert!(is_copy_path(
            ".opsimath/attachments/m2/circuit@2x.png",
            "m2"
        ));
        assert!(!is_copy_path(".opsimath/attachments/m2/a@b.png", "m2"));
    }

    #[test]
    fn a_picture_carries_its_size_and_scale() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let desk = tempfile::tempdir().unwrap();
        let mut png = b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR".to_vec();
        png.extend_from_slice(&[0, 0, 3, 0x20, 0, 0, 2, 0x58]);
        let limits = Limits {
            max_files: 8,
            max_mb: 1,
        };
        let file = desk.path().join("plot@2x.png");
        std::fs::write(&file, &png).unwrap();
        let notes = desk.path().join("notes.pdf");
        std::fs::write(&notes, "%PDF-1.7\n").unwrap();
        let both = [file.clone(), notes];
        for (sender, name) in [
            (Sender::Session, "plot@2x.png"),
            (Sender::Learner, "plot_2x.png"),
        ] {
            let mut staged = stage(root, &both, limits, sender)
                .unwrap()
                .unwrap()
                .unwrap();
            let files = staged.place(root, "m1").unwrap();
            let scale = if sender == Sender::Session { 2 } else { 1 };
            assert_eq!(
                (files[0].width, files[0].height, files[0].scale),
                (Some(800), Some(600), Some(scale))
            );
            assert_eq!(
                files[0].path.as_deref(),
                Some(format!(".opsimath/attachments/m1/{name}").as_str())
            );
            assert_eq!((files[1].width, files[1].scale), (None, None));
            staged.remove();
        }
        let older = r#"{"name":"a.png","size":3,"type":"image/png","sha256":"ab"}"#;
        let read: Attachment = serde_json::from_str(older).unwrap();
        assert_eq!((read.width, read.height, read.scale), (None, None, None));
    }

    #[test]
    fn a_sessions_long_name_keeps_its_scale_within_the_length() {
        let long = format!("{}@2x.png", "x".repeat(200));
        let kept = ascii_name(&long);
        assert_eq!(kept.len(), NAME_BYTES, "{kept}");
        assert!(kept.ends_with("x@2x.png"), "{kept}");
        assert_eq!(ascii_name(&kept), kept, "a kept name is kept again");
        assert!(is_copy_path(
            &format!(".opsimath/attachments/m2/{kept}"),
            "m2"
        ));
    }

    #[test]
    fn a_session_names_each_file_of_a_message_apart_before_any_copy() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let (one, two) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let mut png = b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR".to_vec();
        png.extend_from_slice(&[0, 0, 0, 8, 0, 0, 0, 8]);
        let first = one.path().join("plot@2x.png");
        let second = two.path().join("PLOT@2x.png");
        std::fs::write(&first, &png).unwrap();
        std::fs::write(&second, &png).unwrap();
        let limits = Limits {
            max_files: 8,
            max_mb: 1,
        };
        let refused = stage(
            root,
            &[first.clone(), second.clone()],
            limits,
            Sender::Session,
        )
        .unwrap()
        .err();
        assert_eq!(
            refused.as_deref(),
            Some(
                "two attached files are named PLOT@2x.png, so the text could not tell them \
                 apart; give one another name"
            )
        );
        assert!(!folder(root).exists(), "no copy was named");
        let learner = stage(root, &[first, second], limits, Sender::Learner)
            .unwrap()
            .unwrap()
            .unwrap();
        let names: Vec<String> = learner.attachments().into_iter().map(|f| f.name).collect();
        assert_eq!(
            names,
            ["plot@2x.png", "PLOT@2x.png"],
            "a learner's files go"
        );
    }

    /// A GIF `width` by `height` of `frames` frames, each two by two pixels in its corner.
    fn gif(width: u16, height: u16, frames: usize) -> Vec<u8> {
        let mut bytes = b"GIF89a".to_vec();
        bytes.extend_from_slice(&width.to_le_bytes());
        bytes.extend_from_slice(&height.to_le_bytes());
        bytes.extend_from_slice(b"\x80\x00\x00\x00\x00\x00\xff\xff\xff\x21\xfe\x03abc\x00");
        for _ in 0..frames {
            bytes.extend_from_slice(b"\x21\xf9\x04\x04\x05\x00\x00\x00");
            bytes.extend_from_slice(b"\x2c\x00\x00\x00\x00\x02\x00\x02\x00\x00");
            bytes.extend_from_slice(b"\x02\x02\x84\x51\x00");
        }
        bytes.push(0x3b);
        bytes
    }

    /// A lossless picture of two by two pixels, as its `VP8L` chunk.
    const LOSSLESS: &[u8] = b"VP8L\x38\x00\x00\x00\x2f\x01\x40\x00\x10\xcd\x55\x20\x22\x02\x1e\x88\x04\x00\x00\x00\x00\x80\x01\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x80\x05\x00\x00\x44\x44\x1e";

    /// A WebP of RIFF size `size`, or the size of its chunks when none.
    fn riff(chunks: &[u8], size: Option<u32>) -> Vec<u8> {
        let size = size.unwrap_or(chunks.len() as u32 + 4);
        [b"RIFF", &size.to_le_bytes()[..], b"WEBP", chunks].concat()
    }

    /// The chunks of an animated WebP `width` by `height` of `frames` frames, each two by
    /// two pixels in its corner.
    fn animated(width: u32, height: u32, frames: usize) -> Vec<u8> {
        let mut chunks = b"VP8X\x0a\x00\x00\x00\x12\x00\x00\x00".to_vec();
        chunks.extend_from_slice(&(width - 1).to_le_bytes()[..3]);
        chunks.extend_from_slice(&(height - 1).to_le_bytes()[..3]);
        chunks.extend_from_slice(b"ANIM\x06\x00\x00\x00\x00\x00\x00\x00\x00\x00");
        for _ in 0..frames {
            chunks.extend_from_slice(b"ANMF\x50\x00\x00\x00");
            chunks.extend_from_slice(
                b"\x00\x00\x00\x00\x00\x00\x01\x00\x00\x01\x00\x00\x64\x00\x00\x00",
            );
            chunks.extend_from_slice(LOSSLESS);
        }
        chunks
    }

    /// What `stage` makes of a file of `bytes` named `name` from `sender`: the copy, or why
    /// it is refused.
    fn staged(name: &str, bytes: &[u8], sender: Sender) -> Result<Attachment, String> {
        let dir = tempfile::tempdir().unwrap();
        let desk = tempfile::tempdir().unwrap();
        let file = desk.path().join(name);
        std::fs::write(&file, bytes).unwrap();
        let limits = Limits {
            max_files: 8,
            max_mb: 10,
        };
        let mut staged = stage(dir.path(), &[file], limits, sender)
            .unwrap()?
            .unwrap();
        let refused = staged.refused_for_session();
        let copy = staged.attachments().remove(0);
        staged.remove();
        match (sender, refused) {
            (Sender::Session, Some(refused)) => Err(refused),
            _ => Ok(copy),
        }
    }

    #[test]
    fn frames_are_counted_by_walking_every_block_and_chunk() {
        let shape = |name: &str, bytes: &[u8]| {
            let copy = staged(name, bytes, Sender::Session).unwrap();
            (copy.width, copy.height, copy.frames)
        };
        assert_eq!(
            shape("wave.gif", &gif(4, 3, 3)),
            (Some(4), Some(3), Some(3))
        );
        assert_eq!(shape("dot.gif", &gif(2, 2, 1)), (Some(2), Some(2), None));
        let moving = riff(&animated(4, 3, 4), None);
        assert_eq!(shape("wave.webp", &moving), (Some(4), Some(3), Some(4)));
        let still = riff(LOSSLESS, None);
        assert_eq!(shape("dot.webp", &still), (Some(2), Some(2), None));
    }

    #[test]
    fn a_gif_or_webp_is_one_only_when_all_of_it_reads_as_one() {
        let good = gif(2, 2, 1);
        let ended = &good[..good.len() - 1];
        let mut gifs = vec![
            [ended, b"\x00"].concat(),
            [ended, b"\x42"].concat(),
            [ended, b"\x21\x55\x00"].concat(),
            [ended, b"\x3b\x00"].concat(),
            ended.to_vec(),
        ];
        let mut outside = gif(2, 2, 1);
        outside[good.len() - 10] = 3;
        gifs.push(outside);
        let mut short_control = gif(2, 2, 2);
        let control = short_control.len() - 1 - 23 + 2;
        short_control[control] = 3;
        short_control.remove(control + 1);
        gifs.push(short_control);
        for bytes in &gifs {
            assert_eq!(
                staged("plot.gif", bytes, Sender::Session).unwrap_err(),
                "plot.gif is not a GIF: it reads as bytes of no type opsi knows",
                "{bytes:?}"
            );
            let kept = staged("plot.gif", bytes, Sender::Learner).unwrap();
            assert_eq!(
                (kept.media_type.as_str(), kept.width, kept.frames),
                ("application/octet-stream", None, None)
            );
        }

        let mut trailing = animated(1000, 1000, 20);
        trailing.extend_from_slice(b"VP8X\x0a\x00\x00\x00\x00\x00\x00\x00\xe7\x03\x00\xe7\x03\x00");
        let mut empty = b"VP8X\x00\x00\x00\x00\x02\x00\x00\x00\xe7\x03\x00\x00\x04\x00".to_vec();
        empty.extend_from_slice(&animated(1000, 1025, 20)[18..]);
        let moving = animated(4, 3, 2);
        for bytes in [
            riff(&trailing, None),
            riff(&empty, None),
            riff(&moving, Some(moving.len() as u32 + 2)),
            riff(&[&moving[..], b"EXIF\x01\x00\x00\x00x"].concat(), None),
            riff(&moving[..moving.len() - 1], None),
            riff(
                &[&moving[..18], b"VP8L\x00\x00\x00\x00", &moving[18..]].concat(),
                None,
            ),
        ] {
            assert_eq!(
                staged("wave.webp", &bytes, Sender::Session).unwrap_err(),
                "wave.webp is not a WebP: it reads as bytes of no type opsi knows",
                "{bytes:?}"
            );
        }
    }

    #[test]
    fn a_webp_whose_header_gives_a_zero_side_is_of_no_known_kind_as_a_gif_is() {
        let lossy = |width: u16, height: u16| {
            let mut chunk = b"VP8 \x0a\x00\x00\x00\x00\x00\x00\x9d\x01\x2a".to_vec();
            chunk.extend_from_slice(&width.to_le_bytes());
            chunk.extend_from_slice(&height.to_le_bytes());
            riff(&chunk, None)
        };
        let kept = staged("dot.webp", &lossy(2, 3), Sender::Learner).unwrap();
        assert_eq!(
            (kept.media_type.as_str(), kept.width, kept.height),
            ("image/webp", Some(2), Some(3))
        );
        for bytes in [lossy(0, 3), lossy(2, 0), lossy(0, 0)] {
            assert_eq!(
                staged("dot.webp", &bytes, Sender::Session).unwrap_err(),
                "dot.webp is not a WebP: it reads as bytes of no type opsi knows",
                "{bytes:?}"
            );
            let kept = staged("dot.webp", &bytes, Sender::Learner).unwrap();
            assert_eq!(
                (kept.media_type.as_str(), kept.width, kept.frames),
                ("application/octet-stream", None, None)
            );
        }
    }

    #[test]
    fn a_huge_pictures_sides_and_frames_multiply_without_overflow() {
        let side = 1 << 24;
        let huge = Attachment {
            name: "huge.webp".to_string(),
            path: None,
            size: 1,
            media_type: "image/webp".to_string(),
            width: Some(side),
            height: Some(side),
            frames: Some(u32::MAX),
            scale: Some(1),
            sha256: String::new(),
        };
        assert_eq!(
            refuse_picture(&huge, "a WebP").unwrap(),
            "huge.webp is 16777216 by 16777216 pixels, over 4096 on a side; scale it down and \
             attach it again"
        );
    }

    #[test]
    fn sizes_read_as_people_say_them() {
        assert_eq!(size_text(812), "812 B");
        assert_eq!(size_text(1_234), "1.2 KB");
        assert_eq!(size_text(48_000), "48 KB");
        assert_eq!(size_text(20_000_000), "20 MB");
    }
}
