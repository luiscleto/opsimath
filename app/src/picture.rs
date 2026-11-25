//! Whether the window may draw a picture, read from the file itself before anything decodes
//! it: a raster picture's size from its header, and an SVG's text for anything that would
//! make the renderer read another file. A vault is data anyone may have shaped, whatever
//! its log says of a file.

use std::fs::File;
use std::io::Read;
use std::path::Path;

/// What the window may do with a picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Draw,
    /// Over `MOST_PIXELS` on a side, or an SVG over `SVG_MOST_BYTES`.
    TooLarge,
    /// An SVG that could make the renderer read another file.
    ReachesOut,
    /// Not a picture the window draws, whatever its name or the log says.
    Unreadable,
}

/// The largest side, in pixels, of a picture the window draws: a GPU keeps a picture in one
/// texture, and some hold no more than this. GPUI draws an SVG no larger than this.
pub const MOST_PIXELS: u32 = 4096;

/// How much of a picture's start its header lies in, extra segments of a JPEG included.
const HEADER_BYTES: u64 = 256 * 1024;

/// The largest SVG the window reads, in bytes, as opsi allows a session.
const SVG_MOST_BYTES: u64 = 8_000_000;

/// Whether the window may draw the file at `path`, which opsi logged as `media`. Reads the
/// file, so it runs away from the window.
pub fn verdict(path: &Path, media: &str) -> Verdict {
    let most = if media == "image/svg+xml" {
        SVG_MOST_BYTES + 1
    } else {
        HEADER_BYTES
    };
    let mut bytes = Vec::new();
    let read = File::open(path).and_then(|file| file.take(most).read_to_end(&mut bytes));
    if read.is_err() {
        return Verdict::Unreadable;
    }
    if let Some((width, height)) = pixel_size(&bytes) {
        return if width.max(height) > MOST_PIXELS {
            Verdict::TooLarge
        } else {
            Verdict::Draw
        };
    }
    if media != "image/svg+xml" || std::str::from_utf8(&bytes).is_err() || !is_svg(&bytes) {
        return Verdict::Unreadable;
    }
    if bytes.len() as u64 > SVG_MOST_BYTES {
        Verdict::TooLarge
    } else if reaches_out(&bytes) {
        Verdict::ReachesOut
    } else {
        Verdict::Draw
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

/// Whether text is an SVG drawing: after any byte order mark, XML declaration, comments,
/// processing instructions and document type, its first element is `svg`, in any case and
/// with any namespace prefix.
fn is_svg(text: &[u8]) -> bool {
    let mut rest = text.strip_prefix(b"\xef\xbb\xbf").unwrap_or(text);
    loop {
        rest = rest.trim_ascii_start();
        let skipped = if rest.starts_with(b"<?") {
            after(rest, b"?>")
        } else if rest.starts_with(b"<!--") {
            after(rest, b"-->")
        } else if rest.len() >= 9 && rest[..9].eq_ignore_ascii_case(b"<!doctype") {
            after_doctype(rest)
        } else {
            break;
        };
        match skipped {
            Some(next) => rest = next,
            None => return false,
        }
    }
    match rest.strip_prefix(b"<") {
        Some(tag) => tag_name(tag).is_some_and(|name| name.eq_ignore_ascii_case(b"svg")),
        None => false,
    }
}

/// The local name of the tag that starts `tag`, without its prefix, when a space, `>` or
/// `/` ends it.
fn tag_name(tag: &[u8]) -> Option<&[u8]> {
    let end = tag
        .iter()
        .position(|b| b.is_ascii_whitespace() || matches!(b, b'>' | b'/'))?;
    let name = &tag[..end];
    Some(match name.iter().rposition(|b| *b == b':') {
        Some(colon) => &name[colon + 1..],
        None => name,
    })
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

/// Whether an SVG holds an `image` or `feImage` element, under any prefix and in any case,
/// which usvg loads from any path it names, or declares an XML entity, whose text could
/// become such an element once expanded.
fn reaches_out(svg: &[u8]) -> bool {
    let entity = svg
        .windows(8)
        .any(|window| window.eq_ignore_ascii_case(b"<!entity"));
    let linking = |at: usize| {
        tag_name(&svg[at + 1..]).is_some_and(|name| {
            name.eq_ignore_ascii_case(b"image") || name.eq_ignore_ascii_case(b"feimage")
        })
    };
    entity || (0..svg.len()).any(|at| svg[at] == b'<' && linking(at))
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
        assert_eq!(
            verdict(&file("plot.png", &png(640, 480)), "image/png"),
            Verdict::Draw
        );
        assert_eq!(
            verdict(&file("wide.png", &png(20_000, 100)), "image/png"),
            Verdict::TooLarge
        );
        assert_eq!(
            verdict(&file("tall.png", &png(100, 4097)), "image/png"),
            Verdict::TooLarge
        );
        assert_eq!(
            verdict(&file("text.png", b"not a picture"), "image/png"),
            Verdict::Unreadable,
            "whatever the log says of it"
        );
        assert_eq!(
            verdict(&file("gif.png", b"GIF89a\x40\x01\xf0\x00"), "image/png"),
            Verdict::Draw,
            "the bytes say what it is"
        );
        assert_eq!(
            verdict(
                &file("photo.heic", b"\x00\x00\x00\x18ftypheic"),
                "image/heic"
            ),
            Verdict::Unreadable
        );
        assert_eq!(
            verdict(&PathBuf::from("/nowhere/at/all.png"), "image/png"),
            Verdict::Unreadable
        );
    }

    #[test]
    fn an_svg_is_drawn_only_when_it_reads_no_other_file() {
        let plain = br#"<svg xmlns="http://www.w3.org/2000/svg"><path d="M0 0h9"/></svg>"#;
        assert_eq!(
            verdict(&file("plain.svg", plain), "image/svg+xml"),
            Verdict::Draw
        );
        for (name, svg) in [
            ("linked.svg", r#"<svg><image href="/etc/passwd"/></svg>"#),
            ("prefixed.svg", r#"<s:svg><s:Image href="a.png"/></s:svg>"#),
            ("filtered.svg", r#"<svg><feImage href="b.png"/></svg>"#),
            (
                "entity.svg",
                r#"<!DOCTYPE svg [<!ENTITY i "x">]><svg>&i;</svg>"#,
            ),
        ] {
            assert_eq!(
                verdict(&file(name, svg.as_bytes()), "image/svg+xml"),
                Verdict::ReachesOut,
                "{name}"
            );
        }
        let gzip = file("packed.svg", b"\x1f\x8b\x08\x00");
        assert_eq!(verdict(&gzip, "image/svg+xml"), Verdict::Unreadable);
        let huge = format!("<svg>{}</svg>", " ".repeat(8_000_001));
        assert_eq!(
            verdict(&file("huge.svg", huge.as_bytes()), "image/svg+xml"),
            Verdict::TooLarge
        );
    }
}
