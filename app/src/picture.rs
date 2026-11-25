//! Whether the window may draw a picture, judged from the bytes it draws: a PNG, JPEG, GIF
//! or WebP, by its own bytes, of a size its header gives, and, when it moves, of few
//! enough frames. The window draws no other kind, SVG least of all: an SVG is a program for
//! whatever draws it. A vault is data anyone may have shaped, whatever its log says of a
//! file. Also how many pictures the window keeps drawn, and which it lets go. No GPUI here.

use std::collections::HashMap;
use std::fs::File;
use std::hash::Hash;
use std::io::Read;
use std::path::Path;

/// What the window may do with a picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Draw,
    /// Over `MOST_PIXELS` on a side, over `MOST_FRAME_PIXELS` in all its frames, or over
    /// `MOST_BYTES` as a file.
    TooLarge,
    /// Not a picture the window draws, or one of no pixels, whatever its name or the log
    /// says.
    Unreadable,
}

/// The largest side, in device pixels, of a picture the window draws: a GPU keeps a picture
/// in one texture, and some hold no more than this.
pub const MOST_PIXELS: u32 = 4096;

/// The most pixels a moving picture may hold in all its frames together. The window decodes
/// every frame before it shows the first, four bytes to a pixel.
pub const MOST_FRAME_PIXELS: u64 = 16_000_000;

/// The largest file the window reads as a picture.
pub const MOST_BYTES: u64 = 64 * 1024 * 1024;

/// The kinds of picture the window draws.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Png,
    Jpeg,
    Gif,
    Webp,
}

/// A picture's file read once: what the window may do with it, and, when it may draw it,
/// the very bytes that were judged, for the window to draw.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checked {
    pub verdict: Verdict,
    pub picture: Option<(Kind, Vec<u8>)>,
}

/// Reads the file at `path` once and judges what it read: see `judge`. A file that does not
/// start as a picture is not read further. Reads the disk, so it runs away from the window.
pub fn read(path: &Path) -> Checked {
    let refused = |verdict| Checked {
        verdict,
        picture: None,
    };
    let Ok(file) = File::open(path) else {
        return refused(Verdict::Unreadable);
    };
    let mut bytes = Vec::new();
    let mut file = file.take(MOST_BYTES + 1);
    if (&mut file).take(16).read_to_end(&mut bytes).is_err() || kind(&bytes).is_none() {
        return refused(Verdict::Unreadable);
    }
    if file.read_to_end(&mut bytes).is_err() {
        return refused(Verdict::Unreadable);
    }
    if bytes.len() as u64 > MOST_BYTES {
        return refused(Verdict::TooLarge);
    }
    match (judge(&bytes), kind(&bytes)) {
        (Verdict::Draw, Some(kind)) => Checked {
            verdict: Verdict::Draw,
            picture: Some((kind, bytes)),
        },
        (verdict, _) => refused(verdict),
    }
}

/// What the window may do with a picture's bytes: draw a PNG, JPEG, GIF or WebP whose
/// header gives a size of at most `MOST_PIXELS` on a side and, when it has more than one
/// frame, at most `MOST_FRAME_PIXELS` in all of them, counted without decoding any.
pub fn judge(bytes: &[u8]) -> Verdict {
    let Some((width, height)) = pixel_size(bytes) else {
        return Verdict::Unreadable;
    };
    if width.min(height) == 0 {
        return Verdict::Unreadable;
    }
    let frames = match kind(bytes) {
        Some(Kind::Gif) => gif_frames(bytes),
        Some(Kind::Webp) => webp_frames(bytes),
        _ => 1,
    };
    let all = u64::from(width) * u64::from(height) * frames;
    if width.max(height) > MOST_PIXELS || (frames > 1 && all > MOST_FRAME_PIXELS) {
        Verdict::TooLarge
    } else {
        Verdict::Draw
    }
}

/// The kind of picture `bytes` start as, by its signature.
fn kind(bytes: &[u8]) -> Option<Kind> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some(Kind::Png)
    } else if bytes.starts_with(b"\xff\xd8\xff") {
        Some(Kind::Jpeg)
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some(Kind::Gif)
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        Some(Kind::Webp)
    } else {
        None
    }
}

/// How many frames a GIF holds: its image descriptors, read past its colour tables and
/// the blocks of data after each. Each frame is decoded as large as the whole picture.
fn gif_frames(bytes: &[u8]) -> u64 {
    let table = |flags: u8| {
        if flags & 0x80 == 0 {
            0
        } else {
            3 << ((flags & 7) + 1)
        }
    };
    let mut frames = 0;
    let Some(&flags) = bytes.get(10) else {
        return frames;
    };
    let mut at = 13 + table(flags);
    // Data comes in blocks, each its length and then that many bytes, until one of none.
    let past_blocks = |mut at: usize| loop {
        match bytes.get(at) {
            Some(0) => return Some(at + 1),
            Some(&length) => at += 1 + usize::from(length),
            None => return None,
        }
    };
    loop {
        match bytes.get(at) {
            Some(0x21) => match past_blocks(at + 2) {
                Some(next) => at = next,
                None => return frames,
            },
            Some(0x2c) => {
                frames += 1;
                let Some(&flags) = bytes.get(at + 9) else {
                    return frames;
                };
                match past_blocks(at + 10 + table(flags) + 1) {
                    Some(next) => at = next,
                    None => return frames,
                }
            }
            _ => return frames,
        }
    }
}

/// How many frames a WebP holds: one, or, when its header says it moves, its frame
/// chunks. Each frame is decoded as large as the whole picture.
fn webp_frames(bytes: &[u8]) -> u64 {
    let moves = bytes.get(12..16) == Some(b"VP8X") && bytes.get(20).is_some_and(|f| f & 2 != 0);
    if !moves {
        return 1;
    }
    let mut frames = 0;
    let mut at = 12;
    while let (Some(name), Some(size)) = (bytes.get(at..at + 4), bytes.get(at + 4..at + 8)) {
        let size = u32::from_le_bytes([size[0], size[1], size[2], size[3]]) as usize;
        if name == b"ANMF" {
            frames += 1;
        }
        at = at
            .saturating_add(8)
            .saturating_add(size)
            .saturating_add(size % 2);
    }
    frames
}

/// The width and height a PNG, JPEG, GIF or WebP gives in its header, told apart by its
/// signature; none for any other bytes, which the window does not draw.
fn pixel_size(bytes: &[u8]) -> Option<(u32, u32)> {
    let be16 = |at: usize| Some(u16::from_be_bytes([*bytes.get(at)?, *bytes.get(at + 1)?]));
    let le16 = |at: usize| Some(u16::from_le_bytes([*bytes.get(at)?, *bytes.get(at + 1)?]));
    let le24 = |at: usize| {
        Some(u32::from_le_bytes([
            *bytes.get(at)?,
            *bytes.get(at + 1)?,
            *bytes.get(at + 2)?,
            0,
        ]))
    };
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        if bytes.get(12..16)? != b"IHDR" {
            return None;
        }
        let width = u32::from_be_bytes(bytes.get(16..20)?.try_into().ok()?);
        let height = u32::from_be_bytes(bytes.get(20..24)?.try_into().ok()?);
        return Some((width, height));
    }
    if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        return Some((u32::from(le16(6)?), u32::from(le16(8)?)));
    }
    if bytes.starts_with(b"RIFF") && bytes.get(8..12)? == b"WEBP" {
        return match bytes.get(12..16)? {
            b"VP8 " if bytes.get(23..26)? == [0x9d, 0x01, 0x2a] => {
                Some((u32::from(le16(26)? & 0x3fff), u32::from(le16(28)? & 0x3fff)))
            }
            b"VP8L" if *bytes.get(20)? == 0x2f => {
                let bits = u32::from_le_bytes(bytes.get(21..25)?.try_into().ok()?);
                Some(((bits & 0x3fff) + 1, ((bits >> 14) & 0x3fff) + 1))
            }
            b"VP8X" => Some((le24(24)? + 1, le24(27)? + 1)),
            _ => None,
        };
    }
    if !bytes.starts_with(b"\xff\xd8\xff") {
        return None;
    }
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

/// Pictures the window keeps drawn, by what drew them, each with its weight, such as the
/// bytes it holds. Past `most` of them or `most_weight` in all, `end_frame` lets go of
/// those used longest ago, never one used in the frame just drawn: that frame still needs
/// it, and a frame that uses more than fit keeps all it uses.
pub struct Kept<K, V> {
    all: HashMap<K, Entry<V>>,
    most: usize,
    most_weight: u64,
    weight: u64,
    frame: u64,
    ending: bool,
}

struct Entry<V> {
    value: V,
    weight: u64,
    used: u64,
}

impl<K: Hash + Eq + Clone, V: Clone> Kept<K, V> {
    pub fn new(most: usize, most_weight: u64) -> Kept<K, V> {
        Kept {
            all: HashMap::new(),
            most,
            most_weight,
            weight: 0,
            frame: 0,
            ending: false,
        }
    }

    /// The picture kept by `key`, marked as used in this frame.
    pub fn get(&mut self, key: &K) -> Option<V> {
        let entry = self.all.get_mut(key)?;
        entry.used = self.frame;
        Some(entry.value.clone())
    }

    /// Keeps a picture, used in this frame.
    pub fn keep(&mut self, key: K, value: V, weight: u64) {
        let entry = Entry {
            value,
            weight,
            used: self.frame,
        };
        self.weight += weight;
        if let Some(gone) = self.all.insert(key, entry) {
            self.weight -= gone.weight;
        }
    }

    /// Whether the caller should see that `end_frame` runs once this frame is drawn: true
    /// the first time it is asked in a frame.
    pub fn frame_needs_ending(&mut self) -> bool {
        !std::mem::replace(&mut self.ending, true)
    }

    /// Ends the frame: lets go of the pictures used longest ago while too many are kept,
    /// none used in this frame, and hands them back to be freed.
    pub fn end_frame(&mut self) -> Vec<V> {
        let frame = self.frame;
        self.frame += 1;
        self.ending = false;
        let over = |kept: &Self| kept.all.len() > kept.most || kept.weight > kept.most_weight;
        if !over(self) {
            return Vec::new();
        }
        let mut old: Vec<(u64, K)> = self
            .all
            .iter()
            .filter(|(_, entry)| entry.used < frame)
            .map(|(key, entry)| (entry.used, key.clone()))
            .collect();
        old.sort_by_key(|(used, _)| *used);
        let mut gone = Vec::new();
        for (_, key) in old {
            if !over(self) {
                break;
            }
            if let Some(entry) = self.all.remove(&key) {
                self.weight -= entry.weight;
                gone.push(entry.value);
            }
        }
        gone
    }
}

#[cfg(test)]
mod tests {
    use super::{Kept, Kind, MOST_BYTES, Verdict, read};
    use std::path::{Path, PathBuf};

    fn verdict(path: &Path) -> Verdict {
        read(path).verdict
    }

    fn file(name: &str, bytes: &[u8]) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("opsimath-picture-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(name);
        std::fs::write(&path, bytes).unwrap();
        path
    }

    fn png(width: u32, height: u32) -> Vec<u8> {
        let mut bytes = b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR".to_vec();
        bytes.extend_from_slice(&width.to_be_bytes());
        bytes.extend_from_slice(&height.to_be_bytes());
        bytes
    }

    #[test]
    fn a_raster_picture_is_drawn_only_when_its_header_says_it_fits() {
        assert_eq!(verdict(&file("plot.png", &png(640, 480))), Verdict::Draw);
        assert_eq!(
            verdict(&file("wide.png", &png(20_000, 100))),
            Verdict::TooLarge
        );
        assert_eq!(
            verdict(&file("tall.png", &png(100, 4097))),
            Verdict::TooLarge
        );
        for (name, header) in [
            ("flat.png", png(640, 0)),
            ("thin.png", png(0, 480)),
            ("none.gif", b"GIF89a\x00\x00\x00\x00".to_vec()),
        ] {
            assert_eq!(
                verdict(&file(name, &header)),
                Verdict::Unreadable,
                "{name}: a side of no pixels is no picture"
            );
        }
        assert_eq!(
            verdict(&file("text.png", b"not a picture")),
            Verdict::Unreadable,
            "whatever its name says"
        );
        assert_eq!(
            verdict(&file("gif.png", b"GIF89a\x40\x01\xf0\x00")),
            Verdict::Draw,
            "the bytes say what it is"
        );
        assert_eq!(
            verdict(&file("photo.heic", b"\x00\x00\x00\x18ftypheic")),
            Verdict::Unreadable
        );
        assert_eq!(
            verdict(&PathBuf::from("/nowhere/at/all.png")),
            Verdict::Unreadable
        );
    }

    #[test]
    fn the_pictures_used_longest_ago_go_first_and_never_one_this_frame_uses() {
        let mut kept: Kept<u32, u32> = Kept::new(3, u64::MAX);
        for at in 0..3 {
            kept.keep(at, at, 1);
            assert!(kept.frame_needs_ending());
            assert!(!kept.frame_needs_ending(), "once a frame");
            assert!(kept.end_frame().is_empty());
        }
        assert_eq!(kept.get(&0), Some(0));
        kept.keep(3, 3, 1);
        let mut gone = kept.end_frame();
        gone.sort();
        assert_eq!(gone, [1], "the one used longest ago");
        assert_eq!(kept.get(&1), None);
        assert_eq!(kept.get(&2), Some(2));
    }

    #[test]
    fn a_frame_that_uses_more_than_fit_keeps_them_all_while_it_uses_them() {
        let mut kept: Kept<u32, u32> = Kept::new(4, u64::MAX);
        for frame in 0..3 {
            for at in 0..10 {
                if kept.get(&at).is_none() {
                    assert_eq!(frame, 0, "a picture made again in frame {frame}");
                    kept.keep(at, at, 1);
                }
            }
            assert!(kept.end_frame().is_empty(), "frame {frame} lets go of none");
        }
        kept.get(&0);
        assert_eq!(kept.end_frame().len(), 6, "the next frame uses one of them");
    }

    #[test]
    fn pictures_go_when_they_weigh_too_much_together() {
        let mut kept: Kept<u32, u32> = Kept::new(100, 10);
        kept.keep(0, 0, 6);
        kept.end_frame();
        kept.keep(1, 1, 6);
        assert_eq!(kept.end_frame(), [0]);
        kept.keep(1, 1, 2);
        kept.keep(2, 2, 8);
        assert!(
            kept.end_frame().is_empty(),
            "a picture kept again weighs once"
        );
    }

    /// A GIF `width` by `height` of `frames` frames, each with a control block before it,
    /// and with a colour table when `table`.
    fn gif(width: u16, height: u16, frames: usize, table: bool) -> Vec<u8> {
        let mut bytes = b"GIF89a".to_vec();
        bytes.extend_from_slice(&width.to_le_bytes());
        bytes.extend_from_slice(&height.to_le_bytes());
        bytes.extend_from_slice(&[if table { 0x81 } else { 0 }, 0, 0]);
        if table {
            bytes.extend_from_slice(&[0; 12]);
        }
        bytes.extend_from_slice(b"\x21\xff\x0bNETSCAPE2.0\x03\x01\x00\x00\x00");
        for _ in 0..frames {
            bytes.extend_from_slice(b"\x21\xf9\x04\x00\x0a\x00\x00\x00");
            bytes.push(0x2c);
            bytes.extend_from_slice(&[0; 4]);
            bytes.extend_from_slice(&width.to_le_bytes());
            bytes.extend_from_slice(&height.to_le_bytes());
            bytes.extend_from_slice(&[0x80, 0, 0, 0, 1, 1, 1, 1, 1, 1]);
            bytes.extend_from_slice(&[2, 3, 0x44, 0x01, 0x01, 0]);
        }
        bytes.push(0x3b);
        bytes
    }

    /// A WebP `width` by `height` that moves when `frames` is some, with that many frames.
    fn webp(width: u32, height: u32, frames: Option<usize>) -> Vec<u8> {
        let mut body = b"WEBPVP8X\x0a\x00\x00\x00".to_vec();
        body.push(if frames.is_some() { 0x02 } else { 0 });
        body.extend_from_slice(&[0; 3]);
        body.extend_from_slice(&(width - 1).to_le_bytes()[..3]);
        body.extend_from_slice(&(height - 1).to_le_bytes()[..3]);
        body.extend_from_slice(b"ANIM\x06\x00\x00\x00\x00\x00\x00\x00\x00\x00");
        for _ in 0..frames.unwrap_or(0) {
            body.extend_from_slice(b"ANMF\x11\x00\x00\x00");
            body.extend_from_slice(&[0; 18]);
        }
        let mut bytes = b"RIFF".to_vec();
        bytes.extend_from_slice(&(body.len() as u32).to_le_bytes());
        bytes.extend_from_slice(&body);
        bytes
    }

    #[test]
    fn a_moving_picture_is_drawn_only_when_its_frames_hold_few_enough_pixels() {
        for (name, bytes, expected) in [
            ("eight.gif", gif(4096, 4096, 8, false), Verdict::TooLarge),
            ("wave.gif", gif(800, 500, 60, true), Verdict::TooLarge),
            ("short.gif", gif(800, 500, 40, true), Verdict::Draw),
            ("still.gif", gif(4096, 4000, 1, false), Verdict::Draw),
            ("many.webp", webp(1000, 1000, Some(20)), Verdict::TooLarge),
            ("few.webp", webp(1000, 1000, Some(16)), Verdict::Draw),
            ("still.webp", webp(4000, 4000, None), Verdict::Draw),
        ] {
            assert_eq!(verdict(&file(name, &bytes)), expected, "{name}");
        }
    }

    #[test]
    fn the_bytes_judged_are_the_bytes_handed_back_to_draw() {
        let bytes = gif(20, 10, 2, true);
        let checked = read(&file("two.gif", &bytes));
        assert_eq!(checked.verdict, Verdict::Draw);
        assert_eq!(checked.picture, Some((Kind::Gif, bytes)));
        let refused = read(&file("many.gif", &gif(4096, 4096, 8, false)));
        assert_eq!(
            refused.picture, None,
            "nothing is kept of a refused picture"
        );
    }

    #[test]
    fn a_file_too_large_to_read_is_not_drawn() {
        let path = file("huge.png", &png(10, 10));
        std::fs::File::options()
            .append(true)
            .open(&path)
            .unwrap()
            .set_len(MOST_BYTES + 1)
            .unwrap();
        assert_eq!(verdict(&path), Verdict::TooLarge);
    }

    #[test]
    fn an_svg_is_never_drawn_whatever_it_holds() {
        let plain = br#"<svg xmlns="http://www.w3.org/2000/svg" width="9" height="9"><path d="M0 0h9"/></svg>"#;
        assert_eq!(verdict(&file("plain.svg", plain)), Verdict::Unreadable);
        assert_eq!(verdict(&file("plain.png", plain)), Verdict::Unreadable);
    }
}
