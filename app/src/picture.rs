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
use std::time::SystemTime;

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

/// Why a picture shows as a file row, in words, by what the window found in its bytes and
/// the media type opsi logged it as; none when the verdict allows drawing it.
pub fn not_shown(verdict: Verdict, media: &str) -> Option<&'static str> {
    match verdict {
        Verdict::Draw => None,
        Verdict::TooLarge => Some("too large to show here"),
        Verdict::Unreadable if media == "image/svg+xml" => {
            Some("pictures of this kind are not shown here")
        }
        Verdict::Unreadable => Some("cannot be shown here"),
    }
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
/// the very bytes that were judged, for the window to draw, with the file's stamp as it
/// was opened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checked {
    pub verdict: Verdict,
    pub picture: Option<(Kind, Vec<u8>)>,
    pub stamp: Option<Stamp>,
}

/// A file's length and when it was last written: once its bytes change, so does this.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stamp {
    length: u64,
    written: Option<SystemTime>,
}

impl Stamp {
    fn of(metadata: &std::fs::Metadata) -> Stamp {
        Stamp {
            length: metadata.len(),
            written: metadata.modified().ok(),
        }
    }
}

/// The stamp of the file at `path`; none when it cannot be read. Reads the disk, so it
/// runs away from the window.
pub fn stamp(path: &Path) -> Option<Stamp> {
    std::fs::metadata(path)
        .ok()
        .map(|metadata| Stamp::of(&metadata))
}

/// Reads the file at `path` once and judges what it read: see `judge`. A file that does not
/// start as a picture is not read further. Reads the disk, so it runs away from the window.
pub fn read(path: &Path) -> Checked {
    let Ok(file) = File::open(path) else {
        return Checked {
            verdict: Verdict::Unreadable,
            picture: None,
            stamp: None,
        };
    };
    let stamp = file.metadata().ok().map(|metadata| Stamp::of(&metadata));
    let refused = |verdict| Checked {
        verdict,
        picture: None,
        stamp,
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
            stamp,
        },
        (verdict, _) => refused(verdict),
    }
}

/// What the window may do with a picture's bytes: draw a PNG, JPEG, GIF or WebP whose
/// header gives a size of at most `MOST_PIXELS` on a side and, when it has more than one
/// frame, at most `MOST_FRAME_PIXELS` in all of them, counted without decoding any. A GIF
/// or WebP is drawn only when `gif` or `webp` reads all of it.
pub fn judge(bytes: &[u8]) -> Verdict {
    let Some(Shape {
        width,
        height,
        frames,
    }) = shape(bytes)
    else {
        return Verdict::Unreadable;
    };
    if width.min(height) == 0 {
        return Verdict::Unreadable;
    }
    if width.max(height) > MOST_PIXELS {
        return Verdict::TooLarge;
    }
    let all = (u64::from(width) * u64::from(height)).saturating_mul(u64::from(frames));
    if frames > 1 && all > MOST_FRAME_PIXELS {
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

/// What a picture's bytes say of its size and frames, by its kind; none for bytes that are
/// no picture the window draws.
fn shape(bytes: &[u8]) -> Option<Shape> {
    match kind(bytes)? {
        Kind::Png | Kind::Jpeg => pixel_size(bytes).map(|(width, height)| Shape {
            width,
            height,
            frames: 1,
        }),
        Kind::Gif => gif(bytes),
        Kind::Webp => webp(bytes),
    }
}

/// The size of a picture and how many frames the window decodes of it, each as large as the
/// whole picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Shape {
    width: u32,
    height: u32,
    frames: u32,
}

/// The bytes of a picture not yet read.
struct Rest<'a>(&'a [u8]);

impl<'a> Rest<'a> {
    fn take(&mut self, count: usize) -> Option<&'a [u8]> {
        if count > self.0.len() {
            return None;
        }
        let (taken, rest) = self.0.split_at(count);
        self.0 = rest;
        Some(taken)
    }

    fn byte(&mut self) -> Option<u8> {
        Some(self.take(1)?[0])
    }
}

fn le16(bytes: &[u8], at: usize) -> u32 {
    u32::from(u16::from_le_bytes([bytes[at], bytes[at + 1]]))
}

fn le24(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], 0])
}

fn le32(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

/// The size in bytes of the colour table a GIF's packed flags give.
fn gif_table(flags: u8) -> usize {
    if flags & 0x80 == 0 {
        0
    } else {
        3 << ((flags & 7) + 1)
    }
}

/// A GIF's screen and frames, when its bytes are exactly a header, a screen, extension
/// blocks the format defines and frames, each with well-formed blocks of data, and the
/// trailer, with nothing after it. Each frame lies inside the screen and has a colour
/// table, and its codes end, with none the decoder refuses, once they give all its pixels.
/// GIF's decoder loops for ever on some blocks and codes it cannot read, and decodes a frame
/// as large as its own header says, so a GIF it could read otherwise than this is no picture.
fn gif(bytes: &[u8]) -> Option<Shape> {
    let mut rest = Rest(bytes.get(6..)?);
    let screen = rest.take(7)?;
    let (width, height, global) = (le16(screen, 0), le16(screen, 2), screen[4]);
    rest.take(gif_table(global))?;
    let mut frames: u32 = 0;
    loop {
        match rest.byte()? {
            0x21 => match rest.byte()? {
                // A graphic control block holds four bytes, and the decoder reads any
                // other for ever.
                0xf9 => {
                    let control = rest.take(6)?;
                    if control[0] != 4 || control[5] != 0 {
                        return None;
                    }
                }
                0x01 | 0xfe | 0xff => gif_blocks(&mut rest)?,
                _ => return None,
            },
            0x2c => {
                let frame = rest.take(9)?;
                let (left, top) = (le16(frame, 0), le16(frame, 2));
                let (across, down, flags) = (le16(frame, 4), le16(frame, 6), frame[8]);
                let inside =
                    across > 0 && down > 0 && left + across <= width && top + down <= height;
                if !inside || (flags & 0x80 == 0 && global & 0x80 == 0) {
                    return None;
                }
                rest.take(gif_table(flags))?;
                let code_size = rest.byte()?;
                if !(2..=8).contains(&code_size) {
                    return None;
                }
                let mut codes = Lzw::new(code_size);
                loop {
                    match rest.byte()? {
                        0 => break,
                        length => {
                            for &byte in rest.take(usize::from(length))? {
                                codes.read(byte)?;
                            }
                        }
                    }
                }
                if !codes.ended || codes.pixels != u64::from(across * down) {
                    return None;
                }
                frames += 1;
            }
            0x3b if rest.0.is_empty() && frames > 0 => {
                return Some(Shape {
                    width,
                    height,
                    frames,
                });
            }
            _ => return None,
        }
    }
}

/// Reads past a GIF's blocks of data, each its length and then that many bytes, up to the
/// empty one that ends them.
fn gif_blocks(rest: &mut Rest) -> Option<()> {
    loop {
        match rest.byte()? {
            0 => return Some(()),
            length => rest.take(usize::from(length))?,
        };
    }
}

/// A GIF frame's LZW codes followed as GIF's decoder reads them, without making a pixel:
/// how many pixels they give, and whether the end code has come.
struct Lzw {
    code_size: u8,
    width: u8,
    next: u16,
    last: Option<u16>,
    /// How many pixels each code in the table gives.
    lengths: Vec<u32>,
    bits: u32,
    held: u8,
    pixels: u64,
    ended: bool,
}

impl Lzw {
    fn new(code_size: u8) -> Lzw {
        let mut lengths = vec![0; 4096];
        lengths[..1 << code_size].fill(1);
        Lzw {
            code_size,
            width: code_size + 1,
            next: (1 << code_size) + 2,
            last: None,
            lengths,
            bits: 0,
            held: 0,
            pixels: 0,
            ended: false,
        }
    }

    /// Reads the codes `byte` completes; none on a code the decoder refuses. Nothing after
    /// the end code is read, as the decoder reads nothing after it.
    fn read(&mut self, byte: u8) -> Option<()> {
        if self.ended {
            return Some(());
        }
        self.bits |= u32::from(byte) << self.held;
        self.held += 8;
        while !self.ended && self.held >= self.width {
            let code = (self.bits & ((1 << self.width) - 1)) as u16;
            self.bits >>= self.width;
            self.held -= self.width;
            self.code(code)?;
        }
        Some(())
    }

    fn code(&mut self, code: u16) -> Option<()> {
        let clear = 1 << self.code_size;
        if code == clear {
            self.width = self.code_size + 1;
            self.next = clear + 2;
            self.last = None;
            return Some(());
        }
        if code == clear + 1 {
            self.ended = true;
            return Some(());
        }
        let length = match self.last {
            None if code < self.next => 1,
            Some(_) if code < self.next => self.lengths[usize::from(code)],
            Some(last) if code == self.next => self.lengths[usize::from(last)] + 1,
            _ => return None,
        };
        if let Some(last) = self.last
            && self.next < 4096
        {
            self.lengths[usize::from(self.next)] = self.lengths[usize::from(last)] + 1;
            if self.next >= (1 << self.width) - 1 && self.width < 12 {
                self.width += 1;
            }
            self.next += 1;
        }
        self.pixels += u64::from(length);
        self.last = Some(code);
        Some(())
    }
}

/// One chunk of a WebP: its name and what it holds, without the byte that pads it.
struct Chunk<'a> {
    name: &'a [u8],
    data: &'a [u8],
}

/// A WebP's size and frames, when its RIFF size is the file's, its chunks fill it exactly,
/// each padded to an even length, and they are what WebP's decoder reads as this walk does.
/// The first chunk decides the kind: a lone `VP8 ` or `VP8L` picture, or a `VP8X` header
/// of ten bytes, then one picture, or `ANIM` and frames in a row, which the decoder reads one
/// after another. No chunk but `ANMF` comes twice. Every picture's own header gives the
/// size it is drawn at, since the decoder makes room for that size before it compares.
fn webp(bytes: &[u8]) -> Option<Shape> {
    let riff = bytes.get(4..8)?;
    if u64::from(le32(riff, 0)) + 8 != bytes.len() as u64 {
        return None;
    }
    let mut rest = Rest(bytes.get(12..)?);
    let mut chunks = Vec::new();
    while !rest.0.is_empty() {
        let head = rest.take(8)?;
        let size = le32(head, 4) as usize;
        let data = rest.take(size)?;
        rest.take(size % 2)?;
        let name = &head[..4];
        if name != b"ANMF" && chunks.iter().any(|chunk: &Chunk| chunk.name == name) {
            return None;
        }
        chunks.push(Chunk { name, data });
    }
    let (first, others) = chunks.split_first()?;
    match first.name {
        b"VP8 " | b"VP8L" if others.is_empty() => {
            let (width, height) = webp_picture(first)?;
            Some(Shape {
                width,
                height,
                frames: 1,
            })
        }
        b"VP8X" if first.data.len() == 10 => webp_extended(first.data, others),
        _ => None,
    }
}

/// The size and frames of a WebP whose `VP8X` header is `header`, and whose other chunks,
/// in order, are `chunks`.
fn webp_extended(header: &[u8], chunks: &[Chunk]) -> Option<Shape> {
    let flags = header[0];
    let (width, height) = (le24(header, 4) + 1, le24(header, 7) + 1);
    let named = |name: &[u8]| chunks.iter().position(|chunk| chunk.name == name);
    let metadata = (flags & 0x08 == 0 || named(b"EXIF").is_some())
        && (flags & 0x04 == 0 || named(b"XMP ").is_some());
    if !metadata {
        return None;
    }
    if flags & 0x02 == 0 {
        if named(b"ANIM").is_some() || named(b"ANMF").is_some() {
            return None;
        }
        let picture = match (named(b"VP8 "), named(b"VP8L"), named(b"ALPH")) {
            (Some(at), None, alpha) if alpha.is_some() || flags & 0x10 == 0 => at,
            (None, Some(at), None) => at,
            _ => return None,
        };
        let drawn = webp_picture(&chunks[picture])?;
        return (drawn == (width, height)).then_some(Shape {
            width,
            height,
            frames: 1,
        });
    }
    let stills = [b"VP8 ", b"VP8L", b"ALPH"].map(|name| named(name));
    let anim = named(b"ANIM").map(|at| chunks[at].data.len());
    let first = named(b"ANMF")?;
    if stills.iter().any(Option::is_some) || anim != Some(6) {
        return None;
    }
    let mut frames: u32 = 0;
    for chunk in &chunks[first..] {
        if chunk.name != b"ANMF" {
            break;
        }
        webp_frame(chunk.data, width, height)?;
        frames += 1;
    }
    let all = chunks.iter().filter(|chunk| chunk.name == b"ANMF").count();
    (all == frames as usize).then_some(Shape {
        width,
        height,
        frames,
    })
}

/// Checks one `ANMF` frame of a WebP on a canvas `width` by `height`: it lies on the canvas,
/// and holds a `VP8L` picture, or a `VP8 ` one with or without its `ALPH`, of its own size,
/// within the frame's chunk.
fn webp_frame(data: &[u8], width: u32, height: u32) -> Option<()> {
    if data.len() < 32 || data.len() % 2 == 1 {
        return None;
    }
    let (left, top) = (le24(data, 0) * 2, le24(data, 3) * 2);
    let (across, down) = (le24(data, 6) + 1, le24(data, 9) + 1);
    if left + across > width || top + down > height {
        return None;
    }
    let mut rest = Rest(&data[16..]);
    let mut chunk = || {
        let head = rest.take(8)?;
        let size = le32(head, 4) as usize;
        let data = rest.take(size)?;
        rest.take(size % 2)?;
        Some(Chunk {
            name: &head[..4],
            data,
        })
    };
    let picture = match chunk()? {
        alpha if alpha.name == b"ALPH" => {
            let picture = chunk()?;
            (picture.name == b"VP8 ").then_some(picture)?
        }
        picture => picture,
    };
    (webp_picture(&picture)? == (across, down)).then_some(())
}

/// The size a `VP8 ` or `VP8L` chunk's own header gives: a key frame's, or a lossless
/// picture's of version 0.
fn webp_picture(chunk: &Chunk) -> Option<(u32, u32)> {
    let data = chunk.data;
    match chunk.name {
        b"VP8 " => {
            let head = data.get(..10)?;
            let key = head[0] & 1 == 0 && head[3..6] == [0x9d, 0x01, 0x2a];
            key.then(|| (le16(head, 6) & 0x3fff, le16(head, 8) & 0x3fff))
        }
        b"VP8L" => {
            let head = data.get(..5)?;
            let bits = le32(head, 1);
            (head[0] == 0x2f && bits >> 29 == 0)
                .then(|| ((bits & 0x3fff) + 1, ((bits >> 14) & 0x3fff) + 1))
        }
        _ => None,
    }
}

/// The width and height a PNG or JPEG gives in its header, told apart by its signature;
/// none for any other bytes.
fn pixel_size(bytes: &[u8]) -> Option<(u32, u32)> {
    let be16 = |at: usize| Some(u16::from_be_bytes([*bytes.get(at)?, *bytes.get(at + 1)?]));
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        if bytes.get(12..16)? != b"IHDR" {
            return None;
        }
        let width = u32::from_be_bytes(bytes.get(16..20)?.try_into().ok()?);
        let height = u32::from_be_bytes(bytes.get(20..24)?.try_into().ok()?);
        return Some((width, height));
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
/// it, and a frame that uses more than fit keeps all it uses. A frame that uses none of
/// them lets go of them all.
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

    /// Lets go of the picture kept by `key`, and hands it back to be freed.
    pub fn forget(&mut self, key: &K) -> Option<V> {
        let entry = self.all.remove(key)?;
        self.weight -= entry.weight;
        Some(entry.value)
    }

    /// Whether the caller should see that `end_frame` runs once this frame is drawn: true
    /// the first time it is asked in a frame.
    pub fn frame_needs_ending(&mut self) -> bool {
        !std::mem::replace(&mut self.ending, true)
    }

    /// Ends the frame: lets go of the pictures used longest ago while too many are kept,
    /// none used in this frame, or of all when it used none, and hands them back to be
    /// freed.
    pub fn end_frame(&mut self) -> Vec<V> {
        let frame = self.frame;
        self.frame += 1;
        self.ending = false;
        if self.all.values().all(|entry| entry.used < frame) {
            self.weight = 0;
            return self.all.drain().map(|(_, entry)| entry.value).collect();
        }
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
mod moving;

#[cfg(test)]
mod tests {
    use super::{Kept, MOST_BYTES, Verdict, not_shown, read, stamp};
    use crate::scratch::Scratch;
    use std::path::{Path, PathBuf};

    fn verdict(path: &Path) -> Verdict {
        read(path).verdict
    }

    fn file(dir: &Scratch, name: &str, bytes: &[u8]) -> PathBuf {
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
        let dir = Scratch::new("picture-raster");
        assert_eq!(
            verdict(&file(&dir, "plot.png", &png(640, 480))),
            Verdict::Draw
        );
        assert_eq!(
            verdict(&file(&dir, "wide.png", &png(20_000, 100))),
            Verdict::TooLarge
        );
        assert_eq!(
            verdict(&file(&dir, "tall.png", &png(100, 4097))),
            Verdict::TooLarge
        );
        for (name, header) in [
            ("flat.png", png(640, 0)),
            ("thin.png", png(0, 480)),
            ("none.gif", b"GIF89a\x00\x00\x00\x00".to_vec()),
        ] {
            assert_eq!(
                verdict(&file(&dir, name, &header)),
                Verdict::Unreadable,
                "{name}: a side of no pixels is no picture"
            );
        }
        assert_eq!(
            verdict(&file(&dir, "text.png", b"not a picture")),
            Verdict::Unreadable,
            "whatever its name says"
        );
        assert_eq!(
            verdict(&file(&dir, "png.gif", &png(320, 240))),
            Verdict::Draw,
            "the bytes say what it is"
        );
        assert_eq!(
            verdict(&file(&dir, "photo.heic", b"\x00\x00\x00\x18ftypheic")),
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
    fn a_frame_asked_to_end_by_many_callers_ends_once() {
        let mut kept: Kept<u32, u32> = Kept::new(100, u64::MAX);
        kept.keep(0, 0, 1);
        assert!(kept.frame_needs_ending(), "the window's first ask");
        assert!(!kept.frame_needs_ending(), "prose asks in the same frame");
        assert!(kept.end_frame().is_empty());
        assert!(
            kept.frame_needs_ending(),
            "the next frame, which draws nothing"
        );
        assert_eq!(kept.end_frame(), [0]);
        assert!(
            kept.frame_needs_ending(),
            "a frame with nothing kept still ends"
        );
        assert!(kept.end_frame().is_empty());
    }

    #[test]
    fn a_frame_that_draws_none_of_the_pictures_lets_go_of_them_all() {
        let mut kept: Kept<u32, u32> = Kept::new(100, u64::MAX);
        kept.keep(0, 0, 1);
        kept.keep(1, 1, 1);
        assert!(kept.end_frame().is_empty());
        kept.get(&1);
        assert!(
            kept.end_frame().is_empty(),
            "a frame that draws one keeps both"
        );
        let mut gone = kept.end_frame();
        gone.sort();
        assert_eq!(gone, [0, 1], "a frame that draws none");
        assert_eq!(kept.get(&1), None);
        kept.keep(2, 2, 6);
        assert!(kept.end_frame().is_empty());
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

    #[test]
    fn a_pictures_stamp_follows_its_bytes() {
        let dir = Scratch::new("picture-stamp");
        let path = file(&dir, "stamped.png", &png(10, 10));
        let read = read(&path).stamp;
        assert!(read.is_some());
        assert_eq!(stamp(&path), read, "unchanged");
        std::fs::write(&path, png(20, 10)).unwrap();
        let earlier = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(9);
        let file = std::fs::File::options().write(true).open(&path).unwrap();
        file.set_modified(earlier).unwrap();
        assert_ne!(stamp(&path), read, "the same length, written again");
        assert_eq!(stamp(Path::new("/nowhere/at/all.png")), None);
    }

    #[test]
    fn a_picture_kept_can_be_forgotten() {
        let mut kept: Kept<u32, u32> = Kept::new(1, 10);
        kept.keep(0, 0, 8);
        assert_eq!(kept.forget(&0), Some(0));
        assert_eq!(kept.forget(&0), None);
        kept.keep(1, 1, 8);
        assert!(
            kept.end_frame().is_empty(),
            "the one forgotten weighs nothing"
        );
    }

    #[test]
    fn a_file_too_large_to_read_is_not_drawn() {
        let dir = Scratch::new("picture-huge");
        let path = file(&dir, "huge.png", &png(10, 10));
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
        let dir = Scratch::new("picture-svg");
        let plain = br#"<svg xmlns="http://www.w3.org/2000/svg" width="9" height="9"><path d="M0 0h9"/></svg>"#;
        assert_eq!(
            verdict(&file(&dir, "plain.svg", plain)),
            Verdict::Unreadable
        );
        assert_eq!(
            verdict(&file(&dir, "plain.png", plain)),
            Verdict::Unreadable
        );
    }

    #[test]
    fn not_shown_names_why_a_picture_falls_back_to_a_file_row() {
        assert_eq!(not_shown(Verdict::Draw, "image/png"), None);
        assert_eq!(
            not_shown(Verdict::TooLarge, "image/png"),
            Some("too large to show here")
        );
        assert_eq!(
            not_shown(Verdict::TooLarge, "image/svg+xml"),
            Some("too large to show here")
        );
        assert_eq!(
            not_shown(Verdict::Unreadable, "image/svg+xml"),
            Some("pictures of this kind are not shown here")
        );
        assert_eq!(
            not_shown(Verdict::Unreadable, "image/png"),
            Some("cannot be shown here")
        );
    }
}
