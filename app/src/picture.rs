//! Whether the window may draw a picture, read from the file itself before anything decodes
//! it: a PNG, JPEG, GIF or WebP, by its own bytes, of a size its header gives. The window
//! draws no other kind, SVG least of all: an SVG is a program for whatever draws it. A
//! vault is data anyone may have shaped, whatever its log says of a file.

use std::fs::File;
use std::io::Read;
use std::path::Path;

/// What the window may do with a picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Draw,
    /// Over `MOST_PIXELS` on a side.
    TooLarge,
    /// Not a picture the window draws, or one of no pixels, whatever its name or the log
    /// says.
    Unreadable,
}

/// The largest side, in device pixels, of a picture the window draws: a GPU keeps a picture
/// in one texture, and some hold no more than this.
pub const MOST_PIXELS: u32 = 4096;

/// How much of a picture's start its header lies in, extra segments of a JPEG included.
const HEADER_BYTES: u64 = 256 * 1024;

/// Whether the window may draw the file at `path`, from its bytes alone: a PNG, JPEG, GIF or
/// WebP whose header gives its size. Reads the file, so it runs away from the window.
pub fn verdict(path: &Path) -> Verdict {
    let mut head = Vec::new();
    let read = File::open(path).and_then(|file| file.take(HEADER_BYTES).read_to_end(&mut head));
    match read.ok().and_then(|_| pixel_size(&head)) {
        Some((width, height)) if width.min(height) == 0 => Verdict::Unreadable,
        Some((width, height)) if width.max(height) > MOST_PIXELS => Verdict::TooLarge,
        Some(_) => Verdict::Draw,
        None => Verdict::Unreadable,
    }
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

#[cfg(test)]
mod tests {
    use super::{Verdict, verdict};
    use std::path::PathBuf;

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
    fn an_svg_is_never_drawn_whatever_it_holds() {
        let plain = br#"<svg xmlns="http://www.w3.org/2000/svg" width="9" height="9"><path d="M0 0h9"/></svg>"#;
        assert_eq!(verdict(&file("plain.svg", plain)), Verdict::Unreadable);
        assert_eq!(verdict(&file("plain.png", plain)), Verdict::Unreadable);
    }
}
